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
use rdm_engine::fs::{Durability, Fs};
use rdm_engine::store::Options;
use rdm_schema::ids::{Name, NodeId};
use rdm_schema::ops::{CommentOp, Request};

use super::{Action, PathDef, Series, Shape, State, no_step, read, store_error, wrong_state};
use crate::countingfs::{CountingFs, SyscallCounts};
use crate::generator::{SLUG, producer_header};
use crate::matrix::host;

/// How the readers of a cell share the campaign.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sharing {
    /// `T` threads on one handle.
    Threads,
    /// `P` processes with their own handles.
    Processes,
}

/// Share of physical memory the handles of the reader processes may take, in percent. Past it a
/// cell is excluded with the reason `memory` rather than swapping a shared machine.
const MEMORY_SHARE_PERCENT: u64 = 70;

/// State of a window cell: the parent's handle, which answers the probe, serves the threads and
/// writes for the processes, and the series the window filled.
pub struct Window {
    dir: PathBuf,
    handle: Option<CachedCampaign>,
    /// A leaf the writer leaves its comments on.
    node: NodeId,
    /// Seconds of the window; set by the row before the window runs.
    pub(super) seconds: u32,
    pub(super) series: Option<Series>,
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
        handle: Some(handle),
        node,
        seconds: 0,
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
    black_box(handle_of(window)?.read().map_err(store_error)?);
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

/// One comment a second until the window closes, counting each in the second it completed in.
fn write_loop(
    start: Instant,
    seconds: usize,
    node: &NodeId,
    mut comment_once: impl FnMut(&NodeId, u64) -> io::Result<()>,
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
        comment_once(node, tick)?;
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
    let seconds = usize::try_from(window.seconds).map_err(io::Error::other)?;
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
                write_loop(start, seconds, &node, |node, tick| {
                    let asked = Instant::now();
                    let mut guard = lock();
                    let waited = u64::try_from(asked.elapsed().as_nanos()).unwrap_or(u64::MAX);
                    writer_wait_ns.fetch_add(waited, Ordering::Relaxed);
                    writer_locks.fetch_add(1, Ordering::Relaxed);
                    comment(&mut guard, node, tick)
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
        read_stats: None,
        elapsed_ns: u64::try_from(elapsed.as_nanos()).unwrap_or(u64::MAX),
        writer_wait_ns: def.writer.then(|| writer_wait_ns.load(Ordering::Relaxed)),
        writer_locks: writer_locks.load(Ordering::Relaxed),
    });
    Ok(())
}

/// What a reader process printed: its reads by second, the reads after the window, and the `stat`
/// calls its own counted file system saw.
#[derive(Debug, Default)]
struct ChildCounted {
    counted: Counted,
    stats: u64,
}

/// One reader process: its handle is open and settled, and it waits for `go <seconds>`.
struct Reader {
    child: Child,
    out: io::BufReader<ChildStdout>,
    stdin: ChildStdin,
}

/// The reader processes of a session (or of one window outside a session), each of which opened its
/// handle once. A window wakes the first `P` of them with `go`, so the opens are paid once per pool
/// and not once per window. A reader still running when the pool is dropped is killed.
#[derive(Default)]
struct ReaderPool {
    dir: PathBuf,
    readers: Vec<Reader>,
}

thread_local! {
    static READERS: RefCell<Option<ReaderPool>> = const { RefCell::new(None) };
}

impl ReaderPool {
    /// Make sure `count` readers are open on `dir`: start the missing ones together and wait until
    /// each says `ready`.
    fn ensure(&mut self, count: u32, dir: &Path) -> io::Result<()> {
        if self.dir != dir {
            self.quit();
            dir.clone_into(&mut self.dir);
        }
        let have = u32::try_from(self.readers.len()).map_err(io::Error::other)?;
        let exe = std::env::current_exe()?;
        let first_new = self.readers.len();
        for _ in have..count {
            let mut child = Command::new(&exe)
                .arg("reader")
                .arg("--campaign")
                .arg(dir)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()?;
            let stdin = child
                .stdin
                .take()
                .ok_or_else(|| io::Error::other("a reader has no stdin"))?;
            let out = child
                .stdout
                .take()
                .ok_or_else(|| io::Error::other("a reader has no stdout"))?;
            self.readers.push(Reader {
                child,
                out: io::BufReader::new(out),
                stdin,
            });
        }
        for reader in self.readers.iter_mut().skip(first_new) {
            let mut line = String::new();
            reader.out.read_line(&mut line)?;
            if line.trim() != "ready" {
                return Err(io::Error::other(format!(
                    "a reader did not get ready: {line:?}"
                )));
            }
        }
        Ok(())
    }

    /// Tell the first `count` readers to start, and return when they have all finished, with their series.
    fn run(&mut self, count: u32, seconds: usize) -> io::Result<Vec<ChildCounted>> {
        let count = usize::try_from(count).map_err(io::Error::other)?;
        for reader in self.readers.iter_mut().take(count) {
            writeln!(reader.stdin, "go {seconds}")?;
            reader.stdin.flush()?;
        }
        let mut series = Vec::new();
        for reader in self.readers.iter_mut().take(count) {
            let mut child_counted = ChildCounted {
                counted: Counted {
                    seconds: vec![0u64; seconds],
                    late: 0,
                },
                stats: 0,
            };
            let counts = &mut child_counted.counted.seconds;
            loop {
                let mut line = String::new();
                if reader.out.read_line(&mut line)? == 0 {
                    return Err(io::Error::other("a reader failed"));
                }
                let line = line.trim();
                if line == "end" {
                    break;
                }
                if let Some(late) = line.strip_prefix("late_reads=") {
                    child_counted.counted.late = late.parse().map_err(io::Error::other)?;
                    continue;
                }
                if let Some(stats) = line.strip_prefix("stat_calls=") {
                    child_counted.stats = stats.parse().map_err(io::Error::other)?;
                    continue;
                }
                let Some(rest) = line.strip_prefix("second=") else {
                    continue;
                };
                let (second, reads) = rest
                    .split_once(" reads=")
                    .ok_or_else(|| io::Error::other(format!("a reader said {line:?}")))?;
                let second: usize = second.parse().map_err(io::Error::other)?;
                if let Some(count) = counts.get_mut(second) {
                    *count = reads.parse().map_err(io::Error::other)?;
                }
            }
            series.push(child_counted);
        }
        Ok(series)
    }

    /// Tell every reader to quit and wait for it.
    fn quit(&mut self) {
        for reader in &mut self.readers {
            let _ = writeln!(reader.stdin, "quit");
            let _ = reader.stdin.flush();
        }
        for mut reader in self.readers.drain(..) {
            let _ = reader.child.wait();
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

/// Close the session's reader pool: every reader is told to quit and waited for.
pub fn end_reader_pool() {
    if let Some(mut pool) = READERS.with(|r| r.borrow_mut().take()) {
        pool.quit();
    }
}

/// Give the handle of a window cell back to the session.
pub(super) fn give_back(window: Window) {
    if let Some(handle) = window.handle {
        super::give_shared(&window.dir, Durability::default(), handle);
    }
}

/// The error of a window that would not fit in memory: the reason `memory`.
fn memory_error(needed: u64, physical: u64) -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        format!(
            "memory: the handles need about {} MB, over {MEMORY_SHARE_PERCENT}% of the {} MB of the machine",
            needed / 1_000_000,
            physical / 1_000_000
        ),
    )
}

fn procs_window(def: &PathDef, state: &mut State) -> io::Result<()> {
    let State::Window(window) = state else {
        return Err(wrong_state("window of processes"));
    };
    let seconds = usize::try_from(window.seconds).map_err(io::Error::other)?;
    // One handle is what the parent's peak resident size says (the probe opened it); the writer
    // keeps the parent's, and a window without a writer gives it up before the readers open theirs.
    let handles = u64::from(def.processes) + u64::from(def.writer);
    if let (Some(rss), Some(physical)) = (host::max_rss_bytes(), host::physical_memory_bytes()) {
        let needed = rss.saturating_mul(handles);
        if needed > physical / 100 * MEMORY_SHARE_PERCENT {
            return Err(memory_error(needed, physical));
        }
    }
    let mut writer_handle = window.handle.take();
    if !def.writer {
        writer_handle = None;
    }
    // The pool of the session, or one made for this window and closed after it.
    let kept = READERS.with(|r| r.borrow_mut().take());
    let in_session = kept.is_some() || super::in_session();
    let mut pool = kept.unwrap_or_default();
    pool.ensure(def.processes, &window.dir)?;
    let start = Instant::now();
    let node = window.node.clone();
    let writes = std::thread::scope(|scope| {
        let writer = writer_handle.as_mut().map(|handle| {
            scope.spawn(move || {
                write_loop(start, seconds, &node, |node, tick| {
                    comment(handle, node, tick)
                })
            })
        });
        let reads = pool.run(def.processes, seconds);
        let elapsed = start.elapsed();
        let writes = writer.map(|t| t.join());
        (reads, elapsed, writes)
    });
    let (reads, elapsed, writes) = writes;
    if in_session && reads.is_ok() {
        READERS.with(|r| *r.borrow_mut() = Some(pool));
    } else {
        pool.quit();
    }
    let reads = reads?;
    let writes = match writes {
        Some(done) => joined(vec![done])?.pop().unwrap_or_default(),
        None => vec![0; seconds],
    };
    window.series = Some(Series {
        late_reads: reads.iter().map(|c| c.counted.late).sum(),
        read_stats: Some(reads.iter().map(|c| c.stats).sum()),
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
    });
    Ok(())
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

/// The `reader` subcommand: open a handle on `dir`, say `ready`, then serve windows. On each
/// `go <seconds>` it reads for that many seconds and prints `second=<i> reads=<n>` for each second,
/// then `late_reads=<n>`, the `stat_calls=<n>` its counted file system saw since the `go`, and `end`;
/// on `quit` (or the end of its input) it exits.
///
/// # Errors
///
/// The error of opening or reading the campaign, or of the standard streams.
pub fn reader_main(dir: &Path) -> io::Result<()> {
    let slug = Name::parse(SLUG).map_err(io::Error::other)?;
    let fs = Arc::new(CountingFs::new());
    let options = Options {
        // TRAIT_OBJECT: Options.fs is an Arc<dyn Fs>, the store's seam for every file effect
        fs: Arc::clone(&fs) as Arc<dyn Fs + Send + Sync>,
        ..Options::default()
    };
    let mut handle = CachedCampaign::open(dir, &slug, options).map_err(store_error)?;
    handle.read().map_err(store_error)?;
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
        fs.reset();
        let counted = read_loop(Instant::now(), seconds, || {
            black_box(handle.read().map_err(store_error)?);
            Ok(())
        })?;
        for (second, reads) in counted.seconds.iter().enumerate() {
            writeln!(out, "second={second} reads={reads}")?;
        }
        writeln!(out, "late_reads={}", counted.late)?;
        writeln!(out, "stat_calls={}", fs.snapshot().stat.calls)?;
        writeln!(out, "end")?;
        out.flush()?;
    }
}

/// Hold the counts of a window to what its reads must have made: every read, in a second or after
/// the window, made one warm read's calls (`one`). Returns what differs, empty when nothing does.
///
/// Readers that are threads are counted by the parent's file system, so a window without a writer
/// must show exactly `reads x one` of `stat` and `list_dir` and no `read`. With a writer the files
/// grow by one a comment, which each later read stats, so `stat` is at least `reads x files` and at
/// most that plus `reads x comments` plus a write's own calls for each time the writer got the lock.
/// Readers that are processes count their own `stat`s, held to the same two bounds (or exactly
/// `reads x files` without a writer, where the parent then made no call of its own).
pub(super) fn hold_window(
    def: &PathDef,
    one: &SyscallCounts,
    counts: &SyscallCounts,
    series: &Series,
) -> String {
    let reads: u64 = series.reads.iter().sum::<u64>() + series.late_reads;
    let (files, lists) = (one.stat.calls, one.list_dir.calls);
    // Each comment the writer leaves is one more file, which every later read stats.
    let comments = series.writes.iter().sum::<u64>() + series.writer_locks.max(1);
    let growth = if def.writer { reads * comments } else { 0 };
    let mut diff = Vec::new();
    match series.read_stats {
        Some(stats) => {
            if stats < reads * files || stats > reads * files + growth {
                diff.push(format!(
                    "reader stat: {} to {}, {stats}",
                    reads * files,
                    reads * files + growth
                ));
            }
            if !def.writer && counts.stat.calls + counts.list_dir.calls + counts.read.calls != 0 {
                diff.push(format!("parent calls without a writer: {counts:?}"));
            }
        }
        None if def.writer => {
            let extra = growth + series.writer_locks * (files + WRITE_SLACK);
            let stat = counts.stat.calls;
            if stat < reads * files || stat > reads * files + extra {
                diff.push(format!(
                    "stat: {} to {}, {stat}",
                    reads * files,
                    reads * files + extra
                ));
            }
            if counts.list_dir.calls < reads * lists {
                diff.push(format!(
                    "list_dir: at least {}, {}",
                    reads * lists,
                    counts.list_dir.calls
                ));
            }
        }
        None => {
            for (name, expected, got) in [
                ("stat", reads * files, counts.stat.calls),
                ("list_dir", reads * lists, counts.list_dir.calls),
                ("read", 0, counts.read.calls),
            ] {
                if expected != got {
                    diff.push(format!("{name}: {expected}, {got}"));
                }
            }
        }
    }
    diff.join("; ")
}

/// Calls of one `comment()` beyond the files it revalidates: the stats of what it wrote and of the
/// guard files, bounded generously (a count below it is still a failure of the window).
const WRITE_SLACK: u64 = 16;
