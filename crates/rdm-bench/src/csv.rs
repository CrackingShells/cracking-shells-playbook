//! The three contract datasets as Rust rows, with the frozen headers and their writers.
//! Owner: `bench_cells`.
//!
//! The headers equal the variables of `study/dictionary*.json`, in order (a unit test holds them
//! to it). A missing value is written `NA`, the missing code the dictionary declares. Every time
//! is in ns.

use std::fmt::Display;
use std::io::{self, Write};

/// Header of `runs.csv`: one row per run of one cell.
pub const RUNS_HEADER: [&str; 42] = [
    "run_id",
    "cluster_id",
    "host",
    "os",
    "filesystem",
    "cpu",
    "av_state",
    "rustc",
    "harness_sha",
    "load_avg_1m",
    "cpu_busy_pct",
    "path",
    "nodes",
    "files",
    "history",
    "build_profile",
    "durability",
    "threads",
    "processes",
    "concurrent_writer",
    "ceiling_mode",
    "master_hash",
    "copy_method",
    "run_location",
    "order_index",
    "session_pos",
    "warmup",
    "k",
    "excluded",
    "exclusion_reason",
    "signature_ok",
    "median_ns",
    "p95_ns",
    "wall_ns",
    "page_faults",
    "reads_completed",
    "window_ns",
    "reads_per_s",
    "origin",
    "late_reads",
    "read_setting",
    "peak_rss_bytes",
];

/// The value of the `read_setting` column: the store has one read path, and the column stays so that
/// datasets of earlier settings still join.
pub const READ_SETTING: &str = "snapshot";

/// Header of `stages.csv`: one row per run and span, one per system call, and one for the
/// unattributed share.
pub const STAGES_HEADER: [&str; 13] = [
    "run_id",
    "kind",
    "stage",
    "track",
    "file",
    "line",
    "hits",
    "inclusive_ns",
    "exclusive_ns",
    "min_ns",
    "max_ns",
    "bytes",
    "mb_per_s",
];

/// Header of `throughput.csv`: one row per run and second of a concurrency cell.
pub const THROUGHPUT_HEADER: [&str; 4] = ["run_id", "second", "reads", "writes"];

/// Header of `writes.csv`: one row per write a writer process asked of the engine in a window.
pub const WRITES_HEADER: [&str; 13] = [
    "run_id",
    "writer",
    "seq",
    "at_ns",
    "ask_ns",
    "wait_ns",
    "hold_ns",
    "hold_max_ns",
    "takes",
    "outcome",
    "exact",
    "kind",
    "writer_procs",
];

/// How a write ended, in `writes.csv`'s `outcome`: the engine accepted it; refused it because the
/// lock stayed held past its timeout; refused it because the `expected_tree_rev` it presented was
/// no longer the campaign's (`Stale`: optimistic concurrency working, not a lock refusal); or failed.
pub const OUTCOMES: [&str; 4] = ["accepted", "refused", "stale", "error"];

/// A missing value, as the dictionary declares it.
const NA: &str = "NA";

fn opt<T: Display>(value: &Option<T>) -> String {
    value
        .as_ref()
        .map_or_else(|| NA.to_owned(), ToString::to_string)
}

/// Quote a cell when it holds a comma, a quote or a line break.
fn quote(cell: &str) -> String {
    if cell.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", cell.replace('"', "\"\""))
    } else {
        cell.to_owned()
    }
}

fn write_header(out: &mut impl Write, header: &[&str]) -> io::Result<()> {
    writeln!(out, "{}", header.join(","))
}

fn write_rows(out: &mut impl Write, rows: impl Iterator<Item = Vec<String>>) -> io::Result<()> {
    for cells in rows {
        let line: Vec<String> = cells.iter().map(|c| quote(c)).collect();
        writeln!(out, "{}", line.join(","))?;
    }
    Ok(())
}

/// One row of `runs.csv`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RunRow {
    /// id: unique per row; one process run of one cell.
    pub run_id: String,
    /// The run on a host, the dispatch on CI: the bootstrap's resampling unit.
    pub cluster_id: String,
    /// Mac, dlb2, bicmsi on the hosts; ubuntu, macos, windows on CI.
    pub host: String,
    /// Macos, linux or windows.
    pub os: String,
    /// The file system of the run copy.
    pub filesystem: String,
    /// The CPU model.
    pub cpu: String,
    /// Defender state: on, off or na.
    pub av_state: String,
    /// The compiler that built the bench.
    pub rustc: String,
    /// Git SHA of the harness.
    pub harness_sha: String,
    /// 1-minute load average at the start (Unix).
    pub load_avg_1m: Option<f64>,
    /// CPU busy percentage at the start (Windows).
    pub cpu_busy_pct: Option<f64>,
    /// The path measured: a name of cells_expected.csv.
    pub path: String,
    /// Campaign size in nodes.
    pub nodes: u32,
    /// Campaign size in files: x of the slope of SQ1 and SQ2.
    pub files: u64,
    /// History multiplier, 1 or 10.
    pub history: u32,
    /// Off or on: whether the profiler was built in.
    pub build_profile: String,
    /// Process, fsync or na.
    pub durability: String,
    /// Reader threads on one handle.
    pub threads: u32,
    /// Reader processes with their own handles.
    pub processes: u32,
    /// 1 with one concurrent writer.
    pub concurrent_writer: u8,
    /// The P3 ceiling, or none.
    pub ceiling_mode: String,
    /// Hash of the master the run copied; `NA` when the run did not start.
    pub master_hash: Option<String>,
    /// How the run copy kept the master's mtimes; `NA` when the run did not start.
    pub copy_method: Option<String>,
    /// Where the run copy lived: default, workspace or runner_temp.
    pub run_location: String,
    /// Position of the run in the host's randomized order.
    pub order_index: u32,
    /// Position of the run's cell inside its session; `NA` for a run that was not in one.
    pub session_pos: Option<u32>,
    /// Iterations discarded.
    pub warmup: u32,
    /// Iterations summarised.
    pub k: u32,
    /// 1 when the run is excluded.
    pub excluded: u8,
    /// Why, when excluded.
    pub exclusion_reason: Option<String>,
    /// 1 when the first iteration made the cell's system calls.
    pub signature_ok: Option<u8>,
    /// Median of the k iterations.
    pub median_ns: Option<f64>,
    /// 95th percentile of the k iterations.
    pub p95_ns: Option<f64>,
    /// Wall time of the run's measured section.
    pub wall_ns: Option<f64>,
    /// Page faults of the run.
    pub page_faults: Option<u64>,
    /// Reads completed in the window (concurrency cells).
    pub reads_completed: Option<u64>,
    /// Length of the window.
    pub window_ns: Option<f64>,
    /// Reads_completed over the window: the SQ3 throughput.
    pub reads_per_s: Option<f64>,
    /// Simulated-null, simulated-effect, pilot or real.
    pub origin: String,
    /// Reads that finished after the window had closed (concurrency cells); `NA` elsewhere.
    pub late_reads: Option<u64>,
    /// The read setting the run opened its handles with: always [`READ_SETTING`].
    pub read_setting: String,
    /// Peak resident size, in bytes: the run's process, or the largest reader process of a window.
    pub peak_rss_bytes: Option<u64>,
}

impl RunRow {
    fn cells(&self) -> Vec<String> {
        vec![
            self.run_id.clone(),
            self.cluster_id.clone(),
            self.host.clone(),
            self.os.clone(),
            self.filesystem.clone(),
            self.cpu.clone(),
            self.av_state.clone(),
            self.rustc.clone(),
            self.harness_sha.clone(),
            opt(&self.load_avg_1m),
            opt(&self.cpu_busy_pct),
            self.path.clone(),
            self.nodes.to_string(),
            self.files.to_string(),
            self.history.to_string(),
            self.build_profile.clone(),
            self.durability.clone(),
            self.threads.to_string(),
            self.processes.to_string(),
            self.concurrent_writer.to_string(),
            self.ceiling_mode.clone(),
            opt(&self.master_hash),
            opt(&self.copy_method),
            self.run_location.clone(),
            self.order_index.to_string(),
            opt(&self.session_pos),
            self.warmup.to_string(),
            self.k.to_string(),
            self.excluded.to_string(),
            opt(&self.exclusion_reason),
            opt(&self.signature_ok),
            opt(&self.median_ns),
            opt(&self.p95_ns),
            opt(&self.wall_ns),
            opt(&self.page_faults),
            opt(&self.reads_completed),
            opt(&self.window_ns),
            opt(&self.reads_per_s),
            self.origin.clone(),
            opt(&self.late_reads),
            self.read_setting.clone(),
            opt(&self.peak_rss_bytes),
        ]
    }
}

/// One row of `stages.csv`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StageRow {
    /// The run.
    pub run_id: String,
    /// Span, syscall or unattributed.
    pub kind: String,
    /// Block name, Fs method, or unattributed.
    pub stage: String,
    /// Track of a span.
    pub track: Option<u8>,
    /// Site file of a span.
    pub file: Option<String>,
    /// Site line of a span.
    pub line: Option<u32>,
    /// Closes of the block, or calls of the method.
    pub hits: u64,
    /// Inclusive time, or time in the calls.
    pub inclusive_ns: f64,
    /// Exclusive time of a span.
    pub exclusive_ns: Option<f64>,
    /// Shortest single close.
    pub min_ns: Option<f64>,
    /// Longest single close.
    pub max_ns: Option<f64>,
    /// Bytes of the block or calls.
    pub bytes: Option<u64>,
    /// Bytes over inclusive seconds.
    pub mb_per_s: Option<f64>,
}

impl StageRow {
    fn cells(&self) -> Vec<String> {
        vec![
            self.run_id.clone(),
            self.kind.clone(),
            self.stage.clone(),
            opt(&self.track),
            opt(&self.file),
            opt(&self.line),
            self.hits.to_string(),
            self.inclusive_ns.to_string(),
            opt(&self.exclusive_ns),
            opt(&self.min_ns),
            opt(&self.max_ns),
            opt(&self.bytes),
            opt(&self.mb_per_s),
        ]
    }
}

/// One row of `throughput.csv`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ThroughputRow {
    /// The run.
    pub run_id: String,
    /// Second of the window, from 0.
    pub second: u32,
    /// Reads completed in that second.
    pub reads: u64,
    /// Writes completed in that second.
    pub writes: u64,
}

impl ThroughputRow {
    fn cells(&self) -> Vec<String> {
        vec![
            self.run_id.clone(),
            self.second.to_string(),
            self.reads.to_string(),
            self.writes.to_string(),
        ]
    }
}

/// One write of a writer process, as its lock cost it: one row of `writes.csv`. The hold is the sum
/// over the write's lock takes (what the other writers waited for); `hold_max_ns` is the longest
/// single hold and `takes` how many there were.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WriteRow {
    /// The run; empty until the matrix files it.
    pub run_id: String,
    /// The writer process, from 0 in its window.
    pub writer: u32,
    /// The slot of the writer's schedule the write was asked in.
    pub seq: u64,
    /// When the write was asked, from the writer's `go`, in ns.
    pub at_ns: u64,
    /// The time from the call to the answer, in ns.
    pub ask_ns: u64,
    /// Time waiting for the writer lock, in ns; a refused write's whole wait.
    pub wait_ns: u64,
    /// Time holding it, summed over the takes, in ns.
    pub hold_ns: u64,
    pub hold_max_ns: u64,
    pub takes: u64,
    /// One of [`OUTCOMES`].
    pub outcome: String,
    /// Whether the write presented `expected_tree_rev`.
    pub exact: bool,
    /// The kind of write: create, replace, move, comment, batch, delete or exact.
    pub kind: String,
    /// Writer processes of the window.
    pub writer_procs: u32,
}

impl WriteRow {
    fn cells(&self) -> Vec<String> {
        vec![
            self.run_id.clone(),
            self.writer.to_string(),
            self.seq.to_string(),
            self.at_ns.to_string(),
            self.ask_ns.to_string(),
            self.wait_ns.to_string(),
            self.hold_ns.to_string(),
            self.hold_max_ns.to_string(),
            self.takes.to_string(),
            self.outcome.clone(),
            u8::from(self.exact).to_string(),
            self.kind.clone(),
            self.writer_procs.to_string(),
        ]
    }

    /// The line a writer process prints for a write: `<writer> seq=<n> at_ns=<n> ...`.
    #[must_use]
    pub fn line(&self) -> String {
        format!(
            "{} seq={} at_ns={} ask_ns={} wait_ns={} hold_ns={} hold_max_ns={} takes={} outcome={} exact={} kind={}",
            self.writer,
            self.seq,
            self.at_ns,
            self.ask_ns,
            self.wait_ns,
            self.hold_ns,
            self.hold_max_ns,
            self.takes,
            self.outcome,
            u8::from(self.exact),
            self.kind
        )
    }

    /// The row a [`WriteRow::line`] says.
    ///
    /// # Errors
    ///
    /// A field missing, not a number, or an outcome that is none of [`OUTCOMES`].
    pub fn parse(value: &str) -> Result<Self, String> {
        let writer = value.split(' ').next().unwrap_or("");
        let outcome = token(value, "outcome")?;
        if !OUTCOMES.contains(&outcome) {
            return Err(format!("outcome {outcome:?} is none of {OUTCOMES:?}"));
        }
        let n = |name: &str| number::<u64>(token(value, name)?, name);
        Ok(Self {
            run_id: String::new(),
            writer: number(writer, "writer")?,
            seq: n("seq")?,
            at_ns: n("at_ns")?,
            ask_ns: n("ask_ns")?,
            wait_ns: n("wait_ns")?,
            hold_ns: n("hold_ns")?,
            hold_max_ns: n("hold_max_ns")?,
            takes: n("takes")?,
            outcome: outcome.to_owned(),
            exact: token(value, "exact")? == "1",
            kind: token(value, "kind")?.to_owned(),
            writer_procs: 0,
        })
    }
}

/// Write `rows` as `writes.csv`, header first.
///
/// # Errors
///
/// Returns the error of the first failed write to `out`.
pub fn write_writes(out: &mut impl Write, rows: &[WriteRow]) -> io::Result<()> {
    write_header(out, &WRITES_HEADER)?;
    append_writes(out, rows)
}

/// Append `rows` to a `writes.csv` whose header is already written.
///
/// # Errors
///
/// Returns the error of the first failed write to `out`.
pub fn append_writes(out: &mut impl Write, rows: &[WriteRow]) -> io::Result<()> {
    write_rows(out, rows.iter().map(WriteRow::cells))
}

/// Write `rows` as `runs.csv`, header first.
///
/// # Errors
///
/// Returns the error of the first failed write to `out`.
pub fn write_runs(out: &mut impl Write, rows: &[RunRow]) -> io::Result<()> {
    write_header(out, &RUNS_HEADER)?;
    append_runs(out, rows)
}

/// Append `rows` to a `runs.csv` whose header is already written: a matrix writes as it goes, so a
/// run that dies keeps what it measured.
///
/// # Errors
///
/// Returns the error of the first failed write to `out`.
pub fn append_runs(out: &mut impl Write, rows: &[RunRow]) -> io::Result<()> {
    write_rows(out, rows.iter().map(RunRow::cells))
}

/// Write `rows` as `stages.csv`, header first.
///
/// # Errors
///
/// Returns the error of the first failed write to `out`.
pub fn write_stages(out: &mut impl Write, rows: &[StageRow]) -> io::Result<()> {
    write_header(out, &STAGES_HEADER)?;
    append_stages(out, rows)
}

/// Append `rows` to a `stages.csv` whose header is already written.
///
/// # Errors
///
/// Returns the error of the first failed write to `out`.
pub fn append_stages(out: &mut impl Write, rows: &[StageRow]) -> io::Result<()> {
    write_rows(out, rows.iter().map(StageRow::cells))
}

/// Write `rows` as `throughput.csv`, header first.
///
/// # Errors
///
/// Returns the error of the first failed write to `out`.
pub fn write_throughput(out: &mut impl Write, rows: &[ThroughputRow]) -> io::Result<()> {
    write_header(out, &THROUGHPUT_HEADER)?;
    append_throughput(out, rows)
}

/// Append `rows` to a `throughput.csv` whose header is already written.
///
/// # Errors
///
/// Returns the error of the first failed write to `out`.
pub fn append_throughput(out: &mut impl Write, rows: &[ThroughputRow]) -> io::Result<()> {
    write_rows(out, rows.iter().map(ThroughputRow::cells))
}

// ---------------------------------------------------------------------------------------------
// What a run of one cell reports, and how it becomes rows

/// The calls, time and bytes of one `Fs` method, as a run reports them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SyscallLine {
    /// The method's name.
    pub method: String,
    /// Calls made.
    pub calls: u64,
    /// Time in the calls, in ns.
    pub ns: u64,
    /// Bytes the calls handled.
    pub bytes: u64,
}

/// The stage of the row that holds the time a concurrent writer waited for the lock of the handle
/// its readers shared (P4's threads): not a block of the profiler, so no track and no site.
pub const WRITER_LOCK_WAIT: &str = "harness.writer_lock_wait";

/// The stage of the row that holds the longest wait of the engine's writer lock (`lock-trace`
/// builds), in `inclusive_ns`, and the locks taken in `hits`: the engine's own wait, not the
/// harness mutex of [`WRITER_LOCK_WAIT`]. Not a block of the profiler either.
pub const ENGINE_WRITER_LOCK_WAIT_MAX: &str = "engine.writer_lock_wait_max";

/// The stages of the rows that hold what the writer processes of a window got from the engine's lock
/// (`conc_procs_*_w4`): the writes it accepted and the writes it refused after its timeout, in
/// `hits`, and the time from the call to the answer of a write, accepted or refused, at its median,
/// its 99th percentile and its longest, in `inclusive_ns`. Not blocks of the profiler either.
pub const WRITES_ACCEPTED: &str = "harness.writes_accepted";
pub const WRITES_REFUSED: &str = "harness.writes_refused_lock_timeout";
/// The writes that presented an `expected_tree_rev` that was no longer the campaign's, in `hits`.
pub const WRITES_STALE: &str = "harness.writes_stale_tree_rev";
/// The writer processes of a window and the writes a second each offered, in `hits`: a window that
/// asks for a rate (`conc_procs_c11_r30`) gets as many processes as the memory allows.
pub const WRITER_PROCS: &str = "harness.writer_procs";
pub const WRITES_PER_S_EACH: &str = "harness.writes_per_s_each";
/// The slots of the writers' schedule that went by while a write was still running, in `hits`:
/// dropped, not made up, so the offered rate stays what the window asked.
pub const WRITE_SLOTS_MISSED: &str = "harness.write_slots_missed";
/// The time the measured window ran past its nominal length, in `inclusive_ns`: a read that was
/// still running when the window closed holds the window open, because readers have no deadline.
/// Zero when the window closed on time. The rate of a window is its reads completed by the deadline
/// over the nominal length, so this row is what keeps the straggle in the data.
pub const WINDOW_OVERRUN: &str = "harness.window_overrun";
/// The writers' opening, when the lock refused it and it was tried again: the refusals in `hits`
/// and the time spent from the first try to the accepted one in `inclusive_ns`.
pub const OPEN_LOCK_RETRIES: &str = "harness.open_lock_retries";
/// The longest first read of the readers of a sized window, in `inclusive_ns`: what its length was
/// sized by.
pub const WARMUP_FIRST_READ_MAX: &str = "harness.warmup_first_read_max";
/// The paths a failed window's working copy had to have given back from the master, because a
/// writer process died without saying what it changed. Said in the exclusion reason of the failed
/// run (`harness.copy_resynced=<paths>`): a failed run has no stage rows.
pub const COPY_RESYNCED: &str = "harness.copy_resynced";
pub const WRITE_LATENCY: [&str; 3] = [
    "harness.write_latency_p50",
    "harness.write_latency_p99",
    "harness.write_latency_max",
];

/// The value at the `per_mille`-th thousandth of an ascending list, by the nearest rank.
#[must_use]
pub fn percentile_sorted(sorted: &[u64], per_mille: usize) -> u64 {
    let rank = (sorted.len() * per_mille).div_ceil(1000).max(1);
    sorted.get(rank - 1).copied().unwrap_or(0)
}

/// The rows that count what the rebuild path did in a run, in `hits` (`lock-trace` builds), in the
/// order of `Report::engine_rebuilds`.
pub const ENGINE_REBUILD_STAGES: [&str; 4] = [
    "engine.snapshot_reopens",
    "engine.builds_swapped",
    "engine.builds_dropped",
    "engine.builds_busy",
];

/// The stage of the row that holds by how much spans covered more than the wall: the amount the
/// non-negative `unattributed` row had to clamp (a double-counted nested span, or threads running
/// together). Only a run that over-covers has one.
pub const OVER_COVERAGE: &str = "harness.over_coverage";

/// What the child process of a run printed, parsed. The child is the process the run was measured
/// in, so its page faults and peak resident size are the run's.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    /// Why the cell cannot be measured yet, when it cannot.
    pub unsupported: Option<String>,
    /// Whether the first iteration made the cell's calls; `None` when it never ran.
    pub signature_ok: Option<bool>,
    /// The calls that differed, when they did.
    pub signature_diff: String,
    /// Iterations discarded.
    pub warmup: u32,
    /// Iterations summarised, a quotient cell counting its lookups.
    pub k: u64,
    /// Median of the iterations, in ns.
    pub median_ns: Option<f64>,
    /// 95th percentile of the iterations, in ns.
    pub p95_ns: Option<f64>,
    /// Wall time of the measured section, in ns.
    pub wall_ns: u64,
    /// Page faults of the process.
    pub page_faults: Option<u64>,
    /// Seconds of a window discarded as warm-up.
    pub discard_s: u32,
    /// Reads that finished after the window had closed; `None` for a cell with no window.
    pub late_reads: Option<u64>,
    /// Peak resident size of the process, or of the largest reader of a window.
    pub peak_rss_bytes: Option<u64>,
    /// Reads and writes completed in each second of a window, from its start.
    pub seconds: Vec<(u64, u64)>,
    /// Time the writer waited for the lock of a handle its readers shared.
    pub writer_wait_ns: Option<u64>,
    /// Times the writer got that lock.
    pub writer_locks: u64,
    /// The longest wait for the engine's writer lock, and the locks taken (`lock-trace` builds).
    pub engine_writer_lock_wait_max_ns: Option<u64>,
    pub engine_writer_locks: u64,
    /// Reopens, rebuilds installed, dropped and found in progress, in every process of the window.
    pub engine_rebuilds: [u64; 4],
    /// What the writer processes got from the engine's lock: writes accepted and refused, and the
    /// latency of a write at p50, p99 and max in ns. `None` where the writers are not processes.
    pub write_outcomes: Option<WriteOutcomes>,
    /// Every write of the writer processes, as each said it (`run_id` empty).
    pub write_rows: Vec<WriteRow>,
    /// Writer processes of the window and the writes a second each offered; 0 when not said.
    pub writer_procs: u32,
    pub writes_per_s_each: u32,
    /// The longest first read of the readers, in ns.
    pub longest_first_read_ns: u64,
    /// Refusals of the writers' opening tried again, and the time they took.
    pub open_lock_retries: u64,
    pub open_lock_retry_ns: u64,
    /// Every `Fs` method that was called.
    pub syscalls: Vec<SyscallLine>,
    /// The span rows of a profile build, with an empty `run_id`.
    pub spans: Vec<StageRow>,
}

/// The writes of a window's writer processes, as the cell printed them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WriteOutcomes {
    pub accepted: u64,
    pub refused: u64,
    /// Writes that presented an `expected_tree_rev` that was no longer the campaign's.
    pub stale: u64,
    pub slots_missed: u64,
    pub latency_ns: [u64; 3],
}

/// The value of a `name=value` token of a line.
fn token<'a>(line: &'a str, name: &str) -> Result<&'a str, String> {
    line.split(' ')
        .find_map(|t| t.strip_prefix(name).and_then(|r| r.strip_prefix('=')))
        .ok_or_else(|| format!("no {name}= in {line:?}"))
}

fn number<T: std::str::FromStr>(text: &str, what: &str) -> Result<T, String>
where
    T::Err: Display,
{
    text.parse()
        .map_err(|e| format!("{what}: {text:?} is not a number: {e}"))
}

/// Reads a second of a window, from the reads completed by its deadline and its nominal length.
#[must_use]
pub fn reads_per_s(reads_completed: u64, nominal_window_ns: u64) -> f64 {
    to_f64(reads_completed) / (to_f64(nominal_window_ns.max(1)) / 1e9)
}

impl Report {
    /// The nominal length of the measured window, in ns: its seconds less the warm-up ones. What
    /// `wall_ns` is meant to be, and is when no read outlasts the window.
    #[must_use]
    pub fn nominal_window_ns(&self) -> u64 {
        let measured = self
            .seconds
            .len()
            .saturating_sub(usize::try_from(self.discard_s).unwrap_or(usize::MAX));
        u64::try_from(measured)
            .unwrap_or(u64::MAX)
            .saturating_mul(1_000_000_000)
    }

    /// How far the measured window ran past its nominal length, in ns.
    #[must_use]
    pub fn window_overrun_ns(&self) -> u64 {
        self.wall_ns.saturating_sub(self.nominal_window_ns())
    }

    /// Parse the `key=value` lines `rdm-bench cell` prints.
    ///
    /// # Errors
    ///
    /// A line of a known key whose value is not what the key holds.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut report = Self::default();
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            match key {
                "unsupported" => report.unsupported = Some(value.to_owned()),
                "signature_ok" => report.signature_ok = Some(value == "1"),
                "signature_diff" => value.clone_into(&mut report.signature_diff),
                "warmup" => report.warmup = number(value, key)?,
                "k" => report.k = number(value, key)?,
                "median_ns" => report.median_ns = Some(number(value, key)?),
                "p95_ns" => report.p95_ns = Some(number(value, key)?),
                "wall_ns" => report.wall_ns = number(value, key)?,
                "page_faults" => report.page_faults = Some(number(value, key)?),
                "discard_s" => report.discard_s = number(value, key)?,
                "late_reads" => report.late_reads = Some(number(value, key)?),
                "peak_rss_bytes" => report.peak_rss_bytes = Some(number(value, key)?),
                "writer_wait_ns" => report.writer_wait_ns = Some(number(value, key)?),
                "writer_locks" => report.writer_locks = number(value, key)?,
                "engine_writer_lock_wait_max_ns" => {
                    report.engine_writer_lock_wait_max_ns = Some(number(value, key)?);
                }
                "engine_writer_locks" => report.engine_writer_locks = number(value, key)?,
                "longest_first_read_ns" => report.longest_first_read_ns = number(value, key)?,
                "open_lock_retries" => report.open_lock_retries = number(value, key)?,
                "open_lock_retry_ns" => report.open_lock_retry_ns = number(value, key)?,
                "writes_accepted" => {
                    report.write_outcomes.get_or_insert_default().accepted = number(value, key)?;
                }
                "writes_refused" => {
                    report.write_outcomes.get_or_insert_default().refused = number(value, key)?;
                }
                "writes_stale" => {
                    report.write_outcomes.get_or_insert_default().stale = number(value, key)?;
                }
                "writer_procs" => report.writer_procs = number(value, key)?,
                "writes_per_s_each" => report.writes_per_s_each = number(value, key)?,
                "write" => report.write_rows.push(WriteRow::parse(value)?),
                "write_slots_missed" => {
                    report.write_outcomes.get_or_insert_default().slots_missed =
                        number(value, key)?;
                }
                "write_p50_ns" => {
                    report.write_outcomes.get_or_insert_default().latency_ns[0] =
                        number(value, key)?;
                }
                "write_p99_ns" => {
                    report.write_outcomes.get_or_insert_default().latency_ns[1] =
                        number(value, key)?;
                }
                "write_max_ns" => {
                    report.write_outcomes.get_or_insert_default().latency_ns[2] =
                        number(value, key)?;
                }
                "engine_rebuilds" => {
                    for (slot, n) in report.engine_rebuilds.iter_mut().zip(value.split(',')) {
                        *slot = number(n, key)?;
                    }
                }
                "second" => {
                    let second: usize = number(value.split(' ').next().unwrap_or(""), key)?;
                    let reads = number(token(line, "reads")?, "reads")?;
                    let writes = number(token(line, "writes")?, "writes")?;
                    if second != report.seconds.len() {
                        return Err(format!("second {second} is out of order"));
                    }
                    report.seconds.push((reads, writes));
                }
                "syscall" => report.syscalls.push(SyscallLine {
                    method: value.split(' ').next().unwrap_or("").to_owned(),
                    calls: number(token(line, "calls")?, "calls")?,
                    ns: number(token(line, "ns")?, "ns")?,
                    bytes: number(token(line, "bytes")?, "bytes")?,
                }),
                "span" => report.spans.push(parse_span(value)?),
                _ => {}
            }
        }
        Ok(report)
    }

    /// The rows of `stages.csv` of this run: its spans, one per system call that was made, the wait
    /// of a writer that shared its readers' lock, and the share nothing accounts for.
    ///
    /// With spans (the profile build) the unattributed share is the wall time less the exclusive
    /// time of every span, which partition the time inside spans. Without them it is the wall time
    /// less the time in system calls. A negative remainder is written 0, and its size is the
    /// `harness.over_coverage` row, except for a window, whose readers run together.
    #[must_use]
    pub fn stage_rows(&self, run_id: &str) -> Vec<StageRow> {
        let mut rows: Vec<StageRow> = self
            .spans
            .iter()
            .map(|span| StageRow {
                run_id: run_id.to_owned(),
                ..span.clone()
            })
            .collect();
        for call in self.syscalls.iter().filter(|c| c.calls > 0) {
            rows.push(StageRow {
                run_id: run_id.to_owned(),
                kind: "syscall".to_owned(),
                stage: call.method.clone(),
                hits: call.calls,
                inclusive_ns: to_f64(call.ns),
                bytes: (call.bytes > 0).then_some(call.bytes),
                ..StageRow::default()
            });
        }
        // The harness's own wait for a lock it shares with its readers: a span of its own, with no
        // site and no track, that the profiler's blocks do not include.
        if let Some(wait) = self.writer_wait_ns {
            rows.push(StageRow {
                run_id: run_id.to_owned(),
                kind: "span".to_owned(),
                stage: WRITER_LOCK_WAIT.to_owned(),
                hits: self.writer_locks,
                inclusive_ns: to_f64(wait),
                exclusive_ns: Some(to_f64(wait)),
                ..StageRow::default()
            });
        }
        if !self.seconds.is_empty() {
            let mut harness = |stage: &str, hits: u64, ns: u64| {
                rows.push(StageRow {
                    run_id: run_id.to_owned(),
                    kind: "span".to_owned(),
                    stage: stage.to_owned(),
                    hits,
                    inclusive_ns: to_f64(ns),
                    exclusive_ns: Some(to_f64(ns)),
                    ..StageRow::default()
                });
            };
            harness(WINDOW_OVERRUN, 1, self.window_overrun_ns());
            if self.longest_first_read_ns > 0 {
                harness(WARMUP_FIRST_READ_MAX, 1, self.longest_first_read_ns);
            }
            if self.open_lock_retries > 0 {
                harness(
                    OPEN_LOCK_RETRIES,
                    self.open_lock_retries,
                    self.open_lock_retry_ns,
                );
            }
        }
        if let Some(w) = self.write_outcomes {
            let counts = [
                (WRITES_ACCEPTED, w.accepted),
                (WRITES_REFUSED, w.refused),
                (WRITES_STALE, w.stale),
                (WRITE_SLOTS_MISSED, w.slots_missed),
            ];
            for (stage, hits) in counts {
                rows.push(StageRow {
                    run_id: run_id.to_owned(),
                    kind: "span".to_owned(),
                    stage: stage.to_owned(),
                    hits,
                    inclusive_ns: 0.0,
                    exclusive_ns: Some(0.0),
                    ..StageRow::default()
                });
            }
            for (stage, hits) in [
                (WRITER_PROCS, u64::from(self.writer_procs)),
                (WRITES_PER_S_EACH, u64::from(self.writes_per_s_each)),
            ] {
                if hits > 0 {
                    rows.push(StageRow {
                        run_id: run_id.to_owned(),
                        kind: "span".to_owned(),
                        stage: stage.to_owned(),
                        hits,
                        inclusive_ns: 0.0,
                        exclusive_ns: Some(0.0),
                        ..StageRow::default()
                    });
                }
            }
            for (stage, ns) in WRITE_LATENCY.iter().zip(w.latency_ns) {
                rows.push(StageRow {
                    run_id: run_id.to_owned(),
                    kind: "span".to_owned(),
                    stage: (*stage).to_owned(),
                    hits: w.accepted + w.refused + w.stale,
                    inclusive_ns: to_f64(ns),
                    exclusive_ns: Some(to_f64(ns)),
                    ..StageRow::default()
                });
            }
        }
        if let Some(max) = self.engine_writer_lock_wait_max_ns {
            rows.push(StageRow {
                run_id: run_id.to_owned(),
                kind: "span".to_owned(),
                stage: ENGINE_WRITER_LOCK_WAIT_MAX.to_owned(),
                hits: self.engine_writer_locks,
                inclusive_ns: to_f64(max),
                exclusive_ns: Some(to_f64(max)),
                ..StageRow::default()
            });
            for (stage, hits) in ENGINE_REBUILD_STAGES.iter().zip(self.engine_rebuilds) {
                rows.push(StageRow {
                    run_id: run_id.to_owned(),
                    kind: "span".to_owned(),
                    stage: (*stage).to_owned(),
                    hits,
                    inclusive_ns: 0.0,
                    exclusive_ns: Some(0.0),
                    ..StageRow::default()
                });
            }
        }
        let attributed: f64 = if self.spans.is_empty() {
            self.syscalls.iter().map(|c| to_f64(c.ns)).sum()
        } else {
            self.spans.iter().filter_map(|s| s.exclusive_ns).sum()
        };
        // The dictionary bounds `inclusive_ns` below at 0, so a remainder under 0 (spans that cover
        // more than the wall: a nested span counted twice, or threads that ran together) is written
        // as 0 and its size is kept in a row of its own, which the closure control reads.
        let remainder = to_f64(self.wall_ns) - attributed;
        rows.push(StageRow {
            run_id: run_id.to_owned(),
            kind: "unattributed".to_owned(),
            stage: "unattributed".to_owned(),
            inclusive_ns: remainder.max(0.0),
            ..StageRow::default()
        });
        // A window of threads or processes over-covers by construction, so it has no such row.
        if remainder < 0.0 && self.seconds.is_empty() {
            rows.push(StageRow {
                run_id: run_id.to_owned(),
                kind: "span".to_owned(),
                stage: OVER_COVERAGE.to_owned(),
                hits: 1,
                inclusive_ns: -remainder,
                exclusive_ns: Some(-remainder),
                ..StageRow::default()
            });
        }
        rows
    }

    /// The rows of `throughput.csv` of this run: the seconds of its measurement window, from 0,
    /// after the warm-up seconds were dropped.
    #[must_use]
    pub fn throughput_rows(&self, run_id: &str) -> Vec<ThroughputRow> {
        let dropped = usize::try_from(self.discard_s).unwrap_or(usize::MAX);
        self.seconds
            .iter()
            .skip(dropped)
            .zip(0u32..)
            .map(|(&(reads, writes), second)| ThroughputRow {
                run_id: run_id.to_owned(),
                second,
                reads,
                writes,
            })
            .collect()
    }

    /// The rows of `writes.csv` of this run: the writes asked in its measurement window, with `at_ns`
    /// counted from the end of the warm-up, as the seconds of [`Report::throughput_rows`] are.
    #[must_use]
    pub fn writes_rows(&self, run_id: &str) -> Vec<WriteRow> {
        let dropped = u64::from(self.discard_s).saturating_mul(1_000_000_000);
        self.write_rows
            .iter()
            .filter(|w| w.at_ns >= dropped)
            .map(|w| WriteRow {
                run_id: run_id.to_owned(),
                at_ns: w.at_ns - dropped,
                writer_procs: self.writer_procs,
                ..w.clone()
            })
            .collect()
    }

    /// Reads completed in the measurement window.
    #[must_use]
    pub fn reads_completed(&self) -> u64 {
        let dropped = usize::try_from(self.discard_s).unwrap_or(usize::MAX);
        self.seconds
            .iter()
            .skip(dropped)
            .map(|&(reads, _)| reads)
            .sum()
    }
}

fn to_f64(ns: u64) -> f64 {
    // CAST: u64 -> f64; a time in ns loses precision only past 2^53 ns, about 104 days.
    ns as f64
}

/// One span row as `track|name|file|line|hits|inclusive|exclusive|min|max|bytes|mb_per_s`, `NA`
/// for a missing value: the form a profile build's child prints and the matrix parses.
#[cfg(feature = "profile")]
#[must_use]
pub fn span_line(row: &StageRow) -> String {
    let columns = [
        opt(&row.track),
        row.stage.clone(),
        opt(&row.file),
        opt(&row.line),
        row.hits.to_string(),
        row.inclusive_ns.to_string(),
        opt(&row.exclusive_ns),
        opt(&row.min_ns),
        opt(&row.max_ns),
        opt(&row.bytes),
        opt(&row.mb_per_s),
    ];
    columns.join("|")
}

fn parse_span(text: &str) -> Result<StageRow, String> {
    let columns: Vec<&str> = text.split('|').collect();
    let [
        track,
        stage,
        file,
        line,
        hits,
        inclusive,
        exclusive,
        min,
        max,
        bytes,
        mb,
    ] = columns[..]
    else {
        return Err(format!("a span line has 11 columns: {text:?}"));
    };
    let some = |v: &str| (v != NA).then(|| v.to_owned());
    let parsed = |v: &str, what: &str| -> Result<Option<f64>, String> {
        some(v).map(|v| number(&v, what)).transpose()
    };
    Ok(StageRow {
        run_id: String::new(),
        kind: "span".to_owned(),
        stage: stage.to_owned(),
        track: some(track).map(|v| number(&v, "track")).transpose()?,
        file: some(file),
        line: some(line).map(|v| number(&v, "line")).transpose()?,
        hits: number(hits, "hits")?,
        inclusive_ns: number(inclusive, "inclusive_ns")?,
        exclusive_ns: parsed(exclusive, "exclusive_ns")?,
        min_ns: parsed(min, "min_ns")?,
        max_ns: parsed(max, "max_ns")?,
        bytes: some(bytes).map(|v| number(&v, "bytes")).transpose()?,
        mb_per_s: parsed(mb, "mb_per_s")?,
    })
}

/// The span rows of a profile build's results, blocks of one name on one track summed into one row.
///
/// Two sites may carry the same name on a track (a function entered from two places), and the
/// dictionary keys a stage by its name; the sums keep the share. The site file and line are kept
/// when one site made the row and are `NA` otherwise, as they are for the profiler's overflow
/// slot, whose site is empty. `mb_per_s` is `ProfileBlock::mb_per_s` of the summed block, its one
/// definition.
#[cfg(feature = "profile")]
#[must_use]
pub fn span_rows(results: &stichotrope::ProfilerResults) -> Vec<StageRow> {
    let mut merged: Vec<(stichotrope::ProfileBlock, bool)> = Vec::new();
    for block in &results.blocks {
        let found = merged
            .iter_mut()
            .find(|(m, _)| m.track == block.track && m.name == block.name);
        match found {
            Some((m, one_site)) => {
                *one_site &= m.file == block.file && m.line == block.line;
                m.hits = m.hits.saturating_add(block.hits);
                m.inclusive_ns = m.inclusive_ns.saturating_add(block.inclusive_ns);
                m.exclusive_ns = m.exclusive_ns.saturating_add(block.exclusive_ns);
                m.min_ns = m.min_ns.min(block.min_ns);
                m.max_ns = m.max_ns.max(block.max_ns);
                m.bytes = m.bytes.saturating_add(block.bytes);
            }
            None => merged.push((block.clone(), true)),
        }
    }
    merged
        .into_iter()
        .map(|(block, one_site)| {
            let sited = one_site && !block.file.is_empty() && block.line > 0;
            StageRow {
                run_id: String::new(),
                kind: "span".to_owned(),
                stage: block.name.to_owned(),
                track: Some(block.track),
                file: sited.then(|| block.file.to_owned()),
                line: sited.then_some(block.line),
                hits: block.hits,
                inclusive_ns: to_f64(block.inclusive_ns),
                exclusive_ns: Some(to_f64(block.exclusive_ns)),
                min_ns: Some(to_f64(block.min_ns)),
                max_ns: Some(to_f64(block.max_ns)),
                bytes: (block.bytes > 0).then_some(block.bytes),
                mb_per_s: block.mb_per_s(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The variable names of a dictionary file, in order.
    fn dictionary_names(file: &str) -> Vec<String> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("study")
            .join(file);
        let text = std::fs::read_to_string(&path).expect("the dictionary file exists");
        let json: serde_json::Value = serde_json::from_str(&text).expect("the dictionary is JSON");
        json["variables"]
            .as_array()
            .expect("variables is an array")
            .iter()
            .map(|v| {
                v["name"]
                    .as_str()
                    .expect("a variable has a name")
                    .to_owned()
            })
            .collect()
    }

    #[test]
    fn headers_equal_the_dictionaries() {
        assert_eq!(dictionary_names("dictionary.json"), RUNS_HEADER);
        assert_eq!(dictionary_names("dictionary.stages.json"), STAGES_HEADER);
        assert_eq!(
            dictionary_names("dictionary.throughput.json"),
            THROUGHPUT_HEADER
        );
        assert_eq!(
            dictionary_names("data/write_path/probe_p1/dictionary.writes.json"),
            WRITES_HEADER
        );
    }

    fn a_write(outcome: &str, at_ns: u64) -> WriteRow {
        WriteRow {
            writer: 2,
            seq: 7,
            at_ns,
            ask_ns: 900,
            wait_ns: 300,
            hold_ns: 500,
            hold_max_ns: 400,
            takes: 2,
            outcome: outcome.to_owned(),
            exact: true,
            kind: "exact".to_owned(),
            ..WriteRow::default()
        }
    }

    #[test]
    fn a_write_says_its_lock_cost_and_is_read_back_whole() {
        let row = a_write("stale", 5);
        let back = WriteRow::parse(&row.line()).expect("parses");
        assert_eq!(back, row);
        assert_eq!(row.cells().len(), WRITES_HEADER.len());
        let text = row.line().replace("outcome=stale", "outcome=lost");
        assert!(
            WriteRow::parse(&text)
                .expect_err("an unknown outcome")
                .contains("lost")
        );
    }

    #[test]
    fn the_writes_of_a_run_start_after_its_warm_up_and_carry_the_writers_of_the_window() {
        let report = Report {
            discard_s: 5,
            writer_procs: 4,
            write_rows: vec![
                a_write("accepted", 4_999_999_999),
                a_write("refused", 5_000_000_100),
            ],
            ..Report::default()
        };
        let rows = report.writes_rows("r1");
        assert_eq!(rows.len(), 1, "the warm-up write is dropped");
        assert_eq!((rows[0].at_ns, rows[0].writer_procs), (100, 4));
        assert_eq!(
            (rows[0].run_id.as_str(), rows[0].outcome.as_str()),
            ("r1", "refused")
        );
    }

    #[test]
    fn a_row_has_one_cell_per_header_column() {
        assert_eq!(RunRow::default().cells().len(), RUNS_HEADER.len());
        assert_eq!(StageRow::default().cells().len(), STAGES_HEADER.len());
        assert_eq!(
            ThroughputRow::default().cells().len(),
            THROUGHPUT_HEADER.len()
        );
    }

    #[test]
    fn missing_values_are_written_na_and_commas_are_quoted() {
        let row = StageRow {
            stage: "a,b".to_owned(),
            ..StageRow::default()
        };
        let mut out = Vec::new();
        write_stages(&mut out, &[row]).expect("writes to a Vec");
        let text = String::from_utf8(out).expect("UTF-8");
        let line = text.lines().nth(1).expect("a data row");
        assert!(line.contains("\"a,b\""), "{line}");
        assert!(line.contains(",NA,"), "{line}");
    }

    const CHILD: &str = "cell=warm_read_nochange\nsignature_ok=1\nwarmup=2\nk=10\nmedian_ns=900\n\
        p95_ns=1000\nwall_ns=10000\npage_faults=7\nsyscall=stat calls=30 ns=4000 bytes=0\n\
        syscall=read calls=0 ns=0 bytes=0\nsyscall=list_dir calls=3 ns=500 bytes=0\n";

    #[test]
    fn a_report_parses_what_the_child_prints() {
        let report = Report::parse(CHILD).expect("parses");
        assert_eq!(report.signature_ok, Some(true));
        assert_eq!((report.warmup, report.k), (2, 10));
        assert_eq!(
            (report.median_ns, report.p95_ns),
            (Some(900.0), Some(1000.0))
        );
        assert_eq!(report.page_faults, Some(7));
        assert_eq!(report.syscalls.len(), 3);
        assert!(
            Report::parse("k=ten").is_err(),
            "a bad number is an error, not a zero"
        );
    }

    #[test]
    fn stage_rows_are_the_calls_made_and_the_share_no_span_covers() {
        let rows = Report::parse(CHILD).expect("parses").stage_rows("r");
        let kinds: Vec<(&str, &str)> = rows
            .iter()
            .map(|r| (r.kind.as_str(), r.stage.as_str()))
            .collect();
        assert_eq!(
            kinds,
            [
                ("syscall", "stat"),
                ("syscall", "list_dir"),
                ("unattributed", "unattributed")
            ],
            "a method that was never called has no row"
        );
        let unattributed = rows.last().expect("a last row");
        assert!(
            (unattributed.inclusive_ns - 5500.0).abs() < f64::EPSILON,
            "wall less call time"
        );
        assert_eq!(unattributed.hits, 0);
        assert_eq!(unattributed.exclusive_ns, None);
    }

    #[test]
    fn spans_make_the_unattributed_share_their_exclusive_time_not_the_calls() {
        let text = format!("{CHILD}span=1|io.stat|a.rs|9|30|3000|2500|10|900|NA|NA\n");
        let rows = Report::parse(&text).expect("parses").stage_rows("r");
        let unattributed = rows.last().expect("a last row");
        assert!(
            (unattributed.inclusive_ns - 7500.0).abs() < f64::EPSILON,
            "{unattributed:?}"
        );
        assert_eq!(rows.first().map(|r| r.kind.as_str()), Some("span"));
        assert_eq!(rows.first().map(|r| r.track), Some(Some(1)));
    }

    #[test]
    fn a_negative_remainder_is_written_zero_and_its_size_is_kept() {
        let text = "wall_ns=100\nsyscall=stat calls=1 ns=900 bytes=0\n";
        let rows = Report::parse(text).expect("parses").stage_rows("r");
        let unattributed = rows
            .iter()
            .find(|r| r.kind == "unattributed")
            .expect("a row");
        assert!(
            unattributed.inclusive_ns == 0.0,
            "the column is bounded below at 0"
        );
        let over = rows
            .iter()
            .find(|r| r.stage == OVER_COVERAGE)
            .expect("the clamped amount");
        assert_eq!(
            (over.kind.as_str(), over.track, over.hits),
            ("span", None, 1)
        );
        assert!((over.inclusive_ns - 800.0).abs() < f64::EPSILON);
        let covered = Report::parse("wall_ns=1000\nsyscall=stat calls=1 ns=900 bytes=0\n")
            .expect("parses")
            .stage_rows("r");
        assert!(
            covered.iter().all(|r| r.stage != OVER_COVERAGE),
            "only an over-covering run has one"
        );
    }

    #[test]
    fn a_window_has_no_over_coverage_row_whatever_its_readers_add_up_to() {
        let text = "wall_ns=100\nsecond=0 reads=1 writes=0\nsyscall=stat calls=1 ns=900 bytes=0\n";
        let rows = Report::parse(text).expect("parses").stage_rows("r");
        assert!(rows.iter().all(|r| r.stage != OVER_COVERAGE), "{rows:?}");
        let unattributed = rows
            .iter()
            .find(|r| r.kind == "unattributed")
            .expect("a row");
        assert!(unattributed.inclusive_ns == 0.0);
    }

    /// A window of 7 seconds, the first dropped: 6 measured, 600 reads by the deadline, but a read
    /// held it open until 12 s of measurement.
    const STRAGGLED: &str = "discard_s=1\nwall_ns=12000000000\nlongest_first_read_ns=2000000000\n\
        second=0 reads=5 writes=0\nsecond=1 reads=100 writes=0\nsecond=2 reads=100 writes=0\n\
        second=3 reads=100 writes=0\nsecond=4 reads=100 writes=0\nsecond=5 reads=100 writes=0\n\
        second=6 reads=100 writes=0\n";

    #[test]
    fn the_rate_of_a_window_is_its_reads_by_the_deadline_over_the_nominal_length() {
        let report = Report::parse(STRAGGLED).expect("parses");
        assert_eq!(report.nominal_window_ns(), 6_000_000_000);
        assert_eq!(report.reads_completed(), 600);
        assert_eq!(report.window_overrun_ns(), 6_000_000_000);
        let rate = reads_per_s(report.reads_completed(), report.nominal_window_ns());
        assert!((rate - 100.0).abs() < 1e-9, "not 50 a second: {rate}");
        // A window that closed on time has no overrun.
        let on_time =
            Report::parse(&STRAGGLED.replace("12000000000", "6000000000")).expect("parses");
        assert_eq!(on_time.window_overrun_ns(), 0);
    }

    #[test]
    fn a_window_that_ran_long_says_by_how_much_in_a_row_of_its_own() {
        let rows = Report::parse(STRAGGLED).expect("parses").stage_rows("r");
        let find = |stage: &str| rows.iter().find(|r| r.stage == stage);
        let over = find(WINDOW_OVERRUN).expect("an overrun row");
        assert!((over.inclusive_ns - 6e9).abs() < f64::EPSILON);
        let sized = find(WARMUP_FIRST_READ_MAX).expect("what the window was sized by");
        assert!((sized.inclusive_ns - 2e9).abs() < f64::EPSILON);
        assert!(find(OPEN_LOCK_RETRIES).is_none(), "no retries, no row");
        let retried = Report::parse(&format!(
            "{STRAGGLED}open_lock_retries=3\nopen_lock_retry_ns=7000\n"
        ))
        .expect("parses")
        .stage_rows("r");
        let row = retried
            .iter()
            .find(|r| r.stage == OPEN_LOCK_RETRIES)
            .expect("a retries row");
        assert_eq!(row.hits, 3);
        assert!((row.inclusive_ns - 7000.0).abs() < f64::EPSILON);
        // Not a window: none of these rows.
        let none = Report::parse("wall_ns=5\n")
            .expect("parses")
            .stage_rows("r");
        assert!(none.iter().all(|r| r.stage != WINDOW_OVERRUN));
    }

    #[test]
    fn a_window_keeps_its_measurement_seconds_numbered_from_zero() {
        let text = "discard_s=2\nsecond=0 reads=1 writes=0\nsecond=1 reads=2 writes=0\n\
            second=2 reads=30 writes=1\nsecond=3 reads=40 writes=0\n";
        let report = Report::parse(text).expect("parses");
        let rows = report.throughput_rows("r");
        assert_eq!(
            rows.iter()
                .map(|r| (r.second, r.reads, r.writes))
                .collect::<Vec<_>>(),
            [(0, 30, 1), (1, 40, 0)]
        );
        assert_eq!(report.reads_completed(), 70);
        assert!(
            Report::parse("second=1 reads=1 writes=0\n").is_err(),
            "seconds come in order"
        );
    }

    #[test]
    fn the_writes_of_a_window_with_a_refusal_are_kept_as_outcomes() {
        let text = "wall_ns=1000\nwrites_accepted=37\nwrites_refused=3\n\
            write_slots_missed=12\nwrite_p50_ns=100\nwrite_p99_ns=5000\nwrite_max_ns=6000\n";
        let rows = Report::parse(text).expect("parses").stage_rows("r");
        let of = |stage: &str| rows.iter().find(|r| r.stage == stage).expect(stage);
        assert_eq!(of(WRITES_ACCEPTED).hits, 37);
        assert_eq!(of(WRITES_REFUSED).hits, 3);
        assert_eq!(of(WRITE_SLOTS_MISSED).hits, 12);
        assert!((of(WRITE_LATENCY[1]).inclusive_ns - 5000.0).abs() < f64::EPSILON);
        assert_eq!(of(WRITE_LATENCY[2]).hits, 40, "the writes asked for");
        let none = Report::parse("wall_ns=1000\n")
            .expect("parses")
            .stage_rows("r");
        assert!(none.iter().all(|r| r.stage != WRITES_ACCEPTED));
    }

    #[test]
    fn a_percentile_is_the_nearest_rank() {
        let sorted: Vec<u64> = (1..=100).collect();
        assert_eq!(percentile_sorted(&sorted, 500), 50);
        assert_eq!(percentile_sorted(&sorted, 990), 99);
        assert_eq!(percentile_sorted(&[7], 990), 7);
        assert_eq!(percentile_sorted(&[], 500), 0);
    }

    #[test]
    fn the_writers_wait_is_a_span_without_site_or_track_and_not_an_attributed_share() {
        let text = "wall_ns=1000\nwriter_wait_ns=400\nwriter_locks=1\n";
        let rows = Report::parse(text).expect("parses").stage_rows("r");
        let wait = rows
            .iter()
            .find(|r| r.stage == WRITER_LOCK_WAIT)
            .expect("a wait row");
        assert_eq!(
            (wait.kind.as_str(), wait.track, wait.hits),
            ("span", None, 1)
        );
        assert!((wait.inclusive_ns - 400.0).abs() < f64::EPSILON);
        let unattributed = rows.last().expect("a last row");
        assert!((unattributed.inclusive_ns - 1000.0).abs() < f64::EPSILON);
    }

    #[test]
    fn a_span_line_has_the_columns_of_a_span() {
        assert!(parse_span("1|a|b.rs|3").is_err());
        let row = parse_span("NA|<overflow>|NA|NA|2|10|9|1|8|NA|NA").expect("parses");
        assert_eq!((row.track, row.file, row.line), (None, None, None));
    }

    #[cfg(feature = "profile")]
    #[test]
    fn blocks_of_one_name_on_one_track_are_summed_and_mb_per_s_is_the_blocks() {
        let block = |file: &'static str, line, hits, ns, bytes| stichotrope::ProfileBlock {
            track: 1,
            name: "io.read",
            file,
            line,
            hits,
            inclusive_ns: ns,
            exclusive_ns: ns,
            min_ns: ns / hits,
            max_ns: ns,
            bytes,
        };
        let results = stichotrope::ProfilerResults {
            blocks: vec![
                block("a.rs", 1, 2, 1000, 500),
                block("b.rs", 9, 3, 3000, 1500),
            ],
            ..stichotrope::ProfilerResults::default()
        };
        let rows = span_rows(&results);
        assert_eq!(rows.len(), 1, "summed into one row");
        let row = rows.first().expect("a row");
        assert_eq!((row.hits, row.bytes), (5, Some(2000)));
        assert_eq!(
            (row.file.as_deref(), row.line),
            (None, None),
            "two sites have no one site"
        );
        let summed = block("a.rs", 1, 5, 4000, 2000);
        assert_eq!(row.mb_per_s, summed.mb_per_s());
        let line = span_line(row);
        assert_eq!(parse_span(&line).expect("round trip").stage, "io.read");
    }
}
