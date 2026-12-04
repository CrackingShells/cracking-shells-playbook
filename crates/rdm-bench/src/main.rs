//! `rdm-bench`: generate campaigns, run one cell, or run the matrix.
//!
//! ```text
//! rdm-bench generate --nodes N --history H [--seed S] [--dest DIR]
//! rdm-bench cells
//! rdm-bench cell     --cell NAME (--campaign DIR | --nodes N --history H [--seed S] [--keep])
//!                    [--warmup W] [--k K] [--window-s S] [--run-id ID]
//! rdm-bench reader   --campaign DIR --window-s S
//! rdm-bench matrix   --host HOST [--cells CSV] [--cell FILTER] [--nodes N] [--history H] [--runs R] [--run-id ID]
//!                    [--out DIR] [--skip CELL --reason TEXT]... [--origin ORIGIN]
//!                    [--run-location L] [--filesystem FS] [--av-state S]
//!                    [--gate-limit X] [--gate-attempts N] [--gate-wait-s S] [--own-load-wait-s S]
//!                    [--warmup W] [--k K] [--window-s S]
//! ```
//!
//! `cell` runs one cell in this process and prints `key=value` lines. With `--campaign` it runs on
//! that run copy (what the matrix does, one child process per run); with `--nodes` and `--history`
//! it generates or finds the master, makes its own run copy, runs on it and removes it, unless
//! `--keep`. `generate --dest` writes a plain campaign of one's own where `generate` alone makes the
//! master. `reader` is the child of a window cell with processes. `matrix` is the load-gated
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

use cells::{Measured, PathDef, Tuning, measure, reader_main, registry};
use countingfs::CountingFs;
use generator::{Spec, bench_home, generate, generate_master};
use matrix::{
    GATE_ATTEMPTS, GATE_WAIT_S, MatrixArgs, OWN_LOAD_WAIT_S, SEED, copy_preserving_mtimes, host,
    run_matrix,
};

/// Runs of every cell of the grid: R01's 10.
const DEFAULT_RUNS: u32 = 10;

/// What `--help` prints: the subcommands, and the environment the bench reads.
const USAGE: &str = "usage: rdm-bench <generate|cells|cell|reader|matrix> [flags]

  generate --nodes N --history H [--seed S] [--dest DIR]
  cells
  cell     --cell NAME (--campaign DIR | --nodes N --history H [--seed S] [--keep])
           [--warmup W] [--k K] [--window-s S] [--run-id ID]
  reader   --campaign DIR --window-s S
  matrix   --host HOST [--cells CSV] [--cell FILTER] [--nodes N] [--history H] [--runs R]
           [--run-id ID] [--out DIR] [--skip CELL --reason TEXT]... [--origin ORIGIN]
           [--run-location L] [--filesystem FS] [--av-state S]
           [--gate-limit X] [--gate-attempts N] [--gate-wait-s S] [--own-load-wait-s S]
           [--warmup W] [--k K] [--window-s S]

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
    grid: Option<PathBuf>,
    dest: Option<PathBuf>,
    keep: bool,
    nodes: u32,
    history: u32,
    seed: u64,
    warmup: Option<u32>,
    k: Option<u32>,
    window_s: Option<u32>,
    runs: Option<u32>,
    skips: Vec<(String, String)>,
    run_location: Option<String>,
    filesystem: Option<String>,
    av_state: Option<String>,
    origin: Option<String>,
    gate_limit: Option<f64>,
    gate_attempts: Option<u32>,
    gate_wait_s: Option<u64>,
    own_load_wait_s: Option<u64>,
}

fn parse(flags: &[String]) -> Result<Args, String> {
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
        let value = it.next().ok_or_else(|| format!("{flag} needs a value"))?;
        let number = |e: std::num::ParseIntError| format!("{flag}: {e}");
        match flag.as_str() {
            "--cell" => args.cell = Some(value.clone()),
            "--host" => args.host.clone_from(value),
            "--run-id" => args.run_id.clone_from(value),
            "--out" => args.out = PathBuf::from(value),
            "--campaign" => args.campaign = Some(PathBuf::from(value)),
            "--cells" => args.grid = Some(PathBuf::from(value)),
            "--dest" => args.dest = Some(PathBuf::from(value)),
            "--nodes" => args.nodes = value.parse().map_err(number)?,
            "--history" => args.history = value.parse().map_err(number)?,
            "--seed" => args.seed = value.parse().map_err(number)?,
            "--warmup" => args.warmup = Some(value.parse().map_err(number)?),
            "--k" => args.k = Some(value.parse().map_err(number)?),
            "--window-s" => args.window_s = Some(value.parse().map_err(number)?),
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
            "--gate-limit" => {
                args.gate_limit = Some(value.parse().map_err(|e| format!("{flag}: {e}"))?);
            }
            "--gate-attempts" => args.gate_attempts = Some(value.parse().map_err(number)?),
            "--gate-wait-s" => args.gate_wait_s = Some(value.parse().map_err(number)?),
            "--own-load-wait-s" => args.own_load_wait_s = Some(value.parse().map_err(number)?),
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
    if let Some(rss) = host::max_rss_bytes() {
        println!("max_rss_bytes={rss}");
    }
    if let Some(series) = &measured.series {
        println!("discard_s={}", measured.discard_s);
        for (second, reads) in series.reads.iter().enumerate() {
            let writes = series.writes.get(second).copied().unwrap_or(0);
            println!("second={second} reads={reads} writes={writes}");
        }
        if let Some(wait) = series.writer_wait_ns {
            println!("writer_wait_ns={wait}");
            println!("writer_locks={}", series.writer_locks);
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
    let fs = Arc::new(
        CountingFs::new().with_stat_delay(Duration::from_micros(u64::from(def.stat_delay_us))),
    );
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
                println!("{} {:?}", cell.name(), cell.def().family);
            }
            Ok(())
        }
        "cell" => run_cell(args),
        "reader" => {
            let dir = args
                .campaign
                .as_deref()
                .ok_or_else(|| io::Error::other("reader needs --campaign"))?;
            reader_main(dir, args.window_s.unwrap_or(0))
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
            runs: args.runs.unwrap_or(DEFAULT_RUNS),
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
            gate_limit: args.gate_limit,
            gate_attempts: args.gate_attempts.unwrap_or(GATE_ATTEMPTS),
            gate_wait_s: args.gate_wait_s.unwrap_or(GATE_WAIT_S),
            own_load_wait_s: args.own_load_wait_s.unwrap_or(OWN_LOAD_WAIT_S),
            warmup: args.warmup,
            k: args.k,
            window_s: args.window_s,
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
    let args = match parse(flags) {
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
