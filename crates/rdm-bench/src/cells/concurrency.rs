//! The concurrency cells (P4): reads per second against T threads on one handle and P processes
//! with their own handles, with and without one concurrent writer.
//!
//! One iteration of these cells is a whole window. `T` threads share one `CachedCampaign` behind a
//! mutex, as a server would, and `P` processes each open their own handle on the same run copy
//! (the `reader` subcommand). The writer makes one `comment()` a second at the `Fsync` tier, the
//! call rate of one agent. Every read and write is counted in the second it completed in, for the
//! steady-state check of SQ3. The signature is held to one probe read of the parent's handle,
//! before any reader or writer starts.

use std::hint::black_box;
use std::io::{self, BufRead, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use rdm_engine::cache::CachedCampaign;
use rdm_engine::fs::Durability;
use rdm_engine::store::Options;
use rdm_schema::ids::{Name, NodeId};
use rdm_schema::ops::{CommentOp, Request};

use super::{Action, PathDef, Series, Shape, State, no_step, read, store_error, wrong_state};
use crate::countingfs::CountingFs;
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
    let mut handle = read::open(dir, fs, Durability::default())?;
    read::settle(&mut handle, fs)?;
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

/// Read until the window closes, counting each read in the second it completed in. `read` is one
/// read of whatever handle the reader has.
fn read_loop(
    start: Instant,
    seconds: usize,
    mut read_once: impl FnMut() -> io::Result<()>,
) -> io::Result<Vec<u64>> {
    let mut counts = vec![0u64; seconds];
    let end = start + Duration::from_secs(u64::try_from(seconds).unwrap_or(0));
    while Instant::now() < end {
        read_once()?;
        if let Some(count) = second_of(start, seconds).and_then(|s| counts.get_mut(s)) {
            *count += 1;
        }
    }
    Ok(counts)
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

/// The first error of a set of threads, or their series.
fn joined(results: Vec<std::thread::Result<io::Result<Vec<u64>>>>) -> io::Result<Vec<Vec<u64>>> {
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
    let (reads, writes) = std::thread::scope(|scope| {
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
        (
            readers.into_iter().map(|t| t.join()).collect::<Vec<_>>(),
            writer.map(|t| t.join()),
        )
    });
    let reads = summed(&joined(reads)?, seconds);
    let writes = match writes {
        Some(done) => joined(vec![done])?.pop().unwrap_or_default(),
        None => vec![0; seconds],
    };
    window.series = Some(Series {
        reads,
        writes,
        writer_wait_ns: def.writer.then(|| writer_wait_ns.load(Ordering::Relaxed)),
        writer_locks: writer_locks.load(Ordering::Relaxed),
    });
    Ok(())
}

/// The child processes of a window, ready and waiting for the signal to start.
struct Readers {
    children: Vec<Child>,
}

impl Readers {
    /// Start `count` `reader` processes on `dir` and wait until each has opened its handle.
    fn spawn(count: u32, dir: &Path, seconds: u32) -> io::Result<Self> {
        let exe = std::env::current_exe()?;
        let mut readers = Self {
            children: Vec::new(),
        };
        for _ in 0..count {
            let child = Command::new(&exe)
                .arg("reader")
                .arg("--campaign")
                .arg(dir)
                .arg("--window-s")
                .arg(seconds.to_string())
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()?;
            readers.children.push(child);
        }
        for child in &mut readers.children {
            let out = child
                .stdout
                .as_mut()
                .ok_or_else(|| io::Error::other("a reader has no stdout"))?;
            let mut line = String::new();
            io::BufReader::new(out).read_line(&mut line)?;
            if line.trim() != "ready" {
                return Err(io::Error::other(format!(
                    "a reader did not get ready: {line:?}"
                )));
            }
        }
        Ok(readers)
    }

    /// Tell every reader to start, and return when they have all finished, with their series.
    fn run(mut self, seconds: usize) -> io::Result<Vec<Vec<u64>>> {
        for child in &mut self.children {
            let stdin = child
                .stdin
                .as_mut()
                .ok_or_else(|| io::Error::other("a reader has no stdin"))?;
            writeln!(stdin, "go")?;
            stdin.flush()?;
        }
        let mut series = Vec::new();
        for child in self.children.drain(..) {
            let output = child.wait_with_output()?;
            if !output.status.success() {
                return Err(io::Error::other("a reader failed"));
            }
            let mut counts = vec![0u64; seconds];
            for line in String::from_utf8_lossy(&output.stdout).lines() {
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
            series.push(counts);
        }
        Ok(series)
    }
}

impl Drop for Readers {
    /// A reader still running when the window fails is killed, not left on a shared machine.
    fn drop(&mut self) {
        for child in &mut self.children {
            let _ = child.kill();
            let _ = child.wait();
        }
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
    let readers = Readers::spawn(def.processes, &window.dir, window.seconds)?;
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
        let reads = readers.run(seconds);
        let writes = writer.map(|t| t.join());
        (reads, writes)
    });
    let (reads, writes) = writes;
    let writes = match writes {
        Some(done) => joined(vec![done])?.pop().unwrap_or_default(),
        None => vec![0; seconds],
    };
    window.series = Some(Series {
        reads: summed(&reads?, seconds),
        writes,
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

/// The `reader` subcommand: open a handle on `dir`, say `ready`, wait for `go` on the standard
/// input, then read for `seconds` and print `second=<i> reads=<n>` for each second.
///
/// # Errors
///
/// The error of opening or reading the campaign, or of the standard streams.
pub fn reader_main(dir: &Path, seconds: u32) -> io::Result<()> {
    let slug = Name::parse(SLUG).map_err(io::Error::other)?;
    let mut handle = CachedCampaign::open(dir, &slug, Options::default()).map_err(store_error)?;
    handle.read().map_err(store_error)?;
    let mut out = io::stdout().lock();
    writeln!(out, "ready")?;
    out.flush()?;
    let mut go = String::new();
    io::stdin().lock().read_line(&mut go)?;
    let seconds = usize::try_from(seconds).map_err(io::Error::other)?;
    let counts = read_loop(Instant::now(), seconds, || {
        black_box(handle.read().map_err(store_error)?);
        Ok(())
    })?;
    for (second, reads) in counts.iter().enumerate() {
        writeln!(out, "second={second} reads={reads}")?;
    }
    Ok(())
}
