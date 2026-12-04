//! The three contract datasets as Rust rows, with the frozen headers and their writers.
//! Owner: `bench_cells`.
//!
//! The headers equal the variables of `study/dictionary*.json`, in order (a unit test holds them
//! to it). A missing value is written `NA`, the missing code the dictionary declares. Every time
//! is in ns.

use std::fmt::Display;
use std::io::{self, Write};

/// Header of `runs.csv`: one row per run of one cell.
pub const RUNS_HEADER: [&str; 38] = [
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
];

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

fn write_rows(
    out: &mut impl Write,
    header: &[&str],
    rows: impl Iterator<Item = Vec<String>>,
) -> io::Result<()> {
    writeln!(out, "{}", header.join(","))?;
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
    /// Hash of the master the run copied.
    pub master_hash: String,
    /// How the run copy kept the master's mtimes.
    pub copy_method: String,
    /// Where the run copy lived: default, workspace or runner_temp.
    pub run_location: String,
    /// Position of the run in the host's randomized order.
    pub order_index: u32,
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
            self.master_hash.clone(),
            self.copy_method.clone(),
            self.run_location.clone(),
            self.order_index.to_string(),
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

/// Write `rows` as `runs.csv`, header first.
///
/// # Errors
///
/// Returns the error of the first failed write to `out`.
pub fn write_runs(out: &mut impl Write, rows: &[RunRow]) -> io::Result<()> {
    write_rows(out, &RUNS_HEADER, rows.iter().map(RunRow::cells))
}

/// Write `rows` as `stages.csv`, header first.
///
/// # Errors
///
/// Returns the error of the first failed write to `out`.
pub fn write_stages(out: &mut impl Write, rows: &[StageRow]) -> io::Result<()> {
    write_rows(out, &STAGES_HEADER, rows.iter().map(StageRow::cells))
}

/// Write `rows` as `throughput.csv`, header first.
///
/// # Errors
///
/// Returns the error of the first failed write to `out`.
pub fn write_throughput(out: &mut impl Write, rows: &[ThroughputRow]) -> io::Result<()> {
    write_rows(
        out,
        &THROUGHPUT_HEADER,
        rows.iter().map(ThroughputRow::cells),
    )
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
}
