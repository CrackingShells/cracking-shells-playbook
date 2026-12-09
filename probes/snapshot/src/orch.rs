//! The orchestrator: 30 reader processes and one writer thread on one snapshot, one row per run.

use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::layout::Snap;
use crate::mem::{self, Proc};
use crate::reader::HIST;
use crate::writer::{WStats, Writer};

/// One kind of run.
#[derive(Clone)]
pub struct Case {
    pub label: &'static str,
    pub decode: bool,
    pub grace_ms: u64,
    pub check: bool,
    /// Updates per second; 0 as fast as pages allow; negative: no writer.
    pub rate: i64,
    pub grow: bool,
    /// Readers stall mid-read (see `Reader`): the hazard the stamp check exists for.
    pub stall: bool,
    /// Total reads per second across the readers (0: unpaced).
    pub pace: u32,
}

pub const HEADER: &str = "host\tlabel\trun\tdepth\tgrace_ms\tcheck\tstall\tpace\trate\treaders\tsecs\treads\treads_per_s\tretries\ttorn\tfailed\tdecode_errors\tread_p50_us\tread_p99_us\tread_max_us\tupdates\tupdates_per_s\tupd_p50_us\tupd_p99_us\tupd_max_us\tstall_ms\textensions\textend_ms\tremaps\tremap_ms\tmem_private_mb\tmem_total_once_mb\tavail_delta_mb\tload1";

struct Kid {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

fn field(line: &str, k: &str) -> u64 {
    line.split_whitespace()
        .find_map(|w| w.strip_prefix(k)?.strip_prefix('=')?.parse().ok())
        .unwrap_or(0)
}

fn pct(h: &[u64], q: f64) -> f64 {
    let total: u64 = h.iter().sum();
    // CAST: counts stay far below 2^53.
    let want = (total as f64 * q).ceil();
    let mut acc = 0.0;
    for (i, c) in h.iter().enumerate() {
        acc += *c as f64;
        if acc >= want {
            // the upper edge of the log2 bucket, in microseconds
            return 2_f64.powi(i32::try_from(i + 1).unwrap_or(40)) / 1000.0;
        }
    }
    0.0
}

fn quant(v: &mut [u64], q: f64) -> f64 {
    v.sort_unstable();
    // CAST: an index below the length.
    let i = ((v.len().saturating_sub(1)) as f64 * q) as usize;
    v.get(i).map_or(0.0, |x| *x as f64 / 1000.0)
}

/// Runs one case for `secs` seconds with `readers` reader processes and returns its row.
///
/// # Errors
/// A process cannot be started, or a reader does not get ready.
pub fn run_once(exe: &Path, snap_in: &Path, case: &Case, run: usize, readers: usize, secs: f64, host: &str) -> io::Result<String> {
    // A growth run extends the file, so it works on a copy and leaves the snapshot's size alone.
    let grown = snap_in.with_extension("grow");
    let snap: &Path = if case.grow {
        std::fs::copy(snap_in, &grown)?;
        &grown
    } else {
        snap_in
    };
    let mut kids: Vec<Kid> = Vec::new();
    for _ in 0..readers {
        let mut child = Command::new(exe)
            .arg("reader")
            .arg(snap)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let stdin = child.stdin.take().ok_or_else(|| io::Error::other("no stdin"))?;
        let stdout = BufReader::new(child.stdout.take().ok_or_else(|| io::Error::other("no stdout"))?);
        kids.push(Kid { child, stdin, stdout });
    }
    let mut procs = Vec::new();
    for k in &mut kids {
        let mut line = String::new();
        k.stdout.read_line(&mut line)?;
        let f: Vec<&str> = line.split_whitespace().collect();
        let [ "ready", base, len ] = f.as_slice() else {
            return Err(io::Error::other(format!("a reader did not get ready: {line:?}")));
        };
        procs.push(Proc {
            pid: k.child.id(),
            base: base.parse().map_err(io::Error::other)?,
            len: len.parse().map_err(io::Error::other)?,
        });
    }
    let file = OpenOptions::new().read(true).write(true).open(snap)?;
    let own = Snap::ro(&file)?;
    let stop = AtomicBool::new(false);
    let go = format!(
        "go {secs} {} {} {} {}\n",
        if case.decode { "decode" } else { "lookup" },
        if case.check { "on" } else { "off" },
        if case.stall { "200000 100" } else { "0 0" },
        f64::from(case.pace) / f64::from(u32::try_from(readers).unwrap_or(1).max(1))
    );
    let writer = if case.rate >= 0 {
        Some(Writer::open(snap, Duration::from_millis(case.grace_ms), case.grow)?)
    } else {
        None
    };
    let rate = u32::try_from(case.rate.max(0)).unwrap_or(u32::MAX);
    let before = mem::available();
    let load = mem::load1();
    let (lines, sample, mid, ws) = std::thread::scope(|s| -> io::Result<_> {
        let h = writer.map(|mut w| {
            let stop = &stop;
            s.spawn(move || w.run(rate, stop))
        });
        for k in &mut kids {
            k.stdin.write_all(go.as_bytes())?;
            k.stdin.flush()?;
        }
        std::thread::sleep(Duration::from_secs_f64(secs * 0.4));
        let sample = mem::sample(&procs, (own.base(), own.len()));
        let mid = mem::available();
        let mut lines = Vec::new();
        for k in &mut kids {
            let mut line = String::new();
            k.stdout.read_line(&mut line)?;
            lines.push(line);
        }
        stop.store(true, Ordering::Relaxed);
        let ws = match h {
            Some(h) => h.join().map_err(|_| io::Error::other("the writer panicked"))??,
            None => WStats::default(),
        };
        Ok((lines, sample, mid, ws))
    })?;
    for k in &mut kids {
        let _ = writeln!(k.stdin, "quit");
        let _ = k.child.wait();
    }
    if case.grow {
        std::fs::remove_file(&grown)?;
    }
    let mut sum = [0_u64; 8];
    let mut hist = vec![0_u64; HIST];
    for l in &lines {
        if !l.starts_with("done") {
            return Err(io::Error::other(format!("a reader failed: {l:?}")));
        }
        for (i, k) in ["reads", "retries", "torn", "failed", "decode_errors", "remaps", "remap_ns"].iter().enumerate() {
            if let Some(x) = sum.get_mut(i) {
                *x += field(l, k);
            }
        }
        sum[7] = sum[7].max(field(l, "max_ns"));
        if let Some(h) = l.split("hist=").nth(1) {
            for (i, v) in h.trim().split(',').enumerate() {
                if let Some(x) = hist.get_mut(i) {
                    *x += v.parse::<u64>().unwrap_or(0);
                }
            }
        }
    }
    let mut lat = ws.lat_ns.clone();
    // CAST: counts and byte totals are far below 2^53; megabytes are for reading.
    let mb = |b: u64| b as f64 / 1e6;
    let reads = sum[0];
    let delta = match (before, mid) {
        (Some(b), Some(m)) => (b as f64 - m as f64) / 1e6,
        _ => f64::NAN,
    };
    Ok(format!(
        "{host}\t{}\t{run}\t{}\t{}\t{}\t{}\t{}\t{}\t{readers}\t{secs}\t{reads}\t{:.0}\t{}\t{}\t{}\t{}\t{:.1}\t{:.1}\t{:.1}\t{}\t{:.0}\t{:.1}\t{:.1}\t{:.1}\t{:.0}\t{}\t{:.1}\t{}\t{:.1}\t{:.0}\t{:.0}\t{:.0}\t{:.2}",
        case.label,
        if case.decode { "decode" } else { "lookup" },
        case.grace_ms,
        if case.check { "on" } else { "off" },
        if case.stall { "stall" } else { "-" },
        case.pace,
        case.rate,
        reads as f64 / secs,
        sum[1],
        sum[2],
        sum[3],
        sum[4],
        pct(&hist, 0.5),
        pct(&hist, 0.99),
        sum[7] as f64 / 1000.0,
        ws.updates,
        ws.updates as f64 / secs,
        quant(&mut lat, 0.5),
        quant(&mut lat, 0.99),
        lat.last().map_or(0.0, |x| *x as f64 / 1000.0),
        ws.stall_ns as f64 / 1e6,
        ws.extensions,
        ws.extend_ns as f64 / 1e6,
        sum[5],
        sum[6] as f64 / 1e6,
        mb(sample.private),
        mb(sample.total_once),
        delta,
        load.unwrap_or(f64::NAN),
    ))
}

/// Appends `row` to `out`, with the header if the file is new.
///
/// # Errors
/// The file cannot be written.
pub fn append(out: &Path, row: &str) -> io::Result<()> {
    let new = !out.exists();
    let mut f: File = OpenOptions::new().create(true).append(true).open(out)?;
    if new {
        writeln!(f, "{HEADER}")?;
    }
    writeln!(f, "{row}")
}
