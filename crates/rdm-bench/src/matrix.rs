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
    READ_SETTING, Report, RunRow, StageRow, ThroughputRow, WriteRow, append_runs, append_stages,
    append_throughput, append_writes, write_runs, write_stages, write_throughput, write_writes,
};
use crate::generator::{
    Fnv1a, Meta, Spec, bench_home, generate_master, make_writable, master_path,
};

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

/// The grids of the write path, by name (`--cells NAME` in place of a file): written by
/// `budget.py --emit-grid --grid NAME`, which owns their composition and prices them. The three dataset
/// versions run one grid: three names for one file, until a leaf makes them differ.
/// Probe P1's grid (`study/grids/write_path_probe_p1.csv`) is a record of what ran and is not embedded:
/// its one-writer cell was retired with the probe, so no harness registers it any more.
const NAMED_GRIDS: [(&str, &str); 5] = [
    (
        "write_leaf_probe",
        include_str!("../study/grids/write_leaf_probe.csv"),
    ),
    (
        "write_path_baseline",
        include_str!("../study/grids/write_path.csv"),
    ),
    (
        "write_path_after_a",
        include_str!("../study/grids/write_path.csv"),
    ),
    (
        "write_path_after_b",
        include_str!("../study/grids/write_path.csv"),
    ),
    (
        "write_path_concurrency",
        include_str!("../study/grids/write_path_concurrency.csv"),
    ),
];

/// The cells a grid declares skipped, each with the reason in its `skip_reason` column: merged into
/// `--skip`, so every run of the grid writes the same excluded rows for them.
fn declared_skips(grid: &str) -> Vec<(String, String)> {
    let mut lines = grid.lines();
    let header: Vec<&str> = lines.next().unwrap_or("").split(',').collect();
    let (Some(path), Some(reason)) = (
        header.iter().position(|c| *c == "path"),
        header.iter().position(|c| *c == "skip_reason"),
    ) else {
        return Vec::new();
    };
    let mut skips: Vec<(String, String)> = Vec::new();
    for line in lines {
        let cells: Vec<&str> = line.split(',').collect();
        if let (Some(p), Some(r)) = (cells.get(path), cells.get(reason))
            && !r.is_empty()
            && !skips.iter().any(|(name, _)| name == p)
        {
            skips.push(((*p).to_owned(), (*r).to_owned()));
        }
    }
    skips
}

/// The text of a grid: a named grid of the write path, else the file at the path.
fn grid_text(grid: &Path) -> io::Result<String> {
    let named = grid
        .to_str()
        .and_then(|g| NAMED_GRIDS.iter().find(|(name, _)| *name == g));
    match named {
        Some((_, text)) => Ok((*text).to_owned()),
        None => std::fs::read_to_string(grid),
    }
}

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
    /// The binary built with `--features mimalloc` that runs `ceiling_decode_value_mimalloc`; without
    /// it that cell is an excluded row with the reason `allocator`.
    pub bin_mimalloc: Option<PathBuf>,
    /// The budget of the projection, in hours; the host's own when `None`.
    pub max_hours: Option<f64>,
    /// Run although the projection is above the budget.
    pub accept_projection: bool,
    /// A `cost_table.csv` of one's own, in place of the embedded one: the tests of the refusal.
    pub cost_table: Option<PathBuf>,
    /// Start although another `cargo`, `rustc` or `rdm-bench generate` runs: for the tests of the matrix
    /// itself, which cannot know what else the machine builds. A real run never sets it.
    pub ignore_builders: bool,
    /// Passed to every child: iterations discarded.
    pub warmup: Option<u32>,
    /// Passed to every child: iterations summarised.
    pub k: Option<u32>,
    /// Passed to every child: seconds of a window.
    pub window_s: Option<u32>,
    /// Run only the rows of a named group of the grid (`drift_control`); every row when `None`.
    pub group: Option<String>,
}

/// The group of the grid that shows the build did not drift from the baseline: the cells of 1 600
/// nodes (`drift_control` of `cells_expected.csv`).
pub const DRIFT_CONTROL: &str = "drift_control";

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
    /// Whether the row is of the `drift_control` group; false in a grid that has no such column.
    pub drift_control: bool,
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
    let drift = optional("drift_control");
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
            drift_control: drift.map_or(Ok(false), |i| at(i).map(|v| v == "1"))?,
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

/// The draw of one item: SplitMix64 seeded with the study's `seed` mixed with a hash of the item's own
/// `key`. It depends on that item and on the seed, and on nothing else in the list.
fn draw(seed: u64, key: &str) -> u64 {
    let mut hash = Fnv1a::new();
    hash.write(key.as_bytes());
    SplitMix64(seed ^ hash.finish()).next()
}

/// Order `items` by their draws (the key breaks a tie). Because each position comes from the item's own
/// draw, a list with some items filtered out keeps the relative order of the rest, which a shuffle of
/// a shorter list does not.
fn order_by_draw<T>(items: &mut [T], seed: u64, key: impl Fn(&T) -> String) {
    items.sort_by_cached_key(|item| {
        let key = key(item);
        (draw(seed, &key), key)
    });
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
    let mut files = Vec::new();
    plan_copy(from, to, &mut files)?;
    for (src, dst) in &files {
        copy_file(src, dst).map_err(|e| with_path(e, src))?;
    }
    Ok(COPY_METHOD)
}

// ---------------------------------------------------------------------------------------------
// The working copy: made once per master, restored after a writing cell, checked by a manifest

/// What the checkpoint compares of one path: its size and its modification time to the nanosecond
/// (a directory: its presence only, since directory mtimes are not restored and the engine never
/// reads them).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub size: u64,
    pub mtime_ns: u128,
    pub dir: bool,
}

/// Every path under a campaign, relative and `/`-separated, with its [`Entry`].
pub type Manifest = BTreeMap<String, Entry>;

/// The modification time of a file as nanoseconds since the epoch.
fn mtime_ns(meta: &std::fs::Metadata) -> io::Result<u128> {
    let since = meta
        .modified()?
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(io::Error::other)?;
    Ok(since.as_nanos())
}

/// Walk `root` and record every path: one `stat` of each file, one listing of each directory.
///
/// # Errors
///
/// The error of the first entry that cannot be listed or read.
pub fn manifest(root: &Path) -> io::Result<Manifest> {
    let mut out = Manifest::new();
    walk(root, "", &mut out)?;
    Ok(out)
}

fn walk(dir: &Path, rel: &str, out: &mut Manifest) -> io::Result<()> {
    for entry in std::fs::read_dir(dir).map_err(|e| with_path(e, dir))? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = if rel.is_empty() {
            name
        } else {
            format!("{rel}/{name}")
        };
        let meta = entry.metadata()?;
        if meta.is_dir() {
            out.insert(
                path.clone(),
                Entry {
                    size: 0,
                    mtime_ns: 0,
                    dir: true,
                },
            );
            walk(&entry.path(), &path, out)?;
        } else {
            out.insert(
                path,
                Entry {
                    size: meta.len(),
                    mtime_ns: mtime_ns(&meta)?,
                    dir: false,
                },
            );
        }
    }
    Ok(())
}

/// The first `limit` differences between two manifests, as text: a path in one only, or an entry that
/// differs. Empty when they are equal.
#[must_use]
pub fn manifest_diff(want: &Manifest, got: &Manifest, limit: usize) -> Vec<String> {
    let mut diffs = Vec::new();
    for (path, entry) in want {
        match got.get(path) {
            None => diffs.push(format!("missing: {path}")),
            Some(other) if other != entry => diffs.push(format!(
                "differs: {path} (size {} mtime {} against size {} mtime {})",
                entry.size, entry.mtime_ns, other.size, other.mtime_ns
            )),
            Some(_) => {}
        }
    }
    for path in got.keys().filter(|p| !want.contains_key(*p)) {
        diffs.push(format!("extra: {path}"));
    }
    diffs.truncate(limit);
    diffs
}

/// How much older than the host clock every file of a shipped master must be, in seconds: the engine
/// reads again any file younger than its racily-clean window (2 s), and a clock that disagrees with
/// the one that stamped the master by up to a minute must not make one of them racy.
pub const MIN_AGE_S: u64 = 60;

/// Refuse a master with a file younger than [`MIN_AGE_S`] before `now` (or stamped in its future),
/// naming the youngest.
///
/// # Errors
///
/// The refusal, with the path and its age.
pub fn preflight_mtimes(
    manifest: &Manifest,
    now: std::time::SystemTime,
    min_age_s: u64,
) -> Result<(), String> {
    let now_ns = now
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| format!("the host clock is before 1970: {e}"))?
        .as_nanos();
    let limit = now_ns.saturating_sub(u128::from(min_age_s) * 1_000_000_000);
    let youngest = manifest
        .iter()
        .filter(|(_, e)| !e.dir)
        .max_by_key(|(_, e)| e.mtime_ns);
    match youngest {
        Some((path, entry)) if entry.mtime_ns > limit => {
            let age_s = (now_ns as f64 - entry.mtime_ns as f64) / 1e9;
            Err(format!(
                "{path} is {age_s:.1} s old, under the {min_age_s} s a shipped master must be older than the host clock: \
                 a clock that disagrees with the one that stamped the master would make it racy"
            ))
        }
        _ => Ok(()),
    }
}

/// Copy one file, keeping its mtime to the nanosecond: a new file with the default (writable)
/// permissions, written, and stamped before it is closed.
fn copy_file(from: &Path, to: &Path) -> io::Result<()> {
    let bytes = std::fs::read(from)?;
    let mut file = File::create(to)?;
    file.write_all(&bytes)?;
    file.set_modified(std::fs::metadata(from)?.modified()?)
}

/// Make the directories of `from` under `to` and list every file to copy.
fn plan_copy(from: &Path, to: &Path, files: &mut Vec<(PathBuf, PathBuf)>) -> io::Result<()> {
    std::fs::create_dir(to).map_err(|e| with_path(e, to))?;
    for entry in std::fs::read_dir(from).map_err(|e| with_path(e, from))? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            plan_copy(&entry.path(), &target, files)?;
        } else {
            files.push((entry.path(), target));
        }
    }
    Ok(())
}

/// Workers of the threaded copy: one thread costs 5.8 ms a file on bic-msi and eight 0.39 ms (R03
/// Appendix D).
const COPY_THREADS: usize = 8;

/// The copy of a master where no `clonefile` is offered: every directory made first, then the files
/// copied by [`COPY_THREADS`] workers, each stamped with the master's mtime.
///
/// # Errors
///
/// The error of the first file that cannot be copied; `AlreadyExists` when `to` exists.
pub fn copy_threaded(from: &Path, to: &Path) -> io::Result<()> {
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut files = Vec::new();
    plan_copy(from, to, &mut files)?;
    let next = std::sync::atomic::AtomicUsize::new(0);
    let workers = std::thread::available_parallelism()
        .map_or(1, std::num::NonZero::get)
        .min(COPY_THREADS);
    let results: Vec<io::Result<()>> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                scope.spawn(|| -> io::Result<()> {
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some((src, dst)) = files.get(i) else {
                            return Ok(());
                        };
                        copy_file(src, dst).map_err(|e| with_path(e, src))?;
                    }
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| {
                h.join()
                    .unwrap_or_else(|_| Err(io::Error::other("a copy worker panicked")))
            })
            .collect()
    });
    results.into_iter().collect()
}

/// `copy_method` of a working copy made by `clonefile(2)` of the directory.
pub const COPY_CLONEFILE: &str = "clonefile";
/// `copy_method` of a working copy made by [`copy_threaded`].
pub const COPY_THREADED: &str = "copy_set_modified";

/// The file `unpack` leaves beside a master it put on this host: the master was stamped by another
/// clock, so the matrix holds it to the clock-skew preflight.
#[must_use]
pub fn shipped_marker(master: &Path) -> PathBuf {
    master.with_file_name(format!(
        "{}.shipped",
        master.file_name().unwrap_or_default().to_string_lossy()
    ))
}

/// Where the working copy of the master at `master` lives: beside the masters, under `work/`.
#[must_use]
pub fn work_path(master: &Path) -> PathBuf {
    let home = master
        .parent()
        .and_then(Path::parent)
        .map_or_else(bench_home, Path::to_path_buf);
    home.join("work")
        .join(master.file_name().unwrap_or_default())
}

/// Make the working copy of `master` at `work`, which must not exist, and hold it to the master's
/// manifest: `clonefile` of the directory and `chmod -R u+w` on the Mac, the threaded copy elsewhere
/// or when the clone does not keep a nanosecond. Returns the `copy_method`.
///
/// # Errors
///
/// The error of the copy, or the first differences when even the threaded copy is not the master.
pub fn make_working_copy(master: &Path, work: &Path, want: &Manifest) -> io::Result<&'static str> {
    if let Some(parent) = work.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if host::clonefile(master, work).is_ok() {
        make_writable(work)?;
        if manifest(work)? == *want {
            return Ok(COPY_CLONEFILE);
        }
        // A clone that lost a mtime or a path is not the master: give it back and copy instead.
        make_writable(work)?;
        std::fs::remove_dir_all(work)?;
    }
    copy_threaded(master, work)?;
    let got = manifest(work)?;
    let diffs = manifest_diff(want, &got, 5);
    if diffs.is_empty() {
        Ok(COPY_THREADED)
    } else {
        Err(io::Error::other(format!(
            "the working copy {} is not the master: {}",
            work.display(),
            diffs.join("; ")
        )))
    }
}

/// Give the working copy back to the master's bytes, from the paths the journal says were touched:
/// remove `.rdm/`; for every touched path the master has as a file, copy the master's bytes over it
/// and stamp the master's mtime; for every other touched path, remove what the run created. Returns
/// the number of paths looked at. Directory mtimes are not restored.
///
/// # Errors
///
/// The error of the first path that cannot be restored.
pub fn restore(master: &Path, copy: &Path, touched: &[PathBuf]) -> io::Result<usize> {
    match std::fs::remove_dir_all(copy.join(".rdm")) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(with_path(e, &copy.join(".rdm"))),
    }
    let mut rels: Vec<&Path> = Vec::new();
    for path in touched {
        // A journaled path outside the copy is a defect of the journal, and restoring around it would
        // leave the run's change in place unseen.
        let rel = path.strip_prefix(copy).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "the journal holds {}, which is outside the working copy {}",
                    path.display(),
                    copy.display()
                ),
            )
        })?;
        if !rel.starts_with(".rdm") {
            rels.push(rel);
        }
    }
    rels.sort_unstable();
    rels.dedup();
    for rel in &rels {
        let (from, to) = (master.join(rel), copy.join(rel));
        if from.is_file() {
            if let Some(parent) = to.parent() {
                std::fs::create_dir_all(parent)?;
            }
            copy_file(&from, &to).map_err(|e| with_path(e, &to))?;
        } else if from.is_dir() {
            // A directory the master has: the run made nothing of it to give back.
        } else {
            match std::fs::symlink_metadata(&to) {
                Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(&to)?,
                Ok(_) => std::fs::remove_file(&to)?,
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(with_path(e, &to)),
            }
        }
    }
    Ok(rels.len())
}

/// Bring the working copy back to the master from the master itself, for a cell whose journal
/// cannot be trusted (a writer process died without saying what it changed): walk both trees, and
/// give back, with [`restore`], every path that is not the master's. Returns the number of paths
/// given back. It is made for a failure only: its cost is the size of the campaign.
///
/// # Errors
///
/// The error of walking either tree or of the restore.
pub fn resync(master: &Path, copy: &Path) -> io::Result<usize> {
    let (want, got) = (manifest(master)?, manifest(copy)?);
    let mut paths: std::collections::BTreeSet<&String> = std::collections::BTreeSet::new();
    paths.extend(
        want.iter()
            .filter(|(p, e)| got.get(*p) != Some(*e))
            .map(|(p, _)| p),
    );
    paths.extend(got.keys().filter(|p| !want.contains_key(*p)));
    let touched: Vec<PathBuf> = paths.iter().map(|p| copy.join(p)).collect();
    restore(master, copy, &touched)?;
    Ok(touched.len())
}

/// The paths a journal file holds, one a line.
///
/// # Errors
///
/// The error of reading the file; a journal that does not exist is empty.
pub fn read_journal(file: &Path) -> io::Result<Vec<PathBuf>> {
    match std::fs::read_to_string(file) {
        Ok(text) => Ok(text.lines().map(PathBuf::from).collect()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}

/// What the host says about this process and itself: the only `unsafe` of the crate, in one module.
pub mod host {
    /// `clonefile(2)` of a directory tree: a copy-on-write copy that keeps every mtime. The Mac only;
    /// elsewhere it says `Unsupported` and the caller copies.
    ///
    /// # Errors
    ///
    /// The error of the call, or `Unsupported`.
    #[cfg(target_os = "macos")]
    pub fn clonefile(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
        use std::os::unix::ffi::OsStrExt;
        let cstr = |p: &std::path::Path| {
            std::ffi::CString::new(p.as_os_str().as_bytes())
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e))
        };
        let (src, dst) = (cstr(from)?, cstr(to)?);
        // SAFETY: both pointers are NUL-terminated C strings that live through the call, and
        // `clonefile` reads them and nothing else; flags 0 asks for the default clone.
        let status = unsafe { libc::clonefile(src.as_ptr(), dst.as_ptr(), 0) };
        if status == 0 {
            Ok(())
        } else {
            Err(std::io::Error::last_os_error())
        }
    }

    /// No `clonefile` outside the Mac: the caller copies.
    ///
    /// # Errors
    ///
    /// Always `Unsupported`.
    #[cfg(not(target_os = "macos"))]
    pub fn clonefile(_: &std::path::Path, _: &std::path::Path) -> std::io::Result<()> {
        Err(std::io::Error::from(std::io::ErrorKind::Unsupported))
    }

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

    /// The memory available to a new process now, in bytes: what the system can hand out without
    /// taking it from another process (Linux `MemAvailable`; on the Mac, free and inactive pages).
    #[cfg(target_os = "linux")]
    #[must_use]
    pub fn available_memory_bytes() -> Option<u64> {
        let text = std::fs::read_to_string("/proc/meminfo").ok()?;
        let line = text.lines().find(|l| l.starts_with("MemAvailable:"))?;
        let kib: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
        kib.checked_mul(1024)
    }

    /// See the Linux one.
    #[cfg(target_os = "macos")]
    #[must_use]
    pub fn available_memory_bytes() -> Option<u64> {
        let mut stats = std::mem::MaybeUninit::<libc::vm_statistics64>::zeroed();
        let mut count = libc::HOST_VM_INFO64_COUNT;
        // `mach_host_self` is deprecated in `libc` in favour of the `mach2` crate, which would be a new
        // dependency for one call; the function itself is stable.
        // SAFETY: the call takes no argument and returns this process's own host port.
        #[allow(deprecated)]
        let host = unsafe { libc::mach_host_self() };
        // SAFETY: `host_statistics64` writes at most `count` integers into `stats`, which holds a
        // whole `vm_statistics64`; `count` is that struct's size in integers and the host port is
        // this process's own.
        let status = unsafe {
            libc::host_statistics64(
                host,
                libc::HOST_VM_INFO64,
                stats.as_mut_ptr().cast(),
                &mut count,
            )
        };
        // SAFETY: the struct was zeroed, and on success (0) the call filled it.
        let stats = (status == 0).then(|| unsafe { stats.assume_init() })?;
        // SAFETY: `sysconf` reads a system constant and takes no pointer.
        let size = u64::try_from(unsafe { libc::sysconf(libc::_SC_PAGESIZE) }).ok()?;
        u64::from(stats.free_count)
            .checked_add(u64::from(stats.inactive_count))?
            .checked_mul(size)
    }

    /// Not read on the other Unix systems: no memory check.
    #[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]
    #[must_use]
    pub fn available_memory_bytes() -> Option<u64> {
        None
    }

    /// The memory available: not read on Windows (finding B1), so no memory check.
    #[cfg(windows)]
    #[must_use]
    pub fn available_memory_bytes() -> Option<u64> {
        None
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
// The projection: what the matrix will cost, printed before the first run and held to a budget

/// The per-run cost of every cell of the three machines, from the pilot (`budget.py --emit`): data, not
/// a model in Rust. The CI runners have no rows.
const COST_TABLE: &str = include_str!("../study/cost_table.csv");

/// What the table is called in the projection line.
const MODEL_NOTE: &str = "model of 2026-12-07 pilot";

/// One row of `cost_table.csv`.
#[derive(Clone, Debug, PartialEq)]
pub struct CostRow {
    pub host: String,
    pub build: String,
    pub path: String,
    pub nodes: u32,
    pub history: u32,
    /// Seconds of one run of the cell, setup included.
    pub per_run_s: f64,
    /// How the row was priced: `M` measured, `I` interpolated, `A` and `E` extrapolated.
    pub label: String,
}

/// Parse the text of `cost_table.csv`.
///
/// # Errors
///
/// `InvalidData` for a missing column or a number that is not one.
pub fn parse_cost_table(text: &str) -> io::Result<Vec<CostRow>> {
    let bad = |what: String| io::Error::new(io::ErrorKind::InvalidData, what);
    let mut lines = text.lines();
    let header: Vec<&str> = lines.next().unwrap_or("").split(',').collect();
    let column = |name: &str| {
        header
            .iter()
            .position(|c| *c == name)
            .ok_or_else(|| bad(format!("cost_table.csv has no {name} column")))
    };
    let (host, build, path, nodes, history, per_run, label) = (
        column("host")?,
        column("build_profile")?,
        column("path")?,
        column("nodes")?,
        column("history")?,
        column("per_run_s")?,
        column("label")?,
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
        rows.push(CostRow {
            host: at(host)?.to_owned(),
            build: at(build)?.to_owned(),
            path: at(path)?.to_owned(),
            nodes: at(nodes)?
                .parse()
                .map_err(|e| bad(format!("{line:?}: {e}")))?,
            history: at(history)?
                .parse()
                .map_err(|e| bad(format!("{line:?}: {e}")))?,
            per_run_s: at(per_run)?
                .parse()
                .map_err(|e| bad(format!("{line:?}: {e}")))?,
            label: at(label)?.to_owned(),
        });
    }
    Ok(rows)
}

/// What this host measured of itself before the first run: seconds a file costs to walk (the
/// preflight of every master) and to copy (the first working copy made).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rates {
    pub walk_s_per_file: f64,
    pub copy_s_per_file: f64,
}

/// The projected cost of a matrix.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Projection {
    /// Everything, in seconds.
    pub total_s: f64,
    /// The cells' runs, from the table.
    pub table_s: f64,
    /// The working copies still to make.
    pub copy_s: f64,
    /// The checkpoints: every 25 restores of a master's copy, and one at the end.
    pub checkpoint_s: f64,
    pub cells: usize,
    pub runs: u32,
    /// Share of the projected seconds priced by an extrapolation of `E` or `A`, in percent.
    pub e_percent: f64,
    pub a_percent: f64,
    /// The costliest cells: name, nodes, history, runs and seconds.
    pub costliest: Vec<(String, u32, u32, u32, f64)>,
    /// Seconds by family of cell.
    pub by_family: BTreeMap<String, f64>,
    /// Cells of the grid that the table has no row for.
    pub unpriced: Vec<String>,
}

/// The family of a cell by name, as it is named in the report.
fn family_name(path: &str) -> String {
    registry()
        .iter()
        .map(|c| c.def())
        .find(|d| d.name == path)
        .map_or_else(
            || "unknown".to_owned(),
            |d| format!("{:?}", d.family).to_lowercase(),
        )
}

/// What is projected: the grid's rows of one host and build, `--runs`, the file count of each master and
/// the masters whose working copy is still to make.
#[derive(Clone, Copy, Debug)]
pub struct Ask<'a> {
    pub rows: &'a [Expected],
    pub over: u32,
    pub host: &'a str,
    pub build: &'a str,
    pub files: &'a BTreeMap<(u32, u32), u64>,
    pub to_copy: &'a [(u32, u32)],
}

/// Project the matrix of `rows` on `host` and `build`: the sum of `runs x per_run_s` over the table,
/// plus the working copies still to make (`to_copy`, at the measured copy rate) and the checkpoints of
/// every master (`ceil(restores / 25) + 1` walks at the measured walk rate). `None` for a host the table
/// has no row for: no model, and no guess.
#[must_use]
pub fn project(table: &[CostRow], ask: &Ask, rates: &Rates) -> Option<Projection> {
    let Ask {
        rows,
        over,
        host,
        build,
        files,
        to_copy,
    } = *ask;
    let mine: Vec<&CostRow> = table
        .iter()
        .filter(|r| r.host == host && r.build == build)
        .collect();
    if table.iter().all(|r| r.host != host) {
        return None;
    }
    let mut p = Projection::default();
    let mut restores: BTreeMap<(u32, u32), u64> = BTreeMap::new();
    let (mut e_s, mut a_s) = (0f64, 0f64);
    let mut priced: Vec<(String, u32, u32, u32, f64)> = Vec::new();
    for row in rows {
        let runs = runs_of(row, over);
        let hit = mine
            .iter()
            .find(|r| r.path == row.path && r.nodes == row.nodes && r.history == row.history);
        p.cells += 1;
        p.runs += runs;
        let Some(hit) = hit else {
            p.unpriced
                .push(format!("{} {}x{}", row.path, row.nodes, row.history));
            continue;
        };
        let seconds = f64::from(runs) * hit.per_run_s;
        p.table_s += seconds;
        *p.by_family.entry(family_name(&row.path)).or_default() += seconds;
        priced.push((row.path.clone(), row.nodes, row.history, runs, seconds));
        if hit.label.contains('E') {
            e_s += seconds;
        }
        if hit.label.contains('A') {
            a_s += seconds;
        }
        let writes = registry()
            .iter()
            .map(|c| c.def())
            .find(|d| d.name == row.path)
            .is_some_and(|d| !crate::cells::is_pure(d));
        if writes {
            *restores.entry((row.nodes, row.history)).or_default() += u64::from(runs);
        }
    }
    for (key, n) in files {
        let walks = n_walks(restores.get(key).copied().unwrap_or(0));
        // CAST: u64 -> f64; a file count is far below 2^53.
        p.checkpoint_s += walks * rates.walk_s_per_file * (*n as f64);
        if to_copy.contains(key) {
            p.copy_s += rates.copy_s_per_file * (*n as f64);
        }
    }
    p.total_s = p.table_s + p.copy_s + p.checkpoint_s;
    // Shares of the seconds the table prices, not of the cells: an unpriced cell has no seconds.
    let share = |part: f64| {
        if p.table_s > 0.0 {
            100.0 * part / p.table_s
        } else {
            0.0
        }
    };
    p.e_percent = share(e_s);
    p.a_percent = share(a_s);
    priced.sort_by(|x, y| y.4.total_cmp(&x.4));
    priced.truncate(5);
    p.costliest = priced;
    Some(p)
}

/// Walks of one master's working copy: every [`CHECKPOINT_EVERY`] restores and one at the end.
fn n_walks(restores: u64) -> f64 {
    // CAST: u64 -> f64; a restore count is tiny.
    (restores.div_ceil(u64::from(CHECKPOINT_EVERY)) + 1) as f64
}

/// `32m`, `1h05`, `7h16`, `45s`: a duration the way the projection line prints it.
#[must_use]
pub fn fmt_duration(seconds: f64) -> String {
    // CAST: f64 -> u64; a non-negative number of seconds, rounded.
    let s = seconds.max(0.0).round() as u64;
    match (s / 3600, (s % 3600) / 60) {
        (0, 0) => format!("{s}s"),
        (0, m) => format!("{m}m"),
        (h, m) => format!("{h}h{m:02}"),
    }
}

/// The text printed before the first run.
#[must_use]
pub fn projection_text(p: &Projection, rates: &Rates) -> String {
    let mut text = format!(
        "projected {} ({} cells, {} runs; {:.0}% of the seconds from E rows, {:.0}% from A rows; {} cells with no price; {MODEL_NOTE})\n",
        fmt_duration(p.total_s),
        p.cells,
        p.runs,
        p.e_percent,
        p.a_percent,
        p.unpriced.len()
    );
    text.push_str(&format!(
        "  of which working copies {} and checkpoints {} (this host: walk {:.1} us a file, copy {:.1} us a file)\n",
        fmt_duration(p.copy_s),
        fmt_duration(p.checkpoint_s),
        rates.walk_s_per_file * 1e6,
        rates.copy_s_per_file * 1e6
    ));
    for (path, nodes, history, runs, seconds) in &p.costliest {
        text.push_str(&format!(
            "  {path} {nodes}x{history}: {runs} runs, {}\n",
            fmt_duration(*seconds)
        ));
    }
    if !p.unpriced.is_empty() {
        text.push_str(&format!(
            "  {} cells have no row in the table and are not in the figure\n",
            p.unpriced.len()
        ));
    }
    text
}

/// The budget of a host, in hours: 1 on the Mac and dlb2, 7.5 on bic-msi; none on a CI runner.
#[must_use]
pub fn default_max_hours(host: &str) -> Option<f64> {
    match host {
        "mac" | "dlb2" => Some(1.0),
        "bicmsi" => Some(7.5),
        _ => None,
    }
}

/// The share of a grid's cells the table may leave unpriced before a real run is refused, in percent.
pub const UNPRICED_MAX_PERCENT: f64 = 20.0;

/// Refuse a projection above the budget unless it was accepted. A real run (`real`) is also refused
/// when more than [`UNPRICED_MAX_PERCENT`] of its cells have no price: such a figure is small because
/// the table does not know the cells, and says nothing about the budget.
///
/// # Errors
///
/// The refusal, naming both and the flag that accepts it.
pub fn refuse_above(
    p: &Projection,
    max_hours: Option<f64>,
    accept: bool,
    real: bool,
) -> Result<(), String> {
    if accept {
        return Ok(());
    }
    let Some(hours) = max_hours else {
        return Ok(());
    };
    if p.total_s > hours * 3600.0 {
        return Err(format!(
            "projected {} is above the budget of {hours} h: pass --max-hours to change the budget or --accept-projection to run anyway",
            fmt_duration(p.total_s)
        ));
    }
    // CAST: usize -> f64; a cell count is tiny.
    let unpriced = 100.0 * p.unpriced.len() as f64 / p.cells.max(1) as f64;
    if real && unpriced > UNPRICED_MAX_PERCENT {
        return Err(format!(
            "{} of {} cells ({unpriced:.0}%) have no price in the cost table, above {UNPRICED_MAX_PERCENT:.0}%: the projected {} does not bound the run; pass --accept-projection to run anyway",
            p.unpriced.len(),
            p.cells,
            fmt_duration(p.total_s)
        ));
    }
    Ok(())
}

/// The projection beside what happened, by family.
#[must_use]
pub fn projected_vs_actual(p: &Projection, actual: &BTreeMap<String, f64>, wall_s: f64) -> String {
    let mut text = format!(
        "projected {} against actual {} (wall clock, ratio {:.2})\n",
        fmt_duration(p.total_s),
        fmt_duration(wall_s),
        wall_s / p.total_s.max(f64::MIN_POSITIVE)
    );
    for (family, projected) in &p.by_family {
        let got = actual.get(family).copied().unwrap_or(0.0);
        text.push_str(&format!(
            "  {family}: projected {:.1} s, actual {got:.1} s\n",
            projected
        ));
    }
    text
}

// ---------------------------------------------------------------------------------------------
// Shipping a master: pack and unpack

/// The SHA-256 of a file, as lower-case hex, read in blocks.
///
/// # Errors
///
/// The error of reading the file.
pub fn sha256_file(path: &Path) -> io::Result<String> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut file = File::open(path).map_err(|e| with_path(e, path))?;
    let mut hash = Sha256::new();
    let mut block = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut block)?;
        if n == 0 {
            break;
        }
        // INDEX: `n` is at most the block's length, which `read` returned for it.
        hash.update(&block[..n]);
    }
    Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Run the system `tar` and hand back its failure as text.
fn tar(args: &[&std::ffi::OsStr]) -> io::Result<()> {
    // bsdtar on macOS adds AppleDouble `._*` entries for extended attributes unless told not to;
    // the variable is ignored by GNU tar and by Windows.
    let done = Command::new("tar")
        .env("COPYFILE_DISABLE", "1")
        .args(args)
        .output()
        .map_err(|e| {
            io::Error::new(
                e.kind(),
                format!("the system tar did not start ({e}): pack and unpack need one"),
            )
        })?;
    if done.status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "tar failed: {}",
            String::from_utf8_lossy(&done.stderr).trim()
        )))
    }
}

/// Whether the system `tar` is GNU tar (it says so in `--version`; bsdtar says `bsdtar`).
fn tar_is_gnu() -> bool {
    Command::new("tar")
        .arg("--version")
        .output()
        .is_ok_and(|out| String::from_utf8_lossy(&out.stdout).contains("GNU tar"))
}

/// The master `Spec` a master directory is named for: `n<nodes>-h<history>-s<seed>-g<sha>`.
fn spec_of_name(name: &str) -> io::Result<Spec> {
    let bad = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{name} is not a master's name"),
        )
    };
    let mut parts = name.split('-');
    let field =
        |part: Option<&str>, tag: char| -> Option<u64> { part?.strip_prefix(tag)?.parse().ok() };
    let nodes = field(parts.next(), 'n').ok_or_else(bad)?;
    let history = field(parts.next(), 'h').ok_or_else(bad)?;
    let seed = field(parts.next(), 's').ok_or_else(bad)?;
    Ok(Spec {
        nodes: u32::try_from(nodes).map_err(|_| bad())?,
        history: u32::try_from(history).map_err(|_| bad())?,
        seed,
    })
}

/// The master of `spec` that `unpack` put under `home` when it is not the one this generator would
/// make: the name's generator SHA is another host's. It is used as it is, with its own name, once its
/// files hash to the sidecar's `master_hash`; the generator never builds a second one beside it. `None`
/// when the master of this generator exists (it is verified by the generator) or none was shipped.
///
/// # Errors
///
/// A shipped master whose files do not hash to its sidecar.
pub fn shipped_master(home: &Path, spec: &Spec) -> io::Result<Option<(PathBuf, Meta)>> {
    if master_path_here(home, spec).is_dir() {
        return Ok(None);
    }
    let prefix = format!("n{}-h{}-s{}-g", spec.nodes, spec.history, spec.seed);
    let Ok(listing) = std::fs::read_dir(home.join("masters")) else {
        return Ok(None);
    };
    let mut found: Vec<PathBuf> = listing
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.is_dir()
                && p.file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with(&prefix))
                && shipped_marker(p).exists()
        })
        .collect();
    found.sort();
    let Some(master) = found.pop() else {
        return Ok(None);
    };
    let started = std::time::Instant::now();
    let (hash, counts) = hash_directory(&master)?;
    if sidecar_hash(&master).is_some_and(|promised| promised != hash) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{} no longer hashes to its sidecar", master.display()),
        ));
    }
    let name = master
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let meta = Meta {
        spec: *spec,
        nodes: counts[2],
        amendments: counts[0],
        comments: counts[1],
        files: counts.iter().sum(),
        master_hash: hash,
        generator_sha: name.rsplit("-g").next().unwrap_or_default().to_owned(),
        slug: String::from(crate::generator::SLUG),
        elapsed_ns: u64::try_from(started.elapsed().as_nanos()).map_err(io::Error::other)?,
    };
    Ok(Some((master, meta)))
}

/// Where the master of this generator is under `home`.
fn master_path_here(home: &Path, spec: &Spec) -> PathBuf {
    crate::generator::master_path_in(home, spec)
}

/// What `pack` records beside its archive and `unpack` holds the extraction to.
#[derive(Debug, PartialEq, Eq)]
struct PackManifest {
    name: String,
    sha256: String,
    files: u64,
    master_hash: String,
}

impl PackManifest {
    fn text(&self) -> String {
        format!(
            "name={}\narchive_sha256={}\nfiles={}\nmaster_hash={}\n",
            self.name, self.sha256, self.files, self.master_hash
        )
    }

    fn parse(text: &str) -> Option<Self> {
        let get = |key: &str| {
            text.lines()
                .find_map(|l| l.strip_prefix(key)?.strip_prefix('='))
                .map(str::to_owned)
        };
        Some(Self {
            name: get("name")?,
            sha256: get("archive_sha256")?,
            files: get("files")?.parse().ok()?,
            master_hash: get("master_hash")?,
        })
    }
}

fn manifest_file(archive: &Path) -> PathBuf {
    let mut name = archive.as_os_str().to_owned();
    name.push(".manifest");
    PathBuf::from(name)
}

/// The record directories of a campaign, in the order the generator hashes them.
const RECORD_DIRS: [&str; 3] = ["_amendments", "_comments", "nodes"];

/// The `master_hash` of the campaign at `root` from its own bytes: the algorithm of the generator's
/// `hash_tree` (FNV-1a over each record file's relative path, a zero, its length and its bytes, the
/// three record directories in order, the names sorted), so the hash of a master that another
/// generator made is checked without generating anything. Returns the hash and the counts of
/// each record directory (amendments, comments, nodes).
///
/// # Errors
///
/// A record directory that cannot be listed, a name that is not UTF-8, or an entry that is not a file.
pub fn hash_directory(root: &Path) -> io::Result<(String, [u64; 3])> {
    let mut hash = Fnv1a::new();
    let mut counts = [0u64; 3];
    for (dir, count) in RECORD_DIRS.into_iter().zip(counts.iter_mut()) {
        let mut names = Vec::new();
        // A directory that does not exist holds nothing: a fresh campaign has no comments.
        let listing = match std::fs::read_dir(root.join(dir)) {
            Ok(listing) => listing,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(with_path(e, &root.join(dir))),
        };
        for entry in listing {
            let entry = entry?;
            if !entry.file_type()?.is_file() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("{} is not a file", entry.path().display()),
                ));
            }
            names.push(entry.file_name().into_string().map_err(|n| {
                io::Error::new(io::ErrorKind::InvalidData, format!("{n:?} is not UTF-8"))
            })?);
        }
        names.sort();
        for name in names {
            let bytes = std::fs::read(root.join(dir).join(&name))?;
            // BORROW: explicit .as_bytes() to hash the relative path
            hash.write(format!("{dir}/{name}").as_bytes());
            hash.write(&[0]);
            hash.write(
                &u64::try_from(bytes.len())
                    .map_err(io::Error::other)?
                    .to_le_bytes(),
            );
            hash.write(&bytes);
            *count += 1;
        }
    }
    Ok((hash.hex(), counts))
}

/// The `master_hash` a master's sidecar `<name>.hash` promises, when it has one.
fn sidecar_hash(master: &Path) -> Option<String> {
    let mut text = master.as_os_str().to_owned();
    text.push(".hash");
    std::fs::read_to_string(PathBuf::from(text))
        .ok()?
        .lines()
        .find_map(|l| l.strip_prefix("master_hash=").map(str::to_owned))
}

/// The number of files in a tree.
fn count_files(root: &Path) -> io::Result<u64> {
    let walked = manifest(root)?;
    u64::try_from(walked.values().filter(|e| !e.dir).count()).map_err(io::Error::other)
}

/// Pack the master at `master` (a directory of `<home>/masters`) into `out`: the system `tar` in the
/// pax format, which carries mtimes to the nanosecond, and gzip, with the master's sidecar; and
/// `<out>.manifest` with the archive's SHA-256, the file count and the master's `master_hash`, which
/// is recomputed from the files first (G5).
///
/// # Errors
///
/// A master that does not match its sidecar, the system `tar` failing, or an error of reading.
pub fn pack(master: &Path, out: &Path) -> io::Result<String> {
    let name = master
        .file_name()
        .ok_or_else(|| io::Error::other("--master has no name"))?
        .to_string_lossy()
        .into_owned();
    let masters = master
        .parent()
        .ok_or_else(|| io::Error::other("--master has no parent"))?;
    let (hash, _) = hash_directory(master)?;
    match sidecar_hash(master) {
        Some(promised) if promised != hash => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "{} hashes to {hash}, its sidecar says {promised}",
                    master.display()
                ),
            ));
        }
        _ => {}
    }
    let sidecar = format!("{name}.hash");
    tar(&[
        "--format=pax".as_ref(),
        "-czf".as_ref(),
        out.as_os_str(),
        "-C".as_ref(),
        masters.as_os_str(),
        name.as_ref(),
        sidecar.as_ref(),
    ])?;
    let recorded = PackManifest {
        name,
        sha256: sha256_file(out)?,
        files: count_files(master)?,
        master_hash: hash,
    };
    std::fs::write(manifest_file(out), recorded.text())?;
    Ok(format!(
        "archive={} sha256={} files={} master_hash={}",
        out.display(),
        recorded.sha256,
        recorded.files,
        recorded.master_hash
    ))
}

/// Unpack `archive` into `home`: verify its SHA-256 against its manifest, extract it under
/// `<home>/masters`, hold the extraction to the recorded file count and the recorded `master_hash`
/// (`hash_tree`, through the generator's own check of a master against its sidecar), mark the master
/// as shipped, run the clock-skew preflight, and make its working copy. Returns what it measured:
/// the `hash_tree` seconds and files, which is the host's rate for the check, and the copy method.
///
/// # Errors
///
/// A hash, a count or a master that differs, a master that is already there, a master with a file
/// younger than a minute, or the error of the system `tar`.
pub fn unpack(archive: &Path, home: &Path) -> io::Result<String> {
    let bad = |what: String| io::Error::new(io::ErrorKind::InvalidData, what);
    let text = std::fs::read_to_string(manifest_file(archive))
        .map_err(|e| with_path(e, &manifest_file(archive)))?;
    let recorded = PackManifest::parse(&text).ok_or_else(|| {
        bad(format!(
            "{} is not a pack manifest",
            manifest_file(archive).display()
        ))
    })?;
    spec_of_name(&recorded.name)?;
    let sha = sha256_file(archive)?;
    if sha != recorded.sha256 {
        return Err(bad(format!(
            "{} has SHA-256 {sha}, its manifest says {}",
            archive.display(),
            recorded.sha256
        )));
    }
    let masters = home.join("masters");
    let master = masters.join(&recorded.name);
    if master.exists() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("{} is already there", master.display()),
        ));
    }
    // Extracted and verified under a temporary name, renamed into place last: a failed or killed
    // unpack leaves nothing that looks shipped, and can be run again.
    let stage = masters.join(format!(".unpack-{}-{}", recorded.name, std::process::id()));
    std::fs::create_dir_all(&masters)?;
    remove_unpack_leftovers(&masters, &recorded.name)?;
    std::fs::create_dir_all(&stage)?;
    let done = unpack_into(archive, &stage, &recorded, &master).and_then(|(took, files)| {
        rename_retrying(&stage.join(&recorded.name), &master)?;
        // Read-only only once in place: moving a directory to another parent writes to it.
        crate::generator::make_read_only(&master)?;
        let sidecar = format!("{}.hash", recorded.name);
        if stage.join(&sidecar).exists() {
            rename_retrying(&stage.join(&sidecar), &masters.join(&sidecar))?;
        }
        std::fs::write(shipped_marker(&master), "shipped\n")?;
        Ok((took, files))
    });
    let _ = make_writable(&stage).and_then(|()| std::fs::remove_dir_all(&stage));
    let (hash_ns, files) = done?;
    let (want, _) = walk_master(&master)?;
    let (_, took) = build_copy(&master, want)?;
    Ok(format!(
        "master={} files={files} hash_tree_ns={hash_ns} hash_tree_us_per_file={:.2} working_copy_s={took:.2}",
        master.display(),
        // CAST: u64 -> f64; a time in ns and a file count are far below 2^53.
        hash_ns as f64 / 1e3 / files.max(1) as f64
    ))
}

/// Rename `from` to `to`, trying again for a few seconds when the system says "access denied": on
/// Windows a directory that was just extracted cannot be renamed while the virus scanner (or the
/// indexer) still holds one of its files open, and it lets go a moment later.
fn rename_retrying(from: &Path, to: &Path) -> io::Result<()> {
    let mut tries = 0;
    loop {
        match std::fs::rename(from, to) {
            Err(e)
                if cfg!(windows)
                    && e.kind() == io::ErrorKind::PermissionDenied
                    && tries < RENAME_TRIES =>
            {
                tries += 1;
                std::thread::sleep(RENAME_WAIT);
            }
            done => return done.map_err(|e| with_path(e, from)),
        }
    }
}

/// How often and how long [`rename_retrying`] waits: 40 times 250 ms, ten seconds in all.
const RENAME_TRIES: u32 = 40;
const RENAME_WAIT: std::time::Duration = std::time::Duration::from_millis(250);

/// Remove what a killed `unpack` of `name` left under `masters`.
fn remove_unpack_leftovers(masters: &Path, name: &str) -> io::Result<()> {
    let prefix = format!(".unpack-{name}-");
    for entry in std::fs::read_dir(masters)? {
        let entry = entry?;
        if entry.file_name().to_string_lossy().starts_with(&prefix) {
            make_writable(&entry.path())?;
            std::fs::remove_dir_all(entry.path())?;
        }
    }
    Ok(())
}

/// Extract `archive` into `stage` and hold the extraction to the manifest from its own bytes: the
/// file count, the hash of the files (never of a master generated here), the sidecar it carries, and
/// the clock-skew preflight. Returns the hash time in ns and the file count.
fn unpack_into(
    archive: &Path,
    stage: &Path,
    recorded: &PackManifest,
    master: &Path,
) -> io::Result<(u64, u64)> {
    let bad = |what: String| io::Error::new(io::ErrorKind::InvalidData, what);
    // bsdtar lists every directory first, read-only as `generate` left it. GNU tar then restores a
    // directory's mode before its files are in, and cannot create them: it is told to wait. bsdtar
    // rejects that flag, and has no such need.
    let mut args: Vec<&std::ffi::OsStr> = Vec::new();
    if tar_is_gnu() {
        args.push("--delay-directory-restore".as_ref());
    }
    args.extend([
        "-xzf".as_ref(),
        archive.as_os_str(),
        "-C".as_ref(),
        stage.as_os_str(),
    ]);
    tar(&args)?;
    let extracted = stage.join(&recorded.name);
    // The master is read-only; Linux refuses to rename a read-only directory to another parent, so
    // the extraction is writable until it is in place (`unpack` makes it read-only again).
    make_writable(&extracted)?;
    let files = count_files(&extracted)?;
    if files != recorded.files {
        return Err(bad(format!(
            "{} holds {files} files, its manifest says {}",
            master.display(),
            recorded.files
        )));
    }
    let started = std::time::Instant::now();
    let (hash, _) = hash_directory(&extracted)?;
    let took = u64::try_from(started.elapsed().as_nanos()).map_err(io::Error::other)?;
    if hash != recorded.master_hash {
        return Err(bad(format!(
            "{} hashes to {hash}, its manifest says {}",
            master.display(),
            recorded.master_hash
        )));
    }
    if let Some(promised) = sidecar_hash(&extracted)
        && promised != hash
    {
        return Err(bad(format!(
            "{} hashes to {hash}, its sidecar says {promised}",
            master.display()
        )));
    }
    preflight_mtimes(
        &manifest(&extracted)?,
        std::time::SystemTime::now(),
        MIN_AGE_S,
    )
    .map_err(|why| bad(format!("{}: {why}", master.display())))?;
    Ok((took, files))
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
    /// `cold_open`: a process of its own, the open is the measurement.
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
/// are ordered by the host's seed, the cells of each by its own, each by a draw of its own (so a
/// filtered rerun keeps the relative order of what it keeps).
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
    order_by_draw(&mut sessions, order_seed(host), |s| {
        format!("{},{},{},{}", s.master.0, s.master.1, s.run, s.group.name())
    });
    for session in &mut sessions {
        let seed = inner_seed(host, session.master, session.run, session.group);
        order_by_draw(&mut session.cells, seed, |c| c.path.clone());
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

/// The `harness_sha` a binary was built with (`rdm-bench version`), `None` when it says `unknown`.
fn binary_sha(exe: &Path) -> io::Result<Option<String>> {
    let out = Command::new(exe).arg("version").output()?;
    let text = String::from_utf8_lossy(&out.stdout);
    Ok(text
        .lines()
        .find_map(|l| l.strip_prefix("harness_sha="))
        .filter(|v| *v != "unknown")
        .map(str::to_owned))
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

/// What a session child printed, split into one block for each cell it got to: the cells that
/// finished end with `---`; the block of a cell it failed in is the tail, which has no `---`.
fn split_blocks(text: &str) -> Vec<Block> {
    let mut parts: Vec<&str> = text.split("\n---\n").collect();
    let tail = parts.pop().unwrap_or_default();
    let mut blocks: Vec<Block> = parts
        .into_iter()
        .filter(|b| !b.trim().is_empty())
        .map(|b| Block {
            text: b.to_owned(),
            finished: true,
        })
        .collect();
    if !tail.trim().is_empty() && tail.trim() != "---" {
        blocks.push(Block {
            text: tail.to_owned(),
            finished: false,
        });
    }
    blocks
}

/// One cell's block of a child's output.
#[derive(Clone, Debug)]
struct Block {
    text: String,
    /// The cell printed its `---`: it ran to its end.
    finished: bool,
}

/// How many of the `sent` cells the child got to: all of them when it did not fail, else the cells
/// that finished, and the one it was in when it failed, which has a block of its own when it printed
/// anything before it failed and none when it died at once. A child fails only before it prints the
/// `---` of that cell, so a finished block is never the failed one.
fn cells_begun(blocks: &[Block], failed: bool, sent: usize) -> usize {
    if !failed {
        return sent;
    }
    let finished = blocks.iter().filter(|b| b.finished).count();
    (finished + 1).min(sent)
}
/// The id of a run: the matrix, the session and the position in it.
fn run_id_of(matrix: &str, job: &Job) -> String {
    format!("{matrix}-{:05}-{:02}", job.session, job.pos)
}

/// One run as written: its row and the rows of the other two files. Kept in memory as well, so that
/// the rows since a checkpoint that failed can be rewritten as `copy_dirty`.
struct Logged {
    run: RunRow,
    stages: Vec<StageRow>,
    throughput: Vec<ThroughputRow>,
    writes: Vec<WriteRow>,
}

/// The writers of the three CSVs, flushed after every row so that a matrix that dies keeps what it
/// measured.
struct Outputs {
    dir: PathBuf,
    runs: BufWriter<File>,
    stages: BufWriter<File>,
    throughput: BufWriter<File>,
    writes: BufWriter<File>,
    log: Vec<Logged>,
}

impl Outputs {
    fn create(dir: &Path) -> io::Result<Self> {
        std::fs::create_dir_all(dir)?;
        let open = |name: &str| -> io::Result<BufWriter<File>> {
            Ok(BufWriter::new(File::create(dir.join(name))?))
        };
        let mut out = Self {
            dir: dir.to_path_buf(),
            runs: open("runs.csv")?,
            stages: open("stages.csv")?,
            throughput: open("throughput.csv")?,
            writes: open("writes.csv")?,
            log: Vec::new(),
        };
        // Each file starts with its header, which an empty set of rows writes.
        write_runs(&mut out.runs, &[])?;
        write_stages(&mut out.stages, &[])?;
        write_throughput(&mut out.throughput, &[])?;
        write_writes(&mut out.writes, &[])?;
        Ok(out)
    }

    fn append(
        &mut self,
        run: &RunRow,
        stages: &[StageRow],
        throughput: &[ThroughputRow],
        writes: &[WriteRow],
    ) -> io::Result<()> {
        append_runs(&mut self.runs, std::slice::from_ref(run))?;
        append_stages(&mut self.stages, stages)?;
        append_throughput(&mut self.throughput, throughput)?;
        append_writes(&mut self.writes, writes)?;
        self.runs.flush()?;
        self.stages.flush()?;
        self.throughput.flush()?;
        self.writes.flush()?;
        self.log.push(Logged {
            run: run.clone(),
            stages: stages.to_vec(),
            throughput: throughput.to_vec(),
            writes: writes.to_vec(),
        });
        Ok(())
    }

    /// Rewrite the three files with the runs `dirty` excluded as `copy_dirty`: what was measured on a
    /// copy that was not the master is not a measurement.
    fn mark_dirty(&mut self, dirty: &[String]) -> io::Result<()> {
        let mut runs = Vec::new();
        let (mut stages, mut throughput, mut writes) = (Vec::new(), Vec::new(), Vec::new());
        for logged in &mut self.log {
            if dirty.contains(&logged.run.run_id) {
                let run = &mut logged.run;
                run.excluded = 1;
                run.exclusion_reason = Some("copy_dirty".to_owned());
                run.signature_ok = None;
                run.median_ns = None;
                run.p95_ns = None;
                run.wall_ns = None;
                run.reads_completed = None;
                run.window_ns = None;
                run.reads_per_s = None;
                logged.stages.clear();
                logged.throughput.clear();
                logged.writes.clear();
            }
            runs.push(logged.run.clone());
            stages.extend(logged.stages.iter().cloned());
            throughput.extend(logged.throughput.iter().cloned());
            writes.extend(logged.writes.iter().cloned());
        }
        write_runs(
            &mut BufWriter::new(File::create(self.dir.join("runs.csv"))?),
            &runs,
        )?;
        write_stages(
            &mut BufWriter::new(File::create(self.dir.join("stages.csv"))?),
            &stages,
        )?;
        write_throughput(
            &mut BufWriter::new(File::create(self.dir.join("throughput.csv"))?),
            &throughput,
        )?;
        write_writes(
            &mut BufWriter::new(File::create(self.dir.join("writes.csv"))?),
            &writes,
        )
    }
}

/// The master a spec's runs copy, and what its generator counted.
type Masters = HashMap<(u32, u32), (PathBuf, Meta)>;

/// A master's working copy during a matrix: where it is, how it was made, what it must equal, and
/// the runs since it was last checked.
struct Copy {
    work: PathBuf,
    method: &'static str,
    manifest: Manifest,
    /// Restores since the last checkpoint.
    restores: u32,
    /// The runs made on the copy since the last checkpoint that passed.
    since: Vec<String>,
}

/// The working copies of a matrix, by master.
type Copies = HashMap<(u32, u32), Copy>;

/// Restores between two checkpoints of a copy (R03 §4).
pub const CHECKPOINT_EVERY: u32 = 25;

struct Matrix<'a> {
    args: &'a MatrixArgs,
    facts: Facts,
    masters: Masters,
    copies: HashMap<(u32, u32), Copy>,
    out: Outputs,
    /// Cells that said `Unsupported`, or did not fit in memory, at one campaign: the same answer
    /// for their other runs without a copy of the master.
    refused: BTreeMap<(String, u32, u32), String>,
    /// Runs that failed in a way that is a defect, not attrition.
    failures: u32,
    /// Checkpoints made, and seconds they took.
    checkpoints: (u32, f64),
    /// What was printed before the first run, and the seconds each family took (the cells' own).
    projection: Option<Projection>,
    actual: BTreeMap<String, f64>,
    /// The commit baked into the allocator binary, when it says one.
    alloc_sha: Option<String>,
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
            read_setting: READ_SETTING.to_owned(),
            ..RunRow::default()
        }
    }

    /// Write an excluded row: the run was not measured, and says why.
    fn exclude(&mut self, mut row: RunRow, reason: &str) -> io::Result<()> {
        row.excluded = 1;
        row.exclusion_reason = Some(reason.to_owned());
        self.out.append(&row, &[], &[], &[])
    }

    /// The session's cells that are not run at all: a skip, or a cell that already said it cannot run
    /// at this campaign, are rows of their own, written here.
    /// Write the rows of the cells that did not run whose `order_index` is below `before`.
    fn write_excluded(
        &mut self,
        excluded: &mut std::collections::VecDeque<(Job, u32, String)>,
        before: u32,
    ) -> io::Result<()> {
        while excluded
            .front()
            .is_some_and(|(_, order, _)| *order < before)
        {
            let Some((job, order, reason)) = excluded.pop_front() else {
                break;
            };
            let run_id = run_id_of(&self.args.run_id, &job);
            let row = self.base_row(&job, order, &run_id, &Load::default());
            self.exclude(row, &reason)?;
        }
        Ok(())
    }

    fn run_session(&mut self, session: &Session, number: u32, first_order: u32) -> io::Result<()> {
        let args = self.args;
        let mut sent: Vec<(Job, u32)> = Vec::new();
        // Cells that are not run (skipped, refused, no allocator binary): their rows are written at
        // their place in the session's order, among the rows of the cells that ran.
        let mut excluded: std::collections::VecDeque<(Job, u32, String)> = Default::default();
        for (pos, row) in (0u32..).zip(&session.cells) {
            let job = Job {
                row: row.clone(),
                session: number,
                pos,
            };
            let order = first_order + pos;
            let key = (row.path.clone(), row.nodes, row.history);
            if let Some((_, reason)) = args.skips.iter().find(|(name, _)| *name == row.path) {
                excluded.push_back((job, order, reason.clone()));
            } else if let Some(reason) = self.refused.get(&key).cloned() {
                excluded.push_back((job, order, reason));
            } else if session.group == Group::Alloc && args.bin_mimalloc.is_none() {
                excluded.push_back((job, order, "allocator".to_owned()));
            } else {
                sent.push((job, order));
            }
        }
        if sent.is_empty() {
            return self.write_excluded(&mut excluded, u32::MAX);
        }
        let key = session.master;
        // A child that fails does not end the matrix: what it left of the copy is given back from its
        // journal and held to the master's manifest, and the cells it did not reach run again in a
        // child of their own. A copy the manifest does not prove is the master's ends it, as before.
        let mut next = 0;
        while next < sent.len() {
            let todo = &sent[next..];
            let (blocks, failed) = self.child(session, todo)?;
            let upto = cells_begun(&blocks, !failed.is_empty(), todo.len());
            let mut blocks = blocks.into_iter().map(|b| b.text);
            for (job, order) in &todo[..upto] {
                self.write_excluded(&mut excluded, *order)?;
                let run_id = run_id_of(&args.run_id, job);
                let key3 = (job.row.path.clone(), job.row.nodes, job.row.history);
                let block = blocks.next();
                let load = block.as_deref().map_or_else(Load::default, load_of);
                let mut row = self.base_row(job, *order, &run_id, &load);
                if let (Group::Alloc, Some(sha)) = (session.group, &self.alloc_sha) {
                    row.harness_sha.clone_from(sha);
                }
                if let Some(copy) = self.copies.get_mut(&key) {
                    row.master_hash = self.masters.get(&key).map(|(_, m)| m.master_hash.clone());
                    row.copy_method = Some(copy.method.to_owned());
                    copy.since.push(run_id.clone());
                    if block.as_deref().is_some_and(|b| b.contains("restored=")) {
                        copy.restores += 1;
                    }
                }
                if let Some(ns) = block
                    .as_deref()
                    .and_then(|b| b.lines().find_map(|l| l.strip_prefix("cell_wall_ns=")))
                    .and_then(|v| v.parse::<f64>().ok())
                {
                    *self.actual.entry(family_name(&job.row.path)).or_default() += ns / 1e9;
                }
                let outcome = match block {
                    Some(text) => match text.lines().find_map(|l| l.strip_prefix("error=")) {
                        Some(message) => {
                            // A copy given back from the master, not from the journal, is said in
                            // the reason: a failed run has no stage rows to hold it.
                            let resynced = text
                                .lines()
                                .find_map(|l| l.strip_prefix("copy_resynced="))
                                .map_or_else(String::new, |n| {
                                    format!("; {}={n}", crate::csv::COPY_RESYNCED)
                                });
                            Err(format!("child_failed: {message}{resynced}"))
                        }
                        None => Report::parse(&text).map_err(|e| format!("child_failed: {e}")),
                    },
                    None => Err(format!(
                        "child_failed: the session ended before this cell: {failed}"
                    )),
                };
                self.record(row, outcome, &key3)?;
            }
            next += upto;
            if !failed.is_empty() {
                let journal = self.journal_path(number);
                if let (Some(copy), Some((master, _))) =
                    (self.copies.get(&key), self.masters.get(&key))
                {
                    restore(master, &copy.work, &read_journal(&journal)?)?;
                }
                self.checkpoint(key)?;
            }
        }
        self.write_excluded(&mut excluded, u32::MAX)?;
        // The session ended and the copy is the master's again: its journal has done its work. One
        // that a failed restore left stays, for whoever looks.
        let _ = std::fs::remove_file(self.journal_path(number));
        if self
            .copies
            .get(&key)
            .is_some_and(|c| c.restores >= CHECKPOINT_EVERY)
        {
            self.checkpoint(key)?;
        }
        Ok(())
    }

    fn journal_path(&self, session: u32) -> PathBuf {
        bench_home()
            .join("scratch")
            .join(format!("journal-{}-{session:05}", self.args.run_id))
    }

    /// Run the session's cells in one child process on the master's working copy, in the order drawn,
    /// and split what it printed into one block a cell. The second value is why the child failed, empty
    /// when it did not; a child that failed leaves fewer blocks than cells.
    fn child(&self, session: &Session, sent: &[(Job, u32)]) -> io::Result<(Vec<Block>, String)> {
        let args = self.args;
        let copy = self
            .copies
            .get(&session.master)
            .ok_or_else(|| io::Error::other("a session has no working copy"))?;
        let (master, _) = self
            .masters
            .get(&session.master)
            .ok_or_else(|| io::Error::other("a session has no master"))?;
        let exe = match (&session.group, &args.bin_mimalloc) {
            (Group::Alloc, Some(path)) => path.clone(),
            _ => std::env::current_exe()?,
        };
        let journal = self.journal_path(sent.first().map_or(0, |(j, _)| j.session));
        if let Some(parent) = journal.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let names: Vec<&str> = sent.iter().map(|(j, _)| j.row.path.as_str()).collect();
        let mut command = Command::new(exe);
        command
            .args(["session", "--campaign"])
            .arg(&copy.work)
            .arg("--master")
            .arg(master)
            .arg("--journal")
            .arg(&journal)
            .args(["--cells", &names.join(",")]);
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
        let text = String::from_utf8_lossy(&output.stdout);
        let blocks = split_blocks(&text);
        let failed = if output.status.success() && blocks.len() == sent.len() {
            String::new()
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr);
            stderr.lines().last().unwrap_or("no message").to_owned()
        };
        Ok((blocks, failed))
    }

    /// Walk the working copy of a master and hold it to the master's manifest. A copy that differs
    /// ends the matrix: every run made on it since the last good checkpoint is rewritten as
    /// `copy_dirty`.
    fn checkpoint(&mut self, key: (u32, u32)) -> io::Result<()> {
        let started = std::time::Instant::now();
        let Some(copy) = self.copies.get_mut(&key) else {
            return Ok(());
        };
        let got = manifest(&copy.work)?;
        let diffs = manifest_diff(&copy.manifest, &got, 5);
        self.checkpoints.0 += 1;
        self.checkpoints.1 += started.elapsed().as_secs_f64();
        if diffs.is_empty() {
            copy.restores = 0;
            copy.since.clear();
            return Ok(());
        }
        let dirty = std::mem::take(&mut copy.since);
        self.out.mark_dirty(&dirty)?;
        Err(io::Error::other(format!(
            "copy_dirty: the working copy {} is not the master after {} runs: {}",
            copy.work.display(),
            dirty.len(),
            diffs.join("; ")
        )))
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
            // A refusal is said when it happens, with what it was made of, not only in the row.
            eprintln!("rdm-bench: {} {}: not run: {reason}", row.path, row.run_id);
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
        row.peak_rss_bytes = report.peak_rss_bytes;
        if !report.seconds.is_empty() {
            // The window as measured by the cell, less the warm-up seconds: not its nominal length.
            let window_ns = to_f64(report.wall_ns);
            let reads = report.reads_completed();
            row.reads_completed = Some(reads);
            row.late_reads = report.late_reads;
            row.window_ns = Some(window_ns);
            // The reads completed by the deadline over the nominal window: a straggling read that
            // holds the window open must not lower the rate (it is the `harness.window_overrun` row).
            row.reads_per_s = Some(crate::csv::reads_per_s(reads, report.nominal_window_ns()));
        }
        let stages = report.stage_rows(&row.run_id);
        let throughput = report.throughput_rows(&row.run_id);
        let writes = report.writes_rows(&row.run_id);
        self.out.append(&row, &stages, &throughput, &writes)
    }
}

/// The load a session child read just before a cell: its `load_avg_1m=` and `cpu_busy_pct=` lines.
fn load_of(block: &str) -> Load {
    let value = |key: &str| {
        block
            .lines()
            .find_map(|l| l.strip_prefix(key))
            .and_then(|v| v.parse().ok())
    };
    Load {
        avg_1m: value("load_avg_1m="),
        cpu_busy_pct: value("cpu_busy_pct="),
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
    match args.group.as_deref() {
        None | Some(DRIFT_CONTROL) => {}
        Some(other) => {
            return Err(invalid(format!(
                "--group {other}: the grid has only {DRIFT_CONTROL}"
            )));
        }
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
        Some(path) => grid_text(path)?,
        None => EXPECTED.to_owned(),
    };
    let rows: Vec<Expected> = parse_expected(&grid)?
        .into_iter()
        .filter(|r| r.host == args.host && r.build_profile == build_profile())
        .filter(|r| args.cell.as_deref().is_none_or(|f| r.path.contains(f)))
        .filter(|r| args.nodes == 0 || r.nodes == args.nodes)
        .filter(|r| args.history == 0 || r.history == args.history)
        .filter(|r| args.group.is_none() || r.drift_control)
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
    let mut merged = args.clone();
    let grid = match &args.grid {
        Some(path) => grid_text(path)?,
        None => EXPECTED.to_owned(),
    };
    for (name, reason) in declared_skips(&grid) {
        if !merged.skips.iter().any(|(skipped, _)| *skipped == name) {
            merged.skips.push((name, reason));
        }
    }
    let args = &merged;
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
    if args.ignore_builders && args.origin == "real" {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "--ignore-builders is for tests: a real run keeps our builders off the host",
        ));
    }
    if !args.ignore_builders {
        refuse_if_builders()?;
    }
    let sessions = session_plan(&rows, args.runs, &args.host);
    // The allocator cell runs on another binary, and its rows carry that binary's own commit. Built from
    // another commit than the matrix's, it would put rows of two harnesses in one run.
    let alloc_sha = match &args.bin_mimalloc {
        Some(exe) => binary_sha(exe)?,
        None => None,
    };
    if let Some(sha) = &alloc_sha
        && args.origin == "real"
        && *sha != facts.harness_sha
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "--bin-mimalloc was built from {sha}, the matrix is {}: one run has one harness",
                facts.harness_sha
            ),
        ));
    }

    let mut masters = Masters::new();
    for session in &sessions {
        let key = session.master;
        let skipped = session
            .cells
            .iter()
            .all(|c| args.skips.iter().any(|(name, _)| *name == c.path));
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
        let (path, meta) = match shipped_master(&bench_home(), &spec)? {
            Some(found) => found,
            None => {
                let made = generate_master(&spec)?;
                // The master is where the key says it is, or the generator's two answers have drifted.
                if made.0 != master_path(&spec) {
                    return Err(io::Error::other(format!(
                        "the master of {key:?} is at {}, not at {}",
                        made.0.display(),
                        master_path(&spec).display()
                    )));
                }
                made
            }
        };
        masters.insert(key, (path, meta));
    }

    let started = std::time::Instant::now();
    let (copies, projection) = prepare_copies(args, &rows, &masters)?;
    let mut matrix = Matrix {
        args,
        facts,
        masters,
        copies,
        out: Outputs::create(&args.out)?,
        refused: BTreeMap::new(),
        failures: 0,
        checkpoints: (0, 0.0),
        projection,
        actual: BTreeMap::new(),
        alloc_sha,
    };
    let mut order = 0u32;
    let mut runs = 0usize;
    for (number, session) in (0u32..).zip(&sessions) {
        matrix.run_session(session, number, order)?;
        let n = u32::try_from(session.cells.len()).map_err(io::Error::other)?;
        order += n;
        runs += session.cells.len();
    }
    let keys: Vec<(u32, u32)> = matrix.copies.keys().copied().collect();
    for key in keys {
        matrix.checkpoint(key)?;
    }
    println!(
        "jobs={runs} sessions={} host={} build_profile={} failures={} checkpoints={} checkpoint_s={:.2}",
        sessions.len(),
        args.host,
        build_profile(),
        matrix.failures,
        matrix.checkpoints.0,
        matrix.checkpoints.1
    );
    if let Some(p) = &matrix.projection {
        print!(
            "{}",
            projected_vs_actual(p, &matrix.actual, started.elapsed().as_secs_f64())
        );
    }
    if matrix.failures > 0 {
        return Err(io::Error::other(format!(
            "{} runs failed or broke their signature: see the excluded rows",
            matrix.failures
        )));
    }
    Ok(())
}

/// The walk of a master: its manifest, and the seconds it took. A master `unpack` put here is also
/// held to the clock-skew preflight: it was stamped by another host's clock, and must be old enough
/// that the two cannot make a file racy. One the generator made here was stamped by this clock.
fn walk_master(master: &Path) -> io::Result<(Manifest, f64)> {
    let started = std::time::Instant::now();
    let want = manifest(master)?;
    let took = started.elapsed().as_secs_f64();
    if shipped_marker(master).exists() {
        preflight_mtimes(&want, std::time::SystemTime::now(), MIN_AGE_S).map_err(|why| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{}: {why}", master.display()),
            )
        })?;
    }
    Ok((want, took))
}

/// The working copy a previous matrix (or `unpack`) left, if it still equals the master.
fn adopt_copy(master: &Path, want: &Manifest) -> io::Result<Option<Copy>> {
    let work = work_path(master);
    if !work.exists() {
        return Ok(None);
    }
    let method_file = method_path(&work);
    if let (true, Ok(method)) = (
        manifest_diff(want, &manifest(&work)?, 1).is_empty(),
        std::fs::read_to_string(&method_file),
    ) {
        let method = if method.trim() == COPY_CLONEFILE {
            COPY_CLONEFILE
        } else {
            COPY_THREADED
        };
        return Ok(Some(Copy {
            work,
            method,
            manifest: want.clone(),
            restores: 0,
            since: Vec::new(),
        }));
    }
    // A working copy that is not the master (a killed matrix left it dirty) is made again.
    make_writable(&work)?;
    std::fs::remove_dir_all(&work)?;
    Ok(None)
}

fn method_path(work: &Path) -> PathBuf {
    work.with_file_name(format!(
        "{}.method",
        work.file_name().unwrap_or_default().to_string_lossy()
    ))
}

/// Make the working copy of a master, and the seconds it took.
fn build_copy(master: &Path, want: Manifest) -> io::Result<(Copy, f64)> {
    let work = work_path(master);
    let started = std::time::Instant::now();
    let method = make_working_copy(master, &work, &want)?;
    let took = started.elapsed().as_secs_f64();
    eprintln!(
        "rdm-bench: working copy {} by {method} in {took:.1} s",
        work.display()
    );
    std::fs::write(method_path(&work), method)?;
    Ok((
        Copy {
            work,
            method,
            manifest: want,
            restores: 0,
            since: Vec::new(),
        },
        took,
    ))
}

/// Everything before the first run that touches the masters: walk each (the preflight, and the walk
/// rate of this host), adopt the working copies that are still the master, make the smallest of the
/// others (the copy rate), print the projection and refuse above the budget, then make the rest.
fn prepare_copies(
    args: &MatrixArgs,
    rows: &[Expected],
    masters: &Masters,
) -> io::Result<(Copies, Option<Projection>)> {
    let mut walked: Vec<((u32, u32), Manifest)> = Vec::new();
    let (mut walk_s, mut walk_files) = (0.0, 0u64);
    let mut files: BTreeMap<(u32, u32), u64> = BTreeMap::new();
    for (key, (master, _)) in masters {
        let (want, took) = walk_master(master)?;
        let n =
            u64::try_from(want.values().filter(|e| !e.dir).count()).map_err(io::Error::other)?;
        walk_s += took;
        walk_files += n;
        files.insert(*key, n);
        walked.push((*key, want));
    }
    walked.sort_by_key(|(key, want)| (want.len(), *key));
    let mut rates = Rates {
        // CAST: u64 -> f64; a file count is far below 2^53.
        walk_s_per_file: walk_s / (walk_files.max(1) as f64),
        copy_s_per_file: 0.0,
    };
    let mut copies = HashMap::new();
    let mut missing: Vec<((u32, u32), Manifest)> = Vec::new();
    for (key, want) in walked {
        let master = &masters[&key].0;
        match adopt_copy(master, &want)? {
            Some(copy) => {
                copies.insert(key, copy);
            }
            None => missing.push((key, want)),
        }
    }
    let mut missing = missing.into_iter();
    if let Some((key, want)) = missing.next() {
        // The smallest first: its copy gives the host's copy rate for the others.
        let (copy, took) = build_copy(&masters[&key].0, want)?;
        // CAST: u64 -> f64; a file count is far below 2^53.
        rates.copy_s_per_file = took / (files[&key].max(1) as f64);
        copies.insert(key, copy);
    }
    let table_text = match &args.cost_table {
        Some(path) => std::fs::read_to_string(path)?,
        None => COST_TABLE.to_owned(),
    };
    let remaining: Vec<(u32, u32)> = missing.clone().map(|(key, _)| key).collect();
    let projection = project(
        &parse_cost_table(&table_text)?,
        &Ask {
            rows,
            over: args.runs,
            host: &args.host,
            build: build_profile(),
            files: &files,
            to_copy: &remaining,
        },
        &rates,
    );
    match &projection {
        Some(p) => {
            print!("{}", projection_text(p, &rates));
            refuse_above(
                p,
                args.max_hours.or_else(|| default_max_hours(&args.host)),
                args.accept_projection,
                args.origin == "real",
            )
            .map_err(io::Error::other)?;
        }
        None => println!("no model: the cost table has no row for {}", args.host),
    }
    for (key, want) in missing {
        let (copy, _) = build_copy(&masters[&key].0, want)?;
        copies.insert(key, copy);
    }
    Ok((copies, projection))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_child_is_credited_with_the_cells_that_finished_and_the_one_it_failed_in() {
        let done = "cell=a\njournal=1\ncell_wall_ns=5\n---\n";
        // Failed in the second cell after printing part of its block (a restore that errored, or
        // the copy found dirty): its block is the tail, and the third cell never ran.
        let partial = format!("{done}cell=b\njournal=1\ncopy_dirty=x\n");
        let blocks = split_blocks(&partial);
        assert_eq!(blocks.len(), 2);
        assert!(blocks[0].finished && !blocks[1].finished);
        assert_eq!(cells_begun(&blocks, true, 3), 2);
        // Died before printing anything of the second cell.
        let blocks = split_blocks(done);
        assert_eq!(blocks.len(), 1);
        assert_eq!(cells_begun(&blocks, true, 3), 2);
        // No failure: every cell.
        assert_eq!(cells_begun(&blocks, false, 1), 1);
        // Never past the cells sent.
        assert_eq!(
            cells_begun(&split_blocks(&format!("{done}{done}")), true, 2),
            2
        );
    }

    #[test]
    fn a_journaled_path_outside_the_copy_is_an_error() {
        let root = tempfile::tempdir().expect("a scratch directory");
        let (master, copy) = (root.path().join("m"), root.path().join("c"));
        std::fs::create_dir_all(&master).expect("a master");
        std::fs::create_dir_all(&copy).expect("a copy");
        let outside = root.path().join("elsewhere").join("node.json");
        let said = restore(&master, &copy, &[outside]).expect_err("refused");
        assert_eq!(said.kind(), io::ErrorKind::InvalidData);
        assert!(
            said.to_string().contains("outside the working copy"),
            "{said}"
        );
        assert!(restore(&master, &copy, &[copy.join("nodes").join("a.json")]).is_ok());
    }

    #[test]
    fn a_resync_gives_back_what_the_master_has_that_the_copy_changed_lost_or_made() {
        let root = tempfile::tempdir().expect("a scratch directory");
        let (master, copy) = (root.path().join("m"), root.path().join("c"));
        for dir in [&master, &copy] {
            std::fs::create_dir_all(dir.join("nodes")).expect("a tree");
            std::fs::write(dir.join("nodes").join("a.json"), "one").expect("a file");
            std::fs::write(dir.join("nodes").join("b.json"), "two").expect("a file");
        }
        // The copy is the master's by its manifest, bytes, sizes and mtimes alike.
        let stamp = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
        for dir in [&master, &copy] {
            for name in ["a.json", "b.json"] {
                let file = std::fs::File::options()
                    .write(true)
                    .open(dir.join("nodes").join(name))
                    .expect("open");
                file.set_modified(stamp).expect("an mtime");
            }
        }
        assert_eq!(resync(&master, &copy).expect("resync"), 0);
        // A writer changed one file, lost another, made a third and a directory, and left `.rdm`.
        std::fs::write(copy.join("nodes").join("a.json"), "changed").expect("changed");
        std::fs::remove_file(copy.join("nodes").join("b.json")).expect("lost");
        std::fs::write(copy.join("nodes").join("c.json"), "made").expect("made");
        std::fs::create_dir_all(copy.join("scratch").join("w1")).expect("a dir");
        std::fs::write(copy.join("scratch").join("w1").join("x"), "x").expect("a file");
        std::fs::create_dir_all(copy.join(".rdm")).expect("a store");
        let given = resync(&master, &copy).expect("resync");
        assert!(given >= 3, "{given}");
        assert_eq!(
            manifest_diff(
                &manifest(&master).expect("m"),
                &manifest(&copy).expect("c"),
                9
            ),
            Vec::<String>::new()
        );
    }

    #[test]
    fn the_hash_of_a_directory_is_the_generators_own() {
        let home = tempfile::tempdir().expect("a scratch directory");
        for history in [1, 10] {
            let spec = Spec {
                nodes: 3,
                history,
                seed: 7,
            };
            let (master, meta) =
                crate::generator::generate_master_in(home.path(), &spec).expect("a master");
            let (hash, counts) = hash_directory(&master).expect("a hash");
            assert_eq!(hash, meta.master_hash, "history {history}");
            assert_eq!(counts, [meta.amendments, meta.comments, meta.nodes]);
        }
        make_writable(home.path()).expect("writable");
    }

    #[test]
    fn a_named_grid_of_the_write_path_is_made_of_registered_cells_of_the_lab_hosts() {
        let names: Vec<&str> = registry().iter().map(|c| c.name()).collect();
        for (name, _) in NAMED_GRIDS {
            let rows = parse_expected(&grid_text(Path::new(name)).expect("a named grid"))
                .expect("it parses");
            assert!(!rows.is_empty(), "{name}");
            for row in &rows {
                assert!(names.contains(&row.path.as_str()), "{name}: {row:?}");
                assert!(is_lab(&row.host), "{name}: {row:?}");
                assert!(row.runs > 0 && !row.role.is_empty(), "{name}: {row:?}");
            }
        }
        // The projection waits for `GraphView`: the study's grid declares it skipped, with the reason
        // `check_coverage.py` reads from the same column.
        let skips = declared_skips(EXPECTED);
        assert_eq!(
            skips,
            [(
                "project_outline".to_owned(),
                crate::cells::NEEDS_GRAPH_VIEW.to_owned()
            )]
        );
    }

    #[test]
    fn the_grid_has_its_cells_per_host_and_build() {
        // The role grid of `budget.py --emit-grid` for the three machines and the CI runners' rows
        // (`budget.py`'s `ci_grid` writes them): the cells CI alone must establish, each with `runs` 9
        // (nine replicate jobs of one dispatch), and on Windows the Defender cells with role `ci_defender`.
        let expected = |host: &str| match host {
            "mac" => 153,
            "dlb2" => 155,
            "bicmsi" => 100,
            "ubuntu" | "macos" => 15,
            _ => 17,
        };
        let rows = parse_expected(EXPECTED).expect("cells_expected.csv parses");
        // The `read_setting` column keeps its one value, so the datasets join: the dictionary names it.
        let dictionary: serde_json::Value =
            serde_json::from_str(include_str!("../study/dictionary.json"))
                .expect("dictionary.json parses");
        let allowed: Vec<&str> = dictionary["variables"]
            .as_array()
            .and_then(|v| v.iter().find(|v| v["name"] == "read_setting"))
            .and_then(|v| v["allowed_values"].as_array())
            .map(|v| v.iter().filter_map(|a| a.as_str()).collect())
            .expect("dictionary.json names read_setting's allowed values");
        assert!(
            allowed.contains(&READ_SETTING),
            "read_setting's allowed values name {READ_SETTING}"
        );
        for host in HOSTS {
            let n = rows.iter().filter(|r| r.host == host).count();
            assert_eq!(
                n,
                expected(host),
                "{host}: the row count of `cells_expected.csv` changed: regenerate it with \
                 `budget.py --emit-grid` (which writes the CI runners' rows, role ci or ci_defender, runs 9) and update `expected`"
            );
        }
        // The battery and `control_overhead` rows of the lab hosts share one n, at least 10. Its value
        // is guarded once, in `budget.py` (`--battery-runs`) and its byte-for-byte test of the file.
        let is_n_row = |r: &Expected| r.role == "battery" || r.path == "control_overhead";
        let lab_n: std::collections::BTreeSet<u32> = rows
            .iter()
            .filter(|r| is_lab(&r.host) && is_n_row(r))
            .map(|r| r.runs)
            .collect();
        assert!(
            lab_n.len() == 1 && lab_n.iter().all(|&n| n >= 10),
            "the lab hosts' battery and control_overhead rows share one n of 10 or more: {lab_n:?}"
        );
        let lab_n = lab_n.into_iter().next().unwrap_or_default();
        for row in &rows {
            assert!(row.runs > 0 && !row.role.is_empty(), "{row:?}");
            let ci = !is_lab(&row.host);
            assert_eq!(row.role.starts_with("ci"), ci, "{row:?}");
            assert!(
                row.role != "ci_defender" || row.host == "windows",
                "only Windows runs a cell twice: {row:?}"
            );
            let n = if ci {
                row.runs == 9
            } else if is_n_row(row) {
                row.runs == lab_n
            } else {
                row.role == "control" || row.runs == 3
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
            drift_control: false,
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
    fn projection_adds_copy_and_checkpoint_time() {
        let row = |runs| Expected {
            host: "mac".to_owned(),
            nodes: 160,
            history: 1,
            path: "write_replace_process".to_owned(),
            build_profile: "off".to_owned(),
            role: "battery".to_owned(),
            runs,
            drift_control: false,
        };
        let table = parse_cost_table(
            "host,build_profile,path,nodes,history,iter_s,warmup,k,setup_s,per_run_s,label\n\
             mac,off,write_replace_process,160,1,0.1,2,10,0,2,M\n",
        )
        .expect("a table");
        let rates = Rates {
            walk_s_per_file: 0.001,
            copy_s_per_file: 0.01,
        };
        let project_with = |files: u64, copy: bool| {
            let sizes = BTreeMap::from([((160, 1), files)]);
            let to_copy = if copy { vec![(160, 1)] } else { Vec::new() };
            let rows = [row(10)];
            let ask = Ask {
                rows: &rows,
                over: 0,
                host: "mac",
                build: "off",
                files: &sizes,
                to_copy: &to_copy,
            };
            project(&table, &ask, &rates).expect("a model")
        };
        let small = project_with(1_000, true);
        assert!((small.table_s - 20.0).abs() < 1e-9, "10 runs x 2 s");
        assert!((small.copy_s - 10.0).abs() < 1e-9, "1 000 files x 10 ms");
        // 10 restores: one checkpoint for them and one at the end, each a walk of 1 000 files.
        assert!(
            (small.checkpoint_s - 2.0).abs() < 1e-9,
            "{}",
            small.checkpoint_s
        );
        assert!((small.total_s - 32.0).abs() < 1e-9);
        let big = project_with(100_000, true);
        assert!(
            (big.copy_s - 1000.0).abs() < 1e-6,
            "the copy moves with the files"
        );
        assert!(
            (big.checkpoint_s - 200.0).abs() < 1e-6,
            "and so do the checkpoints"
        );
        assert!(
            project_with(1_000, false).copy_s.abs() < 1e-12,
            "a copy that exists costs nothing"
        );
        // A host with no rows is not guessed at; a cell with none is said, not priced.
        let none = BTreeMap::new();
        let ask = |rows: &'static [Expected], host: &'static str| Ask {
            rows,
            over: 0,
            host,
            build: "off",
            files: &none,
            to_copy: &[],
        };
        let rows: &'static [Expected] = Box::leak(vec![row(10)].into_boxed_slice());
        assert!(project(&table, &ask(rows, "ubuntu"), &rates).is_none());
        let elsewhere: &'static [Expected] = Box::leak(
            vec![Expected {
                nodes: 500,
                ..row(10)
            }]
            .into_boxed_slice(),
        );
        let unpriced = project(&table, &ask(elsewhere, "mac"), &rates).expect("a model");
        assert_eq!(unpriced.unpriced.len(), 1);
    }

    #[test]
    fn a_real_run_of_a_mostly_unpriced_grid_is_refused_unless_accepted() {
        // Three cells in four have no price: the figure is about nothing, and under any budget.
        let p = Projection {
            total_s: 5.0,
            table_s: 5.0,
            cells: 4,
            unpriced: vec!["a".into(), "b".into(), "c".into()],
            ..Projection::default()
        };
        let said = refuse_above(&p, Some(1.0), false, true).expect_err("refused");
        assert!(
            said.contains("3 of 4 cells") && said.contains("--accept-projection"),
            "{said}"
        );
        assert!(refuse_above(&p, Some(1.0), true, true).is_ok(), "accepted");
        assert!(
            refuse_above(&p, Some(1.0), false, false).is_ok(),
            "only a real run is held to it"
        );
        let few = Projection {
            cells: 10,
            unpriced: vec!["a".into(), "b".into()],
            ..p
        };
        assert!(
            refuse_above(&few, Some(1.0), false, true).is_ok(),
            "20% is allowed"
        );
    }

    #[test]
    fn the_shares_are_of_the_seconds_not_of_the_cells() {
        let row = |path: &str, label: &str, per_run_s: f64| CostRow {
            host: "mac".into(),
            build: "off".into(),
            path: path.into(),
            nodes: 160,
            history: 1,
            per_run_s,
            label: label.into(),
        };
        let table = vec![
            row("warm_read_nochange", "E", 1.0),
            row("tree_rev", "M", 9.0),
        ];
        let rows: Vec<Expected> = ["warm_read_nochange", "tree_rev"]
            .iter()
            .map(|p| Expected {
                host: "mac".into(),
                nodes: 160,
                history: 1,
                path: (*p).to_owned(),
                build_profile: "off".into(),
                role: "battery".into(),
                runs: 1,
                drift_control: false,
            })
            .collect();
        let none = BTreeMap::new();
        let ask = Ask {
            rows: &rows,
            over: 0,
            host: "mac",
            build: "off",
            files: &none,
            to_copy: &[],
        };
        let rates = Rates {
            walk_s_per_file: 0.0,
            copy_s_per_file: 0.0,
        };
        let p = project(&table, &ask, &rates).expect("a model");
        assert!(
            (p.e_percent - 10.0).abs() < 1e-9,
            "1 s of 10 s, not 1 cell of 2: {}",
            p.e_percent
        );
    }

    #[test]
    fn a_projection_over_budget_is_refused_unless_accepted() {
        let p = Projection {
            total_s: 7200.0,
            ..Projection::default()
        };
        assert!(
            refuse_above(&p, Some(1.0), false, false).is_err(),
            "2 h against 1 h"
        );
        assert!(refuse_above(&p, Some(1.0), true, false).is_ok(), "accepted");
        assert!(
            refuse_above(&p, Some(2.0), false, false).is_ok(),
            "at the budget"
        );
        assert!(
            refuse_above(&p, None, false, false).is_ok(),
            "a host with no budget"
        );
        assert_eq!(default_max_hours("mac"), Some(1.0));
        assert_eq!(default_max_hours("dlb2"), Some(1.0));
        assert_eq!(default_max_hours("bicmsi"), Some(7.5));
        assert_eq!(default_max_hours("windows"), None);
        assert_eq!(fmt_duration(32.0 * 60.0 + 28.0), "32m");
        assert_eq!(fmt_duration(7.0 * 3600.0 + 16.0 * 60.0), "7h16");
    }

    #[test]
    fn a_dirty_checkpoint_rewrites_its_runs_as_copy_dirty() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let mut out = Outputs::create(dir.path()).expect("outputs");
        let run = |id: &str| RunRow {
            run_id: id.to_owned(),
            path: "tree_rev".to_owned(),
            signature_ok: Some(1),
            median_ns: Some(5.0),
            wall_ns: Some(9.0),
            ..RunRow::default()
        };
        let stage = |id: &str| StageRow {
            run_id: id.to_owned(),
            ..StageRow::default()
        };
        for id in ["good", "dirty"] {
            out.append(&run(id), &[stage(id)], &[], &[])
                .expect("appends");
        }
        out.mark_dirty(&["dirty".to_owned()]).expect("rewrites");
        let text = std::fs::read_to_string(dir.path().join("runs.csv")).expect("runs");
        let rows: Vec<&str> = text.lines().skip(1).collect();
        assert_eq!(rows.len(), 2, "no row is lost");
        assert!(
            rows[0].starts_with("good,") && !rows[0].contains("copy_dirty"),
            "{}",
            rows[0]
        );
        assert!(
            rows[1].starts_with("dirty,") && rows[1].contains(",1,copy_dirty,"),
            "{}",
            rows[1]
        );
        let stages = std::fs::read_to_string(dir.path().join("stages.csv")).expect("stages");
        assert!(
            stages.contains("good,") && !stages.contains("dirty,"),
            "a dirty run keeps no stage rows"
        );
    }

    #[test]
    fn splitmix64_matches_its_published_vectors() {
        let mut rng = SplitMix64(0);
        assert_eq!(rng.next(), 0xE220_A839_7B1D_CDAF);
        assert_eq!(rng.next(), 0x6E78_9E6A_A1B9_65F4);
    }

    #[test]
    fn an_order_repeats_for_a_seed_differs_by_host_and_survives_a_filter() {
        let ordered: Vec<u32> = (0..200).collect();
        let by = |seed: u64, mut items: Vec<u32>| {
            order_by_draw(&mut items, seed, |n| n.to_string());
            items
        };
        let (a, b, c) = (
            by(order_seed("mac"), ordered.clone()),
            by(order_seed("mac"), ordered.clone()),
            by(order_seed("dlb2"), ordered.clone()),
        );
        assert_eq!(a, b, "the same seed gives the same order");
        assert_ne!(a, c, "another host has an order of its own");
        assert_ne!(a, ordered, "the order is not the list's");
        let mut sorted = a.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, ordered, "an order keeps every element once");
        // Without the multiples of three, the rest are in the order they had.
        let kept: Vec<u32> = ordered.iter().copied().filter(|n| n % 3 != 0).collect();
        let filtered = by(order_seed("mac"), kept);
        let want: Vec<u32> = a.into_iter().filter(|n| n % 3 != 0).collect();
        assert_eq!(filtered, want, "a filter keeps the relative order");
    }

    #[test]
    fn a_filtered_grid_keeps_the_relative_order_of_its_cells_and_sessions() {
        let row = |path: &str| Expected {
            host: "mac".into(),
            nodes: 160,
            history: 1,
            path: path.into(),
            build_profile: "off".into(),
            role: "battery".into(),
            runs: 3,
            drift_control: false,
        };
        let all: Vec<Expected> = [
            "warm_read_nochange",
            "single_node_read",
            "tree_rev",
            "diagnostics",
            "warm_read_after_change",
            "write_create_process",
            "write_replace_process",
            "write_move_process",
            "write_comment_process",
        ]
        .iter()
        .map(|p| row(p))
        .collect();
        let kept: Vec<Expected> = all
            .iter()
            .filter(|r| !r.path.starts_with("diagnostics") && !r.path.starts_with("write_move"))
            .cloned()
            .collect();
        let flat = |rows: &[Expected]| -> Vec<(u32, String)> {
            session_plan(rows, 0, "mac")
                .iter()
                .flat_map(|s| {
                    s.cells
                        .iter()
                        .map(|c| (s.run, c.path.clone()))
                        .collect::<Vec<_>>()
                })
                .collect()
        };
        let want: Vec<(u32, String)> = flat(&all)
            .into_iter()
            .filter(|(_, p)| kept.iter().any(|r| &r.path == p))
            .collect();
        assert_eq!(flat(&kept), want);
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
