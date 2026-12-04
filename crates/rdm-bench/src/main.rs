//! `rdm-bench`: generate campaigns, run one cell, or run the matrix.
//!
//! ```text
//! rdm-bench generate --nodes N --history H [--seed S]
//! rdm-bench cell     --cell NAME --nodes N --history H [--seed S] [--stat-delay-us US] [--host HOST] [--run-id ID] [--out DIR]
//! rdm-bench matrix   --host HOST [--cell FILTER] [--run-id ID] [--out DIR]
//! ```
//!
//! Each subcommand calls the module that owns it. The modules fail with "not implemented: <leaf>"
//! until that leaf fills them in.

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

use countingfs::CountingFs;
use generator::{Spec, generate, master_path};
use matrix::{MatrixArgs, SEED, run_matrix};

/// The error every stub returns, naming the leaf that owns the body.
pub(crate) fn not_implemented(owner: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        format!("not implemented: {owner}"),
    )
}

/// The parsed command line: every flag of every subcommand, the subcommand picking what it reads.
#[derive(Debug, Default)]
struct Args {
    cell: Option<String>,
    host: String,
    run_id: String,
    out: PathBuf,
    nodes: u32,
    history: u32,
    seed: u64,
    /// Delay planted on every `stat` (the positive control), in µs; 0 plants none.
    stat_delay_us: u64,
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
        let value = it.next().ok_or_else(|| format!("{flag} needs a value"))?;
        match flag.as_str() {
            "--cell" => args.cell = Some(value.clone()),
            "--host" => args.host.clone_from(value),
            "--run-id" => args.run_id.clone_from(value),
            "--out" => args.out = PathBuf::from(value),
            "--nodes" => args.nodes = value.parse().map_err(|e| format!("--nodes: {e}"))?,
            "--history" => args.history = value.parse().map_err(|e| format!("--history: {e}"))?,
            "--seed" => args.seed = value.parse().map_err(|e| format!("--seed: {e}"))?,
            "--stat-delay-us" => {
                args.stat_delay_us = value.parse().map_err(|e| format!("--stat-delay-us: {e}"))?;
            }
            other => return Err(format!("unknown flag {other}")),
        }
    }
    Ok(args)
}

fn run(subcommand: &str, args: &Args) -> io::Result<()> {
    let spec = Spec {
        nodes: args.nodes,
        history: args.history,
        seed: args.seed,
    };
    match subcommand {
        "generate" => {
            let meta = generate(&spec, &master_path(&spec))?;
            println!("{}", meta.summary());
            Ok(())
        }
        "cell" => {
            let name = args
                .cell
                .as_deref()
                .ok_or_else(|| io::Error::other("cell needs --cell"))?;
            let mut cell = cells::registry()
                .into_iter()
                .find(|c| c.name() == name)
                .ok_or_else(|| not_implemented("bench_cells"))?;
            let fs = Arc::new(
                CountingFs::new().with_stat_delay(Duration::from_micros(args.stat_delay_us)),
            );
            cell.prepare(&master_path(&spec), Arc::clone(&fs))?;
            // What `prepare` did is not the path: the first iteration is counted from here.
            fs.reset();
            cell.iterate()?;
            let counts = fs.snapshot();
            println!(
                "{} signature_ok={}",
                cell.name(),
                counts == cell.signature()
            );
            for (method, count) in counts.rows() {
                println!(
                    "{method} calls={} ns={} bytes={}",
                    count.calls, count.ns, count.bytes
                );
            }
            Ok(())
        }
        "matrix" => run_matrix(&MatrixArgs {
            host: args.host.clone(),
            cell: args.cell.clone(),
            run_id: args.run_id.clone(),
            out: args.out.clone(),
        }),
        other => Err(io::Error::other(format!("unknown subcommand {other}"))),
    }
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let Some((subcommand, flags)) = argv.split_first() else {
        eprintln!("usage: rdm-bench <generate|cell|matrix> [flags]");
        return ExitCode::from(2);
    };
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
