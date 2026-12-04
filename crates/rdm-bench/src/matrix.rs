//! The matrix: randomized cell order, the load gate, and the run copy that keeps mtimes.
//! Owner: `bench_cells`.

use std::fs::File;
use std::io;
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

/// Copy the master at `from` to `to`, keeping every mtime to the nanosecond, and return the name of
/// the copy method for `copy_method`.
///
/// # Errors
///
/// Returns the error of the copy.
pub fn copy_preserving_mtimes(from: &Path, to: &Path) -> io::Result<&'static str> {
    let _ = (from, to);
    Err(not_implemented(OWNER))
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
