//! The concurrency cells (P4): reads per second against T threads on one handle and P processes
//! with their own handles, with and without one concurrent writer.
//!
//! One iteration of these cells is a whole window. `T` threads share one `CachedCampaign` behind a
//! mutex, as a server would, and `P` processes each open their own handle on the same run copy
//! (the `reader` subcommand). The writer makes one `comment()` a second at the `Fsync` tier, the
//! call rate of one agent. Every read and write is counted in the second it completed in, for the
//! steady-state check of SQ3. The signature is held to one probe read of the parent's handle,
//! before any reader or writer starts.

use std::cell::RefCell;
use std::hint::black_box;
use std::io::{self, BufRead, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use rdm_engine::cache::CachedCampaign;
use rdm_engine::fs::Durability;
use rdm_engine::ids::{OsRng, mint_id};
use rdm_engine::snapshot::SnapshotReader;
use rdm_schema::ids::{Name, NodeId, Rev};
use rdm_schema::ops::{
    BatchOp, CommentOp, CreateOp, DeleteOp, Op, OpResult, RelocateOp, ReplaceOp, Request,
};
use rdm_schema::stored::Node;

use super::{
    Action, PathDef, Series, Shape, State, is_lock_timeout, no_step, read, store_error, wrong_state,
};
use crate::countingfs::{CountingFs, SyscallCounts};
use crate::generator::{SLUG, dir_node, leaf_node, producer_header};
use crate::matrix::host;

/// How the readers of a cell share the campaign.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sharing {
    /// `T` threads on one handle.
    Threads,
    /// `P` processes with their own handles.
    Processes,
}

/// Share of the memory available the handles of the reader processes may take, in percent. Past it a
/// cell is refused with the reason `memory`, before its readers start, rather than swapping a shared machine.
const MEMORY_SHARE_PERCENT: u64 = 70;

/// Seconds a window measures, at least, whatever the reads.
const MIN_MEASURED_S: u64 = 30;

/// How many times the longest read seen in warm-up the measured window is, at least. The rule is
/// written in `manifest.json`'s evolution log, before any data: a window holds several of the
/// slowest reads, so a read that straddles its close is the exception.
const LONGEST_READS: u64 = 3;

/// The seconds of a window given the longest read seen in warm-up, `longest_ns`: the measured part is
/// the larger of [`MIN_MEASURED_S`] and [`LONGEST_READS`] times that read, and the warm-up the
/// window discards (a seventh of it, as `measure_window` does) is added to it. `nominal` when
/// `--window-s` fixed the window or the reads are short.
pub(super) fn window_seconds(nominal: u32, sized: bool, longest_ns: u64) -> u32 {
    if !sized {
        return nominal;
    }
    let seen = longest_ns
        .saturating_mul(LONGEST_READS)
        .div_ceil(1_000_000_000);
    let measured = seen.max(MIN_MEASURED_S);
    // The smallest total whose six sevenths hold `measured` (35 for 30).
    let total = (measured * 7).div_ceil(6);
    nominal.max(u32::try_from(total).unwrap_or(u32::MAX))
}

/// State of a window cell: the parent's handle, which answers the probe, serves the threads and
/// writes for the processes, and the series the window filled.
pub struct Window {
    dir: PathBuf,
    /// The counted file system of the cell: the paths its writer processes touched are journaled on
    /// it, so the restore after the window gives them back.
    fs: Arc<CountingFs>,
    handle: Option<CachedCampaign>,
    /// A leaf the writer leaves its comments on.
    node: NodeId,
    /// Seconds of the window; set by the row before the window runs.
    pub(super) seconds: u32,
    /// Whether the window may be lengthened to hold the reads it sees: not when `--window-s` fixed it.
    pub(super) sized: bool,
    /// How long the probe read took, in ns.
    first_read_ns: u64,
    pub(super) series: Option<Series>,
}

/// What the engine's lock trace counted in this process since the window began: reopens, rebuilds
/// installed, rebuilds dropped, rebuilds another process was already making. Zeros without the
/// `lock-trace` feature.
fn trace_counts() -> [u64; 4] {
    #[cfg(feature = "lock-trace")]
    {
        let t = rdm_engine::lock::observe::stats();
        [t.reopens, t.builds_swapped, t.builds_dropped, t.builds_busy]
    }
    #[cfg(not(feature = "lock-trace"))]
    [0; 4]
}

/// Starts the engine's lock trace over, so a window reports its own counts.
fn trace_reset() {
    #[cfg(feature = "lock-trace")]
    rdm_engine::lock::observe::reset();
}

fn prepare_window(
    _: &PathDef,
    dir: &Path,
    fs: &Arc<CountingFs>,
    _: u32,
) -> io::Result<(State, Shape)> {
    let mut handle = read::settled_handle(dir, fs, Durability::default())?;
    let node = read::first_leaf(&mut handle)?;
    let window = Window {
        dir: dir.to_path_buf(),
        fs: Arc::clone(fs),
        handle: Some(handle),
        node,
        seconds: 0,
        sized: false,
        first_read_ns: 0,
        series: None,
    };
    Ok((State::Window(Box::new(window)), read::shape_of(dir)?))
}

fn handle_of(window: &mut Window) -> io::Result<&mut CachedCampaign> {
    window
        .handle
        .as_mut()
        .ok_or_else(|| io::Error::other("the window cell's handle was given up"))
}

fn probe(_: &PathDef, state: &mut State) -> io::Result<()> {
    let State::Window(window) = state else {
        return Err(wrong_state("window probe"));
    };
    let asked = Instant::now();
    black_box(handle_of(window)?.read().map_err(store_error)?);
    window.first_read_ns = u64::try_from(asked.elapsed().as_nanos()).unwrap_or(u64::MAX);
    Ok(())
}

/// The second of the window a moment falls in, if it falls in it.
fn second_of(start: Instant, seconds: usize) -> Option<usize> {
    let second = usize::try_from(start.elapsed().as_secs()).ok()?;
    (second < seconds).then_some(second)
}

/// What a reader counted: its reads in the second each completed in, and the reads that completed
/// after the window had closed, which made their calls and are in no second.
#[derive(Debug, Default)]
struct Counted {
    seconds: Vec<u64>,
    late: u64,
}

/// Read until the window closes, counting each read in the second it completed in. `read` is one
/// read of whatever handle the reader has.
fn read_loop(
    start: Instant,
    seconds: usize,
    mut read_once: impl FnMut() -> io::Result<()>,
) -> io::Result<Counted> {
    let mut counted = Counted {
        seconds: vec![0u64; seconds],
        late: 0,
    };
    let end = start + Duration::from_secs(u64::try_from(seconds).unwrap_or(0));
    while Instant::now() < end {
        read_once()?;
        match second_of(start, seconds).and_then(|s| counted.seconds.get_mut(s)) {
            Some(count) => *count += 1,
            None => counted.late += 1,
        }
    }
    Ok(counted)
}

/// One write a second until the window closes, counting each accepted write in the second it
/// completed in. `write_once` says whether the write was accepted: a refused one is not counted.
fn write_loop(
    start: Instant,
    seconds: usize,
    mut write_once: impl FnMut(u64) -> io::Result<bool>,
) -> io::Result<Vec<u64>> {
    let mut counts = vec![0u64; seconds];
    let secs = u64::try_from(seconds).unwrap_or(0);
    for tick in 0..secs {
        let due = start + Duration::from_secs(tick);
        if let Some(wait) = due.checked_duration_since(Instant::now()) {
            std::thread::sleep(wait);
        }
        if Instant::now() >= start + Duration::from_secs(secs) {
            break;
        }
        if !write_once(tick)? {
            continue;
        }
        if let Some(count) = second_of(start, seconds).and_then(|s| counts.get_mut(s)) {
            *count += 1;
        }
    }
    Ok(counts)
}

/// One `comment()` of the writer, with a retry key no other write of the run has.
fn comment(handle: &mut CachedCampaign, node: &NodeId, tick: u64) -> io::Result<()> {
    let receipt = handle
        .comment(Request {
            header: producer_header(&format!("bench-window-{tick}"), None),
            op: CommentOp {
                node_id: node.clone(),
                text: vec![format!("comment {tick}")],
            },
        })
        .map_err(store_error)?;
    black_box(receipt);
    Ok(())
}

/// The first error of a set of threads, or what each returned.
fn joined<T>(results: Vec<std::thread::Result<io::Result<T>>>) -> io::Result<Vec<T>> {
    results
        .into_iter()
        .map(|r| r.unwrap_or_else(|_| Err(io::Error::other("a window thread panicked"))))
        .collect()
}

/// Sum series second by second.
fn summed(series: &[Vec<u64>], seconds: usize) -> Vec<u64> {
    (0..seconds)
        .map(|s| series.iter().filter_map(|v| v.get(s)).sum())
        .collect()
}

fn threads_window(def: &PathDef, state: &mut State) -> io::Result<()> {
    let State::Window(window) = state else {
        return Err(wrong_state("window of threads"));
    };
    trace_reset();
    // The threads take turns on one handle: the slowest read a thread sees is every thread's read in turn.
    let longest = window.first_read_ns.saturating_mul(u64::from(def.threads));
    let seconds = window_seconds(window.seconds, window.sized, longest);
    let seconds = usize::try_from(seconds).map_err(io::Error::other)?;
    let node = window.node.clone();
    let shared = Mutex::new(handle_of(window)?);
    let lock = || shared.lock().unwrap_or_else(PoisonError::into_inner);
    // The plain lock the engine documents ("a server shares the handle behind a mutex"): no
    // priority for the writer. When the readers keep the mutex, the writer's wait and its missing
    // writes are the measurement, so both are recorded.
    let writer_wait_ns = AtomicU64::new(0);
    let writer_locks = AtomicU64::new(0);
    let start = Instant::now();
    let reads = std::thread::scope(|scope| {
        let readers: Vec<_> = (0..def.threads)
            .map(|_| {
                scope.spawn(|| {
                    read_loop(start, seconds, || {
                        black_box(lock().read().map_err(store_error)?);
                        Ok(())
                    })
                })
            })
            .collect();
        let writer = def.writer.then(|| {
            scope.spawn(|| {
                write_loop(start, seconds, |tick| {
                    let asked = Instant::now();
                    let mut guard = lock();
                    let waited = u64::try_from(asked.elapsed().as_nanos()).unwrap_or(u64::MAX);
                    writer_wait_ns.fetch_add(waited, Ordering::Relaxed);
                    writer_locks.fetch_add(1, Ordering::Relaxed);
                    comment(&mut guard, &node, tick).map(|()| true)
                })
            })
        });
        let reads: Vec<_> = readers.into_iter().map(|t| t.join()).collect();
        // The window ends when the last reader does: a writer that starved gets its lock only now.
        let elapsed = start.elapsed();
        (reads, elapsed, writer.map(|t| t.join()))
    });
    let (reads, elapsed, writes) = (reads.0, reads.1, reads.2);
    let reads = joined(reads)?;
    let late_reads = reads.iter().map(|c| c.late).sum();
    let reads = summed(
        &reads.into_iter().map(|c| c.seconds).collect::<Vec<_>>(),
        seconds,
    );
    let writes = match writes {
        Some(done) => joined(vec![done])?.pop().unwrap_or_default(),
        None => vec![0; seconds],
    };
    window.series = Some(Series {
        reads,
        writes,
        late_reads,
        peak_rss_bytes: None,
        elapsed_ns: u64::try_from(elapsed.as_nanos()).unwrap_or(u64::MAX),
        writer_wait_ns: def.writer.then(|| writer_wait_ns.load(Ordering::Relaxed)),
        writer_locks: writer_locks.load(Ordering::Relaxed),
        rebuilds: trace_counts(),
        writes_refused: 0,
        write_ns: Vec::new(),
    });
    Ok(())
}

/// What a reader process printed: its reads by second and the reads after the window.
#[derive(Debug, Default)]
struct ChildCounted {
    counted: Counted,
    /// The reader's peak resident size, in bytes, when the OS says it.
    rss: Option<u64>,
    /// What its lock trace counted (see [`trace_counts`]).
    rebuilds: [u64; 4],
    /// The writes a writer process completed in each second.
    writes: Vec<u64>,
    /// The paths a writer process changed, for the restore.
    touched: Vec<PathBuf>,
    /// The writes the engine refused for the lock, and the time of every write it was asked for.
    refused: u64,
    write_ns: Vec<u64>,
}

/// One reader process: its handle is open and settled, and it waits for `go <seconds>`.
struct Reader {
    child: Child,
    out: io::BufReader<ChildStdout>,
    stdin: ChildStdin,
}

/// Start the child of `role` (`reader` or `writer`) on `dir`; a writer is the `index`-th of its window.
fn spawn_child(exe: &Path, role: &str, dir: &Path, index: usize) -> io::Result<Reader> {
    let mut child = Command::new(exe)
        .arg(role)
        .arg("--campaign")
        .arg(dir)
        .arg("--index")
        .arg(index.to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let stdin = child
        .stdin
        .take()
        .ok_or_else(|| io::Error::other(format!("a {role} has no stdin")))?;
    let out = child
        .stdout
        .take()
        .ok_or_else(|| io::Error::other(format!("a {role} has no stdout")))?;
    Ok(Reader {
        child,
        out: io::BufReader::new(out),
        stdin,
    })
}

/// Tell a child to run a window of `seconds`.
fn go(reader: &mut Reader, seconds: usize) -> io::Result<()> {
    writeln!(reader.stdin, "go {seconds}")?;
    reader.stdin.flush()
}

/// What a child printed for its window, until `end`.
fn collect(reader: &mut Reader, seconds: usize) -> io::Result<ChildCounted> {
    let mut child_counted = ChildCounted {
        counted: Counted {
            seconds: vec![0u64; seconds],
            late: 0,
        },
        rss: None,
        rebuilds: [0; 4],
        writes: vec![0u64; seconds],
        touched: Vec::new(),
        refused: 0,
        write_ns: Vec::new(),
    };
    loop {
        let mut line = String::new();
        if reader.out.read_line(&mut line)? == 0 {
            return Err(io::Error::other("a reader or writer process failed"));
        }
        let line = line.trim();
        if line == "end" {
            return Ok(child_counted);
        }
        if let Some(late) = line.strip_prefix("late_reads=") {
            child_counted.counted.late = late.parse().map_err(io::Error::other)?;
            continue;
        }
        if let Some(rss) = line.strip_prefix("max_rss_bytes=") {
            child_counted.rss = rss.parse().ok();
            continue;
        }
        if let Some(write) = line.strip_prefix("write_ns=") {
            // `write_ns=<ns>` or `write_ns=<ns> refused`: one line for each write asked for.
            let (ns, refused) = write
                .split_once(' ')
                .map_or((write, false), |(ns, _)| (ns, true));
            child_counted
                .write_ns
                .push(ns.parse().map_err(io::Error::other)?);
            child_counted.refused += u64::from(refused);
            continue;
        }
        if let Some(path) = line.strip_prefix("touched=") {
            child_counted.touched.push(PathBuf::from(path));
            continue;
        }
        if let Some(counts) = line.strip_prefix("rebuilds=") {
            for (slot, n) in child_counted.rebuilds.iter_mut().zip(counts.split(',')) {
                *slot = n.parse().map_err(io::Error::other)?;
            }
            continue;
        }
        let Some(rest) = line.strip_prefix("second=") else {
            continue;
        };
        let (second, tail) = rest
            .split_once(' ')
            .ok_or_else(|| io::Error::other(format!("a reader said {line:?}")))?;
        let second: usize = second.parse().map_err(io::Error::other)?;
        let slots = match tail.split_once('=') {
            Some(("reads", n)) => child_counted
                .counted
                .seconds
                .get_mut(second)
                .map(|s| (s, n)),
            Some(("writes", n)) => child_counted.writes.get_mut(second).map(|s| (s, n)),
            _ => return Err(io::Error::other(format!("a reader said {line:?}"))),
        };
        if let Some((slot, n)) = slots {
            *slot = n.parse().map_err(io::Error::other)?;
        }
    }
}

/// The writer processes of one window: opened for it and gone with it, because a restore gives back
/// the files whose revisions they hold. A writer still running when the set is dropped is killed.
struct Writers {
    writers: Vec<Reader>,
}

impl Writers {
    /// Start `count` writers together on `dir` and wait until each says `ready`.
    fn start(count: u32, dir: &Path) -> io::Result<Self> {
        let exe = std::env::current_exe()?;
        let mut set = Self {
            writers: Vec::new(),
        };
        for index in 0..usize::try_from(count).map_err(io::Error::other)? {
            set.writers.push(spawn_child(&exe, "writer", dir, index)?);
        }
        for writer in &mut set.writers {
            let mut line = String::new();
            writer.out.read_line(&mut line)?;
            if !line.trim().starts_with("ready") {
                return Err(io::Error::other(format!(
                    "a writer did not get ready: {line:?}"
                )));
            }
        }
        Ok(set)
    }

    fn go(&mut self, seconds: usize) -> io::Result<()> {
        self.writers.iter_mut().try_for_each(|w| go(w, seconds))
    }

    /// No writer child is alive: a set that was never started, or one `finish` has reaped.
    const fn none() -> Self {
        Self {
            writers: Vec::new(),
        }
    }

    /// Read what every writer says, then end and reap every one of them, whatever the reading
    /// found. The set is consumed: only a set with no child left can be handed to
    /// [`ReaderPool::quit`], which removes `.rdm` under the writers' feet otherwise.
    fn finish(mut self, seconds: usize) -> io::Result<Vec<ChildCounted>> {
        let counted = self
            .writers
            .iter_mut()
            .map(|w| collect(w, seconds))
            .collect();
        drop(self);
        counted
    }
}

impl Drop for Writers {
    fn drop(&mut self) {
        for writer in &mut self.writers {
            let _ = writeln!(writer.stdin, "quit");
            let _ = writer.stdin.flush();
        }
        for writer in &mut self.writers {
            let _ = writer.child.kill();
            let _ = writer.child.wait();
        }
    }
}

/// The reader processes of a session (or of one window outside a session), each of which opened its
/// handle once. A window wakes the first `P` of them with `go`, so the opens are paid once per pool
/// and not once per window. A reader still running when the pool is dropped is killed.
#[derive(Default)]
struct ReaderPool {
    dir: PathBuf,
    readers: Vec<Reader>,
    /// The longest first read any reader of the pool made when it opened, in ns: the longest read
    /// seen in warm-up, under the load of its siblings opening together.
    longest_first_read_ns: u64,
}

thread_local! {
    static READERS: RefCell<Option<ReaderPool>> = const { RefCell::new(None) };
}

impl ReaderPool {
    /// Make sure `count` readers are open on `dir`: start the missing ones together and wait until
    /// each says `ready`.
    fn ensure(&mut self, count: u32, dir: &Path) -> io::Result<()> {
        if self.dir != dir {
            // A window starts its writers after its pool is ensured: none lives here.
            self.quit(&Writers::none());
            dir.clone_into(&mut self.dir);
            self.longest_first_read_ns = 0;
        }
        let have = u32::try_from(self.readers.len()).map_err(io::Error::other)?;
        let exe = std::env::current_exe()?;
        let first_new = self.readers.len();
        for _ in have..count {
            self.readers.push(spawn_child(&exe, "reader", dir, 0)?);
        }
        for reader in self.readers.iter_mut().skip(first_new) {
            let mut line = String::new();
            reader.out.read_line(&mut line)?;
            // `ready first_read_ns=<n>`: the handle is open, and this is how long its first read took.
            let Some(ready) = line.trim().strip_prefix("ready") else {
                return Err(io::Error::other(format!(
                    "a reader did not get ready: {line:?}"
                )));
            };
            let first = ready
                .trim()
                .strip_prefix("first_read_ns=")
                .and_then(|n| n.parse().ok())
                .unwrap_or(0);
            self.longest_first_read_ns = self.longest_first_read_ns.max(first);
        }
        Ok(())
    }

    /// Tell the first `count` readers to start, and return when they have all finished, with their series.
    fn run(&mut self, count: u32, seconds: usize) -> io::Result<Vec<ChildCounted>> {
        let count = usize::try_from(count).map_err(io::Error::other)?;
        for reader in self.readers.iter_mut().take(count) {
            go(reader, seconds)?;
        }
        self.readers
            .iter_mut()
            .take(count)
            .map(|reader| collect(reader, seconds))
            .collect()
    }

    /// Ask every reader to wait until its watcher has delivered what happened before now, and wait
    /// for each to say so: a restore changed files under their handles.
    fn await_delivery(&mut self) -> io::Result<()> {
        for reader in &mut self.readers {
            writeln!(reader.stdin, "delivery")?;
            reader.stdin.flush()?;
        }
        for reader in &mut self.readers {
            let mut line = String::new();
            if reader.out.read_line(&mut line)? == 0 {
                return Err(io::Error::other("a reader or writer process failed"));
            }
            if line.trim() != "delivered" {
                return Err(io::Error::other(format!("a reader said {:?}", line.trim())));
            }
        }
        Ok(())
    }

    /// Tell every reader to quit and wait for it, then remove the snapshot they shared. The `.rdm`
    /// goes with it, so no writer of the window may be alive: a write in flight would find its
    /// intent, its `tmp/` or its lock gone, and the next lock would be a new file beside the old.
    ///
    /// # Panics
    ///
    /// When `writers` still has a child: the order (finish the writers, then quit the pool) is the
    /// contract, and a window that breaks it must fail loudly, not corrupt its own run.
    fn quit(&mut self, writers: &Writers) {
        assert!(
            writers.writers.is_empty(),
            "the reader pool is closed while writer processes still run on its campaign"
        );
        for reader in &mut self.readers {
            let _ = writeln!(reader.stdin, "quit");
            let _ = reader.stdin.flush();
        }
        for mut reader in self.readers.drain(..) {
            let _ = reader.child.wait();
        }
        // The snapshot the readers shared is scratch of the window: the copy goes back as it was.
        if !self.dir.as_os_str().is_empty() {
            let _ = std::fs::remove_dir_all(self.dir.join(".rdm"));
        }
    }
}

impl Drop for ReaderPool {
    /// A reader still running when a window fails is killed, not left on a shared machine.
    fn drop(&mut self) {
        for reader in &mut self.readers {
            let _ = reader.child.kill();
            let _ = reader.child.wait();
        }
    }
}

/// Wait until the readers of the session's pool have been delivered what happened before now.
///
/// # Errors
///
/// A reader that failed, or whose marker was not reported in time.
pub fn await_reader_delivery() -> io::Result<()> {
    READERS.with(|r| {
        r.borrow_mut()
            .as_mut()
            .map_or(Ok(()), ReaderPool::await_delivery)
    })
}

/// Close the session's reader pool: every reader is told to quit and waited for.
pub fn end_reader_pool() {
    if let Some(mut pool) = READERS.with(|r| r.borrow_mut().take()) {
        // Writer processes live for one window and are reaped inside it.
        pool.quit(&Writers::none());
    }
}

/// Give the handle of a window cell back to the session.
pub(super) fn give_back(window: Window) {
    if let Some(handle) = window.handle {
        super::give_shared(&window.dir, Durability::default(), handle);
    }
}

/// The refusal of a window whose readers would not fit in the memory available: the reason
/// `memory`, with what it was made of, so whoever reads the row or the log sees why.
fn memory_error(handles: u64, each: u64, available: u64) -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        format!(
            "memory: {handles} handles of about {} MB each need about {} MB, over {MEMORY_SHARE_PERCENT}% of the {} MB available",
            each / 1_000_000,
            each.saturating_mul(handles) / 1_000_000,
            available / 1_000_000
        ),
    )
}

fn procs_window(def: &PathDef, state: &mut State) -> io::Result<()> {
    let State::Window(window) = state else {
        return Err(wrong_state("window of processes"));
    };
    trace_reset();
    // One handle is what the parent's peak resident size says (the probe opened it); the writer
    // keeps the parent's, and a window without a writer gives it up before the readers open theirs.
    // The check is against the memory available now, and comes before any reader starts.
    // A reader of the snapshot holds no store: only the writer's handle counts against the memory.
    let handles = u64::from(def.writer_procs.max(u32::from(def.writer)));
    if let (Some(rss), Some(available)) = (host::max_rss_bytes(), host::available_memory_bytes())
        && rss.saturating_mul(handles) > available / 100 * MEMORY_SHARE_PERCENT
    {
        return Err(memory_error(handles, rss, available));
    }
    let mut writer_handle = window.handle.take();
    // The readers find the snapshot already there: thirty that found none would each build a store.
    if !window.dir.join(".rdm").join("snapshot").exists()
        && let Some(handle) = writer_handle.as_mut()
    {
        handle.publish_snapshot().map_err(store_error)?;
    }
    // A writer of the parent keeps its handle; writer processes open their own, and a window with
    // none gives it up.
    if !def.writer || def.writer_procs > 0 {
        writer_handle = None;
    }
    let readers = def.processes - def.writer_procs;
    // The pool of the session, or one made for this window and closed after it.
    let kept = READERS.with(|r| r.borrow_mut().take());
    let in_session = kept.is_some() || super::in_session();
    let mut pool = kept.unwrap_or_default();
    pool.ensure(readers, &window.dir)?;
    let mut writers = Writers::start(def.writer_procs, &window.dir)?;
    let seconds = window_seconds(window.seconds, window.sized, pool.longest_first_read_ns);
    let seconds = usize::try_from(seconds).map_err(io::Error::other)?;
    let start = Instant::now();
    let node = window.node.clone();
    let writes = std::thread::scope(|scope| {
        let writer = writer_handle.as_mut().map(|handle| {
            scope.spawn(move || {
                write_loop(start, seconds, |tick| {
                    comment(handle, &node, tick).map(|()| true)
                })
            })
        });
        let started = writers.go(seconds);
        let reads = started.and_then(|()| pool.run(readers, seconds));
        let elapsed = start.elapsed();
        let writes = writer.map(|t| t.join());
        (reads, elapsed, writes)
    });
    let (reads, elapsed, writes) = writes;
    let reads = window_fault(def, reads);
    // The writer processes' own series: their writes, their files (journaled here for the restore) and
    // their peak resident size, which is one of the 30 processes' of C5. They are reaped first, on
    // every path: closing the pool removes `.rdm`, which a write in flight needs.
    let by_process = writers.finish(seconds);
    if in_session && reads.is_ok() {
        READERS.with(|r| *r.borrow_mut() = Some(pool));
    } else {
        pool.quit(&Writers::none());
    }
    // The files the writers changed are journaled first, whatever else failed: a window that fails
    // still leaves them changed, and the restore after it can only give back what the journal holds.
    if let Ok(done) = &by_process {
        for path in done.iter().flat_map(|w| &w.touched) {
            window.fs.touch(path);
        }
    }
    let reads = reads?;
    let by_process = by_process?;
    let writes = match writes {
        Some(done) => joined(vec![done])?.pop().unwrap_or_default(),
        None if by_process.is_empty() => vec![0; seconds],
        None => summed(
            &by_process
                .iter()
                .map(|w| w.writes.clone())
                .collect::<Vec<_>>(),
            seconds,
        ),
    };
    let writes_refused = by_process.iter().map(|w| w.refused).sum();
    let write_ns = by_process
        .iter()
        .flat_map(|w| w.write_ns.iter().copied())
        .collect();
    let rebuilds = reads
        .iter()
        .chain(&by_process)
        .fold(trace_counts(), |sum, c| {
            std::array::from_fn(|i| sum[i] + c.rebuilds[i])
        });
    window.series = Some(Series {
        late_reads: reads.iter().map(|c| c.counted.late).sum(),
        peak_rss_bytes: reads.iter().chain(&by_process).filter_map(|c| c.rss).max(),
        reads: summed(
            &reads
                .into_iter()
                .map(|c| c.counted.seconds)
                .collect::<Vec<_>>(),
            seconds,
        ),
        writes,
        elapsed_ns: u64::try_from(elapsed.as_nanos()).unwrap_or(u64::MAX),
        writer_wait_ns: None,
        writer_locks: 0,
        rebuilds,
        writes_refused,
        write_ns,
    });
    Ok(())
}

/// A reader failure made on purpose, for the test that holds the matrix to surviving a window that
/// fails after its writers wrote: the debug build reads `RDM_BENCH_FAULT=<cell>=window`.
#[cfg(debug_assertions)]
fn window_fault<T>(def: &PathDef, reads: io::Result<T>) -> io::Result<T> {
    let fault = std::env::var("RDM_BENCH_FAULT").unwrap_or_default();
    if fault.strip_suffix("=window") == Some(def.name) {
        return Err(io::Error::other("a fault injected by RDM_BENCH_FAULT"));
    }
    reads
}

#[cfg(not(debug_assertions))]
fn window_fault<T>(_: &PathDef, reads: io::Result<T>) -> io::Result<T> {
    reads
}

/// The row's action for a way of sharing the campaign.
pub(super) const fn action(sharing: Sharing) -> Action {
    Action {
        prepare: prepare_window,
        arm: no_step,
        probe,
        iterate: match sharing {
            Sharing::Threads => threads_window,
            Sharing::Processes => procs_window,
        },
    }
}

/// What a reader process reads with: a `SnapshotReader` that makes one call of the kind
/// `RDM_BENCH_SNAPSHOT_CALL` names (`node`, the default, `rev`, `amendments_of` or `tree_rev`) on
/// each read, over ids spread across the campaign.
struct Reading {
    reader: Box<SnapshotReader>,
    ids: Vec<NodeId>,
    call: String,
    next: usize,
}

/// A snapshot reader cross-checks the node it read with the rev the engine reports for it on one
/// read in this many: the check costs two more calls, and a tear is not rarer than the sample.
const REV_CHECK_EVERY: usize = 16;

/// A torn read: the node returned is not the one asked for.
fn check_id(asked: &NodeId, node: &Node) -> io::Result<()> {
    if node.id() == asked {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "torn read: asked for {asked}, got {}",
            node.id()
        )))
    }
}

/// Why the node read and the rev the engine reports for it disagree, if they do.
fn rev_mismatch(node: &Node, reported: Option<&Rev>) -> Option<String> {
    let computed = rdm_engine::rev::rev(node);
    match reported {
        Some(r) if *r == computed => None,
        Some(r) => Some(format!(
            "node {} has rev {computed:?}, the engine reports {r:?}",
            node.id()
        )),
        None => Some(format!(
            "node {} was read, and the engine reports no rev",
            node.id()
        )),
    }
}

/// The most ids a snapshot reader cycles through.
const SPREAD: usize = 1024;

impl Reading {
    fn open(dir: &Path, slug: &Name, fs: &Arc<CountingFs>) -> io::Result<Self> {
        let options = super::options(fs, Durability::default());
        let mut names: Vec<String> = std::fs::read_dir(dir.join("nodes"))?
            .filter_map(|e| {
                Some(
                    e.ok()?
                        .file_name()
                        .to_str()?
                        .trim_end_matches(".json")
                        .to_owned(),
                )
            })
            .collect();
        names.sort();
        let step = names.len().div_ceil(SPREAD).max(1);
        let ids = names
            .iter()
            .step_by(step)
            .filter_map(|n| NodeId::parse(n).ok())
            .collect();
        Ok(Self {
            reader: Box::new(SnapshotReader::open(dir, slug, options).map_err(store_error)?),
            ids,
            call: std::env::var("RDM_BENCH_SNAPSHOT_CALL").unwrap_or_else(|_| "node".to_owned()),
            next: 0,
        })
    }

    fn await_delivery(&mut self) -> io::Result<()> {
        self.reader.await_delivery().map_err(io::Error::other)
    }

    fn once(&mut self) -> io::Result<()> {
        let Self {
            reader,
            ids,
            call,
            next,
        } = self;
        let id = ids.get(*next % ids.len().max(1)).cloned();
        *next += 1;
        let id = id.ok_or_else(|| io::Error::other("the campaign has no node"))?;
        match call.as_str() {
            "rev" => drop(black_box(reader.rev(&id).map_err(store_error)?)),
            "amendments_of" => drop(black_box(reader.amendments_of(&id).map_err(store_error)?)),
            "tree_rev" => drop(black_box(reader.tree_rev().map_err(store_error)?)),
            _ => {
                let node = reader.node(&id).map_err(store_error)?.value;
                if let Some(node) = &node {
                    // A node whose file is gone (a writer's, restored away) is no tear; one that
                    // is there must be the one asked for and, now and then, agree with its rev.
                    check_id(&id, node)?;
                    if *next % REV_CHECK_EVERY == 0 {
                        let reported = reader.rev(&id).map_err(store_error)?.value;
                        if let Some(mismatch) = rev_mismatch(node, reported.as_ref()) {
                            // A writer may have replaced the node between the two calls: look
                            // again, and only a node that still disagrees is torn.
                            let again = reader.node(&id).map_err(store_error)?.value;
                            let reported = reader.rev(&id).map_err(store_error)?.value;
                            if let Some(again) = again.as_ref()
                                && rev_mismatch(again, reported.as_ref()).is_some()
                            {
                                return Err(io::Error::other(format!("torn read: {mismatch}")));
                            }
                        }
                    }
                }
                drop(black_box(node));
            }
        }
        Ok(())
    }

    /// What a snapshot reader did: the call, the counters of `ReaderStats`, and the fallback's
    /// reason if there was one. One line, appended to the file `RDM_BENCH_READER_LOG` names (the
    /// parent does not read a reader's standard error), else written to standard error.
    fn report(&self) {
        #[cfg(feature = "lock-trace")]
        let trace = format!(" {:?}", rdm_engine::lock::observe::stats());
        #[cfg(not(feature = "lock-trace"))]
        let trace = "";
        let line = format!(
            "snapshot_reader pid={} call={} {:?} fallback={:?}{trace}\n",
            std::process::id(),
            self.call,
            self.reader.stats(),
            self.reader.fallback_reason()
        );
        match std::env::var_os("RDM_BENCH_READER_LOG") {
            Some(path) => {
                use std::io::Write as _;
                let _ = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(path)
                    .and_then(|mut f| f.write_all(line.as_bytes()));
            }
            None => eprint!("{line}"),
        }
    }
}

/// The `reader` subcommand: open a handle on `dir`, say `ready`, then serve windows. On each
/// `go <seconds>` it reads for that many seconds and prints `second=<i> reads=<n>` for each second,
/// then `late_reads=<n>`, `max_rss_bytes=<n>` (its peak resident size), and `end`;
/// on `quit` (or the end of its input) it exits.
///
/// # Errors
///
/// The error of opening or reading the campaign, or of the standard streams.
pub fn reader_main(dir: &Path) -> io::Result<()> {
    let slug = Name::parse(SLUG).map_err(io::Error::other)?;
    let fs = Arc::new(CountingFs::new());
    let mut handle = Reading::open(dir, &slug, &fs)?;
    let asked = Instant::now();
    handle.once()?;
    let first_read_ns = asked.elapsed().as_nanos();
    let mut out = io::stdout().lock();
    writeln!(out, "ready first_read_ns={first_read_ns}")?;
    out.flush()?;
    let mut stdin = io::stdin().lock();
    loop {
        let mut line = String::new();
        if stdin.read_line(&mut line)? == 0 {
            return Ok(());
        }
        if line.trim() == "delivery" {
            handle.await_delivery()?;
            writeln!(out, "delivered")?;
            out.flush()?;
            continue;
        }
        let Some(seconds) = line.trim().strip_prefix("go ") else {
            return Ok(());
        };
        let seconds: usize = seconds.parse().map_err(io::Error::other)?;
        fs.reset();
        trace_reset();
        let counted = read_loop(Instant::now(), seconds, || handle.once())?;
        for (second, reads) in counted.seconds.iter().enumerate() {
            writeln!(out, "second={second} reads={reads}")?;
        }
        writeln!(out, "late_reads={}", counted.late)?;
        if let Some(rss) = host::max_rss_bytes() {
            writeln!(out, "max_rss_bytes={rss}")?;
        }
        let [reopens, swapped, dropped, busy] = trace_counts();
        writeln!(out, "rebuilds={reopens},{swapped},{dropped},{busy}")?;
        handle.report();
        writeln!(out, "end")?;
        out.flush()?;
    }
}

/// What a writer process writes with: its own handle, a directory of its own to create under, and
/// the leaves it edits, which no other writer of the window edits.
struct Writing {
    handle: CachedCampaign,
    fs: Arc<CountingFs>,
    scratch: NodeId,
    /// Leaves with their current `rev`; the first is the one renamed and commented on.
    leaves: Vec<(Node, Rev)>,
    /// The leaf the last create made, deleted by the next delete.
    created: Option<NodeId>,
}

/// Leaves each writer edits.
const WRITER_LEAVES: usize = 10;

impl Writing {
    fn open(dir: &Path, index: usize) -> io::Result<Self> {
        let fs = Arc::new(CountingFs::new());
        let mut handle = read::open(dir, &fs, Durability::default())?;
        let (root, leaves) = {
            let store = handle.read().map_err(store_error)?;
            let campaign = store.campaign();
            let root = campaign
                .root()
                .cloned()
                .ok_or_else(|| io::Error::other("the campaign has no root"))?;
            let leaves: Vec<(Node, Rev)> = campaign
                .nodes()
                .filter(|n| matches!(n, Node::Leaf(_)))
                .skip(index * WRITER_LEAVES)
                .filter_map(|n| Some((n.clone(), store.rev(n.id())?.clone())))
                .take(WRITER_LEAVES)
                .collect();
            (root, leaves)
        };
        if leaves.len() < WRITER_LEAVES {
            return Err(io::Error::other(
                "the campaign has too few leaves for the writers",
            ));
        }
        let scratch = mint_id(&mut OsRng, |_: &NodeId| false).map_err(io::Error::other)?;
        let mut writing = Self {
            handle,
            fs,
            scratch: scratch.clone(),
            leaves,
            created: None,
        };
        let header = producer_header(&format!("bench-w{index}-scratch"), Some("scratch"));
        writing
            .handle
            .create(Request {
                header,
                op: CreateOp {
                    node: dir_node(scratch, &format!("bench-writer-{index}"), Some(&root)),
                    position: None,
                },
            })
            .map_err(store_error)?;
        Ok(writing)
    }

    /// The `tick`-th write of the mix of one agent: a create, a replace, a rename, a comment, a batch
    /// of replaces and a delete, in turn (the six kinds of `write.rs`).
    fn once(&mut self, index: usize, tick: u64) -> io::Result<()> {
        let op = |what: &str| format!("bench-w{index}-{what}-{tick}");
        let note = |what: &'static str| producer_header(&op(what), Some(what));
        let goal = format!("goal of write {tick}");
        match tick % 6 {
            0 => {
                let id = mint_id(&mut OsRng, |_: &NodeId| false).map_err(io::Error::other)?;
                let node = leaf_node(id.clone(), &format!("created-{tick}"), &self.scratch);
                let receipt = self
                    .handle
                    .create(Request {
                        header: note("create"),
                        op: CreateOp {
                            node,
                            position: None,
                        },
                    })
                    .map_err(store_error)?;
                black_box(receipt);
                self.created = Some(id);
            }
            1 | 4 => {
                // One replace, or a batch of replaces of every leaf of the writer.
                let all = tick % 6 == 4;
                let count = if all { self.leaves.len() } else { 1 };
                let mut ops = Vec::with_capacity(count);
                for (node, rev) in self.leaves.iter_mut().take(count) {
                    match node {
                        Node::Directory(d) => d.goal.clone_from(&goal),
                        Node::Leaf(l) => l.goal.clone_from(&goal),
                    }
                    ops.push(Op::Replace(ReplaceOp {
                        expected_rev: Some(rev.clone()),
                        node: node.clone(),
                    }));
                }
                let receipt = self
                    .handle
                    .batch(Request {
                        header: note(if all { "batch" } else { "replace" }),
                        op: BatchOp {
                            expected_tree_rev: None,
                            ops,
                            dry_run: false,
                        },
                    })
                    .map_err(store_error)?;
                for ((_, rev), result) in self.leaves.iter_mut().zip(&receipt.result) {
                    if let OpResult::Written(written) = result {
                        rev.clone_from(&written.rev);
                    }
                }
                black_box(receipt);
            }
            2 => {
                let name =
                    Name::parse(&format!("moved-w{index}-{tick}")).map_err(io::Error::other)?;
                let (node, rev) = self
                    .leaves
                    .first_mut()
                    .ok_or_else(|| io::Error::other("no leaf to rename"))?;
                let receipt = self
                    .handle
                    .move_node(Request {
                        header: note("move"),
                        op: RelocateOp {
                            id: node.id().clone(),
                            expected_rev: Some(rev.clone()),
                            parent_id: None,
                            name: Some(name.clone()),
                            position: None,
                        },
                    })
                    .map_err(store_error)?;
                if let Node::Leaf(l) = node {
                    l.name = name;
                }
                rev.clone_from(&receipt.result.rev);
                black_box(receipt);
            }
            3 => {
                let id = self
                    .leaves
                    .first()
                    .map(|(n, _)| n.id().clone())
                    .ok_or_else(|| io::Error::other("no leaf to comment on"))?;
                let receipt = self
                    .handle
                    .comment(Request {
                        header: producer_header(&op("comment"), None),
                        op: CommentOp {
                            node_id: id,
                            text: vec![format!("comment {tick}")],
                        },
                    })
                    .map_err(store_error)?;
                black_box(receipt);
            }
            _ => {
                if let Some(id) = self.created.take() {
                    let rev = self
                        .handle
                        .read()
                        .map_err(store_error)?
                        .subtree_rev(&id)
                        .ok_or_else(|| io::Error::other("the created leaf is gone"))?;
                    let receipt = self
                        .handle
                        .delete_subtree(Request {
                            header: note("delete"),
                            op: DeleteOp {
                                id,
                                expected_subtree_rev: Some(rev),
                            },
                        })
                        .map_err(store_error)?;
                    black_box(receipt);
                }
            }
        }
        Ok(())
    }
}

/// The `writer` subcommand: open a handle on `dir`, say `ready`, then serve windows. On each
/// `go <seconds>` it makes one write a second of the mix of [`Writing::once`] (the call rate of one
/// agent, as the parent's own writer) and prints `second=<i> writes=<n>`, `max_rss_bytes=<n>`,
/// `write_ns=<ns>` for each write asked for (with ` refused` when the lock timed out), `rebuilds=...`, one `touched=<path>` for each file it changed, and `end`; on `quit` it exits.
///
/// # Errors
///
/// The error of opening the campaign or of a write: a write that fails fails the window, except
/// one the engine refused for the lock's timeout, which is counted.
pub fn writer_main(dir: &Path, index: usize) -> io::Result<()> {
    let mut writing = Writing::open(dir, index)?;
    let mut out = io::stdout().lock();
    writeln!(out, "ready")?;
    out.flush()?;
    let mut stdin = io::stdin().lock();
    loop {
        let mut line = String::new();
        if stdin.read_line(&mut line)? == 0 {
            return Ok(());
        }
        let Some(seconds) = line.trim().strip_prefix("go ") else {
            return Ok(());
        };
        let seconds: usize = seconds.parse().map_err(io::Error::other)?;
        trace_reset();
        // The lock is the engine's, and with several writers a write can wait past its timeout:
        // that is an outcome of the window, kept with how long each write took. Any other error
        // still fails it.
        let mut outcomes = Vec::new();
        let counts = write_loop(Instant::now(), seconds, |tick| {
            let asked = Instant::now();
            let result = writing.once(index, tick);
            let ns = u64::try_from(asked.elapsed().as_nanos()).unwrap_or(u64::MAX);
            match result {
                Ok(()) => outcomes.push((ns, false)),
                Err(e) if is_lock_timeout(&e) => outcomes.push((ns, true)),
                Err(e) => return Err(e),
            }
            Ok(matches!(outcomes.last(), Some((_, false))))
        })?;
        for (ns, refused) in outcomes {
            writeln!(
                out,
                "write_ns={ns}{}",
                if refused { " refused" } else { "" }
            )?;
        }
        for (second, writes) in counts.iter().enumerate() {
            writeln!(out, "second={second} writes={writes}")?;
        }
        if let Some(rss) = host::max_rss_bytes() {
            writeln!(out, "max_rss_bytes={rss}")?;
        }
        let [reopens, swapped, dropped, busy] = trace_counts();
        writeln!(out, "rebuilds={reopens},{swapped},{dropped},{busy}")?;
        let mut seen = std::collections::BTreeSet::new();
        for path in writing.fs.take_journal() {
            if seen.insert(path.clone()) {
                writeln!(out, "touched={}", path.display())?;
            }
        }
        writeln!(out, "end")?;
        out.flush()?;
    }
}

/// Hold the counts of a window to what its reads must have made: a read goes by what the OS
/// reported and makes no call, so a window of threads without a writer makes no `stat`, `list_dir`
/// or `read`. With a writer the writer's own calls are in the counts and nothing separates the
/// readers'; readers that are processes count their own calls, which the parent does not see, and
/// the parent's counts hold its setup. Nothing is held for those. Returns what differs, empty
/// when nothing does.
pub(super) fn hold_window(def: &PathDef, counts: &SyscallCounts) -> String {
    if def.writer || !def.name.starts_with("conc_threads") {
        return String::new();
    }
    [
        ("stat", counts.stat.calls),
        ("list_dir", counts.list_dir.calls),
        ("read", counts.read.calls),
    ]
    .iter()
    .filter(|(_, got)| *got != 0)
    .map(|(name, got)| format!("{name}: 0, {got}"))
    .collect::<Vec<_>>()
    .join("; ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generator::leaf_node;

    fn leaf(id: &str, name: &str) -> Node {
        leaf_node(
            NodeId::parse(id).expect("an id"),
            name,
            &NodeId::parse("n_pppppppp").expect("an id"),
        )
    }

    #[test]
    fn only_a_lock_timeout_is_an_outcome_of_a_write_and_any_other_error_fails_it() {
        use rdm_schema::error::StoreError;
        let locked = store_error(StoreError::Locked { holder: None });
        assert!(is_lock_timeout(&locked));
        assert!(locked.to_string().contains("locked"), "the text is kept");
        assert!(!is_lock_timeout(&io::Error::other(
            "campaign locked by pid 1"
        )));
        let io = store_error(StoreError::Io {
            file: "f".to_owned(),
            message: "m".to_owned(),
        });
        assert!(!is_lock_timeout(&io));
    }

    #[test]
    fn a_read_of_another_node_is_a_torn_read() {
        let (a, b) = (leaf("n_aaaaaaaa", "a"), leaf("n_bbbbbbbb", "b"));
        assert!(check_id(a.id(), &a).is_ok());
        let torn = check_id(a.id(), &b).expect_err("another node");
        assert!(torn.to_string().contains("torn read"), "{torn}");
    }

    #[test]
    fn a_node_that_is_not_the_one_the_engine_reports_is_a_torn_read() {
        let (a, b) = (leaf("n_aaaaaaaa", "a"), leaf("n_aaaaaaaa", "other"));
        let reported = rdm_engine::rev::rev(&a);
        assert!(rev_mismatch(&a, Some(&reported)).is_none());
        assert!(
            rev_mismatch(&b, Some(&reported)).is_some(),
            "content differs"
        );
        assert!(rev_mismatch(&a, None).is_some(), "read, but no rev");
    }
}
