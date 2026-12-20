//! The layout of the file: the cursor and records of the codec, the pages and roots, and the
//! lookups a reader and the writer share over an image.

use super::*;

// ---------------------------------------------------------------------------------------------
// Small codec
// ---------------------------------------------------------------------------------------------

/// A cursor over bytes: every read is checked, so a short or garbled record is `None`.
struct Rd<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Rd<'a> {
    fn new(b: &'a [u8]) -> Self {
        Self { b, at: 0 }
    }

    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(n)?;
        let s = self.b.get(self.at..end)?;
        self.at = end;
        Some(s)
    }

    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }

    fn i64(&mut self) -> Option<i64> {
        Some(i64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    fn u8(&mut self) -> Option<u8> {
        Some(*self.take(1)?.first()?)
    }

    /// `n` bytes of text, padded with zeros up to `width`.
    fn padded(&mut self, width: usize, n: usize) -> Option<String> {
        let b = self.take(width)?;
        String::from_utf8(b.get(..n)?.to_vec()).ok()
    }
}

fn put_padded(out: &mut Vec<u8>, text: &str, width: usize) {
    let b = text.as_bytes();
    out.extend_from_slice(b.get(..width.min(b.len())).unwrap_or_default());
    out.resize(out.len() + width.saturating_sub(b.len()), 0);
}

fn put_stat(out: &mut Vec<u8>, s: &FileStat) {
    // A modification time before 1970 is kept as 1970: its record then differs from the file's
    // signature, so the file is read again at every call, which is slow and never wrong.
    let d = s.mtime.duration_since(UNIX_EPOCH).unwrap_or_default();
    out.extend_from_slice(&s.identity.to_le_bytes());
    out.extend_from_slice(&d.as_secs().to_le_bytes());
    out.extend_from_slice(&d.subsec_nanos().to_le_bytes());
    out.extend_from_slice(&u32::from(s.ctime.is_some()).to_le_bytes());
    out.extend_from_slice(&s.size.to_le_bytes());
    let (sec, nsec) = s.ctime.unwrap_or((0, 0));
    out.extend_from_slice(&sec.to_le_bytes());
    out.extend_from_slice(&nsec.to_le_bytes());
}

fn get_stat(r: &mut Rd) -> Option<FileStat> {
    let identity = r.u64()?;
    let secs = r.u64()?;
    let nanos = r.u32()?;
    let has_ctime = r.u32()? != 0;
    let size = r.u64()?;
    let (sec, nsec) = (r.i64()?, r.i64()?);
    Some(FileStat {
        identity,
        mtime: UNIX_EPOCH + Duration::new(secs, nanos),
        size,
        ctime: has_ctime.then_some((sec, nsec)),
    })
}

// ---------------------------------------------------------------------------------------------
// Records

/// The fixed fields at address 0.
#[derive(Clone, Debug, Default)]
pub(super) struct Meta {
    pub(super) tree_rev: String,
    pub(super) published_ms: u64,
    /// When the files were last all checked against their signatures (a sweep, or a full publish).
    pub(super) swept_ms: u64,
    /// The git stamp the snapshot was last swept at.
    pub(super) git: [Option<FileStat>; 2],
    pub(super) nodes_off: u64,
    pub(super) nodes_n: u64,
    /// How many node records fit between `nodes_off` and the heap: the room a create uses.
    pub(super) nodes_cap: u64,
    pub(super) files_off: u64,
    pub(super) files_n: u64,
    pub(super) extra_off: u64,
    pub(super) extra_n: u64,
    pub(super) heap_end: u64,
    /// Bytes of the heap that nothing points at any more.
    pub(super) garbage: u64,
    pub(super) diag_off: u64,
    pub(super) diag_len: u64,
}

impl Meta {
    pub(super) fn encode(&self) -> Vec<u8> {
        let mut o = Vec::with_capacity(META_LEN);
        put_padded(&mut o, &self.tree_rev, 16);
        for v in [self.published_ms, self.swept_ms] {
            o.extend_from_slice(&v.to_le_bytes());
        }
        for g in &self.git {
            o.push(u8::from(g.is_some()));
            match g {
                Some(s) => put_stat(&mut o, s),
                None => o.resize(o.len() + STAT_LEN, 0),
            }
        }
        for v in [
            self.nodes_off,
            self.nodes_n,
            self.files_off,
            self.files_n,
            self.extra_off,
            self.extra_n,
            self.heap_end,
            self.garbage,
            self.diag_off,
            self.diag_len,
            self.nodes_cap,
        ] {
            o.extend_from_slice(&v.to_le_bytes());
        }
        o.resize(META_LEN, 0);
        o
    }

    pub(super) fn decode(b: &[u8]) -> Option<Self> {
        let mut r = Rd::new(b);
        let tree_rev = r.padded(16, 16)?;
        let (published_ms, swept_ms) = (r.u64()?, r.u64()?);
        let mut git = [None, None];
        for g in &mut git {
            let has = r.u8()? != 0;
            let s = get_stat(&mut r)?;
            *g = has.then_some(s);
        }
        Some(Self {
            tree_rev,
            published_ms,
            swept_ms,
            git,
            nodes_off: r.u64()?,
            nodes_n: r.u64()?,
            files_off: r.u64()?,
            files_n: r.u64()?,
            extra_off: r.u64()?,
            extra_n: r.u64()?,
            heap_end: r.u64()?,
            garbage: r.u64()?,
            diag_off: r.u64()?,
            diag_len: r.u64()?,
            nodes_cap: r.u64()?,
        })
    }
}

/// One node of the skeleton, and where its bundle is.
#[derive(Clone, Debug)]
pub(super) struct NodeRec {
    pub(super) id: String,
    pub(super) parent: Option<String>,
    pub(super) order: String,
    pub(super) is_dir: bool,
    pub(super) rev: String,
    pub(super) off: u64,
    pub(super) len: u32,
    pub(super) cap: u32,
}

impl NodeRec {
    pub(super) fn encode(&self) -> Vec<u8> {
        let mut o = Vec::with_capacity(NODE_REC);
        put_padded(&mut o, &self.id, 16);
        put_padded(&mut o, self.parent.as_deref().unwrap_or(""), 16);
        put_padded(&mut o, &self.order, 24);
        o.push(u8::try_from(self.order.len()).unwrap_or(u8::MAX));
        o.push(u8::from(self.is_dir) | (u8::from(self.parent.is_some()) << 1));
        o.resize(64, 0);
        put_padded(&mut o, &self.rev, 16);
        o.extend_from_slice(&self.off.to_le_bytes());
        o.extend_from_slice(&self.len.to_le_bytes());
        o.extend_from_slice(&self.cap.to_le_bytes());
        o
    }

    fn decode(b: &[u8]) -> Option<Self> {
        let mut r = Rd::new(b);
        let id_raw = r.take(16)?;
        let parent_raw = r.take(16)?;
        let order_raw = r.take(24)?;
        let order_len = usize::from(r.u8()?);
        let flags = r.u8()?;
        r.take(6)?;
        let rev = r.padded(16, 16)?;
        let text = |raw: &[u8], n: usize| String::from_utf8(raw.get(..n)?.to_vec()).ok();
        let parent = if flags & 2 != 0 {
            Some(text(parent_raw, text_len(parent_raw))?)
        } else {
            None
        };
        Some(Self {
            id: text(id_raw, text_len(id_raw))?,
            parent,
            order: text(order_raw, order_len)?,
            is_dir: flags & 1 != 0,
            rev,
            off: r.u64()?,
            len: r.u32()?,
            cap: r.u32()?,
        })
    }
}

/// The length of the text in a zero-padded field.
fn text_len(field: &[u8]) -> usize {
    field.iter().position(|b| *b == 0).unwrap_or(field.len())
}

/// One record file: which, its signature when it was read, and the digest of its bytes.
#[derive(Clone, Debug)]
pub(super) struct FileRec {
    pub(super) kind: RecordKind,
    pub(super) name: String,
    pub(super) stat: FileStat,
    pub(super) racy: bool,
    /// The file was deleted: the record keeps its place in the sorted section, which a binary
    /// search needs, and means "not held". A full publish drops it.
    pub(super) gone: bool,
    pub(super) digest: u64,
}

pub(super) fn kind_byte(kind: RecordKind) -> u8 {
    match kind {
        RecordKind::Node => 0,
        RecordKind::Comment => 1,
        RecordKind::Amendment => 2,
    }
}

fn kind_of(b: u8) -> Option<RecordKind> {
    [RecordKind::Node, RecordKind::Comment, RecordKind::Amendment]
        .into_iter()
        .find(|k| kind_byte(*k) == b)
}

impl FileRec {
    fn key(&self) -> (u8, &str) {
        (kind_byte(self.kind), &self.name)
    }

    pub(super) fn encode(&self) -> Vec<u8> {
        let mut o = Vec::with_capacity(FILE_REC);
        o.push(kind_byte(self.kind));
        o.push(u8::from(self.racy) | (u8::from(self.gone) << 1));
        o.push(u8::try_from(self.name.len()).unwrap_or(u8::MAX));
        o.resize(8, 0);
        put_padded(&mut o, &self.name, 32);
        put_stat(&mut o, &self.stat);
        o.extend_from_slice(&self.digest.to_le_bytes());
        o
    }

    pub(super) fn decode(b: &[u8]) -> Option<Self> {
        let mut r = Rd::new(b);
        let kind = kind_of(r.u8()?)?;
        let flags = r.u8()?;
        let name_len = usize::from(r.u8()?);
        r.take(5)?;
        let name = r.padded(32, name_len)?;
        let stat = get_stat(&mut r)?;
        Some(Self {
            kind,
            name,
            stat,
            racy: flags & 1 != 0,
            gone: flags & 2 != 0,
            digest: r.u64()?,
        })
    }
}

/// Everything one node answers from: its `rev`, its file, the amendments that name it and the
/// comments on it, each as the canonical text of its record and sorted by id.
#[derive(Clone, Debug, Default)]
pub(super) struct Bundle {
    pub(super) rev: String,
    pub(super) node: String,
    pub(super) amendments: Vec<(String, String)>,
    pub(super) comments: Vec<(String, String)>,
}

fn put_list(o: &mut Vec<u8>, list: &[(String, String)]) {
    o.extend_from_slice(&u32::try_from(list.len()).unwrap_or(u32::MAX).to_le_bytes());
    for (id, text) in list {
        o.push(u8::try_from(id.len()).unwrap_or(u8::MAX));
        o.extend_from_slice(id.as_bytes());
        o.extend_from_slice(&u32::try_from(text.len()).unwrap_or(u32::MAX).to_le_bytes());
        o.extend_from_slice(text.as_bytes());
    }
}

fn get_list(r: &mut Rd) -> Option<Vec<(String, String)>> {
    let n = r.u32()?;
    let mut out = Vec::new();
    for _ in 0..n {
        let id_len = usize::from(r.u8()?);
        let id = String::from_utf8(r.take(id_len)?.to_vec()).ok()?;
        let len = small(u64::from(r.u32()?));
        out.push((id, String::from_utf8(r.take(len)?.to_vec()).ok()?));
    }
    Some(out)
}

impl Bundle {
    pub(super) fn encode(&self) -> Vec<u8> {
        let mut o = Vec::new();
        put_padded(&mut o, &self.rev, 16);
        o.extend_from_slice(
            &u32::try_from(self.node.len())
                .unwrap_or(u32::MAX)
                .to_le_bytes(),
        );
        o.extend_from_slice(self.node.as_bytes());
        put_list(&mut o, &self.amendments);
        put_list(&mut o, &self.comments);
        let sum = digest(&o);
        o.extend_from_slice(&sum.to_le_bytes());
        o
    }

    /// `None` when the bytes fail their checksum or are cut short.
    fn decode(b: &[u8]) -> Option<Self> {
        let body = b.get(..b.len().checked_sub(8)?)?;
        let sum = u64::from_le_bytes(b.get(body.len()..)?.try_into().ok()?);
        if digest(body) != sum {
            return None;
        }
        let mut r = Rd::new(body);
        let rev = r.padded(16, 16)?;
        let len = small(u64::from(r.u32()?));
        let node = String::from_utf8(r.take(len)?.to_vec()).ok()?;
        Some(Self {
            rev,
            node,
            amendments: get_list(&mut r)?,
            comments: get_list(&mut r)?,
        })
    }
}

pub(super) fn insert_sorted(list: &mut Vec<(String, String)>, id: String, text: String) {
    match list.binary_search_by(|(i, _)| i.as_str().cmp(&id)) {
        Ok(at) => {
            if let Some(slot) = list.get_mut(at) {
                *slot = (id, text);
            }
        }
        Err(at) => list.insert(at, (id, text)),
    }
}

/// What a node's answers depend on among the rules the campaign checks across files: the fields
/// the cross-file diagnostics read. A change that leaves it alone cannot change them.
///
/// Every field of the three stored types is named in a pattern with no `..`, so one added to
/// `Leaf`, `Directory` or `Step` does not compile until it is placed here: read by a cross-file rule
/// (it is in the shape), or not (`_`, with the reason). A field left out of the shape that a rule
/// reads would make a light republish answer from stale diagnostics.
pub(super) fn shape(node: &Node) -> Value {
    match node {
        Node::Directory(Directory {
            schema_version: _,
            id,
            kind,
            name,
            parent_id,
            order,
            // Read by the node's own checks, which `refresh_node` runs again on the new file.
            title: _,
            context: _,
            references,
            goal: _,
            preconditions: _,
            success_gates: _,
            gotchas: _,
            notes: _,
            // Their `mark_target` diagnostics are recomputed from the node and its amendments.
            marks: _,
            // Unknown keys: only `unknown_key` warnings, which the decode recomputes.
            extra: _,
        }) => json_value(&("directory", id, kind, name, parent_id, order, references)),
        Node::Leaf(Leaf {
            schema_version: _,
            id,
            kind,
            name,
            parent_id,
            order,
            title: _,
            status: _,
            status_reason: _,
            goal: _,
            preconditions: _,
            success_gates: _,
            references,
            steps,
            progress: _,
            history: _,
            marks: _,
            extra: _,
        }) => {
            let step_references: Vec<&Vec<Reference>> = steps
                .iter()
                .map(|step| {
                    let Step {
                        id: _,
                        title: _,
                        goal: _,
                        implementation_logic: _,
                        deliverables: _,
                        references,
                        checks: _,
                        commit: _,
                        requires: _,
                        done: _,
                        commit_sha: _,
                        done_at: _,
                        extra: _,
                    } = step;
                    references
                })
                .collect();
            json_value(&(
                "leaf",
                id,
                kind,
                name,
                parent_id,
                order,
                references,
                step_references,
            ))
        }
    }
}

pub(super) fn node_rec(node: &Node, rev: &Rev) -> NodeRec {
    NodeRec {
        id: node.id().to_string(),
        parent: node.parent_id().map(ToString::to_string),
        order: node
            .order()
            .map(|o| o.as_str().to_owned())
            .unwrap_or_default(),
        is_dir: matches!(node, Node::Directory(_)),
        rev: rev.to_string(),
        off: 0,
        len: 0,
        cap: 0,
    }
}

pub(super) fn from_text<T: Stored>(file: &str, text: &str) -> Result<T, Fault> {
    decode::<T>(file, text.as_bytes())
        .map(|d| d.value)
        .map_err(Fault::Store)
}

// ---------------------------------------------------------------------------------------------
// The file

/// A file id no other snapshot file of this campaign had: the clock, the process and a counter,
/// hashed. Not a secret, only distinct.
fn new_id() -> u64 {
    static COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let now = unix_nanos(SystemTime::now());
    digest(format!("{now}/{}/{n}", std::process::id()).as_bytes())
}

fn read_id(file: &File) -> io::Result<u64> {
    let mut b = [0u8; 8];
    read_at(file, &mut b, FILE_ID_AT)?;
    Ok(u64::from_le_bytes(b))
}

pub(super) fn fingerprint() -> u64 {
    digest(b"rdm snapshot hash probe")
}

#[cfg(unix)]
fn read_at(f: &File, buf: &mut [u8], off: u64) -> io::Result<()> {
    std::os::unix::fs::FileExt::read_exact_at(f, buf, off)
}

#[cfg(unix)]
pub(super) fn write_at(f: &File, buf: &[u8], off: u64) -> io::Result<()> {
    std::os::unix::fs::FileExt::write_all_at(f, buf, off)
}

#[cfg(windows)]
fn read_at(f: &File, buf: &mut [u8], off: u64) -> io::Result<()> {
    let mut done = 0;
    while done < buf.len() {
        let n = std::os::windows::fs::FileExt::seek_read(
            f,
            buf.get_mut(done..).unwrap_or_default(),
            off + big(done),
        )?;
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        done += n;
    }
    Ok(())
}

#[cfg(windows)]
pub(super) fn write_at(f: &File, buf: &[u8], off: u64) -> io::Result<()> {
    let mut done = 0;
    while done < buf.len() {
        done += std::os::windows::fs::FileExt::seek_write(
            f,
            buf.get(done..).unwrap_or_default(),
            off + big(done),
        )?;
    }
    Ok(())
}

/// The physical page a logical page is in, and the stamp it must hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Slot {
    pub(super) phys: u64,
    pub(super) stamp: u64,
}

/// The live root: which generation, and the pages of its table.
#[derive(Debug)]
pub(super) struct Root {
    pub(super) slot: usize,
    pub(super) generation: u64,
    n_logical: u64,
    pub(super) stamps: u64,
    pub(super) tables: Vec<Slot>,
    pub(super) dirty: u64,
}

pub(super) struct Snap {
    pub(super) file: File,
    pub(super) writable: bool,
    /// The id in the header: what tells a reader that the file at the path is another file.
    pub(super) id: u64,
}

impl Snap {
    /// Opens the snapshot of the campaign at `root` for reading, and for writing if the file allows.
    pub(super) fn open(root: &Path) -> io::Result<Self> {
        let path = layout::snapshot_path(root);
        let (file, writable) = match OpenOptions::new().read(true).write(true).open(&path) {
            Ok(file) => (file, true),
            Err(_) => (File::open(&path)?, false),
        };
        let id = read_id(&file)?;
        Ok(Self { file, writable, id })
    }

    /// The id of the file at the snapshot path now: one open and one 8-byte read.
    pub(super) fn peek_id(root: &Path) -> io::Result<u64> {
        read_id(&File::open(layout::snapshot_path(root))?)
    }

    /// Opens the snapshot at `path` for a publisher, creating the file with its header (and a new
    /// id) if it is new or of another layout.
    pub(super) fn create(path: &Path) -> io::Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        if file.metadata()?.len() < PAGE {
            file.set_len(PAGE)?;
        }
        let mut head = [0u8; 12];
        if read_at(&file, &mut head, 0).is_err()
            || head[..8] != *MAGIC
            || head[8..] != LAYOUT.to_le_bytes()
        {
            // What the old header left must not be read under the new one: the dirty word, the
            // fingerprint, the file id and both root slots go first, so `read_root` finds no
            // root and the publisher builds the whole file. The header is written after them: a
            // crash between the two leaves the old header over empty slots, which is rebuilt the
            // same way, and the next publisher comes back here; the other order would leave a
            // current header over the old contents.
            write_at(&file, &vec![0u8; small(ROOT_LEN - DIRTY_AT)], DIRTY_AT)?;
            let mut o = MAGIC.to_vec();
            o.extend_from_slice(&LAYOUT.to_le_bytes());
            o.extend_from_slice(&u32::try_from(PAGE).unwrap_or(0).to_le_bytes());
            write_at(&file, &o, 0)?;
            write_at(&file, &new_id().to_le_bytes(), FILE_ID_AT)?;
        }
        let id = read_id(&file)?;
        Ok(Self {
            file,
            writable: true,
            id,
        })
    }

    pub(super) fn pages(&self) -> io::Result<u64> {
        Ok(self.file.metadata()?.len().div_ceil(PAGE))
    }

    pub(super) fn read_root(&self) -> Result<Root, Fault> {
        let mut b = vec![0u8; small(ROOT_LEN)];
        read_at(&self.file, &mut b, 0)?;
        let mut r = Rd::new(&b);
        if r.take(8) != Some(MAGIC.as_slice()) {
            return Err(Fault::Invalid("not a snapshot"));
        }
        if r.u32() != Some(LAYOUT) || u64::from(r.u32().unwrap_or(0)) != PAGE {
            return Err(Fault::Invalid("another layout"));
        }
        let dirty = r.u64().unwrap_or(0);
        // Digests are in the records: a snapshot built by a hash that is not this one's is as
        // unusable as one of another layout, and is rebuilt the same way.
        if r.u64() != Some(fingerprint()) {
            return Err(Fault::Invalid("another hash"));
        }
        let mut best: Option<Root> = None;
        for (i, at) in SLOTS.iter().enumerate() {
            let Some(raw) = b.get(small(*at)..small(*at + SLOT_LEN)) else {
                continue;
            };
            let Some(mut root) = decode_slot(raw) else {
                continue;
            };
            root.slot = i;
            root.dirty = dirty;
            if best.as_ref().is_none_or(|x| root.generation > x.generation) {
                best = Some(root);
            }
        }
        best.ok_or(Fault::Invalid("no valid root"))
    }

    /// The newest generation either root slot names, from the first 8 bytes of each: a reader that
    /// holds that generation needs nothing else of the root.
    pub(super) fn peek_generation(&self) -> io::Result<u64> {
        let mut newest = 0;
        for at in SLOTS {
            let mut b = [0u8; 8];
            read_at(&self.file, &mut b, at)?;
            newest = newest.max(u64::from_le_bytes(b));
        }
        Ok(newest)
    }

    /// Copies `out.len()` bytes at logical address `addr` of the image the table describes. Each
    /// page's stamp must still be the one the table promised once its bytes are copied: checked
    /// here, or, with `defer`, by the caller after the last copy (the page is listed in `defer`).
    pub(super) fn read_logical_into(
        &self,
        table: &[Slot],
        addr: u64,
        out: &mut [u8],
        stats: &mut ReaderStats,
        mut defer: Option<&mut Vec<Slot>>,
    ) -> Result<(), Fault> {
        let (mut at, mut done) = (addr, 0);
        while done < out.len() {
            let inpage = at % CAP;
            let take = (out.len() - done).min(small(CAP - inpage));
            let slot = *table
                .get(small(at / CAP))
                .filter(|s| s.phys != 0)
                .ok_or(Fault::Invalid("an address no page holds"))?;
            let dst = out
                .get_mut(done..done + take)
                .ok_or(Fault::Invalid("a read past its buffer"))?;
            read_at(&self.file, dst, slot.phys * PAGE + HEAD + inpage)?;
            match defer.as_deref_mut() {
                Some(list) => {
                    if !list.contains(&slot) {
                        list.push(slot);
                    }
                }
                None => self.check_stamp(slot, stats)?,
            }
            at += big(take);
            done += take;
        }
        Ok(())
    }

    /// The page still holds the stamp the table promised, or the read that copied it is torn.
    pub(super) fn check_stamp(&self, slot: Slot, stats: &mut ReaderStats) -> Result<(), Fault> {
        let mut stamp = [0u8; 8];
        read_at(&self.file, &mut stamp, slot.phys * PAGE)?;
        if u64::from_le_bytes(stamp) != slot.stamp {
            stats.stamp_retries += 1;
            return Err(Fault::Torn);
        }
        Ok(())
    }

    pub(super) fn read_logical(
        &self,
        table: &[Slot],
        addr: u64,
        len: usize,
        stats: &mut ReaderStats,
    ) -> Result<Vec<u8>, Fault> {
        let mut out = vec![0u8; len];
        self.read_logical_into(table, addr, &mut out, stats, None)?;
        Ok(out)
    }

    pub(super) fn load_table(
        &self,
        root: &Root,
        stats: &mut ReaderStats,
    ) -> Result<Vec<Slot>, Fault> {
        let raw = self.read_logical(&root.tables, 0, small(root.n_logical * 16), stats)?;
        let mut r = Rd::new(&raw);
        let mut table = Vec::new();
        while let (Some(phys), Some(stamp)) = (r.u64(), r.u64()) {
            table.push(Slot { phys, stamp });
        }
        Ok(table)
    }
}

fn decode_slot(raw: &[u8]) -> Option<Root> {
    let mut r = Rd::new(raw);
    let (generation, n_tables, n_logical, stamps) = (r.u64()?, r.u64()?, r.u64()?, r.u64()?);
    let check = r.u64()?;
    let mut tables = Vec::new();
    for _ in 0..n_tables {
        tables.push(Slot {
            phys: r.u64()?,
            stamp: r.u64()?,
        });
    }
    let body = raw.get(..r.at)?;
    let sum = digest(&[body.get(..32)?, body.get(40..)?].concat());
    (generation != 0 && sum == check).then_some(Root {
        slot: 0,
        generation,
        n_logical,
        stamps,
        tables,
        dirty: 0,
    })
}

pub(super) fn encode_slot(
    generation: u64,
    n_logical: u64,
    stamps: u64,
    tables: &[Slot],
) -> Vec<u8> {
    let mut head = Vec::new();
    for v in [generation, big(tables.len()), n_logical, stamps] {
        head.extend_from_slice(&v.to_le_bytes());
    }
    let mut entries = Vec::new();
    for t in tables {
        entries.extend_from_slice(&t.phys.to_le_bytes());
        entries.extend_from_slice(&t.stamp.to_le_bytes());
    }
    let sum = digest(&[head.as_slice(), entries.as_slice()].concat());
    let mut o = head;
    o.extend_from_slice(&sum.to_le_bytes());
    o.extend_from_slice(&entries);
    o.resize(small(SLOT_LEN), 0);
    o
}

// ---------------------------------------------------------------------------------------------
// Reading an image: the same lookups for a reader and for the writer under the lock

pub(super) trait Image {
    fn meta(&self) -> &Meta;
    fn read_into(&mut self, addr: u64, out: &mut [u8]) -> Result<(), Fault>;

    fn read(&mut self, addr: u64, len: usize) -> Result<Vec<u8>, Fault> {
        let mut out = vec![0u8; len];
        self.read_into(addr, &mut out)?;
        Ok(out)
    }
}

fn node_at(img: &mut impl Image, i: u64) -> Result<NodeRec, Fault> {
    let mut raw = [0u8; NODE_REC];
    img.read_into(img.meta().nodes_off + i * big(NODE_REC), &mut raw)?;
    NodeRec::decode(&raw).ok_or(Fault::Invalid("a node record is cut short"))
}

/// Where `id` is in the sorted node records: `Ok` with the record, or `Err` with the index it
/// would be inserted at.
pub(super) fn search_node(
    img: &mut impl Image,
    id: &str,
) -> Result<Result<(u64, NodeRec), u64>, Fault> {
    let (mut lo, mut hi) = (0, img.meta().nodes_n);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let rec = node_at(img, mid)?;
        match rec.id.as_str().cmp(id) {
            std::cmp::Ordering::Equal => return Ok(Ok((mid, rec))),
            std::cmp::Ordering::Less => lo = mid + 1,
            std::cmp::Ordering::Greater => hi = mid,
        }
    }
    Ok(Err(lo))
}

pub(super) fn find_node(img: &mut impl Image, id: &str) -> Result<Option<(u64, NodeRec)>, Fault> {
    Ok(search_node(img, id)?.ok())
}

/// The id in the raw bytes of a node record: what the records are sorted by.
pub(super) fn raw_node_id(raw: &[u8]) -> &[u8] {
    let id = raw.get(..16).unwrap_or(raw);
    id.get(..text_len(id)).unwrap_or(id)
}

/// Every node record, in id order, a chunk at a time.
pub(super) fn scan_nodes(
    img: &mut impl Image,
    mut f: impl FnMut(NodeRec) -> Result<(), Fault>,
) -> Result<(), Fault> {
    let n = img.meta().nodes_n;
    let base = img.meta().nodes_off;
    let mut i = 0;
    while i < n {
        let k = CHUNK.min(n - i);
        let raw = img.read(base + i * big(NODE_REC), small(k) * NODE_REC)?;
        for b in raw.chunks(NODE_REC) {
            f(NodeRec::decode(b).ok_or(Fault::Invalid("a node record is cut short"))?)?;
        }
        i += k;
    }
    Ok(())
}

pub(super) fn read_bundle(img: &mut impl Image, rec: &NodeRec) -> Result<Bundle, Fault> {
    let raw = img.read(rec.off, small(u64::from(rec.len)))?;
    Bundle::decode(&raw).ok_or(Fault::Sum)
}

/// Where a file record is, so it can be written back.
pub(super) struct FileLoc {
    pub(super) addr: u64,
    pub(super) rec: FileRec,
}

fn file_at(img: &mut impl Image, addr: u64) -> Result<FileRec, Fault> {
    let mut raw = [0u8; FILE_REC];
    img.read_into(addr, &mut raw)?;
    FileRec::decode(&raw).ok_or(Fault::Invalid("a file record is cut short"))
}

/// The record of one file, held or gone: [`find_files`] for one.
pub(super) fn find_file(
    img: &mut impl Image,
    kind: RecordKind,
    name: &str,
) -> Result<Option<FileLoc>, Fault> {
    Ok(find_files(img, &[(kind, name)])?.pop().flatten())
}

/// The record of each file asked for, in the order asked: a binary search of the sorted section
/// for each, then one read of the extra section, shared by every file the search did not find.
pub(super) fn find_files(
    img: &mut impl Image,
    wants: &[(RecordKind, &str)],
) -> Result<Vec<Option<FileLoc>>, Fault> {
    let mut found = Vec::with_capacity(wants.len());
    for (kind, name) in wants {
        let want = (kind_byte(*kind), *name);
        let (mut lo, mut hi) = (0, img.meta().files_n);
        let mut at = None;
        while lo < hi && at.is_none() {
            let mid = lo + (hi - lo) / 2;
            let addr = img.meta().files_off + mid * big(FILE_REC);
            let rec = file_at(img, addr)?;
            match rec.key().cmp(&want) {
                std::cmp::Ordering::Equal => at = Some(FileLoc { addr, rec }),
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
            }
        }
        found.push(at);
    }
    let (off, n) = (img.meta().extra_off, img.meta().extra_n);
    if n == 0 || found.iter().all(Option::is_some) {
        return Ok(found);
    }
    let raw = img.read(off, small(n) * FILE_REC)?;
    for (i, b) in raw.chunks(FILE_REC).enumerate() {
        let rec = FileRec::decode(b).ok_or(Fault::Invalid("a file record is cut short"))?;
        for (slot, (kind, name)) in found.iter_mut().zip(wants) {
            if slot.is_none() && rec.key() == (kind_byte(*kind), *name) {
                *slot = Some(FileLoc {
                    addr: off + big(i * FILE_REC),
                    rec: rec.clone(),
                });
            }
        }
    }
    Ok(found)
}

pub(super) fn read_diagnostics(img: &mut impl Image) -> Result<Vec<Diagnostic>, Fault> {
    let (off, len) = (img.meta().diag_off, small(img.meta().diag_len));
    let raw = img.read(off, len)?;
    serde_json::from_slice(&raw).map_err(|_| Fault::Invalid("the diagnostics are not a list"))
}
