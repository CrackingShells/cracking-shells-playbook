//! `rdm-bench`: generate campaigns, run one cell, or run the matrix.
//!
//! ```text
//! rdm-bench generate --nodes N --history H [--seed S] [--dest DIR]
//! rdm-bench cells
//! rdm-bench cell     --cell NAME (--campaign DIR | --nodes N --history H [--seed S] [--keep])
//!                    [--warmup W] [--k K] [--window-s S] [--run-id ID]
//! rdm-bench session  --campaign DIR --master DIR --cells A,B,C [--journal FILE]
//!                    [--warmup W] [--k K] [--window-s S]
//! rdm-bench version
//! rdm-bench preflight   --master DIR
//! rdm-bench verify-copy --master DIR --campaign DIR
//! rdm-bench pack     --master DIR --out FILE
//! rdm-bench unpack   --archive FILE --into DIR
//! rdm-bench reader   --campaign DIR
//! rdm-bench writer   --campaign DIR --index I
//! rdm-bench matrix   --host HOST [--cells CSV] [--cell FILTER] [--nodes N] [--history H] [--runs R] [--run-id ID]
//!                    [--out DIR] [--skip CELL --reason TEXT]... [--origin ORIGIN]
//!                    [--run-location L] [--filesystem FS] [--av-state S]
//!                    [--bin-mimalloc PATH] [--max-hours H] [--accept-projection]
//!                    [--cost-table CSV] [--ignore-builders]
//!                    [--warmup W] [--k K] [--window-s S]
//! ```
//!
//! `cell` runs one cell in this process and prints `key=value` lines. With `--campaign` it runs on
//! that run copy (what the matrix does, one child process per run); with `--nodes` and `--history`
//! it generates or finds the master, makes its own run copy, runs on it and removes it, unless
//! `--keep`. `generate --dest` writes a plain campaign of one's own where `generate` alone makes the
//! master. `reader` is the child of a window cell with processes. `matrix` is the
//! randomized run of the host's grid of `cells_expected.csv`, `--runs` times (10), one child process
//! of `cell` per run, writing `runs.csv`, `stages.csv` and `throughput.csv` to `--out`; `--nodes`
//! and `--history` narrow it (as `--cells`, a grid of one's own), `--skip` writes the rows of a cell it
//! drops as excluded with the reason that follows it. `matrix` always uses the study's seed.
//!
//! **Environment.** `RDM_BENCH_HOME` is where masters, run copies and scratch live (`.rdm-bench` in
//! the working directory when unset). `RDM_BENCH_SHA` and `RDM_BENCH_RUSTC` are the `harness_sha` and
//! `rustc` of every row, for a build step that knows them; when unset they come from `git rev-parse`
//! in the working directory and `rustc --version`, and from nowhere else, so a run from a directory
//! outside the repository records `unknown`, which `matrix --origin real` refuses. Every host's
//! matrix call passes `--filesystem` and `--av-state` (and `--run-location` on CI): their defaults,
//! `unknown`, `na` and `default`, are written to the rows as they are.

mod cells;
mod countingfs;
mod csv;
mod generator;
mod matrix;

use std::io;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use cells::{Measured, PathDef, Tuning, is_pure, measure, reader_main, registry, writer_main};
use countingfs::CountingFs;
use generator::{Spec, bench_home, generate, generate_master};
use matrix::{
    MatrixArgs, SEED, copy_preserving_mtimes, host, manifest, manifest_diff, pack,
    preflight_mtimes, read_load, restore, resync, run_matrix, unpack,
};

/// What `--help` prints: the subcommands, and the environment the bench reads.
const USAGE: &str = "usage: rdm-bench <generate|cells|cell|reader|writer|matrix> [flags]

  generate --nodes N --history H [--seed S] [--dest DIR]
  cells
  cell     --cell NAME (--campaign DIR | --nodes N --history H [--seed S] [--keep])
           [--warmup W] [--k K] [--window-s S] [--run-id ID]
  session  --campaign DIR --master DIR --cells A,B,C [--journal FILE]
           [--warmup W] [--k K] [--window-s S]
  version
  preflight   --master DIR
  verify-copy --master DIR --campaign DIR
  pack     --master DIR --out FILE
  unpack   --archive FILE --into DIR
  reader   --campaign DIR
  writer   --campaign DIR --index I
  matrix   --host HOST [--cells CSV] [--cell FILTER] [--nodes N] [--history H] [--runs R]
           [--run-id ID] [--out DIR] [--skip CELL --reason TEXT]... [--origin ORIGIN]
           [--run-location L] [--filesystem FS] [--av-state S]
           [--bin-mimalloc PATH] [--max-hours H] [--accept-projection]
           [--cost-table CSV] [--ignore-builders]
           [--warmup W] [--k K] [--window-s S] [--group drift_control]

environment:
  RDM_BENCH_HOME   where masters, run copies and scratch live (default .rdm-bench here)
  RDM_BENCH_SHA    the harness_sha of every row (default: git rev-parse here, else unknown)
  RDM_BENCH_RUSTC  the rustc of every row (default: rustc --version, else unknown)

Every host's matrix call passes --filesystem and --av-state (and --run-location on CI): the
defaults unknown, na and default are written to the rows as they are. `matrix --origin real`
refuses an unknown harness_sha or rustc, and matrix has no --seed (it uses the study's).";

/// The parsed command line: every flag of every subcommand, the subcommand picking what it reads.
#[derive(Debug, Default)]
struct Args {
    cell: Option<String>,
    host: String,
    run_id: String,
    out: PathBuf,
    campaign: Option<PathBuf>,
    master: Option<PathBuf>,
    out_file: Option<PathBuf>,
    archive: Option<PathBuf>,
    into: Option<PathBuf>,
    max_hours: Option<f64>,
    accept_projection: bool,
    cost_table: Option<PathBuf>,
    journal: Option<PathBuf>,
    /// The place of a `writer` among the writers of its window.
    index: usize,
    cells_list: Option<String>,
    bin_mimalloc: Option<PathBuf>,
    grid: Option<PathBuf>,
    dest: Option<PathBuf>,
    keep: bool,
    nodes: u32,
    history: u32,
    seed: u64,
    warmup: Option<u32>,
    k: Option<u32>,
    window_s: Option<u32>,
    group: Option<String>,
    runs: Option<u32>,
    skips: Vec<(String, String)>,
    run_location: Option<String>,
    filesystem: Option<String>,
    av_state: Option<String>,
    origin: Option<String>,
    ignore_builders: bool,
}

fn parse(subcommand: &str, flags: &[String]) -> Result<Args, String> {
    let mut args = Args {
        run_id: "run".to_owned(),
        out: PathBuf::from("."),
        seed: SEED,
        ..Args::default()
    };
    let mut it = flags.iter();
    while let Some(flag) = it.next() {
        if flag == "--keep" {
            args.keep = true;
            continue;
        }
        if flag == "--accept-projection" {
            args.accept_projection = true;
            continue;
        }
        if flag == "--ignore-builders" {
            args.ignore_builders = true;
            continue;
        }
        let value = it.next().ok_or_else(|| format!("{flag} needs a value"))?;
        let number = |e: std::num::ParseIntError| format!("{flag}: {e}");
        match flag.as_str() {
            "--cell" => args.cell = Some(value.clone()),
            "--host" => args.host.clone_from(value),
            "--run-id" => args.run_id.clone_from(value),
            "--out" if subcommand == "pack" => args.out_file = Some(PathBuf::from(value)),
            "--out" => args.out = PathBuf::from(value),
            "--campaign" => args.campaign = Some(PathBuf::from(value)),
            "--max-hours" => {
                args.max_hours = Some(value.parse().map_err(|e| format!("{flag}: {e}"))?)
            }
            "--cost-table" => args.cost_table = Some(PathBuf::from(value)),
            "--archive" => args.archive = Some(PathBuf::from(value)),
            "--into" => args.into = Some(PathBuf::from(value)),
            "--master" => args.master = Some(PathBuf::from(value)),
            "--journal" => args.journal = Some(PathBuf::from(value)),
            "--index" => args.index = value.parse().map_err(number)?,
            "--bin-mimalloc" => args.bin_mimalloc = Some(PathBuf::from(value)),
            "--cells" if subcommand == "session" => args.cells_list = Some(value.clone()),
            "--cells" => args.grid = Some(PathBuf::from(value)),
            "--dest" => args.dest = Some(PathBuf::from(value)),
            "--nodes" => args.nodes = value.parse().map_err(number)?,
            "--history" => args.history = value.parse().map_err(number)?,
            "--seed" => args.seed = value.parse().map_err(number)?,
            "--warmup" => args.warmup = Some(value.parse().map_err(number)?),
            "--k" => args.k = Some(value.parse().map_err(number)?),
            "--window-s" => args.window_s = Some(value.parse().map_err(number)?),
            "--group" => args.group = Some(value.clone()),
            "--runs" => args.runs = Some(value.parse().map_err(number)?),
            "--skip" => args.skips.push((value.clone(), String::new())),
            "--reason" => {
                let last = args
                    .skips
                    .last_mut()
                    .ok_or("--reason must follow a --skip")?;
                value.clone_into(&mut last.1);
            }
            "--run-location" => args.run_location = Some(value.clone()),
            "--filesystem" => args.filesystem = Some(value.clone()),
            "--av-state" => args.av_state = Some(value.clone()),
            "--origin" => args.origin = Some(value.clone()),
            other => return Err(format!("unknown flag {other}")),
        }
    }
    Ok(args)
}

/// Print what one run of a cell measured as `key=value` lines: the parameters of its row first, so
/// whoever reads the output needs nothing else, then the outcome.
fn report(def: &PathDef, measured: &Measured, copy: Option<(&str, Duration)>) {
    println!("cell={}", def.name);
    println!("family={:?}", def.family);
    println!("durability={}", def.durability_name());
    println!("threads={}", def.threads);
    println!("processes={}", def.processes);
    println!("concurrent_writer={}", u8::from(def.writer));
    println!("ceiling_mode={}", def.ceiling.mode());
    if let Some((method, took)) = copy {
        println!("copy_method={method}");
        println!("copy_ns={}", took.as_nanos());
    }
    if let Some(reason) = &measured.unsupported {
        println!("unsupported={reason}");
        return;
    }
    println!("signature_ok={}", u8::from(measured.signature_ok));
    if !measured.signature_ok {
        println!("signature_diff={}", measured.signature_diff);
    }
    println!("warmup={}", measured.warmup);
    println!("k={}", measured.k);
    if let Some(median) = measured.median_ns() {
        println!("median_ns={median}");
    }
    if let Some(p95) = measured.p95_ns() {
        println!("p95_ns={p95}");
    }
    println!("wall_ns={}", measured.wall_ns);
    if let Some(faults) = host::page_faults() {
        println!("page_faults={faults}");
    }
    // The largest reader's peak for a window of processes, else this process's own.
    let peak = measured
        .series
        .as_ref()
        .and_then(|s| s.peak_rss_bytes)
        .or_else(host::max_rss_bytes);
    if let Some(rss) = peak {
        println!("peak_rss_bytes={rss}");
    }
    if let Some(series) = &measured.series {
        println!("discard_s={}", measured.discard_s);
        println!("late_reads={}", series.late_reads);
        println!("longest_first_read_ns={}", series.longest_first_read_ns);
        if series.open_lock_retries > 0 || series.open_lock_retry_ns > 0 {
            println!("open_lock_retries={}", series.open_lock_retries);
            println!("open_lock_retry_ns={}", series.open_lock_retry_ns);
        }
        if series.writer_procs > 0 {
            println!("writer_procs={}", series.writer_procs);
            println!("writes_per_s_each={}", series.writes_per_s_each);
        }
        for row in &series.write_rows {
            println!("write={}", row.line());
        }
        for (second, reads) in series.reads.iter().enumerate() {
            let writes = series.writes.get(second).copied().unwrap_or(0);
            println!("second={second} reads={reads} writes={writes}");
        }
        if !series.write_ns.is_empty() {
            let mut sorted = series.write_ns.clone();
            sorted.sort_unstable();
            let asked = u64::try_from(sorted.len()).unwrap_or(u64::MAX);
            println!(
                "writes_accepted={}",
                asked - series.writes_refused - series.writes_stale
            );
            println!("writes_refused={}", series.writes_refused);
            println!("writes_stale={}", series.writes_stale);
            println!("write_slots_missed={}", series.write_slots_missed);
            for (name, p) in [("p50", 500), ("p99", 990)] {
                println!("write_{name}_ns={}", csv::percentile_sorted(&sorted, p));
            }
            println!("write_max_ns={}", sorted.last().copied().unwrap_or(0));
        }
        if let Some(wait) = series.writer_wait_ns {
            println!("writer_wait_ns={wait}");
            println!("writer_locks={}", series.writer_locks);
        }
        #[cfg(feature = "lock-trace")]
        if let Some(writer) = rdm_engine::lock::observe::stats()
            .roles
            .iter()
            .find(|r| r.role == rdm_engine::lock::Role::Writer)
        {
            println!("engine_writer_lock_wait_max_ns={}", writer.wait_max_ns);
            println!("engine_writer_locks={}", writer.taken);
            let [reopens, swapped, dropped, busy] = series.rebuilds;
            println!("engine_rebuilds={reopens},{swapped},{dropped},{busy}");
        }
    }
    for (method, count) in measured.counts.rows() {
        println!(
            "syscall={method} calls={} ns={} bytes={}",
            count.calls, count.ns, count.bytes
        );
    }
    #[cfg(feature = "profile")]
    if let Some(profile) = &measured.profile {
        println!("profile_wall_ns={}", profile.wall_ns);
        for row in csv::span_rows(profile) {
            println!("span={}", csv::span_line(&row));
        }
    }
}

fn run_cell(args: &Args) -> io::Result<()> {
    let name = args
        .cell
        .as_deref()
        .ok_or_else(|| io::Error::other("cell needs --cell"))?;
    let mut cell = registry()
        .into_iter()
        .find(|c| c.name() == name)
        .ok_or_else(|| io::Error::other(format!("no cell is named {name}")))?;
    let def = cell.def();
    // Without --campaign the run makes its own copy of the master: the same copy a matrix run makes.
    let own_copy = match &args.campaign {
        Some(_) => None,
        None => {
            let spec = Spec {
                nodes: args.nodes,
                history: args.history,
                seed: args.seed,
            };
            let (master, _) = generate_master(&spec)?;
            let run_dir = bench_home().join("runs").join(&args.run_id);
            let started = std::time::Instant::now();
            let method = copy_preserving_mtimes(&master, &run_dir)?;
            Some((run_dir, method, started.elapsed()))
        }
    };
    let dir = match (&args.campaign, &own_copy) {
        (Some(dir), _) | (None, Some((dir, _, _))) => dir.clone(),
        (None, None) => return Err(io::Error::other("no campaign to run on")),
    };
    let fs = Arc::new(CountingFs::new());
    let tuning = Tuning {
        warmup: args.warmup,
        k: args.k,
        window_s: args.window_s,
    };
    let result = measure(&mut *cell, &fs, &dir, &tuning);
    // The run copy is a copy of a master: give it back as soon as the run is over.
    drop(cell);
    if let Some((run_dir, _, _)) = &own_copy {
        if args.keep {
            println!("run_copy={}", run_dir.display());
        } else {
            std::fs::remove_dir_all(run_dir)?;
        }
    }
    report(
        def,
        &result?,
        own_copy.as_ref().map(|(_, method, took)| (*method, *took)),
    );
    Ok(())
}

/// The `session` child: run the cells of one session, in the order given, on the working copy of a
/// master, printing one block of `key=value` lines for each, then `---`. A cell that changes the copy
/// is followed by its restore, driven by the journal of the run; a pure cell is not. The handles a
/// cell opens go back to the session for the next, and the reader pool lives as long as the session.
fn run_session(args: &Args) -> io::Result<()> {
    let need = |what: &str, v: &Option<PathBuf>| {
        v.clone()
            .ok_or_else(|| io::Error::other(format!("session needs {what}")))
    };
    let copy = need("--campaign", &args.campaign)?;
    let master = need("--master", &args.master)?;
    let names = args
        .cells_list
        .clone()
        .ok_or_else(|| io::Error::other("session needs --cells"))?;
    let fs = Arc::new(CountingFs::new());
    if let Some(journal) = &args.journal {
        fs.journal_to(std::fs::File::create(journal)?);
    }
    let tuning = Tuning {
        warmup: args.warmup,
        k: args.k,
        window_s: args.window_s,
    };
    cells::begin_session();
    for name in names.split(',').filter(|n| !n.is_empty()) {
        let mut cell = registry()
            .into_iter()
            .find(|c| c.name() == name)
            .ok_or_else(|| io::Error::other(format!("no cell is named {name}")))?;
        let def = cell.def();
        fs.reset();
        // Read just before the cell, never waited for: a covariate of the run.
        let load = read_load();
        let started = std::time::Instant::now();
        let result = match injected_fault(name, &fs, &copy) {
            Some(fault) => fault,
            None => measure(&mut *cell, &fs, &copy, &tuning),
        };
        let failed = result.is_err();
        println!("cell={name}");
        if let Some(v) = load.avg_1m {
            println!("load_avg_1m={v}");
        }
        if let Some(v) = load.cpu_busy_pct {
            println!("cpu_busy_pct={v}");
        }
        match result {
            Ok(measured) => {
                cell.release();
                drop(cell);
                report(def, &measured, None);
            }
            Err(e) => {
                // What the cell held may be half done: nothing of it is kept for the next one.
                drop(cell);
                cells::end_session();
                cells::begin_session();
                println!("error={e}");
            }
        }
        let touched = fs.take_journal();
        println!("journal={}", touched.len());
        if !is_pure(def) {
            let restored = restore(&master, &copy, &touched)?;
            println!("restored={restored}");
            cells::await_delivery()?;
        }
        if cells::take_resync() && !is_pure(def) {
            // A writer died without saying what it changed: the journal is not the whole story, and
            // the copy is brought back from the master itself (a failure's cost, never a cell's).
            let paths = resync(&master, &copy)?;
            println!("copy_resynced={paths}");
            cells::await_delivery()?;
        }
        if failed && !is_pure(def) {
            // What a failed cell changed may be more than its journal holds: the next cell is run on
            // the copy only when the manifest says it is the master's.
            let diffs = manifest_diff(&manifest(&master)?, &manifest(&copy)?, 5);
            if !diffs.is_empty() {
                // No `---`: the cell did not finish, and the matrix reads its block as the failed one.
                println!("copy_dirty={}", diffs.join("; "));
                return Err(io::Error::other(format!(
                    "copy_dirty: after {name} the working copy is not the master: {}",
                    diffs.join("; ")
                )));
            }
        }
        // The cell's own cost to the matrix: its open, its measurement and its restore.
        println!("cell_wall_ns={}", started.elapsed().as_nanos());
        println!("---");
    }
    cells::end_session();
    Ok(())
}

/// A failure made on purpose, for the test that holds the matrix to surviving one. The debug build
/// reads `RDM_BENCH_FAULT=<cell>=<kind>`: the named cell does not run; it leaves `fault.stray` in the
/// working copy and fails (the kind `window` is the cell's own, see `concurrency.rs`). `journaled` registers the file with the journal, as a cell that failed
/// after its writers wrote does; `unjournaled` does not, so the restore cannot give it back; `die` ends the child outright. The
/// release build has no such thing.
#[cfg(debug_assertions)]
fn injected_fault(
    name: &str,
    fs: &Arc<CountingFs>,
    copy: &std::path::Path,
) -> Option<io::Result<cells::Measured>> {
    let spec = std::env::var("RDM_BENCH_FAULT").ok()?;
    let (cell, kind) = spec.split_once('=')?;
    if cell != name || !matches!(kind, "journaled" | "unjournaled" | "die") {
        return None;
    }
    if kind == "die" {
        eprintln!("rdm-bench: a fault injected by RDM_BENCH_FAULT: the child dies in {name}");
        std::process::exit(9);
    }
    let stray = copy.join("fault.stray");
    if kind == "journaled" {
        fs.touch(&stray);
    }
    Some(
        std::fs::write(&stray, b"left by a failed cell")
            .and_then(|()| Err(io::Error::other("a fault injected by RDM_BENCH_FAULT"))),
    )
}

#[cfg(not(debug_assertions))]
fn injected_fault(
    _: &str,
    _: &Arc<CountingFs>,
    _: &std::path::Path,
) -> Option<io::Result<cells::Measured>> {
    None
}

/// `preflight`: the clock-skew check of a shipped master, by itself.
fn run_preflight(args: &Args) -> io::Result<()> {
    let master = args
        .master
        .as_deref()
        .ok_or_else(|| io::Error::other("preflight needs --master"))?;
    let walked = manifest(master)?;
    preflight_mtimes(&walked, std::time::SystemTime::now(), matrix::MIN_AGE_S)
        .map_err(io::Error::other)?;
    println!("files={}", walked.values().filter(|e| !e.dir).count());
    Ok(())
}

/// `verify-copy`: whether a working copy is its master, by path, size and mtime to the nanosecond.
fn run_verify_copy(args: &Args) -> io::Result<()> {
    let (Some(master), Some(copy)) = (args.master.as_deref(), args.campaign.as_deref()) else {
        return Err(io::Error::other(
            "verify-copy needs --master and --campaign",
        ));
    };
    let diffs = manifest_diff(&manifest(master)?, &manifest(copy)?, 10);
    if diffs.is_empty() {
        println!("copy=equal");
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "copy differs: {}",
            diffs.join("; ")
        )))
    }
}

/// A campaign of one's own is never written where masters live: they are read-only, keyed and
/// shared by every run, and a plain campaign among them would be taken for one.
fn refuse_masters(dest: &std::path::Path) -> io::Result<()> {
    let masters = std::path::absolute(bench_home().join("masters"))?;
    if std::path::absolute(dest)?.starts_with(&masters) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "--dest is inside the masters directory {}",
                masters.display()
            ),
        ));
    }
    Ok(())
}

fn run(subcommand: &str, args: &Args) -> io::Result<()> {
    match subcommand {
        "generate" => {
            let spec = Spec {
                nodes: args.nodes,
                history: args.history,
                seed: args.seed,
            };
            // Without --dest the master of the key, generated once and read-only; with it, a plain
            // campaign written there, for whoever needs one that is theirs to change.
            let (path, meta) = match &args.dest {
                Some(dest) => {
                    refuse_masters(dest)?;
                    (dest.clone(), generate(&spec, dest)?)
                }
                None => generate_master(&spec)?,
            };
            println!("path={} {}", path.display(), meta.summary());
            Ok(())
        }
        "cells" => {
            for cell in registry() {
                let class = if is_pure(cell.def()) {
                    "pure"
                } else {
                    "writes"
                };
                println!("{} {:?} {class}", cell.name(), cell.def().family);
            }
            Ok(())
        }
        "cell" => run_cell(args),
        "session" => run_session(args),
        "preflight" => run_preflight(args),
        "version" => {
            // The commit the build step baked into this binary, which no environment at run time can say.
            println!(
                "harness_sha={}",
                option_env!("RDM_BENCH_SHA").unwrap_or("unknown")
            );
            Ok(())
        }
        "pack" => {
            let (Some(master), Some(out)) = (args.master.as_deref(), args.out_file.as_deref())
            else {
                return Err(io::Error::other("pack needs --master and --out"));
            };
            println!("{}", pack(master, out)?);
            Ok(())
        }
        "unpack" => {
            let (Some(archive), Some(into)) = (args.archive.as_deref(), args.into.as_deref())
            else {
                return Err(io::Error::other("unpack needs --archive and --into"));
            };
            println!("{}", unpack(archive, into)?);
            Ok(())
        }
        "verify-copy" => run_verify_copy(args),
        "reader" => {
            let dir = args
                .campaign
                .as_deref()
                .ok_or_else(|| io::Error::other("reader needs --campaign"))?;
            reader_main(dir)
        }
        "writer" => {
            let dir = args
                .campaign
                .as_deref()
                .ok_or_else(|| io::Error::other("writer needs --campaign"))?;
            writer_main(dir, args.index)
        }
        "matrix" if args.seed != SEED => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "matrix has no --seed: it runs the study's masters and order",
        )),
        "matrix" => run_matrix(&MatrixArgs {
            host: args.host.clone(),
            cell: args.cell.clone(),
            grid: args.grid.clone(),
            nodes: args.nodes,
            history: args.history,
            runs: args.runs.unwrap_or(0),
            run_id: args.run_id.clone(),
            out: args.out.clone(),
            skips: args.skips.clone(),
            run_location: args
                .run_location
                .clone()
                .unwrap_or_else(|| "default".to_owned()),
            filesystem: args
                .filesystem
                .clone()
                .unwrap_or_else(|| "unknown".to_owned()),
            av_state: args.av_state.clone().unwrap_or_else(|| "na".to_owned()),
            origin: args.origin.clone().unwrap_or_else(|| "pilot".to_owned()),
            ignore_builders: args.ignore_builders,
            max_hours: args.max_hours,
            accept_projection: args.accept_projection,
            cost_table: args.cost_table.clone(),
            bin_mimalloc: args.bin_mimalloc.clone(),
            warmup: args.warmup,
            k: args.k,
            window_s: args.window_s,
            group: args.group.clone(),
        }),
        other => Err(io::Error::other(format!("unknown subcommand {other}"))),
    }
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let Some((subcommand, flags)) = argv.split_first() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    if matches!(subcommand.as_str(), "--help" | "-h" | "help")
        || flags.iter().any(|f| f == "--help")
    {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let args = match parse(subcommand, flags) {
        Ok(args) => args,
        Err(message) => {
            eprintln!("rdm-bench: {message}");
            return ExitCode::from(2);
        }
    };
    match run(subcommand, &args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("rdm-bench: {err}");
            ExitCode::FAILURE
        }
    }
}
