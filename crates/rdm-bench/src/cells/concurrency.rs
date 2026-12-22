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
use rdm_engine::store::Options;
use rdm_schema::ids::{Name, NodeId, Rev};
use rdm_schema::ops::{
    BatchOp, CommentOp, CreateOp, DeleteOp, Op, OpResult, RelocateOp, ReplaceOp, Request,
};
use rdm_schema::stored::Node;

use super::{
    Action, PathDef, Series, Shape, State, is_lock_timeout, is_stale, no_step, read, store_error,
    wrong_state,
};
use crate::countingfs::{CountingFs, SyscallCounts};
use crate::csv::WriteRow;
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

/// The slot of the window a moment falls in, counting from `start` in steps of `period`.
fn slot_of(elapsed: Duration, period: Duration) -> u64 {
    u64::try_from(elapsed.as_nanos() / period.as_nanos().max(1)).unwrap_or(u64::MAX)
}

/// What a writer did in its window: the writes it made in the slot each completed in, and the slots
/// of its schedule it did not use because a write ran past them.
#[derive(Debug, Default)]
struct Wrote {
    counts: Vec<u64>,
    missed: u64,
    /// The time from the call to the answer of each write that called the engine, accepted or not,
    /// in ns.
    write_ns: Vec<u64>,
    /// The writes the engine refused for the lock's timeout: asked, answered, not counted.
    refused: u64,
}

/// One write a second until the window closes, counting each accepted write in the second it
/// completed in. See [`write_loop_at`].
fn write_loop(
    start: Instant,
    seconds: usize,
    write_once: impl FnMut(u64) -> io::Result<Option<bool>>,
) -> io::Result<Wrote> {
    write_loop_at(start, seconds, Duration::from_secs(1), write_once)
}

/// The schedule of a writer: a slot every `period`, `slots` of them. `write_once(slot)` returns
/// `None` when it made no call to the engine (nothing to count), else whether the write was
/// accepted: a refused one is not counted. The offered rate is constant: a write that ends after
/// its slot is over is followed by the first slot after now, and the slots it ran through are
/// dropped, not made up (a burst would offer the engine a load that is not the one meant). They
/// are counted in `missed`.
fn write_loop_at(
    start: Instant,
    slots: usize,
    period: Duration,
    mut write_once: impl FnMut(u64) -> io::Result<Option<bool>>,
) -> io::Result<Wrote> {
    let mut wrote = Wrote {
        counts: vec![0u64; slots],
        missed: 0,
        write_ns: Vec::new(),
        refused: 0,
    };
    let total = u64::try_from(slots).unwrap_or(0);
    let mut tick = 0u64;
    while tick < total {
        let due = start + period * u32::try_from(tick).unwrap_or(u32::MAX);
        if let Some(wait) = due.checked_duration_since(Instant::now()) {
            std::thread::sleep(wait);
        }
        if slot_of(start.elapsed(), period) >= total {
            break;
        }
        let asked = Instant::now();
        let answer = write_once(tick)?;
        if answer.is_some() {
            wrote
                .write_ns
                .push(u64::try_from(asked.elapsed().as_nanos()).unwrap_or(u64::MAX));
        }
        let accepted = answer == Some(true);
        wrote.refused += u64::from(answer == Some(false));
        let now = slot_of(start.elapsed(), period);
        if accepted
            && let Some(count) = usize::try_from(now)
                .ok()
                .and_then(|s| wrote.counts.get_mut(s))
        {
            *count += 1;
        }
        let next = (tick + 1).max(now.saturating_add(1));
        wrote.missed += next.min(total) - (tick + 1).min(total);
        tick = next;
    }
    Ok(wrote)
}

/// One `comment()` of the writer, with a retry key no other write of the run has.
fn comment(handle: &mut CachedCampaign, node: &NodeId, tick: u64) -> io::Result<()> {
    // The engine's lock timeout, made on purpose after the first write: a debug build reads
    // `RDM_BENCH_FAULT_WRITER=parent:timeout`, for the test that holds the window's own writers to
    // counting a refusal and going on.
    #[cfg(debug_assertions)]
    if tick >= 1 && std::env::var("RDM_BENCH_FAULT_WRITER").is_ok_and(|w| w == "parent:timeout") {
        return Err(store_error(rdm_schema::error::StoreError::Locked {
            holder: None,
        }));
    }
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
                // The one mapping of a write's result; the outcomes it keeps are the loop's own.
                let mut spare = Vec::new();
                write_loop(start, seconds, |tick| {
                    let asked = Instant::now();
                    let mut guard = lock();
                    let waited = u64::try_from(asked.elapsed().as_nanos()).unwrap_or(u64::MAX);
                    writer_wait_ns.fetch_add(waited, Ordering::Relaxed);
                    writer_locks.fetch_add(1, Ordering::Relaxed);
                    let result = comment(&mut guard, &node, tick).map(|()| true);
                    let ns = u64::try_from(asked.elapsed().as_nanos()).unwrap_or(u64::MAX);
                    spare.clear();
                    outcome_of(result, ns, &mut spare)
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
    let wrote = match writes {
        Some(done) => joined(vec![done])?.pop().unwrap_or_default(),
        None => Wrote {
            counts: vec![0; seconds],
            ..Wrote::default()
        },
    };
    window.series = Some(Series {
        reads,
        writes: wrote.counts,
        late_reads,
        peak_rss_bytes: None,
        elapsed_ns: u64::try_from(elapsed.as_nanos()).unwrap_or(u64::MAX),
        writer_wait_ns: def.writer.then(|| writer_wait_ns.load(Ordering::Relaxed)),
        writer_locks: writer_locks.load(Ordering::Relaxed),
        rebuilds: trace_counts(),
        writes_refused: wrote.refused,
        write_ns: wrote.write_ns,
        write_slots_missed: wrote.missed,
        longest_first_read_ns: longest,
        ..Series::default()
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
    /// The writes whose `expected_tree_rev` was no longer the campaign's.
    stale: u64,
    write_ns: Vec<u64>,
    /// Every write the writer asked of the engine, with what its lock cost.
    rows: Vec<WriteRow>,
    /// The slots of its schedule the writer let go by, because a write ran through them.
    slots_missed: u64,
    /// What a writer said when its window failed, after it said what it had changed.
    error: Option<String>,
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
        stale: 0,
        write_ns: Vec::new(),
        rows: Vec::new(),
        slots_missed: 0,
        error: None,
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
        if let Some(write) = line.strip_prefix("write=") {
            // One line for each write asked for: see `WriteRow::line`.
            let row = WriteRow::parse(write).map_err(io::Error::other)?;
            child_counted.write_ns.push(row.ask_ns);
            child_counted.refused += u64::from(row.outcome == "refused");
            child_counted.stale += u64::from(row.outcome == "stale");
            child_counted.rows.push(row);
            continue;
        }
        if let Some(missed) = line.strip_prefix("slots_missed=") {
            child_counted.slots_missed = missed.parse().map_err(io::Error::other)?;
            continue;
        }
        if let Some(path) = line.strip_prefix("touched=") {
            child_counted.touched.push(PathBuf::from(path));
            continue;
        }
        if let Some(error) = line.strip_prefix("error=") {
            child_counted.error = Some(error.to_owned());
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
    /// What the writers' opening made them wait for the lock: refusals tried again, and the time.
    open_retries: u64,
    open_retry_ns: u64,
}

/// What the writers of a window said, all of them read, and the first thing that went wrong.
struct Finished {
    counted: Vec<ChildCounted>,
    error: Option<io::Error>,
}

/// The `<n>,<ns>` of an `open_lock_retries=` line.
fn parse_retries(text: &str) -> io::Result<(u64, u64)> {
    let bad = || io::Error::other(format!("open_lock_retries={text:?} is not <n>,<ns>"));
    let (n, ns) = text.split_once(',').ok_or_else(bad)?;
    Ok((
        n.parse().map_err(|_| bad())?,
        ns.parse().map_err(|_| bad())?,
    ))
}

impl Writers {
    /// Start `count` writers together on `dir` and wait until each says `ready`. A writer says what
    /// it changed in opening (`touched=<path>`) before it says `ready`: those paths are added to
    /// `touched` whether or not every writer opens, because a writer that opened has changed the copy
    /// and one that did not has changed nothing, and the restore can give back only what it is told.
    /// Every writer is read before an error is returned, so none of them is left unread.
    fn start(count: u32, dir: &Path, touched: &mut Vec<PathBuf>) -> io::Result<Self> {
        let exe = std::env::current_exe()?;
        let mut set = Self::none();
        for index in 0..usize::try_from(count).map_err(io::Error::other)? {
            set.writers.push(spawn_child(&exe, "writer", dir, index)?);
        }
        let mut failure = None;
        for writer in &mut set.writers {
            loop {
                let mut line = String::new();
                let read = writer.out.read_line(&mut line);
                let said = line.trim();
                if read.as_ref().map_or(true, |n| *n == 0) {
                    // Ended without a word: what it changed is unknown.
                    super::request_resync();
                }
                if let Some(path) = said.strip_prefix("touched=") {
                    touched.push(PathBuf::from(path));
                } else if let Some(retries) = said.strip_prefix("open_lock_retries=") {
                    // A malformed count is an error, not a 0 that hides a retry.
                    match parse_retries(retries) {
                        Ok((n, ns)) => {
                            set.open_retries += n;
                            set.open_retry_ns += ns;
                        }
                        Err(e) => {
                            failure.get_or_insert(e);
                        }
                    }
                } else if read.as_ref().map_or(true, |n| *n == 0) || !said.starts_with("ready") {
                    failure.get_or_insert_with(|| {
                        io::Error::other(format!("a writer did not get ready: {said:?}"))
                    });
                    break;
                } else {
                    break;
                }
            }
        }
        failure.map_or(Ok(set), Err)
    }

    /// Tell every writer to run a window of `seconds`, offering `per_s` writes a second (0: one a
    /// second from the start) and presenting `expected_tree_rev` on every `exact_every`-th write.
    fn go(&mut self, seconds: usize, per_s: u32, exact_every: u32) -> io::Result<()> {
        for writer in &mut self.writers {
            writeln!(writer.stdin, "go {seconds} {per_s} {exact_every}")?;
            writer.stdin.flush()?;
        }
        Ok(())
    }

    /// No writer child is alive: a set that was never started, or one `finish` has reaped.
    const fn none() -> Self {
        Self {
            writers: Vec::new(),
            open_retries: 0,
            open_retry_ns: 0,
        }
    }

    /// Read what every writer says, then end and reap every one of them, whatever the reading
    /// found. A writer whose window failed says what it changed before it says so, and a writer
    /// that died says nothing: every writer is read, the files they changed are all in the result,
    /// and the first failure is returned with them. The set is consumed: only a set with no child
    /// left can be handed to [`ReaderPool::quit`], which removes `.rdm` under the writers' feet
    /// otherwise.
    fn finish(mut self, seconds: usize) -> Finished {
        let mut finished = Finished {
            counted: Vec::new(),
            error: None,
        };
        for writer in &mut self.writers {
            match collect(writer, seconds) {
                Ok(counted) => {
                    if let Some(said) = &counted.error {
                        finished.error.get_or_insert_with(|| {
                            io::Error::other(format!("a writer failed: {said}"))
                        });
                    }
                    finished.counted.push(counted);
                }
                Err(e) => {
                    // A writer that ended without saying what it changed (killed, panicked before
                    // the print, its pipe broken): the journal cannot be trusted.
                    super::request_resync();
                    finished.error.get_or_insert(e);
                }
            }
        }
        drop(self);
        finished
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
        r.borrow_mut().as_mut().map_or(Ok(()), |pool| {
            pool.await_delivery()?;
            super::leave_no_private_dir(&pool.dir)
        })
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
    let mut writer_procs = def.writer_procs;
    // Each writer edits `WRITER_LEAVES` leaves of its own: a small campaign has room for fewer writers.
    let leaf_fit = window
        .handle
        .as_mut()
        .and_then(|h| h.read().ok())
        .map_or(u64::MAX, |store| {
            let leaves = store
                .campaign()
                .nodes()
                .filter(|n| matches!(n, Node::Leaf(_)))
                .count();
            u64::try_from(leaves / WRITER_LEAVES).unwrap_or(u64::MAX)
        });
    let handles = u64::from(writer_procs.max(u32::from(def.writer)));
    let memory = host::max_rss_bytes().zip(host::available_memory_bytes());
    if def.offered_per_s > 0 {
        // A window that asks for a rate runs the most writers that fit; the rate is the same. The
        // leaves bound them on every host, the memory only where the host says what is available
        // (Windows does not, finding B1).
        let fit = memory.map_or(leaf_fit, |(rss, available)| {
            (available / 100 * MEMORY_SHARE_PERCENT / rss.max(1)).min(leaf_fit)
        });
        writer_procs = writers_for(def, fit);
        if writer_procs == 0 {
            return Err(match memory {
                Some((rss, available)) => memory_error(1, rss, available),
                None => io::Error::other("the campaign has too few leaves for the writers"),
            });
        }
    } else if let Some((rss, available)) = memory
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
    let per_s_each = if def.offered_per_s > 0 {
        def.offered_per_s / writer_procs.max(1)
    } else {
        0
    };
    // The pool of the session, or one made for this window and closed after it.
    let kept = READERS.with(|r| r.borrow_mut().take());
    let in_session = kept.is_some() || super::in_session();
    let mut pool = kept.unwrap_or_default();
    pool.ensure(readers, &window.dir)?;
    let mut opened = Vec::new();
    let started = Writers::start(writer_procs, &window.dir, &mut opened);
    for path in &opened {
        window.fs.touch(path);
    }
    let mut writers = started?;
    let longest = pool.longest_first_read_ns;
    let seconds = window_seconds(window.seconds, window.sized, longest);
    let seconds = usize::try_from(seconds).map_err(io::Error::other)?;
    let start = Instant::now();
    let node = window.node.clone();
    let writes = std::thread::scope(|scope| {
        let writer = writer_handle.as_mut().map(|handle| {
            scope.spawn(move || {
                let mut spare = Vec::new();
                write_loop(start, seconds, |tick| {
                    let asked = Instant::now();
                    let result = comment(handle, &node, tick).map(|()| true);
                    let ns = u64::try_from(asked.elapsed().as_nanos()).unwrap_or(u64::MAX);
                    spare.clear();
                    outcome_of(result, ns, &mut spare)
                })
            })
        });
        let started = writers.go(seconds, per_s_each, def.exact_every);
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
    let (open_retries, open_retry_ns) = (writers.open_retries, writers.open_retry_ns);
    let finished = writers.finish(seconds);
    if in_session && reads.is_ok() {
        READERS.with(|r| *r.borrow_mut() = Some(pool));
    } else {
        pool.quit(&Writers::none());
    }
    // The files the writers changed are journaled first, whatever else failed: a window that fails
    // still leaves them changed, and the restore after it can only give back what the journal holds.
    for path in finished.counted.iter().flat_map(|w| &w.touched) {
        window.fs.touch(path);
    }
    let reads = reads?;
    if let Some(e) = finished.error {
        return Err(e);
    }
    let by_process = finished.counted;
    let own = match writes {
        Some(done) => joined(vec![done])?.pop().unwrap_or_default(),
        None => Wrote::default(),
    };
    let writes = if own.counts.is_empty() && by_process.is_empty() {
        vec![0; seconds]
    } else if own.counts.is_empty() {
        summed(
            &by_process
                .iter()
                .map(|w| w.writes.clone())
                .collect::<Vec<_>>(),
            seconds,
        )
    } else {
        own.counts.clone()
    };
    let writes_refused = own.refused + by_process.iter().map(|w| w.refused).sum::<u64>();
    let writes_stale = by_process.iter().map(|w| w.stale).sum::<u64>();
    let write_rows: Vec<WriteRow> = by_process.iter().flat_map(|w| w.rows.clone()).collect();
    let write_slots_missed = own.missed + by_process.iter().map(|w| w.slots_missed).sum::<u64>();
    let write_ns = own
        .write_ns
        .iter()
        .copied()
        .chain(by_process.iter().flat_map(|w| w.write_ns.iter().copied()))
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
        write_slots_missed,
        writes_stale,
        write_rows,
        writer_procs,
        writes_per_s_each: per_s_each.max(u32::from(writer_procs > 0)),
        longest_first_read_ns: longest,
        open_lock_retries: open_retries,
        open_lock_retry_ns: open_retry_ns,
    });
    Ok(())
}

/// The writer processes of a window that offers `def.offered_per_s` writes a second: the most that
/// divide the rate, are at most `def.writer_procs` and at most `fit`, the handles the memory has room
/// for. 0 when not even one fits.
// `u32::is_multiple_of` is 1.90; the workspace builds on 1.88.
#[allow(clippy::manual_is_multiple_of)]
fn writers_for(def: &PathDef, fit: u64) -> u32 {
    let most = u32::try_from(fit.min(u64::from(def.writer_procs))).unwrap_or(u32::MAX);
    (1..=most)
        .rev()
        .find(|n| def.offered_per_s % n == 0)
        .unwrap_or(0)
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
    /// How many times the lock refused the opening's create and it was tried again, and the time
    /// spent from the first try to the one that was accepted.
    open_retries: u64,
    open_retry_ns: u64,
    /// Every n-th write presents `expected_tree_rev` (0: none does).
    exact_every: u32,
    /// The writes asked of the engine in this window so far (a refused one counts, a delete of
    /// nothing does not): the n of "every n-th" counts these, not the slots, which a write that
    /// overruns its slot makes the loop skip.
    asked: u64,
    /// The kind of the write `once` last made or tried.
    kind: &'static str,
}

/// How long a writer keeps trying to make its directory when the lock is held past its wait.
const OPEN_RETRY: Duration = Duration::from_secs(120);

/// Leaves each writer edits.
const WRITER_LEAVES: usize = 10;

impl Writing {
    fn open(dir: &Path, index: usize) -> io::Result<Self> {
        Self::open_with(dir, index, Options::default().lock_timeout)
    }

    /// [`Writing::open`] with the engine's lock wait set (a test shortens it).
    fn open_with(dir: &Path, index: usize, lock_timeout: Duration) -> io::Result<Self> {
        let fs = Arc::new(CountingFs::new());
        let slug = Name::parse(SLUG).map_err(io::Error::other)?;
        let mut handle = CachedCampaign::open(
            dir,
            &slug,
            Options {
                lock_timeout,
                ..super::options(&fs, Durability::default())
            },
        )
        .map_err(store_error)?;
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
            open_retries: 0,
            open_retry_ns: 0,
            exact_every: 0,
            asked: 0,
            kind: "comment",
        };
        // Setup is not measured: the writers open together and each makes its directory under the one
        // lock, which a big campaign on a slow disk can hold past the lock wait. A refusal is tried
        // again, until the writers' share of the window would have been over.
        let node = dir_node(scratch, &format!("bench-writer-{index}"), Some(&root));
        let began = Instant::now();
        let gave_up = began + OPEN_RETRY;
        loop {
            let made = writing.handle.create(Request {
                header: producer_header(&format!("bench-w{index}-scratch"), Some("scratch")),
                op: CreateOp {
                    node: node.clone(),
                    position: None,
                },
            });
            match made.map_err(store_error) {
                Ok(_) => break,
                Err(e) if is_lock_timeout(&e) && Instant::now() < gave_up => {
                    writing.open_retries += 1;
                    writing.open_retry_ns =
                        u64::try_from(began.elapsed().as_nanos()).unwrap_or(u64::MAX);
                    #[cfg(test)]
                    tests::opening_retried();
                }
                Err(e) => return Err(e),
            }
        }
        Ok(writing)
    }

    /// The `tick`-th write of the mix of one agent: a create, a replace, a rename, a comment, a batch
    /// of replaces and a delete, by `tick % 6` (the six kinds of `write.rs`). Says whether it called
    /// the engine: a delete with nothing to delete does not, and is no write. What the writer
    /// remembers (the created leaf, the goals, the revs) changes only when the engine accepted, so a
    /// refused write leaves the writer as it was: a refused delete is tried again at the next delete
    /// tick, and the mix is no longer a strict cycle once writes are refused.
    fn once(&mut self, index: usize, tick: u64) -> io::Result<bool> {
        // The exact write is the `exact_every`-th write asked of the engine: a write the engine
        // refused counts (it was asked), a delete with nothing to delete does not (it made no call),
        // and the slot the loop is at does not (a write that overruns makes it skip slots).
        let done = if is_exact_turn(self.asked, self.exact_every) {
            self.kind = "exact";
            let header = producer_header(&format!("bench-w{index}-exact-{tick}"), Some("exact"));
            self.exact_replace(&header, &format!("goal of write {tick}"))
                .map(|()| true)
        } else {
            self.mix(index, tick)
        };
        if !matches!(done, Ok(false)) {
            self.asked += 1;
        }
        done
    }

    /// The write of the mix that `tick % 6` names, which is not the exact one.
    fn mix(&mut self, index: usize, tick: u64) -> io::Result<bool> {
        let op = |what: &str| format!("bench-w{index}-{what}-{tick}");
        let note = |what: &'static str| producer_header(&op(what), Some(what));
        let goal = format!("goal of write {tick}");
        let mut called = true;
        self.kind = match tick % 6 {
            0 if self.created.is_some() => "delete",
            0 => "create",
            1 => "replace",
            2 => "move",
            3 => "comment",
            4 => "batch",
            _ => "delete",
        };
        match tick % 6 {
            0 if self.created.is_some() => {
                // A leaf is still pending (its delete was refused or never came): this tick
                // deletes it and makes no new one, so the campaign cannot grow under refusals.
                called = self.delete_created(&note("delete"))?;
            }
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
                for (node, rev) in self.leaves.iter().take(count) {
                    let mut node = node.clone();
                    match &mut node {
                        Node::Directory(d) => d.goal.clone_from(&goal),
                        Node::Leaf(l) => l.goal.clone_from(&goal),
                    }
                    ops.push(Op::Replace(ReplaceOp {
                        expected_rev: Some(rev.clone()),
                        node,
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
                for ((node, rev), result) in self.leaves.iter_mut().zip(&receipt.result) {
                    if let OpResult::Written(written) = result {
                        match node {
                            Node::Directory(d) => d.goal.clone_from(&goal),
                            Node::Leaf(l) => l.goal.clone_from(&goal),
                        }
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
            _ => called = self.delete_created(&note("delete"))?,
        }
        Ok(called)
    }

    /// One replace in a batch that presents the `tree_rev` this handle last read as
    /// `expected_tree_rev`: the engine checks it under the lock, after it has caught up, so a write
    /// by another writer since the read makes it `Stale`.
    fn exact_replace(&mut self, header: &rdm_schema::ops::Header, goal: &str) -> io::Result<()> {
        let tree_rev = self.handle.read().map_err(store_error)?.tree_rev();
        let (node, rev) = self
            .leaves
            .first()
            .ok_or_else(|| io::Error::other("no leaf to replace"))?;
        let mut node = node.clone();
        match &mut node {
            Node::Directory(d) => d.goal = goal.to_owned(),
            Node::Leaf(l) => l.goal = goal.to_owned(),
        }
        let receipt = self
            .handle
            .batch(Request {
                header: header.clone(),
                op: BatchOp {
                    expected_tree_rev: Some(tree_rev),
                    ops: vec![Op::Replace(ReplaceOp {
                        expected_rev: Some(rev.clone()),
                        node: node.clone(),
                    })],
                    dry_run: false,
                },
            })
            .map_err(store_error)?;
        if let Some(OpResult::Written(written)) = receipt.result.first()
            && let Some((held, held_rev)) = self.leaves.first_mut()
        {
            *held = node;
            held_rev.clone_from(&written.rev);
        }
        black_box(receipt);
        Ok(())
    }

    /// Delete the leaf the last create made, if there is one. Says whether it called the engine.
    /// The id is forgotten only once the engine accepted.
    fn delete_created(&mut self, header: &rdm_schema::ops::Header) -> io::Result<bool> {
        let Some(id) = self.created.clone() else {
            return Ok(false);
        };
        let rev = self
            .handle
            .read()
            .map_err(store_error)?
            .subtree_rev(&id)
            .ok_or_else(|| io::Error::other("the created leaf is gone"))?;
        let receipt = self
            .handle
            .delete_subtree(Request {
                header: header.clone(),
                op: DeleteOp {
                    id,
                    expected_subtree_rev: Some(rev),
                },
            })
            .map_err(store_error)?;
        black_box(receipt);
        self.created = None;
        Ok(true)
    }
}

/// What one write of a writer process was, from what `Writing::once` returned and how long it took:
/// `None` when it made no call to the engine, which is no write and leaves no outcome; `Some(true)`
/// when the engine accepted it and `Some(false)` when it refused it for the lock's timeout, each
/// with its time pushed to `outcomes` as `(ns, refused)`. Any other error fails the window.
fn outcome_of(
    result: io::Result<bool>,
    ns: u64,
    outcomes: &mut Vec<(u64, bool)>,
) -> io::Result<Option<bool>> {
    match result {
        Ok(false) => Ok(None),
        Ok(true) => {
            outcomes.push((ns, false));
            Ok(Some(true))
        }
        Err(e) if is_lock_timeout(&e) => {
            outcomes.push((ns, true));
            Ok(Some(false))
        }
        Err(e) => Err(e),
    }
}

/// [`Writing::open`], except in a debug build asked by `RDM_BENCH_FAULT_WRITER=<index>` to fail the
/// opening of that writer, after the others made their directories: the test that holds a window
/// whose writers did not all open to give the copy back.
fn open_or_fault(dir: &Path, index: usize) -> io::Result<Writing> {
    #[cfg(debug_assertions)]
    if std::env::var("RDM_BENCH_FAULT_WRITER").is_ok_and(|w| w == index.to_string()) {
        std::thread::sleep(Duration::from_secs(2));
        return Err(io::Error::other(
            "a fault injected by RDM_BENCH_FAULT_WRITER",
        ));
    }
    // Gone with its directory made and nothing said: the parent reads the end of the pipe while it
    // waits for `ready`. A debug build reads `RDM_BENCH_FAULT_WRITER=<index>:eof`.
    #[cfg(debug_assertions)]
    {
        let writing = Writing::open(dir, index)?;
        if std::env::var("RDM_BENCH_FAULT_WRITER").is_ok_and(|w| w == format!("{index}:eof")) {
            std::process::exit(9);
        }
        Ok(writing)
    }
    #[cfg(not(debug_assertions))]
    Writing::open(dir, index)
}

/// What a writer says of its opening retries: `<n>,<ns>`, or in a debug build asked by
/// `RDM_BENCH_FAULT_WRITER=<index>:badretries`, a count that is not one, for the test that holds the
/// parent to refusing it.
#[cfg(debug_assertions)]
fn retries_said(index: usize, writing: &Writing) -> String {
    if std::env::var("RDM_BENCH_FAULT_WRITER").is_ok_and(|w| w == format!("{index}:badretries")) {
        return "many".to_owned();
    }
    format!("{},{}", writing.open_retries, writing.open_retry_ns)
}

/// One `touched=<path>` line for each file the writer changed since it last said.
fn print_touched(out: &mut impl io::Write, writing: &mut Writing) -> io::Result<()> {
    let mut seen = std::collections::BTreeSet::new();
    for path in writing.fs.take_journal() {
        if seen.insert(path.clone()) {
            writeln!(out, "touched={}", path.display())?;
        }
    }
    Ok(())
}

/// A failure of a write made on purpose, for the test that holds the matrix to surviving a writer
/// that fails in its window after it wrote: a debug build reads
/// `RDM_BENCH_FAULT_WRITER=<index>:window`. What is guaranteed: the writer's slot 0 asks the engine
/// for its first write, and then fails with "a fault injected into a write" whatever the engine
/// answered (accepted, refused for the lock's timeout, or another error); the slot is checked
/// before the answer is looked at. Nothing is guaranteed about the other slots, and it is not
/// guaranteed that the first write changed the copy (a refused one changes nothing). The fault was
/// keyed on the second slot, and then on an answer that was not an error: a first write that ran
/// through the window closed it before the second slot, and a refused first write skipped the fault,
/// so the window ended clean and the test failed.
#[cfg(debug_assertions)]
fn writer_fault(index: usize, tick: u64, done: io::Result<bool>) -> io::Result<bool> {
    let fault = std::env::var("RDM_BENCH_FAULT_WRITER").unwrap_or_default();
    fault_at_first_slot(&fault, index, tick, done)
}

/// [`writer_fault`] on the value of the variable, so that a test can hold it without the process
/// environment.
#[cfg(debug_assertions)]
fn fault_at_first_slot(
    fault: &str,
    index: usize,
    tick: u64,
    done: io::Result<bool>,
) -> io::Result<bool> {
    if tick == 0 && fault == format!("{index}:window") {
        return Err(io::Error::other("a fault injected into a write"));
    }
    done
}

/// An end made on purpose, as soon as the writer's first write has been answered, whatever the
/// answer (accepted, refused for the lock, stale): a debug build reads
/// `RDM_BENCH_FAULT_WRITER=<index>:die` and ends that writer's process with nothing said, as a
/// process the OS killed would, or `<index>:panic` and makes it panic, which the writer catches and
/// says. The fault was keyed on an accepted write, and a loaded host can refuse a writer every write
/// of the window (a write that catches up twice is refused, and nothing orders the waiters before
/// R3's fair lock), so the fault never fired and the run was not excluded. A writer that ends
/// before any write was accepted has changed nothing: the resync then gives back no path.
#[cfg(debug_assertions)]
fn writer_dies(index: usize, outcomes: &[WriteRow]) {
    if !outcomes.is_empty() {
        let fault = std::env::var("RDM_BENCH_FAULT_WRITER").unwrap_or_default();
        if fault == format!("{index}:die") {
            std::process::exit(9);
        }
        assert!(
            fault != format!("{index}:panic"),
            "a fault injected into a write"
        );
    }
}

#[cfg(not(debug_assertions))]
const fn writer_dies(_: usize, _: &[WriteRow]) {}

#[cfg(not(debug_assertions))]
#[allow(clippy::unnecessary_wraps)]
fn writer_fault(_: usize, _: u64, done: io::Result<bool>) -> io::Result<bool> {
    done
}

/// Whether the `nth` write of a window (from 0) is the one that presents `expected_tree_rev`: every
/// `every`-th, the last of each `every` (0: none). It counts the writes asked of the engine and not the
/// slots of the schedule: a write that overruns its slot makes the loop skip the slots it ran through,
/// so a count of slots let a loaded host (or a saturated lock) drop the exact write altogether.
fn is_exact_turn(nth: u64, every: u32) -> bool {
    every > 0 && nth % u64::from(every) == u64::from(every) - 1
}

/// The schedule of a writer that offers `per_s` writes a second for `seconds`: its slots, their
/// period and the phase of its first one. A writer that asks for no rate makes one a second from the
/// start, as the cells of C5 and C8 always did; one that does starts at a random point of its
/// period, so that writers offering together do not arrive in step.
fn schedule_of(per_s: u32, seconds: usize) -> (usize, Duration, Duration) {
    if per_s == 0 {
        return (seconds, Duration::from_secs(1), Duration::ZERO);
    }
    let period = Duration::from_secs(1) / per_s;
    let random = {
        use std::hash::{BuildHasher, Hasher};
        std::collections::hash_map::RandomState::new()
            .build_hasher()
            .finish()
    };
    // CAST: the top 53 bits of a hash, as a fraction of 2^53 in [0, 1): exact in an f64.
    let fraction = (random >> 11) as f64 / (1u64 << 53) as f64;
    let phase = period.mul_f64(fraction);
    let per = usize::try_from(per_s).unwrap_or(1);
    (seconds.saturating_mul(per), period, phase)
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
    let mut out = io::stdout().lock();
    let mut writing = match open_or_fault(dir, index) {
        Ok(writing) => writing,
        Err(e) => {
            // Said to the parent, which reads our stdout and nothing of our stderr.
            writeln!(out, "failed: {e}")?;
            out.flush()?;
            return Err(e);
        }
    };
    print_touched(&mut out, &mut writing)?;
    #[cfg(debug_assertions)]
    writeln!(out, "open_lock_retries={}", retries_said(index, &writing))?;
    #[cfg(not(debug_assertions))]
    writeln!(
        out,
        "open_lock_retries={},{}",
        writing.open_retries, writing.open_retry_ns
    )?;
    writeln!(out, "ready")?;
    out.flush()?;
    let mut stdin = io::stdin().lock();
    loop {
        let mut line = String::new();
        if stdin.read_line(&mut line)? == 0 {
            return Ok(());
        }
        let Some(asked) = line.trim().strip_prefix("go ") else {
            return Ok(());
        };
        // `go <seconds> [<writes a second> <every n-th presents expected_tree_rev>]`.
        let mut words = asked.split_whitespace();
        let mut next = || -> io::Result<u64> {
            words
                .next()
                .map_or(Ok(0), str::parse)
                .map_err(io::Error::other)
        };
        let seconds = usize::try_from(next()?).map_err(io::Error::other)?;
        let per_s = u32::try_from(next()?).map_err(io::Error::other)?;
        writing.exact_every = u32::try_from(next()?).map_err(io::Error::other)?;
        writing.asked = 0;
        trace_reset();
        let _ = rdm_engine::lock::take_writer_times();
        // The lock is the engine's, and with several writers a write can wait past its timeout:
        // that is an outcome of the window, kept with how long each write took and what its lock
        // cost it. Any other error still fails it, after its row is kept.
        let mut outcomes: Vec<WriteRow> = Vec::new();
        let origin = Instant::now();
        let (slots, period, phase) = schedule_of(per_s, seconds);
        // A panic is caught here so that what the writer changed is still said; a process that dies
        // without unwinding says nothing, and the parent brings the copy back from the master.
        let wrote = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            write_loop_at(origin + phase, slots, period, |tick| {
                let asked = Instant::now();
                let result = writer_fault(index, tick, writing.once(index, tick));
                let ask_ns = u64::try_from(asked.elapsed().as_nanos()).unwrap_or(u64::MAX);
                let times = rdm_engine::lock::take_writer_times();
                let outcome = match &result {
                    Ok(false) => return Ok(None),
                    Ok(true) => "accepted",
                    Err(e) if is_lock_timeout(e) => "refused",
                    Err(e) if is_stale(e) => "stale",
                    Err(_) => "error",
                };
                outcomes.push(WriteRow {
                    writer: u32::try_from(index).unwrap_or(u32::MAX),
                    seq: tick,
                    at_ns: u64::try_from(asked.duration_since(origin).as_nanos())
                        .unwrap_or(u64::MAX),
                    ask_ns,
                    wait_ns: times.wait_ns,
                    hold_ns: times.hold_ns,
                    hold_max_ns: times.hold_max_ns,
                    takes: times.takes,
                    outcome: outcome.to_owned(),
                    exact: writing.kind == "exact",
                    kind: writing.kind.to_owned(),
                    ..WriteRow::default()
                });
                writer_dies(index, &outcomes);
                match result {
                    Err(e) if outcome == "error" => Err(e),
                    _ => Ok(Some(outcome == "accepted")),
                }
            })
        }))
        .unwrap_or_else(|_| Err(io::Error::other("the writer panicked")));
        let wrote = match wrote {
            Ok(wrote) => wrote,
            Err(e) => {
                // What the writer changed is said before the failure, so that the restore after
                // the window can give it back and the matrix goes on.
                print_touched(&mut out, &mut writing)?;
                writeln!(out, "error={}", e.to_string().replace('\n', " "))?;
                writeln!(out, "end")?;
                out.flush()?;
                return Err(e);
            }
        };
        for row in &outcomes {
            writeln!(out, "write={}", row.line())?;
        }
        // A writer offering several writes a second counts them in slots of its period: say them
        // by the second, as every writer does.
        let per = usize::try_from(per_s.max(1)).unwrap_or(1);
        let counts: Vec<u64> = (0..seconds)
            .map(|s| wrote.counts.iter().skip(s * per).take(per).sum())
            .collect();
        writeln!(out, "slots_missed={}", wrote.missed)?;
        for (second, writes) in counts.iter().enumerate() {
            writeln!(out, "second={second} writes={writes}")?;
        }
        if let Some(rss) = host::max_rss_bytes() {
            writeln!(out, "max_rss_bytes={rss}")?;
        }
        let [reopens, swapped, dropped, busy] = trace_counts();
        writeln!(out, "rebuilds={reopens},{swapped},{dropped},{busy}")?;
        print_touched(&mut out, &mut writing)?;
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

    /// A stale `expected_tree_rev` is told from the lock's refusal and from any other failure, alone
    /// and inside a batch: the first is a conflict of the class that presents one, the second a refusal
    /// of the lock, the third fails the window.
    #[test]
    fn a_stale_tree_rev_is_told_from_a_lock_timeout_and_from_other_errors() {
        use rdm_schema::error::{Current, StoreError};
        use rdm_schema::ids::TreeRev;
        let stale = || StoreError::Stale {
            current: Current::Tree {
                tree_rev: TreeRev::new("t"),
            },
        };
        let locked = || StoreError::Locked { holder: None };
        let in_batch = |e: StoreError| StoreError::InBatch {
            index: 0,
            source: Box::new(e),
        };
        assert!(is_stale(&store_error(stale())));
        assert!(is_stale(&store_error(in_batch(stale()))));
        assert!(!is_stale(&store_error(locked())));
        assert!(!is_stale(&io::Error::other("disk")));
        assert!(is_lock_timeout(&store_error(locked())) && !is_lock_timeout(&store_error(stale())));
    }

    /// A writer whose writes overrun their slots skips slots, and the exact write is still the 10th
    /// write it asked of the engine: driven through `once` with the ticks of a loop that skips slots,
    /// half of them a delete of nothing. Counted by slot or by calls to `once` the exact write
    /// would come early.
    #[test]
    fn the_exact_write_is_the_nth_asked_of_the_engine_and_not_the_nth_slot() {
        let root = tempfile::tempdir().expect("a scratch directory");
        let (_dir, mut w) = writer_on_a_campaign(root.path());
        w.exact_every = 10;
        let mut asked_of_engine = 0usize;
        let mut exact_at = Vec::new();
        let mut call = 0u64;
        while asked_of_engine < 30 {
            // The loop skips slots (the ticks jump by 6 and more), and every other call is a delete
            // of nothing (tick 5 of the mix, no leaf made), which makes no call to the engine.
            let tick = call * 6 + if call & 1 == 0 { 5 } else { 1 };
            call += 1;
            assert!(call < 200, "{exact_at:?}");
            if w.once(0, tick).expect("a write") {
                if w.kind == "exact" {
                    exact_at.push(asked_of_engine);
                }
                asked_of_engine += 1;
            }
        }
        assert_eq!(exact_at, vec![9, 19, 29], "asked {asked_of_engine}");
    }

    /// C12 asks whether writers slow readers, so its two arms differ in writer count only: 26 reader
    /// processes in the one-writer arm as in the four-writer one.
    #[test]
    fn the_two_arms_of_c12_have_the_same_26_readers() {
        let readers = |name: &str| {
            let def = crate::cells::PATHS
                .iter()
                .find(|d| d.name == name)
                .expect("a cell of C12");
            def.processes - def.writer_procs
        };
        assert_eq!(
            [readers("conc_procs_p30_w4"), readers("conc_procs_p27_wp1")],
            [26, 26]
        );
    }

    /// The writers of a window that asks for a rate are the most that divide it and fit the memory.
    #[test]
    fn a_window_that_asks_for_a_rate_runs_the_most_writers_that_divide_it_and_fit() {
        let def = crate::cells::PATHS
            .iter()
            .find(|d| d.name == "conc_procs_c11_r30")
            .expect("the capacity cell");
        let fit = |room: u64| writers_for(def, room);
        assert_eq!(
            [
                fit(1000),
                fit(30),
                fit(29),
                fit(14),
                fit(9),
                fit(4),
                fit(1),
                fit(0)
            ],
            [30, 30, 15, 10, 6, 3, 1, 0]
        );
    }

    /// The window fault fires at slot 0 whatever the first write's answer, and only there and only
    /// for the writer named: a refused first write (the lock's timeout) used to skip it.
    #[cfg(debug_assertions)]
    #[test]
    fn the_window_fault_fires_at_slot_0_whatever_the_first_write_answered() {
        use rdm_schema::error::StoreError;
        let says = |r: io::Result<bool>| r.expect_err("the fault").to_string();
        let fault = "a fault injected into a write";
        let refused = || Err(store_error(StoreError::Locked { holder: None }));
        assert_eq!(says(fault_at_first_slot("1:window", 1, 0, Ok(true))), fault);
        assert_eq!(
            says(fault_at_first_slot("1:window", 1, 0, Ok(false))),
            fault
        );
        assert_eq!(
            says(fault_at_first_slot("1:window", 1, 0, refused())),
            fault
        );
        assert_eq!(
            says(fault_at_first_slot(
                "1:window",
                1,
                0,
                Err(io::Error::other("disk"))
            )),
            fault
        );
        // not at another slot (the answer goes through), not for another writer, not for another fault
        assert!(fault_at_first_slot("1:window", 1, 1, Ok(true)).is_ok_and(|a| a));
        assert!(is_lock_timeout(
            &fault_at_first_slot("1:window", 1, 1, refused()).expect_err("the refusal")
        ));
        assert!(fault_at_first_slot("1:window", 2, 0, Ok(true)).is_ok());
        assert!(fault_at_first_slot("1:die", 1, 0, Ok(true)).is_ok());
        assert!(fault_at_first_slot("", 1, 0, Ok(true)).is_ok());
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
    fn a_malformed_open_lock_retries_line_is_an_error_not_a_zero() {
        assert_eq!(parse_retries("3,7000").expect("ok"), (3, 7000));
        for bad in ["", "3", "x,1", "1,y", "1,2,3"] {
            assert!(parse_retries(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_write_that_made_no_call_leaves_no_outcome_and_a_timeout_is_a_refused_one() {
        use rdm_schema::error::StoreError;
        let mut outcomes = Vec::new();
        // No call to the engine: no write, no outcome, no line.
        assert_eq!(outcome_of(Ok(false), 7, &mut outcomes).expect("ok"), None);
        assert!(outcomes.is_empty());
        // Accepted: counted, with its time.
        assert_eq!(
            outcome_of(Ok(true), 8, &mut outcomes).expect("ok"),
            Some(true)
        );
        // A lock timeout: a refused outcome, with its time.
        let locked = store_error(StoreError::Locked { holder: None });
        assert_eq!(
            outcome_of(Err(locked), 9, &mut outcomes).expect("ok"),
            Some(false)
        );
        assert_eq!(outcomes, vec![(8, false), (9, true)]);
        // Any other error fails the window and adds nothing.
        let other = outcome_of(Err(io::Error::other("disk")), 10, &mut outcomes);
        assert!(other.is_err());
        assert_eq!(outcomes.len(), 2);
    }

    #[test]
    fn a_create_tick_with_a_leaf_pending_deletes_it_and_makes_no_new_one() {
        let root = tempfile::tempdir().expect("a scratch directory");
        let (dir, mut w) = writer_on_a_campaign(root.path());
        let leaves = |w: &mut Writing| w.handle.read().expect("a read").campaign().nodes().count();
        let before = leaves(&mut w);
        assert!(w.once(0, 0).expect("a create"));
        let pending = w.created.clone().expect("a leaf is pending");
        assert_eq!(leaves(&mut w), before + 1);
        // The delete is refused; the next create tick must delete the pending leaf, not orphan it.
        let lock = held(&dir);
        assert!(is_lock_timeout(&w.once(0, 5).expect_err("refused")));
        lock.release();
        assert_eq!(w.created.as_ref(), Some(&pending));
        assert!(w.once(0, 6).expect("the pending leaf is deleted"));
        assert!(
            w.created.is_none(),
            "nothing is pending, and nothing was made"
        );
        assert_eq!(leaves(&mut w), before, "the campaign did not grow");
        // With nothing pending the same tick creates again.
        assert!(w.once(0, 12).expect("a create"));
        assert_eq!(leaves(&mut w), before + 1);
    }

    thread_local! {
        /// What the opening of a writer on this thread does when the lock refused it and it tries again.
        static ON_OPENING_RETRY: std::cell::RefCell<Option<Box<dyn Fn()>>> =
            const { std::cell::RefCell::new(None) };
    }

    /// Called by [`Writing::open_with`] at each retry, in tests only.
    pub(super) fn opening_retried() {
        ON_OPENING_RETRY.with(|hook| {
            if let Some(hook) = hook.borrow().as_ref() {
                hook();
            }
        });
    }

    #[test]
    fn an_opening_the_lock_refused_counts_its_retries_and_the_time_they_took() {
        let root = tempfile::tempdir().expect("a scratch directory");
        let dir = root.path().join("campaign");
        let spec = crate::generator::Spec {
            nodes: 160,
            history: 1,
            seed: 9,
        };
        crate::generator::generate(&spec, &dir).expect("a campaign");
        std::thread::sleep(Duration::from_secs(3));
        let lock = held(&dir);
        // The lock is let go when the opening has been refused once, not after a time: however long
        // the campaign takes to load, and on a loaded host that was over any time chosen, the opening
        // retries at least once. The cap only ends a test whose hook never fired.
        let (retried, refused) = std::sync::mpsc::channel();
        ON_OPENING_RETRY.with(|hook| {
            *hook.borrow_mut() = Some(Box::new(move || {
                let _ = retried.send(());
            }));
        });
        let release = std::thread::spawn(move || {
            let seen = refused.recv_timeout(Duration::from_secs(60)).is_ok();
            lock.release();
            seen
        });
        let w = Writing::open_with(&dir, 0, Duration::from_millis(150));
        ON_OPENING_RETRY.with(|hook| *hook.borrow_mut() = None);
        assert!(
            release.join().expect("the release"),
            "the opening was not refused and tried again within 60 s"
        );
        let w = w.expect("a writer");
        assert!(w.open_retries >= 1, "{}", w.open_retries);
        assert!(w.open_retry_ns >= 150_000_000, "{}", w.open_retry_ns);
        let quiet = Writing::open_with(&dir, 1, Duration::from_millis(150)).expect("a writer");
        assert_eq!(quiet.open_retries, 0);
    }

    /// The campaign of a writer test, aged past the cache's racy window, and a writer on it whose
    /// lock wait is short.
    fn writer_on_a_campaign(root: &Path) -> (PathBuf, Writing) {
        let dir = root.join("campaign");
        let spec = crate::generator::Spec {
            nodes: 160,
            history: 1,
            seed: 9,
        };
        crate::generator::generate(&spec, &dir).expect("a campaign");
        std::thread::sleep(Duration::from_secs(3));
        let writing = Writing::open_with(&dir, 0, Duration::from_millis(150)).expect("a writer");
        (dir, writing)
    }

    fn held(dir: &Path) -> rdm_engine::lock::Lock {
        rdm_engine::lock::Lock::acquire(dir, Duration::from_secs(5), b"{}").expect("the lock")
    }

    #[test]
    fn a_writer_counts_only_the_calls_it_made_and_a_refusal_changes_nothing_it_remembers() {
        let root = tempfile::tempdir().expect("a scratch directory");
        let (dir, mut w) = writer_on_a_campaign(root.path());
        let goal0 = match &w.leaves[0].0 {
            Node::Leaf(l) => l.goal.clone(),
            Node::Directory(d) => d.goal.clone(),
        };
        // The first create is refused: nothing was written, and the delete tick that follows has
        // nothing to delete, so it makes no call and is no write.
        let lock = held(&dir);
        let refused = w.once(0, 0).expect_err("refused");
        assert!(is_lock_timeout(&refused), "{refused}");
        assert!(w.created.is_none());
        assert!(
            !w.once(0, 5).expect("no call"),
            "a delete of nothing is no write"
        );
        // A refused replace leaves the goal the writer remembers as it was.
        let refused = w.once(0, 1).expect_err("refused");
        assert!(is_lock_timeout(&refused), "{refused}");
        let goal = |w: &Writing| match &w.leaves[0].0 {
            Node::Leaf(l) => l.goal.clone(),
            Node::Directory(d) => d.goal.clone(),
        };
        assert_eq!(goal(&w), goal0);
        lock.release();
        assert!(
            w.once(0, 6).expect("a create"),
            "an accepted write called the engine"
        );
        assert!(w.created.is_some());
        assert!(w.once(0, 7).expect("a replace"));
        assert_ne!(goal(&w), goal0, "an accepted replace is remembered");
        // A refused delete keeps its leaf, and the next delete tick deletes it.
        let lock = held(&dir);
        let refused = w.once(0, 11).expect_err("refused");
        assert!(is_lock_timeout(&refused), "{refused}");
        assert!(w.created.is_some(), "the id is kept");
        lock.release();
        assert!(w.once(0, 17).expect("the delete again"));
        assert!(w.created.is_none());
    }

    #[test]
    fn a_write_that_runs_past_its_slots_drops_them_and_the_next_goes_to_the_first_slot_after_now() {
        let period = Duration::from_millis(200);
        let mut ticks = Vec::new();
        let wrote = write_loop_at(Instant::now(), 8, period, |tick| {
            ticks.push(tick);
            if tick == 0 {
                // ends in slot 2 (at 500 ms): slots 1 and 2 are over
                std::thread::sleep(Duration::from_millis(500));
            }
            Ok(Some(true))
        })
        .expect("the loop");
        assert_eq!(&ticks[..3], &[0, 3, 4], "no burst to make up the slots");
        assert_eq!(wrote.missed, 2);
        assert_eq!(wrote.counts.iter().sum::<u64>(), ticks.len() as u64);
        // A call that was not made, and a write that was refused, count nothing.
        let wrote = write_loop_at(Instant::now(), 3, period, |tick| {
            Ok(if tick == 0 { None } else { Some(tick == 2) })
        })
        .expect("the loop");
        assert_eq!(wrote.counts.iter().sum::<u64>(), 1);
        assert_eq!(wrote.missed, 0);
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
