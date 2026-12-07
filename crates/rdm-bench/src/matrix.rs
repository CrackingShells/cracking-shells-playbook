//! The matrix: the grid of `cells_expected.csv` as randomized runs, written as the three contract
//! CSVs. Owner: `bench_sessions`.
//!
//! There is no load gate: load is read and recorded on every row, the order is randomized from the
//! study's seed, and only our own builders are kept off the host (`refuse_if_builders`). The parent
//! owns what is not a measurement: the order, the copies, the host facts and the rows. A run that is
//! not measured is still a row, with `excluded` 1 and a reason, so that attrition is data and a
//! missing cell is a defect `check_coverage.py` can see.

use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

#[path = "builders.rs"]
mod builders;

use crate::cells::{Family, PathDef, registry};
use crate::csv::{
    Report, RunRow, StageRow, ThroughputRow, append_runs, append_stages, append_throughput,
    write_runs, write_stages, write_throughput,
};
use crate::generator::{Fnv1a, Meta, Spec, bench_home, generate_master, master_path};

/// The seed of every master the study generates.
pub const SEED: u64 = 20_261_204;

/// The hosts of `cells_expected.csv`: three machines and three CI runners.
pub const HOSTS: [&str; 6] = ["mac", "dlb2", "bicmsi", "ubuntu", "macos", "windows"];

/// The values of `origin` a matrix may write.
pub const ORIGINS: [&str; 4] = ["simulated-null", "simulated-effect", "pilot", "real"];

/// Runs of a cell when neither the grid nor `--runs` says: R01's 10.
pub const DEFAULT_RUNS: u32 = 10;

/// The expected cells of every host and build: `check_coverage.py` reads the same file.
const EXPECTED: &str = include_str!("../study/cells_expected.csv");

/// What a matrix run was asked for.
#[derive(Clone, Debug, Default)]
pub struct MatrixArgs {
    /// Host name, a `host` value of `cells_expected.csv`.
    pub host: String,
    /// Run only the cells whose name contains this text.
    pub cell: Option<String>,
    /// The grid to run, in the form of `cells_expected.csv`; the study's own when `None`.
    pub grid: Option<PathBuf>,
    /// Run only campaigns of this many nodes; 0 for every size.
    pub nodes: u32,
    /// Run only this history multiplier; 0 for both.
    pub history: u32,
    /// Runs of every cell, replacing the grid's `runs` column; 0 keeps the grid's.
    pub runs: u32,
    /// Identifier of this matrix run: the `cluster_id` of its rows and the start of every `run_id`.
    pub run_id: String,
    /// Directory the three CSVs are written to.
    pub out: PathBuf,
    /// Cells not run, each with the reason its rows carry (a CI budget, for one).
    pub skips: Vec<(String, String)>,
    /// Where the run copy lives: `default`, `workspace` or `runner_temp`.
    pub run_location: String,
    /// The file system of the run copy, as the OS names it.
    pub filesystem: String,
    /// Windows Defender real-time protection: `on`, `off` or `na`.
    pub av_state: String,
    /// `simulated-null`, `simulated-effect`, `pilot` or `real`.
    pub origin: String,
    /// Start although another `cargo`, `rustc` or `rdm-bench generate` runs: for the tests of the matrix
    /// itself, which cannot know what else the machine builds. A real run never sets it.
    pub ignore_builders: bool,
    /// Passed to every child: iterations discarded.
    pub warmup: Option<u32>,
    /// Passed to every child: iterations summarised.
    pub k: Option<u32>,
    /// Passed to every child: seconds of a window.
    pub window_s: Option<u32>,
}

// ---------------------------------------------------------------------------------------------
// The grid

/// One row of `cells_expected.csv`: a cell of one host's build at one campaign size.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Expected {
    pub host: String,
    pub nodes: u32,
    pub history: u32,
    pub path: String,
    pub build_profile: String,
    /// The role of the cell (`battery`, `P1`..`P4`, `control`, `ci`); empty in a grid that has none.
    pub role: String,
    /// Runs the grid asks of the cell; 0 in a grid that has no `runs` column.
    pub runs: u32,
}

/// Parse the text of `cells_expected.csv`.
///
/// # Errors
///
/// `InvalidData` for a missing column or a number that is not one.
pub fn parse_expected(text: &str) -> io::Result<Vec<Expected>> {
    let bad = |what: String| io::Error::new(io::ErrorKind::InvalidData, what);
    let mut lines = text.lines();
    let header: Vec<&str> = lines.next().unwrap_or("").split(',').collect();
    let column = |name: &str| {
        header
            .iter()
            .position(|c| *c == name)
            .ok_or_else(|| bad(format!("cells_expected.csv has no {name} column")))
    };
    let optional = |name: &str| header.iter().position(|c| *c == name);
    let (role, runs) = (optional("role"), optional("runs"));
    let (host, nodes, history, path, build) = (
        column("host")?,
        column("nodes")?,
        column("history")?,
        column("path")?,
        column("build_profile")?,
    );
    let mut rows = Vec::new();
    for line in lines.filter(|l| !l.is_empty()) {
        let cells: Vec<&str> = line.split(',').collect();
        let at = |i: usize| {
            cells
                .get(i)
                .copied()
                .ok_or_else(|| bad(format!("short row {line:?}")))
        };
        let number = |i: usize| -> io::Result<u32> {
            at(i)?.parse().map_err(|e| bad(format!("{line:?}: {e}")))
        };
        rows.push(Expected {
            host: at(host)?.to_owned(),
            nodes: number(nodes)?,
            history: number(history)?,
            path: at(path)?.to_owned(),
            build_profile: at(build)?.to_owned(),
            role: role.map_or(Ok(""), at)?.to_owned(),
            runs: match runs {
                Some(i) if !at(i)?.is_empty() => number(i)?,
                _ => 0,
            },
        });
    }
    Ok(rows)
}

/// The runs of a cell: the `--runs` override when given, else the role's n from the grid, else the
/// default of R01 (10) for a grid with no `runs` column.
#[must_use]
pub const fn runs_of(row: &Expected, over: u32) -> u32 {
    if over > 0 {
        over
    } else if row.runs > 0 {
        row.runs
    } else {
        DEFAULT_RUNS
    }
}

/// The profile this binary was built with, as `build_profile` of the grid.
#[must_use]
pub const fn build_profile() -> &'static str {
    if cfg!(feature = "profile") {
        "on"
    } else {
        "off"
    }
}

// ---------------------------------------------------------------------------------------------
// The order

/// SplitMix64: the generator of the order, specified here because the order is recorded as
/// `order_index` and must be the same for the same seed on every host and release.
struct SplitMix64(u64);

impl SplitMix64 {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

/// The seed of a host's order.
#[must_use]
pub fn order_seed(host: &str) -> u64 {
    let mut hash = Fnv1a::new();
    hash.write(host.as_bytes());
    SEED ^ hash.finish()
}

/// Shuffle `items` in place, Fisher-Yates over SplitMix64 seeded with `seed`. The modulo bias of
/// one draw is below 2^-50 for any list the matrix has.
fn shuffle<T>(items: &mut [T], seed: u64) {
    let mut rng = SplitMix64(seed);
    for i in (1..items.len()).rev() {
        let draw = rng.next() % (i as u64 + 1);
        // CAST: u64 -> usize; the draw is at most `i`, which is a usize.
        items.swap(i, draw as usize);
    }
}

// ---------------------------------------------------------------------------------------------
// The load: recorded, never a gate

/// The load of the machine at a moment: the one the host can read.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Load {
    /// 1-minute load average (Unix).
    pub avg_1m: Option<f64>,
    /// CPU busy percentage over one second (Windows).
    pub cpu_busy_pct: Option<f64>,
}

/// Read the load of this machine: each system has the number it has (the CPU share takes a second to
/// read on Windows).
#[must_use]
pub fn read_load() -> Load {
    Load {
        avg_1m: host::load_average(),
        cpu_busy_pct: host::cpu_busy_percent(),
    }
}

/// Refuse, naming the pids, while our own `cargo`, `rustc` or `rdm-bench generate` runs on this
/// machine: they would be the load of the measurement. Load itself never refuses.
///
/// # Errors
///
/// `Other` with the refusal, or with why the process listing could not be read.
pub fn refuse_if_builders() -> io::Result<()> {
    let procs = builders::scan().map_err(io::Error::other)?;
    builders::refuse_if_builders(&procs, std::process::id(), None)
        .map(|_| ())
        .map_err(io::Error::other)
}

/// The error with the path it was about in its message, kind kept.
fn with_path(e: io::Error, path: &Path) -> io::Error {
    io::Error::new(e.kind(), format!("{}: {e}", path.display()))
}

/// How the run copy keeps the master's mtimes: each file is read, written to a new file, and given
/// the master's modification time with `File::set_modified` before it is closed. One method on every
/// host, so the hosts differ in nothing but the file system.
pub const COPY_METHOD: &str = "set_modified";

/// Copy the master at `from` to `to`, keeping every file's mtime to the nanosecond, and return the
/// name of the copy method for `copy_method`.
///
/// The copy is a real one: each file is a new file with the default (writable) permissions, so a
/// writer can change the copy without touching the master, which stays read-only, and the copy can
/// be deleted. `to` must not exist.
///
/// # Errors
///
/// Returns the error of the copy, `AlreadyExists` when `to` exists.
pub fn copy_preserving_mtimes(from: &Path, to: &Path) -> io::Result<&'static str> {
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)?;
    }
    copy_tree(from, to)?;
    Ok(COPY_METHOD)
}

fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::create_dir(to).map_err(|e| with_path(e, to))?;
    for entry in std::fs::read_dir(from).map_err(|e| with_path(e, from))? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else {
            let bytes = std::fs::read(entry.path())?;
            let mut file = File::create(&target)?;
            file.write_all(&bytes)?;
            file.set_modified(entry.metadata()?.modified()?)?;
        }
    }
    Ok(())
}

/// What the host says about this process and itself: the only `unsafe` of the crate, in one module.
pub mod host {
    /// The resident set peak of this process, in bytes.
    #[cfg(unix)]
    #[must_use]
    pub fn max_rss_bytes() -> Option<u64> {
        let usage = usage()?;
        // `ru_maxrss` is in bytes on macOS and in KiB elsewhere.
        let unit = if cfg!(target_os = "macos") { 1 } else { 1024 };
        u64::try_from(usage.ru_maxrss).ok()?.checked_mul(unit)
    }

    /// The page faults of this process, minor and major.
    #[cfg(unix)]
    #[must_use]
    pub fn page_faults() -> Option<u64> {
        let usage = usage()?;
        let minor = u64::try_from(usage.ru_minflt).ok()?;
        minor.checked_add(u64::try_from(usage.ru_majflt).ok()?)
    }

    /// The physical memory of the machine, in bytes.
    #[cfg(unix)]
    #[must_use]
    pub fn physical_memory_bytes() -> Option<u64> {
        // SAFETY: `sysconf` reads a system constant, takes no pointer and has no precondition; an
        // unknown name returns -1, which `try_from` below refuses.
        let (pages, size) = unsafe {
            (
                libc::sysconf(libc::_SC_PHYS_PAGES),
                libc::sysconf(libc::_SC_PAGESIZE),
            )
        };
        u64::try_from(pages)
            .ok()?
            .checked_mul(u64::try_from(size).ok()?)
    }

    #[cfg(unix)]
    fn usage() -> Option<libc::rusage> {
        let mut usage = std::mem::MaybeUninit::<libc::rusage>::zeroed();
        // SAFETY: `getrusage` writes one `rusage` through the pointer, which is valid and aligned
        // for one; `RUSAGE_SELF` is a valid `who`, so the call cannot fail with `EINVAL`.
        let status = unsafe { libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr()) };
        // SAFETY: the struct was zeroed, and on success (0) `getrusage` filled it: either way every
        // field holds an initialised integer.
        (status == 0).then(|| unsafe { usage.assume_init() })
    }

    #[cfg(windows)]
    fn counters() -> Option<windows_sys::Win32::System::ProcessStatus::PROCESS_MEMORY_COUNTERS> {
        use windows_sys::Win32::System::ProcessStatus::{
            GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
        };
        use windows_sys::Win32::System::Threading::GetCurrentProcess;

        let size = u32::try_from(std::mem::size_of::<PROCESS_MEMORY_COUNTERS>()).ok()?;
        // SAFETY: `PROCESS_MEMORY_COUNTERS` is a plain struct of integers, all zero is valid.
        let mut counters: PROCESS_MEMORY_COUNTERS = unsafe { std::mem::zeroed() };
        counters.cb = size;
        // SAFETY: the pseudo-handle of the current process is always valid, and `counters` is a
        // valid `PROCESS_MEMORY_COUNTERS` whose `cb` holds its size, as the call requires.
        let status = unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, size) };
        (status != 0).then_some(counters)
    }

    /// The resident set peak of this process, in bytes.
    #[cfg(windows)]
    #[must_use]
    pub fn max_rss_bytes() -> Option<u64> {
        u64::try_from(counters()?.PeakWorkingSetSize).ok()
    }

    /// The page faults of this process.
    #[cfg(windows)]
    #[must_use]
    pub fn page_faults() -> Option<u64> {
        Some(u64::from(counters()?.PageFaultCount))
    }

    /// The physical memory of the machine: not read on Windows (finding B1), so no memory check.
    #[cfg(windows)]
    #[must_use]
    pub fn physical_memory_bytes() -> Option<u64> {
        None
    }

    /// The 1-minute load average of the machine, `None` where the system has no such number.
    #[cfg(unix)]
    #[must_use]
    pub fn load_average() -> Option<f64> {
        let mut averages = [0.0_f64; 3];
        // SAFETY: `getloadavg` writes at most 3 doubles through the pointer, which is valid for the
        // 3 of the array and aligned; the count passed is 3.
        let samples = unsafe { libc::getloadavg(averages.as_mut_ptr(), 3) };
        let [one, _, _] = averages;
        (samples >= 1).then_some(one)
    }

    /// Windows has no load average.
    #[cfg(windows)]
    #[must_use]
    pub fn load_average() -> Option<f64> {
        None
    }

    /// Unix hosts are gated on the load average, not on a CPU share.
    #[cfg(unix)]
    #[must_use]
    pub fn cpu_busy_percent() -> Option<f64> {
        None
    }

    /// The share of CPU time the whole machine was busy over one second, from two reads of
    /// `GetSystemTimes` a second apart.
    #[cfg(windows)]
    #[must_use]
    pub fn cpu_busy_percent() -> Option<f64> {
        let before = system_times()?;
        std::thread::sleep(std::time::Duration::from_secs(1));
        let after = system_times()?;
        let idle = after.0.checked_sub(before.0)?;
        // Kernel time includes idle time, so the total is kernel plus user.
        let total = after
            .1
            .checked_sub(before.1)?
            .checked_add(after.2.checked_sub(before.2)?)?;
        if total == 0 {
            return None;
        }
        // CAST: u64 -> f64; 100-ns tick counts over one second are far below 2^53.
        Some(100.0 * (1.0 - idle as f64 / total as f64))
    }

    /// Idle, kernel and user times of the machine, in 100-ns ticks.
    #[cfg(windows)]
    fn system_times() -> Option<(u64, u64, u64)> {
        use windows_sys::Win32::Foundation::FILETIME;
        use windows_sys::Win32::System::Threading::GetSystemTimes;

        let zero = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let (mut idle, mut kernel, mut user) = (zero, zero, zero);
        // SAFETY: the three pointers are valid, aligned `FILETIME`s that the call fills.
        let status = unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) };
        let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
        (status != 0).then(|| (ticks(idle), ticks(kernel), ticks(user)))
    }
}

// ---------------------------------------------------------------------------------------------
// The sessions

/// The cells that share one process and one open of a working copy (R03 §4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Group {
    /// Warm read, single node, `tree_rev`, diagnostics, after-change, closure and overhead.
    Read,
    /// The writes at the `Process` tier: one handle.
    WProcess,
    /// The writes at the `Fsync` tier: one handle of their own (the tier is an `Options` field).
    WFsync,
    /// The eight windows of threads on one handle.
    ConcThreads,
    /// The eight windows of processes, on the reader pool.
    ConcProcs,
    /// The ceilings: no open.
    Ceiling,
    /// `cold_open` and the planted-stat control: one process each, the open is the measurement.
    Solo,
    /// `ceiling_decode_value_mimalloc`: the other binary.
    Alloc,
}

impl Group {
    /// The name of the group, as a seed and in messages.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::WProcess => "w_process",
            Self::WFsync => "w_fsync",
            Self::ConcThreads => "conc_threads",
            Self::ConcProcs => "conc_procs",
            Self::Ceiling => "ceiling",
            Self::Solo => "solo",
            Self::Alloc => "alloc",
        }
    }
}

/// The group of a cell.
#[must_use]
pub fn group_of(def: &PathDef) -> Group {
    match def.family {
        Family::Read if def.name == "cold_open" => Group::Solo,
        Family::Read => Group::Read,
        Family::Write if def.durability_name() == "fsync" => Group::WFsync,
        Family::Write => Group::WProcess,
        Family::Concurrency if def.name.starts_with("conc_procs") => Group::ConcProcs,
        Family::Concurrency => Group::ConcThreads,
        Family::Ceiling if def.name.ends_with("_mimalloc") => Group::Alloc,
        Family::Ceiling => Group::Ceiling,
        Family::Control if def.stat_delay_us > 0 => Group::Solo,
        Family::Control => Group::Read,
    }
}

/// The group of a cell by name, `Solo` for a name no cell has (its rows are errors elsewhere).
#[must_use]
pub fn group_of_name(name: &str) -> Group {
    registry()
        .iter()
        .map(|c| c.def())
        .find(|d| d.name == name)
        .map_or(Group::Solo, group_of)
}

/// One session: the cells of a group that one process runs on one master, for one run index, in the
/// order the draw gave them.
#[derive(Clone, Debug)]
pub struct Session {
    pub master: (u32, u32),
    pub run: u32,
    pub group: Group,
    pub cells: Vec<Expected>,
}

/// The seed of a session's inner order: the host's, mixed with the session's key, so that a rerun of
/// one session (a filter, a resumed matrix) draws the same inner order.
fn inner_seed(host: &str, master: (u32, u32), run: u32, group: Group) -> u64 {
    let mut hash = Fnv1a::new();
    hash.write(format!("{},{},{run},{}", master.0, master.1, group.name()).as_bytes());
    order_seed(host) ^ hash.finish()
}

/// Build the sessions of a host's grid and draw both orders from the study's seed: the sessions
/// are shuffled by the host's seed, the cells of each by its own.
///
/// A cell asked for `n` runs is in the sessions of run indexes `0..n`, so a probe of 3 runs and a
/// battery cell of 10 on one master share the first three of their sessions.
#[must_use]
pub fn session_plan(rows: &[Expected], over: u32, host: &str) -> Vec<Session> {
    let mut keyed: BTreeMap<((u32, u32), u32, Group), Vec<Expected>> = BTreeMap::new();
    for row in rows {
        let group = group_of_name(&row.path);
        for run in 0..runs_of(row, over) {
            keyed
                .entry(((row.nodes, row.history), run, group))
                .or_default()
                .push(row.clone());
        }
    }
    let mut sessions: Vec<Session> = keyed
        .into_iter()
        .map(|((master, run, group), cells)| Session {
            master,
            run,
            group,
            cells,
        })
        .collect();
    shuffle(&mut sessions, order_seed(host));
    for session in &mut sessions {
        let seed = inner_seed(host, session.master, session.run, session.group);
        shuffle(&mut session.cells, seed);
    }
    sessions
}

// ---------------------------------------------------------------------------------------------
// The run of the grid

/// What the machine and the build are, the same on every row of a matrix.
struct Facts {
    host: String,
    os: &'static str,
    cpu: String,
    rustc: String,
    harness_sha: String,
}

/// The trimmed standard output of a command, `None` when it cannot run or fails.
fn command_output(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program).args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (!text.is_empty()).then_some(text)
}

fn cpu_model() -> Option<String> {
    match std::env::consts::OS {
        "macos" => command_output("sysctl", &["-n", "machdep.cpu.brand_string"]),
        "linux" => std::fs::read_to_string("/proc/cpuinfo")
            .ok()
            .and_then(|text| {
                text.lines()
                    .find_map(|l| l.strip_prefix("model name"))
                    .and_then(|l| l.split_once(':'))
                    .map(|(_, model)| model.trim().to_owned())
            }),
        "windows" => std::env::var("PROCESSOR_IDENTIFIER").ok(),
        _ => None,
    }
}

impl Facts {
    /// The compiler and the harness commit come from `RDM_BENCH_RUSTC` and `RDM_BENCH_SHA` when the
    /// build step set them (the toolchain that runs the bench need not be the one that built it),
    /// else from `rustc --version` and `git rev-parse`.
    fn probe(host: &str) -> Self {
        let known = |var: &str, fallback: Option<String>| {
            std::env::var(var)
                .ok()
                .filter(|v| !v.is_empty())
                .or(fallback)
                .unwrap_or_else(|| "unknown".to_owned())
        };
        Self {
            host: host.to_owned(),
            os: std::env::consts::OS,
            cpu: cpu_model().unwrap_or_else(|| "unknown".to_owned()),
            rustc: known("RDM_BENCH_RUSTC", command_output("rustc", &["--version"])),
            harness_sha: known(
                "RDM_BENCH_SHA",
                command_output("git", &["rev-parse", "--short=12", "HEAD"]),
            ),
        }
    }
}

/// One run to make: a row of the grid, and which of its repeats.
struct Job {
    row: Expected,
    /// The session the run belongs to, in the host's order of sessions.
    session: u32,
    /// Its position inside the session.
    pos: u32,
}

/// The three machines of the lab: a run is their unit. The others are CI runners, whose unit is the
/// dispatch.
#[must_use]
pub fn is_lab(host: &str) -> bool {
    matches!(host, "mac" | "dlb2" | "bicmsi")
}

/// The id of a run: the matrix, the session and the position in it.
fn run_id_of(matrix: &str, job: &Job) -> String {
    format!("{matrix}-{:05}-{:02}", job.session, job.pos)
}

/// The writers of the three CSVs, flushed after every job so that a matrix that dies keeps what it
/// measured.
struct Outputs {
    runs: BufWriter<File>,
    stages: BufWriter<File>,
    throughput: BufWriter<File>,
}

impl Outputs {
    fn create(dir: &Path) -> io::Result<Self> {
        std::fs::create_dir_all(dir)?;
        let open = |name: &str| -> io::Result<BufWriter<File>> {
            Ok(BufWriter::new(File::create(dir.join(name))?))
        };
        let mut out = Self {
            runs: open("runs.csv")?,
            stages: open("stages.csv")?,
            throughput: open("throughput.csv")?,
        };
        // Each file starts with its header, which an empty set of rows writes.
        write_runs(&mut out.runs, &[])?;
        write_stages(&mut out.stages, &[])?;
        write_throughput(&mut out.throughput, &[])?;
        Ok(out)
    }

    fn append(
        &mut self,
        run: &RunRow,
        stages: &[StageRow],
        throughput: &[ThroughputRow],
    ) -> io::Result<()> {
        append_runs(&mut self.runs, std::slice::from_ref(run))?;
        append_stages(&mut self.stages, stages)?;
        append_throughput(&mut self.throughput, throughput)?;
        self.runs.flush()?;
        self.stages.flush()?;
        self.throughput.flush()
    }
}

/// The master a spec's runs copy, and what its generator counted.
type Masters = HashMap<(u32, u32), (PathBuf, Meta)>;

struct Matrix<'a> {
    args: &'a MatrixArgs,
    facts: Facts,
    masters: Masters,
    out: Outputs,
    /// Cells that said `Unsupported`, or did not fit in memory, at one campaign: the same answer
    /// for their other runs without a copy of the master.
    refused: BTreeMap<(String, u32, u32), String>,
    /// Runs that failed in a way that is a defect, not attrition.
    failures: u32,
}

/// The reason a row carries for a cell that said `Unsupported`: `memory` keeps its own word.
fn unsupported_reason(message: &str) -> String {
    if message.starts_with("memory") {
        message.to_owned()
    } else {
        format!("unsupported: {message}")
    }
}

impl Matrix<'_> {
    /// The row every run of this matrix shares, with the outcome of the run still to fill.
    fn base_row(&self, job: &Job, order: u32, run_id: &str, load: &Load) -> RunRow {
        let args = self.args;
        // On a host the run is the unit of the bootstrap; on CI the dispatch is.
        let cluster_id = if is_lab(&self.facts.host) {
            run_id.to_owned()
        } else {
            args.run_id.clone()
        };
        let def = registry()
            .into_iter()
            .map(|c| c.def())
            .find(|d| d.name == job.row.path);
        let master = self.masters.get(&(job.row.nodes, job.row.history));
        RunRow {
            run_id: run_id.to_owned(),
            cluster_id,
            host: self.facts.host.clone(),
            os: self.facts.os.to_owned(),
            filesystem: args.filesystem.clone(),
            cpu: self.facts.cpu.clone(),
            av_state: args.av_state.clone(),
            rustc: self.facts.rustc.clone(),
            harness_sha: self.facts.harness_sha.clone(),
            load_avg_1m: load.avg_1m,
            cpu_busy_pct: load.cpu_busy_pct,
            path: job.row.path.clone(),
            nodes: job.row.nodes,
            files: master.map_or(0, |(_, meta)| meta.files),
            history: job.row.history,
            build_profile: build_profile().to_owned(),
            durability: def.map_or("na", |d| d.durability_name()).to_owned(),
            threads: def.map_or(1, |d| d.threads),
            processes: def.map_or(1, |d| d.processes),
            concurrent_writer: def.map_or(0, |d| u8::from(d.writer)),
            ceiling_mode: def.map_or("none", |d| d.ceiling.mode()).to_owned(),
            master_hash: None,
            copy_method: None,
            run_location: args.run_location.clone(),
            order_index: order,
            session_pos: Some(job.pos),
            origin: args.origin.clone(),
            ..RunRow::default()
        }
    }

    /// Write an excluded row: the run was not measured, and says why.
    fn exclude(&mut self, mut row: RunRow, reason: &str) -> io::Result<()> {
        row.excluded = 1;
        row.exclusion_reason = Some(reason.to_owned());
        self.out.append(&row, &[], &[])
    }

    /// Run one job: read the load, copy the master, run the cell in a child, write what came back.
    fn run_job(&mut self, job: &Job, order: u32) -> io::Result<()> {
        let args = self.args;
        let key = (job.row.path.clone(), job.row.nodes, job.row.history);
        let run_id = run_id_of(&args.run_id, job);
        if let Some((_, reason)) = args.skips.iter().find(|(name, _)| *name == job.row.path) {
            let row = self.base_row(job, order, &run_id, &Load::default());
            return self.exclude(row, reason);
        }
        if let Some(reason) = self.refused.get(&key).cloned() {
            let row = self.base_row(job, order, &run_id, &Load::default());
            return self.exclude(row, &reason);
        }
        let row = self.base_row(job, order, &run_id, &read_load());
        self.run_once(job, row, &key)
    }

    fn run_once(&mut self, job: &Job, mut row: RunRow, key: &(String, u32, u32)) -> io::Result<()> {
        let (master, meta) = self
            .masters
            .get(&(job.row.nodes, job.row.history))
            .ok_or_else(|| io::Error::other("a job has no master"))?;
        row.master_hash = Some(meta.master_hash.clone());
        let run_dir = bench_home().join("runs").join(&row.run_id);
        // A run copy that is already there is not ours: a dead matrix left it, or another is
        // running. It is neither used nor deleted; the run is a row that names it.
        if run_dir.exists() {
            let reason = format!("child_failed: stale run copy {}", run_dir.display());
            eprintln!("rdm-bench: {} {}: {reason}", row.path, row.run_id);
            self.failures += 1;
            return self.exclude(row, &reason);
        }
        let outcome = copy_preserving_mtimes(master, &run_dir).and_then(|method| {
            row.copy_method = Some(method.to_owned());
            self.child(&job.row.path, &run_dir, &row.run_id)
        });
        // The run copy was made here, so it is given back whatever the run did.
        let removed = if run_dir.exists() {
            std::fs::remove_dir_all(&run_dir)
        } else {
            Ok(())
        };
        let outcome = outcome?;
        removed.map_err(|e| with_path(e, &run_dir))?;
        self.record(row, outcome, key)
    }

    /// Run the cell in a child process on the run copy and parse what it printed.
    fn child(
        &self,
        cell: &str,
        run_dir: &Path,
        run_id: &str,
    ) -> io::Result<Result<Report, String>> {
        let args = self.args;
        let mut command = Command::new(std::env::current_exe()?);
        command
            .args(["cell", "--cell", cell, "--run-id", run_id, "--campaign"])
            .arg(run_dir);
        for (flag, value) in [
            ("--warmup", args.warmup),
            ("--k", args.k),
            ("--window-s", args.window_s),
        ] {
            if let Some(value) = value {
                command.arg(flag).arg(value.to_string());
            }
        }
        let output = command.output()?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let said = stderr.lines().last().unwrap_or("no message").to_owned();
            return Ok(Err(format!("child_failed: {said}")));
        }
        Ok(Report::parse(&String::from_utf8_lossy(&output.stdout))
            .map_err(|e| format!("child_failed: {e}")))
    }

    /// Write the rows of a run that started: kept, or excluded for what the child said.
    fn record(
        &mut self,
        mut row: RunRow,
        outcome: Result<Report, String>,
        key: &(String, u32, u32),
    ) -> io::Result<()> {
        let report = match outcome {
            Ok(report) => report,
            Err(reason) => {
                eprintln!("rdm-bench: {} {}: {reason}", row.path, row.run_id);
                self.failures += 1;
                return self.exclude(row, &reason);
            }
        };
        if let Some(message) = &report.unsupported {
            let reason = unsupported_reason(message);
            self.refused.insert(key.clone(), reason.clone());
            return self.exclude(row, &reason);
        }
        if report.signature_ok != Some(true) {
            eprintln!(
                "rdm-bench: {} {}: the system-call signature differs ({})",
                row.path, row.run_id, report.signature_diff
            );
            self.failures += 1;
            row.signature_ok = Some(0);
            return self.exclude(row, "signature_mismatch");
        }
        row.warmup = report.warmup;
        row.k = u32::try_from(report.k).map_err(io::Error::other)?;
        row.signature_ok = Some(1);
        row.median_ns = report.median_ns;
        row.p95_ns = report.p95_ns;
        row.wall_ns = Some(to_f64(report.wall_ns));
        row.page_faults = report.page_faults;
        if !report.seconds.is_empty() {
            // The window as measured by the cell, less the warm-up seconds: not its nominal length.
            let window_ns = to_f64(report.wall_ns);
            let reads = report.reads_completed();
            row.reads_completed = Some(reads);
            row.window_ns = Some(window_ns);
            row.reads_per_s = Some(to_f64(reads) / (window_ns / 1e9));
        }
        let stages = report.stage_rows(&row.run_id);
        let throughput = report.throughput_rows(&row.run_id);
        self.out.append(&row, &stages, &throughput)
    }
}

fn to_f64(n: u64) -> f64 {
    // CAST: u64 -> f64; a time or a count loses precision only past 2^53.
    n as f64
}

/// Check what a matrix was asked for, and the cells it will run.
fn selected(args: &MatrixArgs) -> io::Result<Vec<Expected>> {
    let invalid = |what: String| io::Error::new(io::ErrorKind::InvalidInput, what);
    if !HOSTS.contains(&args.host.as_str()) {
        return Err(invalid(format!("--host must be one of {HOSTS:?}")));
    }
    if !ORIGINS.contains(&args.origin.as_str()) {
        return Err(invalid(format!("--origin must be one of {ORIGINS:?}")));
    }
    let names: Vec<&str> = registry().iter().map(|c| c.name()).collect();
    for (name, reason) in &args.skips {
        if !names.contains(&name.as_str()) {
            return Err(invalid(format!("--skip {name}: no cell has that name")));
        }
        if reason.trim().is_empty() {
            return Err(invalid(format!("--skip {name} needs a --reason")));
        }
    }
    let grid = match &args.grid {
        Some(path) => std::fs::read_to_string(path)?,
        None => EXPECTED.to_owned(),
    };
    let rows: Vec<Expected> = parse_expected(&grid)?
        .into_iter()
        .filter(|r| r.host == args.host && r.build_profile == build_profile())
        .filter(|r| args.cell.as_deref().is_none_or(|f| r.path.contains(f)))
        .filter(|r| args.nodes == 0 || r.nodes == args.nodes)
        .filter(|r| args.history == 0 || r.history == args.history)
        .collect();
    if rows.is_empty() {
        return Err(invalid(format!(
            "no cell of {} on the {} build matches the filters",
            args.host,
            build_profile()
        )));
    }
    Ok(rows)
}

/// Run every selected cell of the grid, gated and in randomized order, and write the three CSVs to
/// `args.out`.
///
/// Every row of the host's grid is run `args.runs` times in one shuffled order (seeded by the
/// host and recorded as `order_index`); each run waits for the gate, copies the master, and runs in
/// a child process. A run that is not measured is an excluded row with its reason. Masters are made
/// first, once, so that no generation falls between two measurements.
///
/// # Errors
///
/// Returns the error of a bad flag, of generating a master, of a copy, or of writing a file. A
/// child that failed, or whose signature did not hold, is a row and then an error at the end: the
/// matrix finishes what it can, and does not call that a success.
pub fn run_matrix(args: &MatrixArgs) -> io::Result<()> {
    let rows = selected(args)?;
    let facts = Facts::probe(&args.host);
    if args.origin == "real" {
        // A real row that cannot say what built it or what ran it is worth nothing to the analysis.
        for (name, value) in [("harness_sha", &facts.harness_sha), ("rustc", &facts.rustc)] {
            if value == "unknown" {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!(
                        "--origin real needs a known {name}: set RDM_BENCH_SHA and RDM_BENCH_RUSTC, or run from the repository"
                    ),
                ));
            }
        }
    }
    if !args.ignore_builders {
        refuse_if_builders()?;
    }
    let mut jobs: Vec<Job> = Vec::new();
    for (session, planned) in (0u32..).zip(session_plan(&rows, args.runs, &args.host)) {
        for (pos, row) in (0u32..).zip(planned.cells) {
            jobs.push(Job { row, session, pos });
        }
    }

    let mut masters = Masters::new();
    for job in &jobs {
        let skipped = args.skips.iter().any(|(name, _)| *name == job.row.path);
        let key = (job.row.nodes, job.row.history);
        if skipped || masters.contains_key(&key) {
            continue;
        }
        let spec = Spec {
            nodes: key.0,
            history: key.1,
            seed: SEED,
        };
        eprintln!(
            "rdm-bench: master of {} nodes, history {}",
            spec.nodes, spec.history
        );
        let (path, meta) = generate_master(&spec)?;
        // The master is where the key says it is, or the generator's two answers have drifted.
        if path != master_path(&spec) {
            return Err(io::Error::other(format!(
                "the master of {key:?} is at {}, not at {}",
                path.display(),
                master_path(&spec).display()
            )));
        }
        masters.insert(key, (path, meta));
    }

    let mut matrix = Matrix {
        args,
        facts,
        masters,
        out: Outputs::create(&args.out)?,
        refused: BTreeMap::new(),
        failures: 0,
    };
    for (order, job) in (0u32..).zip(&jobs) {
        matrix.run_job(job, order)?;
    }
    println!(
        "jobs={} host={} build_profile={} failures={}",
        jobs.len(),
        args.host,
        build_profile(),
        matrix.failures
    );
    if matrix.failures > 0 {
        return Err(io::Error::other(format!(
            "{} runs failed or broke their signature: see the excluded rows",
            matrix.failures
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_grid_has_its_cells_per_host_and_build() {
        // The role grid of `budget.py --emit-grid` for the three machines, and the CI runners' rows
        // as they were, each with `role` ci and `runs` 10 until `run_ci` decides its n.
        let expected = |host: &str| match host {
            "mac" => 126,
            "dlb2" => 128,
            "bicmsi" => 82,
            "ubuntu" => 188,
            _ => 186,
        };
        let rows = parse_expected(EXPECTED).expect("cells_expected.csv parses");
        for host in HOSTS {
            let n = rows.iter().filter(|r| r.host == host).count();
            assert_eq!(n, expected(host), "{host}");
        }
        for row in &rows {
            assert!(row.runs > 0 && !row.role.is_empty(), "{row:?}");
            let ci = !is_lab(&row.host);
            assert_eq!(row.role == "ci", ci, "{row:?}");
            let n = match row.role.as_str() {
                "battery" | "control" | "ci" => (row.runs == 10) || row.role == "control",
                _ => row.runs == 3,
            };
            assert!(n, "the role's n: {row:?}");
        }
    }

    #[test]
    fn the_runs_of_a_cell_are_the_roles_unless_overridden() {
        let row = |runs| Expected {
            host: "mac".to_owned(),
            nodes: 160,
            history: 1,
            path: "tree_rev".to_owned(),
            build_profile: "off".to_owned(),
            role: "P1".to_owned(),
            runs,
        };
        assert_eq!(runs_of(&row(3), 0), 3, "a probe's n");
        assert_eq!(runs_of(&row(10), 0), 10, "a battery cell's n");
        assert_eq!(runs_of(&row(3), 7), 7, "--runs replaces it");
        assert_eq!(
            runs_of(&row(0), 0),
            DEFAULT_RUNS,
            "a grid with no runs column"
        );
    }

    /// A canned Windows listing (what `scan_windows` asks PowerShell for), so the Windows refusal is
    /// checked on every host: names with `.exe` and any case, a command line with commas, a null one.
    #[test]
    fn a_windows_listing_names_our_builders_and_load_is_no_reason_to_refuse() {
        let listing = "4,0,System,\n\
            900,4,Cargo.EXE,cargo test -p rdm-bench\n\
            901,900,rdm-bench.exe,rdm-bench.exe matrix --host bicmsi\n\
            902,901,rdm-bench.exe,rdm-bench.exe cell --cell cold_open\n\
            7001,4,CARGO.exe,cargo build\n\
            7002,7001,rustc.exe,rustc --crate-name a,b\n\
            7003,4,rdm-bench.exe,\"C:\\b\\rdm-bench.exe\" generate --nodes 16000\n\
            7004,4,rdm-bench.exe,rdm-bench.exe cell --cell cold_open\n\
            7005,4,cargo-watch.exe,\n\
            garbage line\n";
        let procs = builders::parse_windows(listing);
        assert_eq!(procs.len(), 9, "the garbage line is skipped");
        assert_eq!(
            builders::builders_among(&procs, 901),
            vec![7001, 7002, 7003]
        );
        let refused = builders::refuse_if_builders(&procs, 901, Some(10.0)).expect_err("builders");
        assert!(refused.contains("7001"), "{refused}");
        let quiet = &procs[..3];
        let started =
            builders::refuse_if_builders(quiet, 901, Some(10.0)).expect("load 10 is fine");
        assert_eq!(started.load_avg_1m, Some(10.0), "the load is recorded");
    }

    #[test]
    fn splitmix64_matches_its_published_vectors() {
        let mut rng = SplitMix64(0);
        assert_eq!(rng.next(), 0xE220_A839_7B1D_CDAF);
        assert_eq!(rng.next(), 0x6E78_9E6A_A1B9_65F4);
    }

    #[test]
    fn a_shuffle_is_a_permutation_that_repeats_for_a_seed_and_differs_by_host() {
        let ordered: Vec<u32> = (0..200).collect();
        let (mut a, mut b, mut c) = (ordered.clone(), ordered.clone(), ordered.clone());
        shuffle(&mut a, order_seed("mac"));
        shuffle(&mut b, order_seed("mac"));
        shuffle(&mut c, order_seed("dlb2"));
        assert_eq!(a, b, "the same seed gives the same order");
        assert_ne!(a, c, "another host has an order of its own");
        assert_ne!(a, ordered, "the order is shuffled");
        let mut sorted = a;
        sorted.sort_unstable();
        assert_eq!(sorted, ordered, "a shuffle keeps every element once");
    }

    #[test]
    fn an_unsupported_cell_keeps_its_reason_and_memory_keeps_its_word() {
        assert_eq!(unsupported_reason("memory: 9 MB"), "memory: 9 MB");
        assert_eq!(
            unsupported_reason("needs serde_json"),
            "unsupported: needs serde_json"
        );
    }
}
