//! A reader: maps the snapshot read-only and reads nodes with no lock. Runs as its own process.

use std::fs::File;
use std::hint::black_box;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{Ordering, fence};
use std::time::{Duration, Instant};

use rdm_schema::stored::Node;

use crate::layout::{H_FILE_PAGES, H_INDEX_N, H_ROOT, KEY_LEN, PAGE, PAGE_HDR, Snap, TABLE_ENTRY, bundle_ok, parts};

/// Attempts at one read before it is reported as failed.
const MAX_ATTEMPTS: u32 = 1000;
pub const HIST: usize = 40;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Depth {
    /// Stamp-checked bytes of the bundle, verified.
    Lookup,
    /// As `Lookup`, then the store's own decode of the node.
    Decode,
}

/// What a window of reads counted.
#[derive(Default)]
pub struct Counts {
    pub reads: u64,
    /// Reads that had to start again (a stamp changed, or a root moved under them).
    pub retries: u64,
    /// Reads that returned a bundle that failed the checksum or named another node.
    pub torn: u64,
    /// Reads that gave up after `MAX_ATTEMPTS`.
    pub failed: u64,
    pub remaps: u64,
    pub remap_ns: u64,
    pub decode_errors: u64,
    pub max_ns: u64,
    /// Log2 histogram of the time of a read, in ns.
    pub hist: Vec<u64>,
}

pub struct Reader {
    path: PathBuf,
    snap: Snap,
    out: Vec<u8>,
    pub remaps: u64,
    pub remap_ns: u64,
    /// A reader suspended between loading its page and copying it: every `stall_every` attempts
    /// it sleeps `stall_ms` there (0: never). It is how a stalled process meets a reused page.
    stall_every: u64,
    stall_ms: u64,
    attempts: u64,
    /// Reads per second this reader holds itself to (0: as fast as it can).
    pub pace_hz: f64,
}

enum Attempt {
    Done,
    Retry,
    Torn,
}

impl Reader {
    /// # Errors
    /// The file cannot be opened or mapped.
    pub fn open(path: &Path) -> io::Result<Self> {
        let snap = Snap::ro(&File::open(path)?)?;
        Ok(Self {
            path: path.to_path_buf(),
            snap,
            out: Vec::with_capacity(PAGE),
            remaps: 0,
            remap_ns: 0,
            stall_every: 0,
            stall_ms: 0,
            attempts: 0,
            pace_hz: 0.0,
        })
    }

    #[must_use]
    pub fn snap(&self) -> &Snap {
        &self.snap
    }

    /// Maps the file again when the writer grew it; returns whether `phys` is inside the map now.
    fn ensure(&mut self, phys: usize) -> io::Result<bool> {
        if phys < self.snap.pages() {
            return Ok(true);
        }
        let t = Instant::now();
        self.snap = Snap::ro(&File::open(&self.path)?)?;
        self.remaps += 1;
        self.remap_ns += u64::try_from(t.elapsed().as_nanos()).unwrap_or(u64::MAX);
        Ok(phys < self.snap.pages())
    }

    fn attempt(&mut self, key: &[u8; KEY_LEN], logical: usize, off: usize, len: usize, check: bool) -> io::Result<Attempt> {
        let g0 = self.snap.word(H_ROOT[0]).load(Ordering::Acquire);
        let g1 = self.snap.word(H_ROOT[1]).load(Ordering::Acquire);
        let slot = H_ROOT[usize::from(g1 > g0)];
        let table = usize::try_from(self.snap.word(slot + 8).load(Ordering::Acquire)).unwrap_or(usize::MAX);
        let tstamp = self.snap.word(slot + 16).load(Ordering::Acquire);
        if !self.ensure(table)? {
            return Ok(if check { Attempt::Retry } else { Attempt::Torn });
        }
        if check && self.snap.stamp(table) != tstamp {
            return Ok(Attempt::Retry);
        }
        let e = table * PAGE + PAGE_HDR + logical * TABLE_ENTRY;
        let phys = usize::try_from(self.snap.word(e).load(Ordering::Acquire)).unwrap_or(usize::MAX);
        let estamp = self.snap.word(e + 8).load(Ordering::Acquire);
        fence(Ordering::Acquire);
        if check && self.snap.stamp(table) != tstamp {
            return Ok(Attempt::Retry);
        }
        if !self.ensure(phys)? {
            return Ok(if check { Attempt::Retry } else { Attempt::Torn });
        }
        if check && self.snap.stamp(phys) != estamp {
            return Ok(Attempt::Retry);
        }
        fence(Ordering::Acquire);
        self.attempts += 1;
        if self.stall_every != 0 && self.attempts % self.stall_every == 0 {
            std::thread::sleep(Duration::from_millis(self.stall_ms));
        }
        self.out.clear();
        self.out.reserve(len);
        // SAFETY: `phys` is inside the map (`ensure`), `off + len` stays inside its page (the
        // index was built that way), and `out` has room for `len` bytes. The bytes may be
        // overwritten while they are copied; that is what the stamp read after the copy detects,
        // and nothing reads them as anything but bytes before the checksum has verified them.
        unsafe {
            std::ptr::copy_nonoverlapping(self.snap.at(phys * PAGE + off), self.out.as_mut_ptr(), len);
            self.out.set_len(len);
        }
        fence(Ordering::Acquire);
        if check && self.snap.stamp(phys) != estamp {
            return Ok(Attempt::Retry);
        }
        Ok(if bundle_ok(&self.out, key) { Attempt::Done } else { Attempt::Torn })
    }

    /// One read of the node at index position `i`: binary search by key, then the bundle.
    ///
    /// # Errors
    /// The file cannot be mapped again after a growth.
    pub fn read(&mut self, i: usize, depth: Depth, check: bool, c: &mut Counts) -> io::Result<()> {
        let (key, ..) = self.snap.entry(i);
        let Some(pos) = self.snap.find(&key) else {
            c.failed += 1;
            return Ok(());
        };
        let (_, logical, off, len) = self.snap.entry(pos);
        for _ in 0..MAX_ATTEMPTS {
            match self.attempt(&key, logical, off, len, check)? {
                Attempt::Retry => c.retries += 1,
                Attempt::Torn => {
                    c.torn += 1;
                    return Ok(());
                }
                Attempt::Done => {
                    black_box(self.out.len());
                    if depth == Depth::Decode {
                        let node = parts(&self.out).map(|p| p.0);
                        match node {
                            Some(bytes) => {
                                if rdm_engine::codec::decode::<Node>("nodes/x.json", bytes).is_err() {
                                    c.decode_errors += 1;
                                }
                            }
                            None => c.decode_errors += 1,
                        }
                    }
                    return Ok(());
                }
            }
        }
        c.failed += 1;
        Ok(())
    }

    /// Reads random nodes for `seconds`.
    ///
    /// # Errors
    /// As [`Reader::read`].
    pub fn window(&mut self, seconds: f64, depth: Depth, check: bool, seed: u64) -> io::Result<Counts> {
        let n = usize::try_from(self.snap.word(H_INDEX_N).load(Ordering::Relaxed)).unwrap_or(1).max(1);
        let _ = self.snap.word(H_FILE_PAGES);
        let mut c = Counts { hist: vec![0; HIST], ..Counts::default() };
        let mut x = seed | 1;
        let start = Instant::now();
        let end = start + Duration::from_secs_f64(seconds);
        let mut k = 0_u32;
        loop {
            let t = Instant::now();
            if t >= end {
                break;
            }
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            let i = usize::try_from(x % u64::try_from(n).unwrap_or(1)).unwrap_or(0);
            self.read(i, depth, check, &mut c)?;
            let ns = u64::try_from(t.elapsed().as_nanos()).unwrap_or(u64::MAX);
            c.reads += 1;
            c.max_ns = c.max_ns.max(ns);
            let b = usize::try_from(63 - ns.max(1).leading_zeros()).unwrap_or(0).min(HIST - 1);
            if let Some(h) = c.hist.get_mut(b) {
                *h += 1;
            }
            if self.pace_hz > 0.0 {
                k += 1;
                let due = start + Duration::from_secs_f64(f64::from(k) / self.pace_hz);
                if let Some(wait) = due.checked_duration_since(Instant::now()) {
                    std::thread::sleep(wait);
                }
            }
        }
        c.remaps = self.remaps;
        c.remap_ns = self.remap_ns;
        Ok(c)
    }
}

/// The `reader` subcommand: map, say `ready <base> <len>`, serve `go <seconds> <depth> <check>`
/// lines with a `done ...` line each, until `quit`.
///
/// # Errors
/// The file cannot be mapped, or the pipes fail.
pub fn main(path: &Path) -> io::Result<()> {
    let mut r = Reader::open(path)?;
    let mut out = io::stdout().lock();
    writeln!(out, "ready {} {}", r.snap().base() as usize, r.snap().len())?;
    out.flush()?;
    for line in io::stdin().lock().lines() {
        let line = line?;
        let f: Vec<&str> = line.split_whitespace().collect();
        match f.as_slice() {
            ["go", secs, depth, check, every, ms, pace] => {
                r.pace_hz = pace.parse().map_err(io::Error::other)?;
                r.stall_every = every.parse().map_err(io::Error::other)?;
                r.stall_ms = ms.parse().map_err(io::Error::other)?;
                let depth = if *depth == "decode" { Depth::Decode } else { Depth::Lookup };
                let seed = u64::from(std::process::id()).wrapping_mul(0x9e37_79b9_7f4a_7c15);
                let c = r.window(secs.parse().map_err(io::Error::other)?, depth, *check == "on", seed)?;
                let hist: Vec<String> = c.hist.iter().map(u64::to_string).collect();
                writeln!(
                    out,
                    "done reads={} retries={} torn={} failed={} remaps={} remap_ns={} decode_errors={} max_ns={} hist={}",
                    c.reads, c.retries, c.torn, c.failed, c.remaps, c.remap_ns, c.decode_errors, c.max_ns, hist.join(",")
                )?;
                out.flush()?;
            }
            ["quit"] => return Ok(()),
            _ => {}
        }
    }
    Ok(())
}
