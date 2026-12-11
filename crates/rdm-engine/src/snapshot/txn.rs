//! Writing: one generation copy-on-write under the lock.

use super::format::*;
use super::*;

// ---------------------------------------------------------------------------------------------
// Writing: copy-on-write under the lock

/// The pages this process replaced lately, so it does not write one again inside the grace
/// period, and when it began, so a process new to the file leaves alone what an earlier writer may
/// have just replaced.
#[derive(Debug)]
pub(crate) struct Pool {
    /// The id of the file the page numbers below belong to: another file at the path (a rebuild
    /// swapped in) makes them meaningless.
    file: u64,
    born: Instant,
    retired: Vec<(u64, Instant)>,
    /// Pages this process replaced more than the grace ago, which no root names: written again
    /// before any other page, so a stream of writes closer together than the grace (which is never
    /// quiet) does not grow the file.
    reusable: Vec<u64>,
    /// Writes of this handle published in place, and in full: for the guard that a structural write
    /// is not rebuilt.
    pub(super) light: u64,
    pub(super) full: u64,
}

impl Default for Pool {
    fn default() -> Self {
        Self {
            file: 0,
            born: Instant::now(),
            retired: Vec::new(),
            reusable: Vec::new(),
            light: 0,
            full: 0,
        }
    }
}

/// One generation being written. Nothing a live root names is overwritten.
pub(super) struct Txn<'a> {
    snap: &'a Snap,
    pool: &'a mut Pool,
    base: Option<Root>,
    table: Vec<Slot>,
    pub(super) meta: Meta,
    pending: BTreeMap<u64, Vec<u8>>,
    free: Vec<u64>,
    next_phys: u64,
    stamps: u64,
    replaced: Vec<u64>,
    flagged: bool,
    /// Calls of [`Txn::write`]: none means nothing of the snapshot was changed.
    pub(super) writes: u64,
}

impl Image for Txn<'_> {
    fn meta(&self) -> &Meta {
        &self.meta
    }

    fn read_into(&mut self, addr: u64, out: &mut [u8]) -> Result<(), Fault> {
        let (mut at, mut done) = (addr, 0);
        while done < out.len() {
            let inpage = small(at % CAP);
            let take = (out.len() - done).min(small(CAP) - inpage);
            let dst = out
                .get_mut(done..done + take)
                .ok_or(Fault::Invalid("a read past its buffer"))?;
            if let Some(page) = self.pending.get(&(at / CAP)) {
                let src = page
                    .get(inpage..inpage + take)
                    .ok_or(Fault::Invalid("a pending page is cut short"))?;
                dst.copy_from_slice(src);
            } else {
                let mut stats = ReaderStats::default();
                self.snap
                    .read_logical_into(&self.table, at, dst, &mut stats, None)?;
            }
            at += big(take);
            done += take;
        }
        Ok(())
    }
}

impl<'a> Txn<'a> {
    fn new(
        snap: &'a Snap,
        pool: &'a mut Pool,
        grace: Duration,
        base: Option<Root>,
        table: Vec<Slot>,
        meta: Meta,
    ) -> Result<Self, Fault> {
        if pool.file != snap.id {
            pool.file = snap.id;
            pool.retired.clear();
            pool.reusable.clear();
        }
        let total = snap.pages()?;
        let mut taken: BTreeSet<u64> = table.iter().map(|s| s.phys).collect();
        if let Some(b) = &base {
            taken.extend(b.tables.iter().map(|s| s.phys));
        }
        let (aged, lately): (Vec<_>, Vec<_>) = std::mem::take(&mut pool.retired)
            .into_iter()
            .partition(|(_, t)| t.elapsed() >= grace);
        pool.retired = lately;
        pool.reusable.extend(aged.into_iter().map(|(p, _)| p));
        let recent: BTreeSet<u64> = pool.retired.iter().map(|(p, _)| *p).collect();
        let published_ago = unix_ms(SystemTime::now()).saturating_sub(meta.published_ms);
        let quiet = pool.born.elapsed() >= grace && u128::from(published_ago) >= grace.as_millis();
        // A page this process retired is named by no root; `taken` still guards a page another
        // writer has taken since.
        let mut free: BTreeSet<u64> = std::mem::take(&mut pool.reusable)
            .into_iter()
            .filter(|p| *p < total && !taken.contains(p))
            .collect();
        if quiet {
            free.extend((1..total).filter(|p| !taken.contains(p) && !recent.contains(p)));
        }
        Ok(Self {
            snap,
            pool,
            // Over a root that cannot be read the stamps of the old file are unknown: the clock
            // seeds them, so a new stamp is above any a reader of that file was promised.
            stamps: base
                .as_ref()
                .map_or_else(|| unix_ms(SystemTime::now()), |b| b.stamps),
            base,
            table,
            meta,
            pending: BTreeMap::new(),
            free: free.into_iter().collect(),
            next_phys: total.max(1),
            replaced: Vec::new(),
            flagged: false,
            writes: 0,
        })
    }

    /// The next generation of a valid, settled snapshot. Anything else needs a full publish.
    pub(super) fn open(snap: &'a Snap, pool: &'a mut Pool, grace: Duration) -> Result<Self, Fault> {
        let root = snap.read_root()?;
        if root.dirty != 0 {
            return Err(Fault::Invalid("a publish was interrupted"));
        }
        let mut stats = ReaderStats::default();
        let table = snap.load_table(&root, &mut stats)?;
        let raw = snap.read_logical(&table, 0, META_LEN, &mut stats)?;
        let meta = Meta::decode(&raw).ok_or(Fault::Invalid("the meta is cut short"))?;
        Self::new(snap, pool, grace, Some(root), table, meta)
    }

    /// An empty image to write the whole snapshot into: every page of the old one is replaced.
    pub(super) fn rebuild(
        snap: &'a Snap,
        pool: &'a mut Pool,
        grace: Duration,
    ) -> Result<Self, Fault> {
        let old = snap.read_root().ok();
        let (table, meta) = old
            .as_ref()
            .and_then(|root| {
                let mut stats = ReaderStats::default();
                let table = snap.load_table(root, &mut stats).ok()?;
                let raw = snap.read_logical(&table, 0, META_LEN, &mut stats).ok()?;
                Some((table, Meta::decode(&raw)?))
            })
            .unwrap_or_default();
        let mut t = Self::new(snap, pool, grace, old, table, meta)?;
        t.replaced.extend(t.table.drain(..).map(|s| s.phys));
        t.meta = Meta::default();
        Ok(t)
    }

    fn alloc(&mut self) -> u64 {
        self.free.pop().unwrap_or_else(|| {
            let p = self.next_phys;
            self.next_phys += 1;
            p
        })
    }

    fn mark_dirty(&mut self) -> Result<(), Fault> {
        if !self.flagged {
            let gen_next = self.base.as_ref().map_or(1, |b| b.generation + 1);
            write_at(&self.snap.file, &gen_next.to_le_bytes(), DIRTY_AT)?;
            self.flagged = true;
        }
        Ok(())
    }

    /// Writes one page: its stamp, then its bytes.
    fn put_page(&mut self, content: &[u8]) -> Result<Slot, Fault> {
        self.mark_dirty()?;
        let phys = self.alloc();
        self.stamps += 1;
        let stamp = self.stamps;
        write_at(&self.snap.file, &stamp.to_le_bytes(), phys * PAGE)?;
        write_at(&self.snap.file, content, phys * PAGE + HEAD)?;
        Ok(Slot { phys, stamp })
    }

    fn flush(&mut self, keep_last: bool) -> Result<(), Fault> {
        let last = self.pending.keys().next_back().copied();
        let lps: Vec<u64> = self
            .pending
            .keys()
            .copied()
            .filter(|lp| !(keep_last && Some(*lp) == last))
            .collect();
        for lp in lps {
            let Some(content) = self.pending.remove(&lp) else {
                continue;
            };
            let slot = self.put_page(&content)?;
            let at = small(lp);
            if self.table.len() <= at {
                self.table.resize(at + 1, Slot { phys: 0, stamp: 0 });
            }
            if let Some(old) = self.table.get_mut(at) {
                if old.phys != 0 {
                    self.replaced.push(old.phys);
                }
                *old = slot;
            }
        }
        Ok(())
    }

    /// Writes `bytes` at logical address `addr`.
    pub(super) fn write(&mut self, addr: u64, bytes: &[u8]) -> Result<(), Fault> {
        self.writes += 1;
        let (mut at, mut rest) = (addr, bytes);
        while !rest.is_empty() {
            let (lp, inpage) = (at / CAP, small(at % CAP));
            let take = rest.len().min(small(CAP) - inpage);
            if !self.pending.contains_key(&lp) {
                let have = self.table.get(small(lp)).is_some_and(|s| s.phys != 0);
                let page = if have {
                    let mut stats = ReaderStats::default();
                    self.snap
                        .read_logical(&self.table, lp * CAP, small(CAP), &mut stats)?
                } else {
                    vec![0u8; small(CAP)]
                };
                self.pending.insert(lp, page);
            }
            if let Some(page) = self.pending.get_mut(&lp) {
                let (head, tail) = rest.split_at(take);
                if let Some(dst) = page.get_mut(inpage..inpage + take) {
                    dst.copy_from_slice(head);
                }
                rest = tail;
            }
            at += big(take);
            if self.pending.len() > FLUSH_PAGES {
                self.flush(true)?;
            }
        }
        Ok(())
    }

    /// Writes the new generation: the meta, the pages, the table, and last the root.
    pub(super) fn commit(mut self) -> Result<(), Fault> {
        let meta = self.meta.encode();
        self.write(0, &meta)?;
        self.flush(false)?;
        let mut raw = Vec::with_capacity(self.table.len() * 16);
        for s in &self.table {
            raw.extend_from_slice(&s.phys.to_le_bytes());
            raw.extend_from_slice(&s.stamp.to_le_bytes());
        }
        let mut tables = Vec::new();
        for chunk in raw.chunks(small(CAP)) {
            tables.push(self.put_page(chunk)?);
        }
        if let Some(b) = &self.base {
            self.replaced.extend(b.tables.iter().map(|s| s.phys));
        }
        if tables.len() > small((SLOT_LEN - 40) / 16) {
            return Err(Fault::Invalid("the snapshot outgrew its table"));
        }
        let generation = self.base.as_ref().map_or(1, |b| b.generation + 1);
        let slot = self.base.as_ref().map_or(0, |b| (b.slot + 1) % 2);
        write_at(
            &self.snap.file,
            &fingerprint().to_le_bytes(),
            FINGERPRINT_AT,
        )?;
        let bytes = encode_slot(generation, big(self.table.len()), self.stamps, &tables);
        write_at(
            &self.snap.file,
            &bytes,
            SLOTS.get(slot).copied().unwrap_or(SLOTS[0]),
        )?;
        write_at(&self.snap.file, &0u64.to_le_bytes(), DIRTY_AT)?;
        let now = Instant::now();
        self.pool
            .retired
            .extend(self.replaced.iter().map(|p| (*p, now)));
        self.pool.reusable.append(&mut self.free);
        Ok(())
    }

    /// Writes `bytes` into the heap, in place if the room set aside at `off` holds them.
    fn place(&mut self, off: u64, cap: u32, bytes: &[u8]) -> Result<(u64, u32), Fault> {
        if big(bytes.len()) <= u64::from(cap) {
            self.write(off, bytes)?;
            return Ok((off, cap));
        }
        self.meta.garbage += u64::from(cap);
        self.append(bytes)
    }

    /// Appends `bytes` to the heap with some room to grow; returns where and how much room.
    pub(super) fn append(&mut self, bytes: &[u8]) -> Result<(u64, u32), Fault> {
        let room = big(bytes.len()) + big(bytes.len()) / 4 + 256;
        let cap = u32::try_from(room).map_err(|_| Fault::Invalid("a bundle is too large"))?;
        let off = self.meta.heap_end;
        self.write(off, bytes)?;
        self.meta.heap_end += room;
        Ok((off, cap))
    }

    pub(super) fn put_node(
        &mut self,
        idx: u64,
        rec: &mut NodeRec,
        b: &Bundle,
    ) -> Result<(), Fault> {
        let bytes = b.encode();
        let (off, cap) = self.place(rec.off, rec.cap, &bytes)?;
        rec.off = off;
        rec.cap = cap;
        rec.len =
            u32::try_from(bytes.len()).map_err(|_| Fault::Invalid("a bundle is too large"))?;
        let at = self.meta.nodes_off + idx * big(NODE_REC);
        self.write(at, &rec.encode())
    }

    /// Adds the records `add` to the sorted node records and removes those named in `remove`, in
    /// one read and one write of the tail from the lowest index touched. Returns `false`, having
    /// written nothing, when the result would not fit the room set aside after the records.
    pub(super) fn splice_nodes(
        &mut self,
        add: &[NodeRec],
        remove: &BTreeSet<String>,
    ) -> Result<bool, Fault> {
        crate::span!(crate::span::IO, "snapshot.splice_nodes");
        let n = self.meta.nodes_n;
        let after = (n + big(add.len())).saturating_sub(big(remove.len()));
        if after > self.meta.nodes_cap {
            return Ok(false);
        }
        if add.is_empty() && remove.is_empty() {
            return Ok(true);
        }
        let mut first = n;
        for id in remove {
            if let Some((i, _)) = find_node(self, id)? {
                first = first.min(i);
            }
        }
        let mut adds: Vec<(&str, Vec<u8>)> = Vec::with_capacity(add.len());
        for rec in add {
            match search_node(self, &rec.id)? {
                Err(i) => first = first.min(i),
                Ok(_) => return Err(Fault::Invalid("a node record is held twice")),
            }
            adds.push((rec.id.as_str(), rec.encode()));
        }
        adds.sort();
        let tail = self.read(
            self.meta.nodes_off + first * big(NODE_REC),
            small(n - first) * NODE_REC,
        )?;
        let mut out = Vec::with_capacity(small(after - first) * NODE_REC);
        let mut adds = adds.into_iter().peekable();
        for raw in tail.chunks(NODE_REC) {
            let id = raw_node_id(raw);
            while let Some((_, bytes)) = adds.next_if(|(k, _)| k.as_bytes() < id) {
                out.extend_from_slice(&bytes);
            }
            if !std::str::from_utf8(id).is_ok_and(|s| remove.contains(s)) {
                out.extend_from_slice(raw);
            }
        }
        for (_, bytes) in adds {
            out.extend_from_slice(&bytes);
        }
        self.write(self.meta.nodes_off + first * big(NODE_REC), &out)?;
        self.meta.nodes_n = after;
        Ok(true)
    }

    pub(super) fn put_diagnostics(&mut self, list: &[Diagnostic]) -> Result<(), Fault> {
        let bytes = serde_json::to_vec(list).map_err(|_| Fault::Invalid("diagnostics"))?;
        self.meta.garbage += self.meta.diag_len;
        let (off, _) = self.append(&bytes)?;
        self.meta.diag_off = off;
        self.meta.diag_len = big(bytes.len());
        Ok(())
    }
}
