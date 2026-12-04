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

use std::io;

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
#[must_use = "a Guard closes its block when dropped: bind it to a named variable"]
#[derive(Debug)]
pub struct Guard {
    track: u8,
    name: &'static str,
    file: &'static str,
    line: u32,
    bytes: u64,
}

impl Guard {
    /// Open a block on `track`. The macros call this with `file!()` and `line!()`.
    #[doc(hidden)]
    #[inline]
    pub const fn new(track: u8, name: &'static str, file: &'static str, line: u32) -> Self {
        Self {
            track,
            name,
            file,
            line,
            bytes: 0,
        }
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
        // Stub body: the accumulators are `profiler_crate`'s. Reading the fields keeps them live.
        std::hint::black_box((self.track, self.name, self.file, self.line, self.bytes));
    }
}

/// The name of a function from the `type_name` of a nested `fn f`. Used by [`function!`].
#[doc(hidden)]
#[inline]
pub fn function_name(nested: &'static str) -> &'static str {
    nested.strip_suffix("::f").unwrap_or(nested)
}

/// Time the rest of the enclosing scope as the block `"name"` on `track` (a `u8`).
///
/// The guard is bound to a hidden variable, so it lives to the end of the scope. Three forms:
/// `block!(track, "name")`, `block!(track, "name", bytes = n)` with `n: usize` known at the open, and
/// `block!(let mut g = track, "name")`, which names the guard `g` so `g.add_bytes(n)` can run later.
#[macro_export]
macro_rules! block {
    (let mut $guard:ident = $track:expr, $name:expr $(,)?) => {
        let mut $guard = $crate::Guard::new($track, $name, file!(), line!());
    };
    ($track:expr, $name:expr, bytes = $bytes:expr $(,)?) => {
        let mut _stichotrope_guard = $crate::Guard::new($track, $name, file!(), line!());
        _stichotrope_guard.add_bytes($bytes);
    };
    ($track:expr, $name:expr $(,)?) => {
        let _stichotrope_guard = $crate::Guard::new($track, $name, file!(), line!());
    };
}

/// Time the rest of the enclosing function as a block on `track`, named after the function.
/// Not called `track!`, which would read as the lane.
#[macro_export]
macro_rules! function {
    ($track:expr $(,)?) => {
        let _stichotrope_guard = $crate::Guard::new(
            $track,
            {
                fn f() {}
                $crate::function_name(::std::any::type_name_of_val(&f))
            },
            file!(),
            line!(),
        );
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
    /// Wall time from the last [`reset`] (or the start) to [`take`], in ns.
    pub wall_ns: u64,
    /// The tracks that have hits.
    pub tracks: Vec<ProfileTrack>,
    /// The blocks that have hits.
    pub blocks: Vec<ProfileBlock>,
}

/// Merge every thread's accumulators into one result and zero them. The site registry is kept.
#[must_use]
pub fn take() -> ProfilerResults {
    ProfilerResults::default()
}

/// Zero every accumulator and restart the wall clock. The site registry is kept.
pub fn reset() {}

/// Name the process-wide profiler, for [`ProfilerResults::name`].
pub fn set_name(name: &str) {
    let _ = name;
}

/// Name `track`, truncated to 32 bytes.
pub fn set_track_name(track: u8, name: &str) {
    let _ = (track, name);
}

/// Switch `track` on or off at run time: one relaxed load at each open. A disabled track records
/// nothing.
pub fn set_track_enabled(track: u8, enabled: bool) {
    let _ = (track, enabled);
}

/// Write `results` as CSV: the header [`CSV_COLUMNS`], then one row per block.
///
/// # Errors
///
/// Returns the error of the first failed write to `out`.
pub fn write_csv<W: io::Write>(results: &ProfilerResults, out: &mut W) -> io::Result<()> {
    writeln!(out, "{}", CSV_COLUMNS.join(","))?;
    // Stub body: the rows are `profiler_crate`'s.
    std::hint::black_box(results);
    Ok(())
}
