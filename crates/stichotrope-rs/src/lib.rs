//! A block profiler in the CppProfiler / Stichotrope family.
//!
//! A call site opens a block on a track, and the block's [`Guard`] closes it when it drops. The
//! results ([`take`]) carry, per block, its hits, inclusive and exclusive time, minimum and maximum,
//! and bytes. Every time is in nanoseconds, taken from `std::time::Instant` (wall time).
//!
//! This is the frozen public surface. The bodies are no-ops until the `profiler_crate` leaf
//! of the rdm read-path campaign fills them in, so a consumer can already build against every
//! name and signature here.

#![forbid(unsafe_code)]

mod accum;
mod registry;

use std::borrow::Cow;
use std::io;
use std::marker::PhantomData;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Instant;

#[doc(hidden)]
pub use registry::Site;

/// Number of tracks (lanes). A track index is a `u8`.
pub const TRACKS: usize = 8;
/// Number of block slots. A slot index is a `u16`. Sites registered past this share one overflow
/// slot, which the results report.
pub const BLOCKS: usize = 1024;

// CAST: usize -> usize widening of a `u8` / `u16` maximum, in a const context where `From` is not
// available; the asserts prove the capacities fit their index types.
const _: () = assert!(TRACKS - 1 <= u8::MAX as usize);
const _: () = assert!(BLOCKS - 1 <= u16::MAX as usize);

/// The 13 columns of [`write_csv`]: Stichotrope's nine first, so its readers still work, then the
/// four this port adds.
pub const CSV_COLUMNS: [&str; 13] = [
    "Track",
    "Block Name",
    "Hit Count",
    "Total Time (ns)",
    "Avg Time (ns)",
    "Min Time (ns)",
    "Max Time (ns)",
    "% Track",
    "% Total",
    "Exclusive Time (ns)",
    "Bytes",
    "File",
    "Line",
];

/// An open block. Its `Drop` closes the block, adding its inclusive time, exclusive time, minimum,
/// maximum and bytes to the block's slot. Build one with [`block!`] or [`function!`], never by
/// binding the result to `_`, which drops it at once.
///
/// A guard belongs to the thread that opened it, so it is neither `Send` nor `Sync`. One opened on a
/// disabled track is inert: it reads no clock, touches no thread state and records nothing.
#[must_use = "a Guard closes its block when dropped: bind it to a named variable"]
#[derive(Debug)]
pub struct Guard {
    /// When the block opened. `None` is an inert guard (its track was off at open).
    start: Option<Instant>,
    /// The parent's child total at open, handed back at close.
    saved_child_ns: u64,
    bytes: u64,
    slot: u16,
    /// Closing adds to the opening thread's accumulator, so the guard stays on that thread.
    _thread_bound: PhantomData<*const ()>,
}

impl Guard {
    /// Open a block at `site`. The macros call this with their own `static` [`Site`].
    ///
    /// The clock is read last, after the site is registered and the thread's state is set up, so the
    /// block does not time its own set-up.
    #[doc(hidden)]
    #[inline]
    pub fn open(site: &'static Site) -> Self {
        let mut guard = Self {
            start: None,
            saved_child_ns: 0,
            bytes: 0,
            slot: 0,
            _thread_bound: PhantomData,
        };
        if TRACK_MASK.load(Ordering::Relaxed) & (1_u32 << site.track()) == 0 {
            return guard;
        }
        guard.slot = site.slot();
        let Some(saved_child_ns) = accum::open_child() else {
            return guard;
        };
        guard.saved_child_ns = saved_child_ns;
        guard.start = Some(Instant::now());
        guard
    }

    /// Add `n` bytes to this block, for a size known only after the work (a read's length).
    #[inline]
    pub fn add_bytes(&mut self, n: usize) {
        // `try_from` saturates; a `usize` fits a `u64` on every supported target.
        self.bytes = self
            .bytes
            .saturating_add(u64::try_from(n).unwrap_or(u64::MAX));
    }
}

impl Drop for Guard {
    #[inline]
    fn drop(&mut self) {
        let Some(start) = self.start else {
            return;
        };
        let inclusive_ns = u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX);
        accum::close(self.slot, inclusive_ns, self.saved_child_ns, self.bytes);
    }
}

/// One bit per track, set when the track records. Read with one relaxed load at each open.
static TRACK_MASK: AtomicU32 = AtomicU32::new((1 << TRACKS) - 1);

/// The instant of the first use of the profiler: the start of the first wall-clock window.
fn epoch() -> Instant {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    *EPOCH.get_or_init(Instant::now)
}

/// Where the current wall-clock window began, in ns after [`epoch`].
static WINDOW_START_NS: AtomicU64 = AtomicU64::new(0);

/// Start a new window and return the length in ns of the one that just ended.
fn restart_window() -> u64 {
    let now = u64::try_from(epoch().elapsed().as_nanos()).unwrap_or(u64::MAX);
    now.saturating_sub(WINDOW_START_NS.swap(now, Ordering::Relaxed))
}

/// The longest track name, in bytes.
const TRACK_NAME_BYTES: usize = 32;

/// The name given by [`set_name`].
static NAME: Mutex<String> = Mutex::new(String::new());

/// The names given by [`set_track_name`], by track.
static TRACK_NAMES: Mutex<[String; TRACKS]> = Mutex::new([const { String::new() }; TRACKS]);

/// Lock `mutex`, taking over a poisoned one: these hold plain strings, which a panic cannot leave
/// half written.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn track_name(track: u8) -> String {
    lock(&TRACK_NAMES)
        .get(usize::from(track))
        .cloned()
        .unwrap_or_default()
}

/// The name of a function from the `type_name` of a nested `fn f`. Used by [`function!`].
#[doc(hidden)]
#[inline]
pub fn function_name(nested: &'static str) -> &'static str {
    nested.strip_suffix("::f").unwrap_or(nested)
}

/// The `static` site of one `block!` or `function!` expansion. Not part of the surface.
#[doc(hidden)]
#[macro_export]
macro_rules! __site {
    ($track:expr, $name:expr) => {{
        static SITE: $crate::Site = $crate::Site::new($track, || $name, file!(), line!());
        &SITE
    }};
}

/// Time the rest of the enclosing scope as the block `"name"` on `track` (a `u8` below
/// [`TRACKS`], known at compile time).
///
/// The guard is bound to a hidden variable, so it lives to the end of the scope. Three forms:
/// `block!(track, "name")`, `block!(track, "name", bytes = n)` with `n: usize` known at the open, and
/// `block!(let mut g = track, "name")`, which names the guard `g` so `g.add_bytes(n)` can run later.
#[macro_export]
macro_rules! block {
    (let mut $guard:ident = $track:expr, $name:expr $(,)?) => {
        let mut $guard = $crate::Guard::open($crate::__site!($track, $name));
    };
    ($track:expr, $name:expr, bytes = $bytes:expr $(,)?) => {
        let mut _stichotrope_guard = $crate::Guard::open($crate::__site!($track, $name));
        _stichotrope_guard.add_bytes($bytes);
    };
    ($track:expr, $name:expr $(,)?) => {
        let _stichotrope_guard = $crate::Guard::open($crate::__site!($track, $name));
    };
}

/// Time the rest of the enclosing function as a block on `track`, named after the function.
/// Not called `track!`, which would read as the lane.
#[macro_export]
macro_rules! function {
    ($track:expr $(,)?) => {
        let _stichotrope_guard = $crate::Guard::open({
            fn f() {}
            $crate::__site!(
                $track,
                $crate::function_name(::std::any::type_name_of_val(&f))
            )
        });
    };
}

/// One track of the results: a lane and the sum of its blocks' exclusive times.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProfileTrack {
    /// The track index, below [`TRACKS`].
    pub track: u8,
    /// The name given by [`set_track_name`], or empty.
    pub name: String,
    /// Sum of the exclusive times of the track's blocks, in ns.
    pub exclusive_ns: u64,
    /// Sum of the hits of the track's blocks.
    pub hits: u64,
}

/// One block of the results. Every time is in ns.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProfileBlock {
    /// The track the site opened it on.
    pub track: u8,
    /// The site's name.
    pub name: &'static str,
    /// The site's `file!()`.
    pub file: &'static str,
    /// The site's `line!()`.
    pub line: u32,
    /// How many times the block closed.
    pub hits: u64,
    /// Total time between open and close, children included, in ns.
    pub inclusive_ns: u64,
    /// Inclusive time minus the children's, in ns.
    pub exclusive_ns: u64,
    /// The shortest single close (inclusive), in ns.
    pub min_ns: u64,
    /// The longest single close (inclusive), in ns.
    pub max_ns: u64,
    /// Bytes added at open or through [`Guard::add_bytes`].
    pub bytes: u64,
}

impl ProfileBlock {
    /// Throughput in MB/s (10^6 bytes per second): bytes over **inclusive** seconds. This is the one
    /// place MB/s is computed, on every path. `None` without bytes or without time.
    #[must_use]
    pub fn mb_per_s(&self) -> Option<f64> {
        if self.bytes == 0 || self.inclusive_ns == 0 {
            return None;
        }
        // CAST: u64 -> f64; a byte count and a nanosecond count lose precision only past 2^53.
        let (bytes, ns) = (self.bytes as f64, self.inclusive_ns as f64);
        Some(bytes / 1e6 / (ns / 1e9))
    }
}

/// What [`take`] returns, merged over threads.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProfilerResults {
    /// The name given by [`set_name`].
    pub name: String,
    /// Wall time of the window this result closes, in ns: from the last [`take`] or [`reset`], or from
    /// the first use of the profiler, to this [`take`].
    pub wall_ns: u64,
    /// The tracks that have hits.
    pub tracks: Vec<ProfileTrack>,
    /// The blocks that have hits.
    pub blocks: Vec<ProfileBlock>,
}

/// Merge every thread's accumulators into one result and zero them. The site registry is kept. It also
/// restarts the wall clock, so successive calls report successive windows, and
/// [`ProfilerResults::wall_ns`] is the length of the window the sums cover.
///
/// Call it once the threads under measurement have finished: a thread still closing guards can lose
/// or double a count at the boundary, and nothing worse. A thread that ended before `take()` is still
/// counted, once.
#[must_use]
pub fn take() -> ProfilerResults {
    let wall_ns = restart_window();
    let totals = accum::drain();
    let entries = registry::snapshot();
    let mut per_track = [(0_u64, 0_u64); TRACKS];
    let mut blocks = Vec::new();
    for (slot, total) in totals.iter().enumerate() {
        if total.hits == 0 {
            continue;
        }
        let Some(entry) = registry::describe(&entries, slot) else {
            continue;
        };
        if let Some((exclusive_ns, hits)) = per_track.get_mut(usize::from(entry.track)) {
            *exclusive_ns = exclusive_ns.saturating_add(total.exclusive_ns);
            *hits = hits.saturating_add(total.hits);
        }
        blocks.push(ProfileBlock {
            track: entry.track,
            name: entry.name,
            file: entry.file,
            line: entry.line,
            hits: total.hits,
            inclusive_ns: total.inclusive_ns,
            exclusive_ns: total.exclusive_ns,
            min_ns: total.min_ns,
            max_ns: total.max_ns,
            bytes: total.bytes,
        });
    }
    let tracks = (0_u8..)
        .zip(per_track)
        .filter(|&(_, (_, hits))| hits > 0)
        .map(|(track, (exclusive_ns, hits))| ProfileTrack {
            track,
            name: track_name(track),
            exclusive_ns,
            hits,
        })
        .collect();
    ProfilerResults {
        name: lock(&NAME).clone(),
        wall_ns,
        tracks,
        blocks,
    }
}

/// Zero every accumulator and restart the wall clock, as [`take`] does, without building results.
/// The site registry is kept.
pub fn reset() {
    let _ = restart_window();
    let _ = accum::drain();
}

/// Name the process-wide profiler, for [`ProfilerResults::name`].
pub fn set_name(name: &str) {
    name.clone_into(&mut lock(&NAME));
}

/// Name `track`, truncated to 32 bytes (at a character boundary). A `track` of [`TRACKS`] or more is
/// ignored.
pub fn set_track_name(track: u8, name: &str) {
    let mut names = lock(&TRACK_NAMES);
    if let Some(slot) = names.get_mut(usize::from(track)) {
        let cut = (0..=name.len().min(TRACK_NAME_BYTES))
            .rev()
            .find(|&at| name.is_char_boundary(at))
            .unwrap_or(0);
        // INDEX: `cut` is a char boundary at or below `name.len()`, found just above.
        name[..cut].clone_into(slot);
    }
}

/// Switch `track` on or off at run time: one relaxed load at each open. A disabled track records
/// nothing.
///
/// The switch is read when a block opens, so a block opened while its track was on still records at
/// close. A `track` of [`TRACKS`] or more is ignored.
pub fn set_track_enabled(track: u8, enabled: bool) {
    if usize::from(track) >= TRACKS {
        return;
    }
    let bit = 1_u32 << track;
    if enabled {
        TRACK_MASK.fetch_or(bit, Ordering::Relaxed);
    } else {
        TRACK_MASK.fetch_and(!bit, Ordering::Relaxed);
    }
}

/// Write `results` as CSV: the header [`CSV_COLUMNS`], then one row per block.
///
/// The first nine columns are Stichotrope's: the track index, the block name, the hits, the inclusive
/// time as `Total Time`, its average, minimum and maximum per hit, then `% Track` and `% Total`. Both
/// percentages are shares of **exclusive** time, so the rows of a track add up to 100 and the tracks
/// add up to 100: `% Track` against the block's track, `% Total` against every track. The last four
/// are this port's: `Exclusive Time (ns)`, `Bytes`, `File` and `Line`. A field with a comma, a quote
/// or a line break is quoted, with quotes doubled.
///
/// # Errors
///
/// Returns the error of the first failed write to `out`.
pub fn write_csv<W: io::Write>(results: &ProfilerResults, out: &mut W) -> io::Result<()> {
    writeln!(out, "{}", CSV_COLUMNS.join(","))?;
    let total = results
        .tracks
        .iter()
        .fold(0_u64, |sum, t| sum.saturating_add(t.exclusive_ns));
    for b in &results.blocks {
        let track = results
            .tracks
            .iter()
            .find(|t| t.track == b.track)
            .map_or(0, |t| t.exclusive_ns);
        writeln!(
            out,
            "{},{},{},{},{},{},{},{},{},{},{},{},{}",
            b.track,
            csv_field(b.name),
            b.hits,
            b.inclusive_ns,
            b.inclusive_ns / b.hits.max(1),
            b.min_ns,
            b.max_ns,
            percent(b.exclusive_ns, track),
            percent(b.exclusive_ns, total),
            b.exclusive_ns,
            b.bytes,
            csv_field(b.file),
            b.line,
        )?;
    }
    Ok(())
}

/// `part` as a percentage of `whole`, with two decimals; `0.00` when `whole` is zero.
fn percent(part: u64, whole: u64) -> String {
    if whole == 0 {
        return String::from("0.00");
    }
    // CAST: u64 -> f64, nanosecond sums lose precision only past 2^53, far below a percentage's needs.
    format!("{:.2}", part as f64 * 100.0 / whole as f64)
}

/// `text` as one CSV field: quoted, with quotes doubled, if it holds a comma, a quote or a line break.
fn csv_field(text: &str) -> Cow<'_, str> {
    if text.contains([',', '"', '\n', '\r']) {
        Cow::Owned(format!("\"{}\"", text.replace('"', "\"\"")))
    } else {
        Cow::Borrowed(text)
    }
}
