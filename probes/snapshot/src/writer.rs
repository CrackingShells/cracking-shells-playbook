//! The one writer: copy-on-write page updates, a root published last, pages reused after a grace.

use std::collections::VecDeque;
use std::fs::{File, OpenOptions};
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering, fence};
use std::time::{Duration, Instant};

use crate::layout::{
    BUNDLE_HDR, ENTRY, H_FILE_PAGES, H_INDEX_N, H_LOGICAL_N, H_ROOT, KEY_LEN, PAGE, PAGE_HDR, Snap,
    TABLE_ENTRY, checksum,
};

/// What the writer did in a window.
#[derive(Default)]
pub struct WStats {
    pub updates: u64,
    pub lat_ns: Vec<u64>,
    pub stall_ns: u64,
    pub extensions: u64,
    pub extend_ns: u64,
}

pub struct Writer {
    file: File,
    snap: Snap,
    /// Pages free to reuse, oldest first; `None` was free before the writer started.
    free: VecDeque<(Option<Instant>, usize)>,
    stamp: u64,
    gen_: u64,
    slot: usize,
    table: usize,
    tbl: Vec<(usize, u64)>,
    /// Per logical page: `(offset, len)` of each bundle on it.
    bundles: Vec<Vec<(usize, usize)>>,
    grace: Duration,
    grow: bool,
    rng: u64,
}

fn us(v: u64) -> usize {
    usize::try_from(v).unwrap_or(usize::MAX)
}

impl Writer {
    /// Opens the snapshot for writing and works out which pages are free from the live root.
    ///
    /// With `grow` the writer reuses no page and extends the file by 16 pages whenever it runs out.
    ///
    /// # Errors
    /// The file cannot be opened or mapped.
    pub fn open(path: &Path, grace: Duration, grow: bool) -> io::Result<Self> {
        let file = OpenOptions::new().read(true).write(true).open(path)?;
        let snap = Snap::rw(&file)?;
        let g0 = snap.word(H_ROOT[0]).load(Ordering::Acquire);
        let g1 = snap.word(H_ROOT[1]).load(Ordering::Acquire);
        let slot = usize::from(g1 > g0);
        let base = H_ROOT[slot];
        let table = us(snap.word(base + 8).load(Ordering::Acquire));
        let logical_n = us(snap.word(H_LOGICAL_N).load(Ordering::Relaxed));
        let index_n = us(snap.word(H_INDEX_N).load(Ordering::Relaxed));
        let mut tbl = Vec::with_capacity(logical_n);
        for l in 0..logical_n {
            let e = table * PAGE + PAGE_HDR + l * TABLE_ENTRY;
            tbl.push((us(snap.word(e).load(Ordering::Acquire)), snap.word(e + 8).load(Ordering::Acquire)));
        }
        let mut bundles = vec![Vec::new(); logical_n];
        for i in 0..index_n {
            let (_, l, o, n) = snap.entry(i);
            if let Some(v) = bundles.get_mut(l) {
                v.push((o, n));
            }
        }
        let index_pages = (index_n * ENTRY).div_ceil(PAGE);
        let mut live = vec![false; snap.pages()];
        for p in 0..=index_pages {
            if let Some(f) = live.get_mut(p) {
                *f = true;
            }
        }
        for p in std::iter::once(table).chain(tbl.iter().map(|t| t.0)) {
            if let Some(f) = live.get_mut(p) {
                *f = true;
            }
        }
        let mut stamp = g0.max(g1);
        for p in index_pages + 1..snap.pages() {
            stamp = stamp.max(snap.stamp(p));
        }
        let mut free: VecDeque<(Option<Instant>, usize)> = (0..snap.pages())
            .filter(|p| !live.get(*p).copied().unwrap_or(true))
            .map(|p| (None, p))
            .collect();
        if grow {
            free.truncate(16);
        }
        Ok(Self {
            file,
            snap,
            free,
            stamp,
            gen_: g0.max(g1),
            slot,
            table,
            tbl,
            bundles,
            grace,
            grow,
            rng: 0x9e37_79b9_7f4a_7c15 ^ u64::from(std::process::id()),
        })
    }

    fn next(&mut self) -> u64 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        self.rng
    }

    fn extend(&mut self, s: &mut WStats) -> io::Result<()> {
        let t = Instant::now();
        let old = self.snap.pages();
        self.file.set_len(u64::try_from((old + 16) * PAGE).map_err(io::Error::other)?)?;
        self.snap = Snap::rw(&self.file)?;
        self.snap.word(H_FILE_PAGES).store(u64::try_from(old + 16).map_err(io::Error::other)?, Ordering::Release);
        for p in old..old + 16 {
            self.free.push_back((None, p));
        }
        s.extensions += 1;
        s.extend_ns += u64::try_from(t.elapsed().as_nanos()).unwrap_or(u64::MAX);
        Ok(())
    }

    fn alloc(&mut self, s: &mut WStats) -> io::Result<usize> {
        let mut stalled: Option<Instant> = None;
        loop {
            if let Some(&(at, p)) = self.free.front() {
                if at.is_none_or(|t| t.elapsed() >= self.grace) {
                    self.free.pop_front();
                    if let Some(t) = stalled {
                        s.stall_ns += u64::try_from(t.elapsed().as_nanos()).unwrap_or(u64::MAX);
                    }
                    return Ok(p);
                }
            }
            if self.grow {
                self.extend(s)?;
                continue;
            }
            stalled.get_or_insert_with(Instant::now);
            std::thread::sleep(Duration::from_micros(50));
        }
    }

    fn stamp_page(&mut self, p: usize) -> u64 {
        self.stamp += 1;
        self.snap.word(p * PAGE).store(self.stamp, Ordering::Release);
        fence(Ordering::Release);
        self.stamp
    }

    /// Replaces one bundle of logical page `l`: copy the page, change the rev of one node, copy the
    /// page table, publish a root that names both.
    ///
    /// # Errors
    /// The file cannot be extended (growth mode).
    pub fn update(&mut self, l: usize, s: &mut WStats) -> io::Result<()> {
        let t0 = Instant::now();
        let (old, _) = *self.tbl.get(l).ok_or_else(|| io::Error::other("no such logical page"))?;
        let new = self.alloc(s)?;
        let st_new = self.stamp_page(new);
        let n = self.bundles.get(l).map_or(0, Vec::len).max(1);
        let pick = usize::try_from(self.next() % u64::try_from(n).unwrap_or(1)).unwrap_or(0);
        let (off, len) = self.bundles.get(l).and_then(|v| v.get(pick)).copied().unwrap_or((PAGE_HDR, 0));
        // SAFETY: both pages are inside the map; `new` is a free page no live root names, so only a
        // stale reader (past the grace) can see it, and that reader's stamp check is what detects it.
        unsafe {
            std::ptr::copy_nonoverlapping(
                self.snap.at(old * PAGE + PAGE_HDR),
                self.snap.at(new * PAGE + PAGE_HDR),
                PAGE - PAGE_HDR,
            );
            if len > BUNDLE_HDR + 8 {
                let b = self.snap.at(new * PAGE + off);
                let rd = |o: usize| usize::try_from(b.add(KEY_LEN + o).cast::<u32>().read_unaligned()).unwrap_or(0);
                let (nl, rl) = (rd(0), rd(4));
                let rev = std::slice::from_raw_parts_mut(b.add(BUNDLE_HDR + nl), rl);
                for c in rev {
                    *c = match *c {
                        b'0'..=b'8' | b'a'..=b'e' => *c + 1,
                        b'9' => b'a',
                        b'f' => b'0',
                        o => o,
                    };
                }
                let body = std::slice::from_raw_parts(b, len - 8);
                let ck = checksum(body);
                b.add(len - 8).cast::<u64>().write_unaligned(ck);
            }
        }
        let new_table = self.alloc(s)?;
        let st_table = self.stamp_page(new_table);
        // SAFETY: as above, for the page table copy.
        unsafe {
            std::ptr::copy_nonoverlapping(
                self.snap.at(self.table * PAGE + PAGE_HDR),
                self.snap.at(new_table * PAGE + PAGE_HDR),
                PAGE - PAGE_HDR,
            );
        }
        let e = new_table * PAGE + PAGE_HDR + l * TABLE_ENTRY;
        self.snap.word(e).store(u64::try_from(new).map_err(io::Error::other)?, Ordering::Relaxed);
        self.snap.word(e + 8).store(st_new, Ordering::Relaxed);
        fence(Ordering::Release);
        let slot = 1 - self.slot;
        let base = H_ROOT[slot];
        self.snap.word(base + 8).store(u64::try_from(new_table).map_err(io::Error::other)?, Ordering::Relaxed);
        self.snap.word(base + 16).store(st_table, Ordering::Relaxed);
        self.gen_ += 1;
        self.snap.word(base).store(self.gen_, Ordering::Release);
        let old_table = std::mem::replace(&mut self.table, new_table);
        self.slot = slot;
        if let Some(t) = self.tbl.get_mut(l) {
            *t = (new, st_new);
        }
        if !self.grow {
            let now = Some(Instant::now());
            self.free.push_back((now, old));
            self.free.push_back((now, old_table));
        }
        s.updates += 1;
        s.lat_ns.push(u64::try_from(t0.elapsed().as_nanos()).unwrap_or(u64::MAX));
        Ok(())
    }

    /// Updates random pages until `stop`, at `rate` per second (0: as fast as pages allow).
    ///
    /// # Errors
    /// As [`Writer::update`].
    pub fn run(&mut self, rate: u32, stop: &AtomicBool) -> io::Result<WStats> {
        let mut s = WStats::default();
        let every = if rate == 0 { Duration::ZERO } else { Duration::from_secs_f64(1.0 / f64::from(rate)) };
        let mut due = Instant::now();
        let n = u64::try_from(self.tbl.len().max(1)).unwrap_or(1);
        while !stop.load(Ordering::Relaxed) {
            let l = usize::try_from(self.next() % n).unwrap_or(0);
            self.update(l, &mut s)?;
            due += every;
            let now = Instant::now();
            if due > now {
                std::thread::sleep(due - now);
            } else if rate != 0 && now - due > Duration::from_millis(200) {
                due = now;
            }
        }
        Ok(s)
    }
}
