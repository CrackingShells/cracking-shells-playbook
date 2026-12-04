//! The matrix: randomized cell order, the load gate, and the run copy that keeps mtimes.
//! Owner: `bench_cells`.

use std::fs::File;
use std::io::{self, Write};
use std::path::Path;
use std::sync::Arc;

use crate::cells::registry;
use crate::countingfs::CountingFs;
use crate::csv::{RunRow, StageRow, ThroughputRow, write_runs, write_stages, write_throughput};
use crate::generator::{Spec, bench_home, master_path};
use crate::not_implemented;

const OWNER: &str = "bench_cells";

/// The five campaign sizes of the study, in nodes (R01 Part 1).
pub const SIZES: [u32; 5] = [160, 500, 1600, 5000, 16000];
/// The two history levels: fresh (1) and aged (10).
pub const HISTORIES: [u32; 2] = [1, 10];
/// The seed of every master the study generates.
pub const SEED: u64 = 20_261_204;

/// What a matrix run was asked for.
#[derive(Clone, Debug, Default)]
pub struct MatrixArgs {
    /// Host name, a `host` value of `cells_expected.csv`.
    pub host: String,
    /// Run only the cells whose name contains this text.
    pub cell: Option<String>,
    /// Identifier of this matrix run, also the name of its run-copy directory and the CI `cluster_id`.
    pub run_id: String,
    /// Directory the three CSVs are written to.
    pub out: std::path::PathBuf,
}

/// The load of the machine now, and whether it is below the host's gate (1.5 on the Mac, 1.0 on
/// dlb2 and CPU below 10% on bic-msi).
///
/// # Errors
///
/// Returns the error of reading the load.
pub fn load_gate(host: &str) -> io::Result<bool> {
    let _ = host;
    Err(not_implemented(OWNER))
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
    std::fs::create_dir(to)?;
    for entry in std::fs::read_dir(from)? {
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
}

/// Run every selected cell of the grid, gated and in randomized order, and write the three CSVs.
///
/// # Errors
///
/// Returns the first error of a run. Until `bench_cells` fills the registry, it fails and names
/// that leaf.
pub fn run_matrix(args: &MatrixArgs) -> io::Result<()> {
    let mut cells: Vec<_> = registry()
        .into_iter()
        .filter(|c| args.cell.as_deref().is_none_or(|f| c.name().contains(f)))
        .collect();
    if cells.is_empty() {
        return Err(not_implemented(OWNER));
    }
    let runs: Vec<RunRow> = Vec::new();
    let stages: Vec<StageRow> = Vec::new();
    let series: Vec<ThroughputRow> = Vec::new();
    for nodes in SIZES {
        for history in HISTORIES {
            let spec = Spec {
                nodes,
                history,
                seed: SEED,
            };
            for cell in &mut cells {
                if !load_gate(&args.host)? {
                    continue;
                }
                let run_dir = bench_home().join("runs").join(&args.run_id);
                copy_preserving_mtimes(&master_path(&spec), &run_dir)?;
                let fs = Arc::new(CountingFs::new());
                cell.prepare(&run_dir, Arc::clone(&fs))?;
                cell.iterate()?;
                if fs.snapshot() != cell.signature() {
                    return Err(io::Error::other(format!(
                        "{}: the system-call signature differs",
                        cell.name()
                    )));
                }
            }
        }
    }
    write_runs(&mut File::create(args.out.join("runs.csv"))?, &runs)?;
    write_stages(&mut File::create(args.out.join("stages.csv"))?, &stages)?;
    write_throughput(&mut File::create(args.out.join("throughput.csv"))?, &series)
}
