//! snapshot-probe: bounds option E (a shared memory-mapped snapshot) on one host.
//!
//! ```text
//! snapshot-probe build  <master dir> <snapshot file> [headroom pages]
//! snapshot-probe matrix <snapshot file> <results.tsv> <host> [seconds] [repeats] [readers]
//! snapshot-probe reader <snapshot file>        (started by matrix)
//! ```

mod build;
mod layout;
mod mem;
mod orch;
mod reader;
mod writer;

use std::io;
use std::path::PathBuf;

use orch::Case;

const fn case(label: &'static str, decode: bool, grace_ms: u64, check: bool, rate: i64, grow: bool, stall: bool, pace: u32) -> Case {
    Case { label, decode, grace_ms, check, rate, grow, stall, pace }
}

/// The cases of a host and how often each runs: the gate cases five times, the rest fewer.
fn cases(repeats: usize) -> Vec<(Case, usize)> {
    vec![
        (case("lookup_gate", false, 2000, true, 100, false, false, 0), repeats),
        (case("decode_gate", true, 2000, true, 100, false, false, 0), repeats),
        (case("lookup_writer_max", false, 2000, true, 0, false, false, 0), 3),
        (case("lookup_no_writer", false, 2000, true, -1, false, false, 0), 3),
        (case("stress_g0_check", false, 0, true, 0, false, true, 0), 3),
        (case("mutant_g0_nocheck", false, 0, false, 0, false, true, 0), 3),
        (case("lookup_gate_stalled", false, 2000, true, 100, false, true, 0), 3),
        (case("lookup_paced300", false, 2000, true, 100, false, false, 300), 5),
        (case("decode_paced300", true, 2000, true, 100, false, false, 300), 5),
        (case("growth", false, 2000, true, 100, true, false, 0), 1),
    ]
}

fn run() -> io::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let arg = |i: usize| args.get(i).map(String::as_str);
    match arg(1) {
        Some("build") => {
            let (Some(master), Some(out)) = (arg(2), arg(3)) else {
                return Err(io::Error::other("build <master> <snapshot> [headroom]"));
            };
            let headroom = arg(4).map_or(Ok(4096), str::parse).map_err(io::Error::other)?;
            let b = build::build(&PathBuf::from(master), &PathBuf::from(out), headroom)?;
            // CAST: nanosecond totals of a build are far below 2^53.
            let s = |n: u128| n as f64 / 1e9;
            println!(
                "built nodes={} logical_pages={} file_bytes={} bundle_bytes={} open_s={:.3} encode_s={:.3} write_s={:.3}",
                b.nodes, b.logical_pages, b.bytes, b.bundle_bytes, s(b.open_ns), s(b.encode_ns), s(b.write_ns)
            );
            Ok(())
        }
        Some("reader") => reader::main(&PathBuf::from(arg(2).ok_or_else(|| io::Error::other("reader <snapshot>"))?)),
        Some("matrix") => {
            let (Some(snap), Some(out), Some(host)) = (arg(2), arg(3), arg(4)) else {
                return Err(io::Error::other("matrix <snapshot> <out.tsv> <host> [secs] [repeats] [readers] [only]"));
            };
            let secs: f64 = arg(5).map_or(Ok(20.0), str::parse).map_err(io::Error::other)?;
            let repeats: usize = arg(6).map_or(Ok(5), str::parse).map_err(io::Error::other)?;
            let readers: usize = arg(7).map_or(Ok(30), str::parse).map_err(io::Error::other)?;
            let exe = std::env::current_exe()?;
            let mut plan: Vec<(Case, usize)> = Vec::new();
            let only = arg(8);
            for (c, n) in cases(repeats) {
                if only.is_some_and(|o| !c.label.contains(o)) {
                    continue;
                }
                for r in 0..n {
                    plan.push((c.clone(), r));
                }
            }
            // The order is shuffled with a seed recorded in the row order, not fixed.
            let mut x = 0x2026_1209_u64 ^ u64::from(std::process::id());
            for i in (1..plan.len()).rev() {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                plan.swap(i, usize::try_from(x % u64::try_from(i + 1).unwrap_or(1)).unwrap_or(0));
            }
            let snap = PathBuf::from(snap);
            let out = PathBuf::from(out);
            for (c, r) in &plan {
                let s = if c.grow { secs.max(25.0) } else { secs };
                let row = orch::run_once(&exe, &snap, c, *r, readers, s, host)?;
                orch::append(&out, &row)?;
                println!("{row}");
            }
            Ok(())
        }
        _ => Err(io::Error::other("usage: snapshot-probe <build|matrix|reader> ...")),
    }
}

fn main() {
    if let Err(e) = run() {
        eprintln!("snapshot-probe: {e}");
        std::process::exit(1);
    }
}
