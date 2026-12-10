//! The shared snapshot (`store.md`, §Snapshot): one file, `.rdm/snapshot`, that the processes
//! reading a campaign share instead of each holding a copy of it.
//!
//! A [`SnapshotReader`] answers per-node and per-query calls from the file with positional reads,
//! takes no lock to read, and holds no store. The writers' step is [`publish_written`]; the step
//! any reader may take, under the writer lock, is [`SnapshotReader`]'s republish. The file is
//! derived data: delete it and every reader falls back to a store of its own.
//!
//! # Layout
//!
//! Pages of 64 KiB. Page 0 holds the magic, the layout version and two root slots; a slot names the
//! table of the generation and carries a check word, so a slot torn by a partial write is rejected
//! and the other one is used. Every other page starts with a stamp. The content is a *logical byte
//! space* cut into pages, which the table maps to physical pages with the stamp each must hold:
//!
//! ```text
//! 0      meta (256 bytes)            tree_rev, git stamp, times, where each section is
//! 256    heap                        one bundle per node: rev, the node, its amendments and comments
//!        files, extra files          one record per record file: signature, digest; sorted, then
//!                                    the files added since the last full publish
//!        nodes                       one record per node, sorted by id: parent, order, rev, bundle
//!        diagnostics                 a JSON list
//! ```
//!
//! # Protocol
//!
//! A page is never overwritten while a live root names it. A new page gets its stamp first and
//! then its bytes; the root is written last. A reader copies the bytes and then reads the stamp
//! again: a copy that overlapped a rewrite sees a stamp that is not the one the table promised and
//! starts over from the root. Pages a newer generation replaced are written again only after a
//! grace period ([`crate::store::Options::snapshot_grace`]). Every bundle ends with a checksum, a
//! second oracle independent of the stamps.
//!
//! The one writer is whichever process holds `.rdm/lock`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rdm_schema::campaign::Diagnostic;
use rdm_schema::error::{Rule, StoreError};
use rdm_schema::ids::{AmendmentId, CommentId, Name, NodeId, Rev, SubtreeRev, TreeRev};
use rdm_schema::stored::{Amendment, Comment, Directory, Leaf, Node, Reference, Step};
use rdm_schema::validate::check_node;
use serde_json::Value;

use crate::cache::{CachedCampaign, digest, is_racy, kept, listed_files};
use crate::codec::{Stored, decode, encode, json_value};
use crate::fs::{Durability, FileStat, Fs};
use crate::gitstamp::GitStamp;
use crate::layout::{self, RecordKind};
use crate::lock::WriterLock;
use crate::rev;
use crate::store::{Options, ReadPath, Store, io_error, mark_diagnostics_of, removed_items};
use crate::watch::Watch;
use crate::write::take_lock;

const PAGE: u64 = 64 * 1024;
const HEAD: u64 = 16;
const CAP: u64 = PAGE - HEAD;
const MAGIC: &[u8; 8] = b"RDMSNAP\x01";
const LAYOUT: u32 = 1;
const SLOT_LEN: u64 = 16 * 1024;
const SLOTS: [u64; 2] = [4096, 4096 + SLOT_LEN];
const DIRTY_AT: u64 = 16;
/// Where the fingerprint of the hash that built the snapshot is, in the header.
const FINGERPRINT_AT: u64 = 24;
const ROOT_LEN: u64 = SLOTS[1] + SLOT_LEN;

const META_LEN: usize = 256;
const NODE_REC: usize = 96;
const FILE_REC: usize = 96;
const STAT_LEN: usize = 48;
/// The files added since the last full publish that fit beside the sorted ones; past this the next
/// change publishes in full.
const EXTRA_CAP: u64 = 4096;
const CHUNK: u64 = 512;
const FLUSH_PAGES: usize = 128;
/// How often a read starts over from the root after a stamp or a checksum disagreed, before the
/// reader gives the snapshot up for this call.
const RETRIES: usize = 64;
/// How many lock waits an opener that finds no usable snapshot lets pass before it builds a store
/// of its own: 120 of the default 5 s is ten minutes, past the longest full build measured.
const OPEN_WAITS: u32 = 120;

// ---------------------------------------------------------------------------------------------
// Small codec

fn big(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

fn small(n: u64) -> usize {
    usize::try_from(n).unwrap_or(usize::MAX)
}

pub(crate) fn unix_ms(t: SystemTime) -> u64 {
    u64::try_from(t.duration_since(UNIX_EPOCH).unwrap_or_default().as_millis()).unwrap_or(u64::MAX)
}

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
// What a call can fail with inside the snapshot

#[derive(Debug)]
enum Fault {
    /// A page held another stamp than the table promised: start again from the root.
    Torn,
    /// A bundle failed its checksum: start again from the root.
    Sum,
    /// The snapshot cannot answer: not there, not of this layout, or damaged for good.
    Invalid(&'static str),
    /// A file of the campaign is refused, naming it: the contract of every read path.
    Store(StoreError),
}

impl From<io::Error> for Fault {
    fn from(_: io::Error) -> Self {
        Fault::Invalid("the snapshot file could not be read")
    }
}

impl From<StoreError> for Fault {
    fn from(e: StoreError) -> Self {
        Fault::Store(e)
    }
}

/// What one reader did, for the report: not part of any answer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReaderStats {
    /// Times a page held another stamp than the table promised, and the read started again.
    pub stamp_retries: u64,
    /// Times a bundle failed its checksum, and the read started again.
    pub checksum_failures: u64,
    /// Calls answered from a store of the reader's own, for want of a usable snapshot.
    pub fallbacks: u64,
    /// Times this reader brought the snapshot up to the files under the lock.
    pub republishes: u64,
    /// Times this reader built a store and published the whole snapshot.
    pub full_publishes: u64,
    /// Answers given from the snapshot as it was, after the wait for a republish ran out.
    pub stale_answers: u64,
    /// Instrumentation for the bench, not part of any answer: calls answered from the snapshot, and
    /// the time they spent after the lookup in checking the answer against the files, the watcher
    /// and the git stamp, in ns. It costs two clock reads a call.
    pub calls: u64,
    pub check_ns: u64,
}

// ---------------------------------------------------------------------------------------------
// Records

/// The fixed fields at address 0.
#[derive(Clone, Debug, Default)]
struct Meta {
    tree_rev: String,
    published_ms: u64,
    /// When the files were last all checked against their signatures (a sweep, or a full publish).
    swept_ms: u64,
    /// The git stamp the snapshot was last swept at.
    git: [Option<FileStat>; 2],
    nodes_off: u64,
    nodes_n: u64,
    files_off: u64,
    files_n: u64,
    extra_off: u64,
    extra_n: u64,
    heap_end: u64,
    /// Bytes of the heap that nothing points at any more.
    garbage: u64,
    diag_off: u64,
    diag_len: u64,
}

impl Meta {
    fn encode(&self) -> Vec<u8> {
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
        ] {
            o.extend_from_slice(&v.to_le_bytes());
        }
        o.resize(META_LEN, 0);
        o
    }

    fn decode(b: &[u8]) -> Option<Self> {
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
        })
    }
}

/// One node of the skeleton, and where its bundle is.
#[derive(Clone, Debug)]
struct NodeRec {
    id: String,
    parent: Option<String>,
    order: String,
    is_dir: bool,
    rev: String,
    off: u64,
    len: u32,
    cap: u32,
}

impl NodeRec {
    fn encode(&self) -> Vec<u8> {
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
struct FileRec {
    kind: RecordKind,
    name: String,
    stat: FileStat,
    racy: bool,
    digest: u64,
}

fn kind_byte(kind: RecordKind) -> u8 {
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

    fn encode(&self) -> Vec<u8> {
        let mut o = Vec::with_capacity(FILE_REC);
        o.push(kind_byte(self.kind));
        o.push(u8::from(self.racy));
        o.push(u8::try_from(self.name.len()).unwrap_or(u8::MAX));
        o.resize(8, 0);
        put_padded(&mut o, &self.name, 32);
        put_stat(&mut o, &self.stat);
        o.extend_from_slice(&self.digest.to_le_bytes());
        o
    }

    fn decode(b: &[u8]) -> Option<Self> {
        let mut r = Rd::new(b);
        let kind = kind_of(r.u8()?)?;
        let racy = r.u8()? != 0;
        let name_len = usize::from(r.u8()?);
        r.take(5)?;
        let name = r.padded(32, name_len)?;
        let stat = get_stat(&mut r)?;
        Some(Self {
            kind,
            name,
            stat,
            racy,
            digest: r.u64()?,
        })
    }
}

/// Everything one node answers from: its `rev`, its file, the amendments that name it and the
/// comments on it, each as the canonical text of its record and sorted by id.
#[derive(Clone, Debug, Default)]
struct Bundle {
    rev: String,
    node: String,
    amendments: Vec<(String, String)>,
    comments: Vec<(String, String)>,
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
    fn encode(&self) -> Vec<u8> {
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

fn insert_sorted(list: &mut Vec<(String, String)>, id: String, text: String) {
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
fn shape(node: &Node) -> Value {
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

fn node_rec(node: &Node, rev: &Rev) -> NodeRec {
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

fn from_text<T: Stored>(file: &str, text: &str) -> Result<T, Fault> {
    decode::<T>(file, text.as_bytes())
        .map(|d| d.value)
        .map_err(Fault::Store)
}

// ---------------------------------------------------------------------------------------------
// The file

// Positional reads this thread made of a snapshot file, for the guard on the cost of a call.
#[cfg(feature = "test-support")]
thread_local! {
    static PREADS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// How many positional reads of a snapshot file the calling thread has made.
#[cfg(feature = "test-support")]
#[must_use]
pub fn preads_on_this_thread() -> u64 {
    PREADS.with(std::cell::Cell::get)
}

fn fingerprint() -> u64 {
    digest(b"rdm snapshot hash probe")
}

fn read_at(f: &File, buf: &mut [u8], off: u64) -> io::Result<()> {
    #[cfg(feature = "test-support")]
    PREADS.with(|c| c.set(c.get() + 1));
    os_read_at(f, buf, off)
}

#[cfg(unix)]
fn os_read_at(f: &File, buf: &mut [u8], off: u64) -> io::Result<()> {
    std::os::unix::fs::FileExt::read_exact_at(f, buf, off)
}

#[cfg(unix)]
fn write_at(f: &File, buf: &[u8], off: u64) -> io::Result<()> {
    std::os::unix::fs::FileExt::write_all_at(f, buf, off)
}

#[cfg(windows)]
fn os_read_at(f: &File, buf: &mut [u8], off: u64) -> io::Result<()> {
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
fn write_at(f: &File, buf: &[u8], off: u64) -> io::Result<()> {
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
struct Slot {
    phys: u64,
    stamp: u64,
}

/// The live root: which generation, and the pages of its table.
#[derive(Debug)]
struct Root {
    slot: usize,
    generation: u64,
    n_logical: u64,
    stamps: u64,
    tables: Vec<Slot>,
    dirty: u64,
}

struct Snap {
    file: File,
    writable: bool,
}

impl Snap {
    /// Opens the snapshot of the campaign at `root` for reading, and for writing if the file allows.
    fn open(root: &Path) -> io::Result<Self> {
        let path = layout::snapshot_path(root);
        match OpenOptions::new().read(true).write(true).open(&path) {
            Ok(file) => Ok(Self {
                file,
                writable: true,
            }),
            Err(_) => Ok(Self {
                file: File::open(&path)?,
                writable: false,
            }),
        }
    }

    /// Opens the snapshot for a publisher, creating the file with its header if it is new.
    fn create(root: &Path) -> io::Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(layout::snapshot_path(root))?;
        if file.metadata()?.len() < PAGE {
            file.set_len(PAGE)?;
        }
        let snap = Self {
            file,
            writable: true,
        };
        let mut head = [0u8; 8];
        if read_at(&snap.file, &mut head, 0).is_err() || &head != MAGIC {
            let mut o = MAGIC.to_vec();
            o.extend_from_slice(&LAYOUT.to_le_bytes());
            o.extend_from_slice(&u32::try_from(PAGE).unwrap_or(0).to_le_bytes());
            write_at(&snap.file, &o, 0)?;
        }
        Ok(snap)
    }

    fn pages(&self) -> io::Result<u64> {
        Ok(self.file.metadata()?.len().div_ceil(PAGE))
    }

    fn read_root(&self) -> Result<Root, Fault> {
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
    fn peek_generation(&self) -> io::Result<u64> {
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
    fn read_logical_into(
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
    fn check_stamp(&self, slot: Slot, stats: &mut ReaderStats) -> Result<(), Fault> {
        let mut stamp = [0u8; 8];
        read_at(&self.file, &mut stamp, slot.phys * PAGE)?;
        if u64::from_le_bytes(stamp) != slot.stamp {
            stats.stamp_retries += 1;
            return Err(Fault::Torn);
        }
        Ok(())
    }

    fn read_logical(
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

    fn load_table(&self, root: &Root, stats: &mut ReaderStats) -> Result<Vec<Slot>, Fault> {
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

fn encode_slot(generation: u64, n_logical: u64, stamps: u64, tables: &[Slot]) -> Vec<u8> {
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

trait Image {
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

fn find_node(img: &mut impl Image, id: &str) -> Result<Option<(u64, NodeRec)>, Fault> {
    let (mut lo, mut hi) = (0, img.meta().nodes_n);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let rec = node_at(img, mid)?;
        match rec.id.as_str().cmp(id) {
            std::cmp::Ordering::Equal => return Ok(Some((mid, rec))),
            std::cmp::Ordering::Less => lo = mid + 1,
            std::cmp::Ordering::Greater => hi = mid,
        }
    }
    Ok(None)
}

/// Every node record, in id order, a chunk at a time.
fn scan_nodes(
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

fn read_bundle(img: &mut impl Image, rec: &NodeRec) -> Result<Bundle, Fault> {
    let raw = img.read(rec.off, small(u64::from(rec.len)))?;
    Bundle::decode(&raw).ok_or(Fault::Sum)
}

/// Where a file record is, so it can be written back.
struct FileLoc {
    addr: u64,
    rec: FileRec,
}

fn file_at(img: &mut impl Image, addr: u64) -> Result<FileRec, Fault> {
    let mut raw = [0u8; FILE_REC];
    img.read_into(addr, &mut raw)?;
    FileRec::decode(&raw).ok_or(Fault::Invalid("a file record is cut short"))
}

fn find_file(img: &mut impl Image, kind: RecordKind, name: &str) -> Result<Option<FileLoc>, Fault> {
    let want = (kind_byte(kind), name);
    let (mut lo, mut hi) = (0, img.meta().files_n);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let addr = img.meta().files_off + mid * big(FILE_REC);
        let rec = file_at(img, addr)?;
        match rec.key().cmp(&want) {
            std::cmp::Ordering::Equal => {
                return Ok(Some(FileLoc { addr, rec }));
            }
            std::cmp::Ordering::Less => lo = mid + 1,
            std::cmp::Ordering::Greater => hi = mid,
        }
    }
    let (off, n) = (img.meta().extra_off, img.meta().extra_n);
    if n == 0 {
        return Ok(None);
    }
    let raw = img.read(off, small(n) * FILE_REC)?;
    for (i, b) in raw.chunks(FILE_REC).enumerate() {
        let rec = FileRec::decode(b).ok_or(Fault::Invalid("a file record is cut short"))?;
        if rec.key() == want {
            return Ok(Some(FileLoc {
                addr: off + big(i * FILE_REC),
                rec,
            }));
        }
    }
    Ok(None)
}

fn read_diagnostics(img: &mut impl Image) -> Result<Vec<Diagnostic>, Fault> {
    let (off, len) = (img.meta().diag_off, small(img.meta().diag_len));
    let raw = img.read(off, len)?;
    serde_json::from_slice(&raw).map_err(|_| Fault::Invalid("the diagnostics are not a list"))
}

// ---------------------------------------------------------------------------------------------
// A reader's view of the live image

struct Live {
    snap: Snap,
    generation: u64,
    table: Vec<Slot>,
    meta: Meta,
    stats: ReaderStats,
    pool: Pool,
    /// Inside [`Live::run`]: the stamp of a page is checked once, after the last copy of the
    /// query, not after each.
    deferred: bool,
    /// The pages the query copied from, whose stamps are still to be checked.
    touched: Vec<Slot>,
}

impl Image for Live {
    fn meta(&self) -> &Meta {
        &self.meta
    }

    fn read_into(&mut self, addr: u64, out: &mut [u8]) -> Result<(), Fault> {
        let defer = if self.deferred {
            Some(&mut self.touched)
        } else {
            None
        };
        self.snap
            .read_logical_into(&self.table, addr, out, &mut self.stats, defer)
    }
}

impl Live {
    fn open(root: &Path) -> Result<Self, Fault> {
        let mut live = Self {
            snap: Snap::open(root)?,
            generation: 0,
            table: Vec::new(),
            meta: Meta::default(),
            stats: ReaderStats::default(),
            pool: Pool::default(),
            deferred: false,
            touched: Vec::new(),
        };
        live.follow_root()?;
        Ok(live)
    }

    /// Reads the root, and the table and meta again if a newer generation was published.
    fn follow_root(&mut self) -> Result<(), Fault> {
        if self.generation != 0 && self.snap.peek_generation()? == self.generation {
            return Ok(());
        }
        let root = self.snap.read_root()?;
        if root.generation == self.generation {
            return Ok(());
        }
        self.table = self.snap.load_table(&root, &mut self.stats)?;
        let raw = self
            .snap
            .read_logical(&self.table, 0, META_LEN, &mut self.stats)?;
        self.meta = Meta::decode(&raw).ok_or(Fault::Invalid("the meta is cut short"))?;
        self.generation = root.generation;
        Ok(())
    }

    /// Runs `q` against the newest generation, starting over from the root when a page or a bundle
    /// disagrees with the table, up to [`RETRIES`] times.
    fn attempt<T>(&mut self, q: &impl Fn(&mut Self) -> Result<T, Fault>) -> Result<T, Fault> {
        self.run(q, true)
    }

    /// [`Live::attempt`] against the generation already held: the root is read only if the query
    /// finds the pages changed.
    fn attempt_here<T>(&mut self, q: &impl Fn(&mut Self) -> Result<T, Fault>) -> Result<T, Fault> {
        self.run(q, false)
    }

    fn run<T>(
        &mut self,
        q: &impl Fn(&mut Self) -> Result<T, Fault>,
        mut follow: bool,
    ) -> Result<T, Fault> {
        for _ in 0..RETRIES {
            let step = if follow { self.follow_root() } else { Ok(()) };
            follow = true;
            let step = step.and_then(|()| {
                self.deferred = true;
                let answer = q(self);
                self.deferred = false;
                // Whatever `q` made of the bytes counts only if no page was rewritten meanwhile.
                self.verify()?;
                answer
            });
            match step {
                Err(Fault::Torn) => self.generation = 0,
                Err(Fault::Sum) => {
                    self.stats.checksum_failures += 1;
                    self.generation = 0;
                }
                other => return other,
            }
        }
        Err(Fault::Invalid("the snapshot kept changing under a read"))
    }

    /// Checks the stamp of each page the query copied from. A stamp that is still the promised one
    /// shows that no rewrite of the page had begun before it was read, so every copy was whole.
    fn verify(&mut self) -> Result<(), Fault> {
        let mut pages = std::mem::take(&mut self.touched);
        let checked = pages
            .iter()
            .try_for_each(|slot| self.snap.check_stamp(*slot, &mut self.stats));
        pages.clear();
        self.touched = pages;
        checked
    }

    fn bundle(&mut self, id: &NodeId) -> Result<Option<(NodeRec, Bundle)>, Fault> {
        let Some((_, rec)) = find_node(self, id.as_str())? else {
            return Ok(None);
        };
        let b = read_bundle(self, &rec)?;
        Ok(Some((rec, b)))
    }
}

/// An answer, and the record files it was made from: what a reader checks against the disk.
struct Fetched<T> {
    value: T,
    files: Vec<(RecordKind, String)>,
}

fn node_file(id: &NodeId) -> (RecordKind, String) {
    (RecordKind::Node, RecordKind::Node.file_name(id))
}

impl Live {
    fn node(&mut self, id: &NodeId) -> Result<Fetched<Option<Node>>, Fault> {
        let value = match self.bundle(id)? {
            Some((_, b)) => Some(from_text::<Node>(&RecordKind::Node.logical(id), &b.node)?),
            None => None,
        };
        Ok(Fetched {
            value,
            files: vec![node_file(id)],
        })
    }

    fn rev(&mut self, id: &NodeId) -> Result<Fetched<Option<Rev>>, Fault> {
        let value = find_node(self, id.as_str())?.map(|(_, r)| Rev::new(r.rev));
        Ok(Fetched {
            value,
            files: vec![node_file(id)],
        })
    }

    fn history<T: Stored>(
        &mut self,
        id: &NodeId,
        kind: RecordKind,
        pick: fn(Bundle) -> Vec<(String, String)>,
    ) -> Result<Fetched<Option<Vec<T>>>, Fault> {
        let Some((_, b)) = self.bundle(id)? else {
            return Ok(Fetched {
                value: None,
                files: vec![node_file(id)],
            });
        };
        let mut files = vec![node_file(id)];
        let mut out = Vec::new();
        for (rid, text) in pick(b) {
            files.push((kind, format!("{rid}.json")));
            out.push(from_text::<T>(&kind.logical(&rid), &text)?);
        }
        Ok(Fetched {
            value: Some(out),
            files,
        })
    }

    fn children(&mut self, id: &NodeId) -> Result<Vec<NodeId>, Fault> {
        match find_node(self, id.as_str())? {
            Some((_, rec)) if rec.is_dir => {}
            _ => return Ok(Vec::new()),
        }
        let mut kids: Vec<(String, String)> = Vec::new();
        scan_nodes(self, |r| {
            if r.parent.as_deref() == Some(id.as_str()) {
                kids.push((r.order, r.id));
            }
            Ok(())
        })?;
        kids.sort();
        kids.into_iter()
            .map(|(_, k)| NodeId::parse(&k).map_err(|_| Fault::Invalid("a node id is garbled")))
            .collect()
    }

    fn subtree_rev(&mut self, id: &NodeId) -> Result<Option<SubtreeRev>, Fault> {
        let mut all: BTreeMap<String, NodeRec> = BTreeMap::new();
        scan_nodes(self, |r| {
            all.insert(r.id.clone(), r);
            Ok(())
        })?;
        if !all.contains_key(id.as_str()) {
            return Ok(None);
        }
        let mut kids: BTreeMap<&str, Vec<(&str, &str)>> = BTreeMap::new();
        for r in all.values() {
            if let Some(p) = r.parent.as_deref() {
                kids.entry(p)
                    .or_default()
                    .push((r.order.as_str(), r.id.as_str()));
            }
        }
        // The node and every descendant through directories, each once: `Campaign::subtree`.
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        let mut stack = vec![id.as_str()];
        let mut revs: BTreeMap<NodeId, Rev> = BTreeMap::new();
        while let Some(n) = stack.pop() {
            if !seen.insert(n) {
                continue;
            }
            let Some(rec) = all.get(n) else { continue };
            let nid = NodeId::parse(n).map_err(|_| Fault::Invalid("a node id is garbled"))?;
            revs.insert(nid, Rev::new(rec.rev.clone()));
            if rec.is_dir {
                stack.extend(kids.get(n).into_iter().flatten().map(|(_, k)| *k));
            }
        }
        Ok(Some(rev::subtree_rev(revs.keys(), &revs)))
    }
}

// ---------------------------------------------------------------------------------------------
// Writing: copy-on-write under the lock

/// The pages this process replaced lately, so it does not write one again inside the grace
/// period, and when it began, so a process new to the file leaves alone what an earlier writer may
/// have just replaced.
#[derive(Debug)]
pub(crate) struct Pool {
    born: Instant,
    retired: Vec<(u64, Instant)>,
}

impl Default for Pool {
    fn default() -> Self {
        Self {
            born: Instant::now(),
            retired: Vec::new(),
        }
    }
}

/// One generation being written. Nothing a live root names is overwritten.
struct Txn<'a> {
    snap: &'a Snap,
    pool: &'a mut Pool,
    base: Option<Root>,
    table: Vec<Slot>,
    meta: Meta,
    pending: BTreeMap<u64, Vec<u8>>,
    free: Vec<u64>,
    next_phys: u64,
    stamps: u64,
    replaced: Vec<u64>,
    flagged: bool,
    /// Calls of [`Txn::write`]: none means nothing of the snapshot was changed.
    writes: u64,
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
        let total = snap.pages()?;
        let mut taken: BTreeSet<u64> = table.iter().map(|s| s.phys).collect();
        if let Some(b) = &base {
            taken.extend(b.tables.iter().map(|s| s.phys));
        }
        pool.retired.retain(|(_, t)| t.elapsed() < grace);
        let recent: BTreeSet<u64> = pool.retired.iter().map(|(p, _)| *p).collect();
        let published_ago = unix_ms(SystemTime::now()).saturating_sub(meta.published_ms);
        let quiet = pool.born.elapsed() >= grace && u128::from(published_ago) >= grace.as_millis();
        let free = if quiet {
            (1..total)
                .filter(|p| !taken.contains(p) && !recent.contains(p))
                .collect()
        } else {
            Vec::new()
        };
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
            free,
            next_phys: total.max(1),
            replaced: Vec::new(),
            flagged: false,
            writes: 0,
        })
    }

    /// The next generation of a valid, settled snapshot. Anything else needs a full publish.
    fn open(snap: &'a Snap, pool: &'a mut Pool, grace: Duration) -> Result<Self, Fault> {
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
    fn rebuild(snap: &'a Snap, pool: &'a mut Pool, grace: Duration) -> Result<Self, Fault> {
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
    fn write(&mut self, addr: u64, bytes: &[u8]) -> Result<(), Fault> {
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
    fn commit(mut self) -> Result<(), Fault> {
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
    fn append(&mut self, bytes: &[u8]) -> Result<(u64, u32), Fault> {
        let room = big(bytes.len()) + big(bytes.len()) / 4 + 256;
        let cap = u32::try_from(room).map_err(|_| Fault::Invalid("a bundle is too large"))?;
        let off = self.meta.heap_end;
        self.write(off, bytes)?;
        self.meta.heap_end += room;
        Ok((off, cap))
    }

    fn put_node(&mut self, idx: u64, rec: &mut NodeRec, b: &Bundle) -> Result<(), Fault> {
        let bytes = b.encode();
        let (off, cap) = self.place(rec.off, rec.cap, &bytes)?;
        rec.off = off;
        rec.cap = cap;
        rec.len =
            u32::try_from(bytes.len()).map_err(|_| Fault::Invalid("a bundle is too large"))?;
        let at = self.meta.nodes_off + idx * big(NODE_REC);
        self.write(at, &rec.encode())
    }

    fn put_diagnostics(&mut self, list: &[Diagnostic]) -> Result<(), Fault> {
        let bytes = serde_json::to_vec(list).map_err(|_| Fault::Invalid("diagnostics"))?;
        self.meta.garbage += self.meta.diag_len;
        let (off, _) = self.append(&bytes)?;
        self.meta.diag_off = off;
        self.meta.diag_len = big(bytes.len());
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------
// Publishing the whole store

/// Writes the whole snapshot from a store that equals the files: the first one of a campaign, a
/// republish after a change of shape, and a reader's choice when it found none. The caller holds
/// the lock. `at_ms` is when the store began to be brought up to the files: the snapshot says it was
/// swept then, not when it was finished.
///
/// # Errors
/// `Io` when the snapshot file cannot be written.
pub(crate) fn publish_full(store: &mut Store, at_ms: u64) -> Result<(), StoreError> {
    let git = store.entries.git_seen();
    let grace = store.options.snapshot_grace;
    let snap = Snap::create(&store.root).map_err(|e| io_error(".rdm/snapshot", &e))?;
    let mut pool = std::mem::take(&mut store.pool);
    let done = write_full(&snap, &mut pool, grace, store, git, at_ms);
    store.pool = pool;
    done.map_err(|f| match f {
        Fault::Store(e) => e,
        Fault::Torn | Fault::Sum | Fault::Invalid(_) => io_error(
            ".rdm/snapshot",
            &io::Error::other("the snapshot could not be written"),
        ),
    })
}

fn write_full(
    snap: &Snap,
    pool: &mut Pool,
    grace: Duration,
    store: &Store,
    git: [Option<FileStat>; 2],
    at_ms: u64,
) -> Result<(), Fault> {
    let mut txn = Txn::rebuild(snap, pool, grace)?;
    let state = &store.state;
    let mut amendments: BTreeMap<&NodeId, Vec<&Amendment>> = BTreeMap::new();
    for a in state.amendments.values() {
        let named: BTreeSet<&NodeId> = a.changes.iter().map(|c| &c.node_id).collect();
        for n in named {
            amendments.entry(n).or_default().push(a);
        }
    }
    let mut comments: BTreeMap<&NodeId, Vec<&Comment>> = BTreeMap::new();
    for c in state.comments.values() {
        comments.entry(&c.node_id).or_default().push(c);
    }
    txn.meta.heap_end = big(META_LEN);
    let mut recs = Vec::new();
    for node in state.campaign.nodes() {
        let Some(rev) = state.revs.get(node.id()) else {
            continue;
        };
        let bundle = Bundle {
            rev: rev.to_string(),
            node: encode(node),
            amendments: amendments
                .get(node.id())
                .into_iter()
                .flatten()
                .map(|a| (a.id.to_string(), encode(*a)))
                .collect(),
            comments: comments
                .get(node.id())
                .into_iter()
                .flatten()
                .map(|c| (c.id.to_string(), encode(*c)))
                .collect(),
        };
        let bytes = bundle.encode();
        let (off, cap) = txn.append(&bytes)?;
        let mut rec = node_rec(node, rev);
        rec.off = off;
        rec.cap = cap;
        rec.len =
            u32::try_from(bytes.len()).map_err(|_| Fault::Invalid("a bundle is too large"))?;
        recs.push(rec);
    }
    // The files, sorted by kind and name.
    txn.meta.files_off = txn.meta.heap_end;
    let mut at = txn.meta.files_off;
    let mut buf: Vec<u8> = Vec::new();
    let mut written = Ok(());
    for kind in [RecordKind::Node, RecordKind::Comment, RecordKind::Amendment] {
        store.entries.each_file(kind, |name, stat, racy, sum| {
            let rec = FileRec {
                kind,
                name: name.to_owned(),
                stat: *stat,
                racy,
                digest: sum,
            };
            buf.extend_from_slice(&rec.encode());
            txn.meta.files_n += 1;
            if buf.len() >= small(CAP) && written.is_ok() {
                written = txn.write(at, &buf);
                at += big(buf.len());
                buf.clear();
            }
        });
    }
    written?;
    txn.write(at, &buf)?;
    at += big(buf.len());
    txn.meta.extra_off = at;
    txn.meta.extra_n = 0;
    at += EXTRA_CAP * big(FILE_REC);
    txn.meta.nodes_off = at;
    txn.meta.nodes_n = big(recs.len());
    let nodes: Vec<u8> = recs.iter().flat_map(NodeRec::encode).collect();
    txn.write(at, &nodes)?;
    txn.meta.heap_end = at + big(nodes.len());
    txn.meta.garbage = 0;
    txn.put_diagnostics(&store.diagnostics())?;
    let tree = store.tree_rev();
    txn.meta.tree_rev = tree.to_string();
    txn.meta.published_ms = unix_ms(SystemTime::now());
    txn.meta.swept_ms = at_ms;
    txn.meta.git = git;
    txn.commit()
}

// ---------------------------------------------------------------------------------------------
// Bringing the snapshot up to named files, without a store

enum Outcome {
    Done,
    /// The files are as the snapshot holds them: nothing was written and nothing is published.
    Nothing,
    /// The change is of a shape only a store can publish: a node created, deleted, moved or
    /// renamed, a record file replaced or removed, or a snapshot that needs compacting.
    NeedFull,
}

/// What a sweep learned about the repository, to record: when it began and the git stamp it saw
/// before it began, so a change made during it is not taken for one it saw.
#[derive(Clone, Copy)]
struct Swept {
    at_ms: u64,
    git: [Option<FileStat>; 2],
}

fn valid_name(kind: RecordKind, name: &str) -> bool {
    RecordKind::id_of_file(name).is_some_and(|id| match kind {
        RecordKind::Node => NodeId::is_valid(id),
        RecordKind::Comment => CommentId::is_valid(id),
        RecordKind::Amendment => AmendmentId::is_valid(id),
    })
}

/// The diagnostics a changed record file takes over from the old ones.
struct DiagEdit {
    /// `(file, rule)` pairs whose diagnostics are dropped before the new ones are added.
    drop: Vec<(String, Rule)>,
    add: Vec<Diagnostic>,
}

/// [`refresh_files`], and the commit of what it wrote.
fn commit_outcome(
    mut txn: Txn,
    fs: &dyn Fs,
    root: &Path,
    files: &BTreeSet<(RecordKind, String)>,
    swept: Option<Swept>,
) -> Result<Outcome, Fault> {
    match refresh_files(&mut txn, fs, root, files, swept)? {
        Outcome::Done => txn.commit().map(|()| Outcome::Done),
        other => Ok(other),
    }
}

fn refresh_files(
    txn: &mut Txn,
    fs: &dyn Fs,
    root: &Path,
    files: &BTreeSet<(RecordKind, String)>,
    swept: Option<Swept>,
) -> Result<Outcome, Fault> {
    let mut edit = DiagEdit {
        drop: Vec::new(),
        add: Vec::new(),
    };
    let mut revs_changed = false;
    for (kind, name) in files {
        if !valid_name(*kind, name) {
            continue;
        }
        let logical = kind.logical_of_file(name);
        let path = kind.dir_path(root).join(name);
        let read_at = SystemTime::now();
        let known = find_file(txn, *kind, name)?;
        let (stat, bytes) = match (fs.stat(&path), fs.read(&path)) {
            (Ok(s), Ok(b)) => (s, b),
            (Err(e), _) | (_, Err(e)) if e.kind() == io::ErrorKind::NotFound => {
                if known.is_some() {
                    return Ok(Outcome::NeedFull);
                }
                continue;
            }
            (Err(e), _) | (_, Err(e)) => return Err(Fault::Store(io_error(&logical, &e))),
        };
        let sum = digest(&bytes);
        let racy = is_racy(stat.mtime, read_at);
        if let Some(loc) = &known {
            if loc.rec.digest == sum {
                if !kept(&loc.rec.stat, loc.rec.racy, &stat) {
                    let rec = FileRec {
                        stat,
                        racy,
                        ..loc.rec.clone()
                    };
                    txn.write(loc.addr, &rec.encode())?;
                }
                continue;
            }
            if *kind != RecordKind::Node {
                return Ok(Outcome::NeedFull);
            }
        } else if *kind == RecordKind::Node {
            return Ok(Outcome::NeedFull);
        }
        let stem = RecordKind::id_of_file(name).unwrap_or(name);
        let rec = FileRec {
            kind: *kind,
            name: name.clone(),
            stat,
            racy,
            digest: sum,
        };
        let outcome = match kind {
            RecordKind::Node => {
                let d = decode::<Node>(&logical, &bytes)?;
                refresh_node(txn, d.value, stem, &logical, d.diagnostics, &mut edit)?
            }
            RecordKind::Comment => {
                let d = decode::<Comment>(&logical, &bytes)?;
                refresh_comment(txn, d.value, stem, &logical, d.diagnostics, &mut edit)?
            }
            RecordKind::Amendment => {
                let d = decode::<Amendment>(&logical, &bytes)?;
                refresh_amendment(txn, d.value, stem, &logical, d.diagnostics, &mut edit)?
            }
        };
        let Some(changed_rev) = outcome else {
            return Ok(Outcome::NeedFull);
        };
        revs_changed |= changed_rev;
        match &known {
            Some(loc) => txn.write(loc.addr, &rec.encode())?,
            None => {
                if txn.meta.extra_n >= EXTRA_CAP {
                    return Ok(Outcome::NeedFull);
                }
                let at = txn.meta.extra_off + txn.meta.extra_n * big(FILE_REC);
                txn.write(at, &rec.encode())?;
                txn.meta.extra_n += 1;
            }
        }
    }
    if txn.writes == 0 {
        return Ok(Outcome::Nothing);
    }
    if !edit.drop.is_empty() || !edit.add.is_empty() {
        let mut list = read_diagnostics(txn)?;
        let before = list.clone();
        list.retain(|d| !edit.drop.iter().any(|(f, r)| *f == d.file && *r == d.rule));
        list.extend(edit.add);
        list.sort();
        if list != before {
            txn.put_diagnostics(&list)?;
        }
    }
    if revs_changed {
        let mut revs: BTreeMap<NodeId, Rev> = BTreeMap::new();
        scan_nodes(txn, |r| {
            let id = NodeId::parse(&r.id).map_err(|_| Fault::Invalid("a node id is garbled"))?;
            revs.insert(id, Rev::new(r.rev));
            Ok(())
        })?;
        txn.meta.tree_rev = rev::tree_rev(&revs).to_string();
    }
    let now = unix_ms(SystemTime::now());
    txn.meta.published_ms = now;
    if let Some(s) = swept {
        txn.meta.swept_ms = s.at_ms;
        txn.meta.git = s.git;
    }
    if txn.meta.garbage * 4 > txn.meta.heap_end {
        return Ok(Outcome::NeedFull);
    }
    Ok(Outcome::Done)
}

/// The refusals of the store for a record: the file's name is its id, and a node obeys its own
/// rules.
fn check_stem(logical: &str, stem: &str, id: &str) -> Result<(), Fault> {
    if stem == id {
        return Ok(());
    }
    Err(Fault::Store(StoreError::invalid(
        logical,
        Rule::FileIdMismatch,
        format!("the file is named {stem} and holds the id {id}"),
    )))
}

/// `Some(true)` when the node's `rev` changed, `None` when only a full publish can take the change.
fn refresh_node(
    txn: &mut Txn,
    node: Node,
    stem: &str,
    logical: &str,
    warnings: Vec<Diagnostic>,
    edit: &mut DiagEdit,
) -> Result<Option<bool>, Fault> {
    check_stem(logical, stem, node.id().as_str())?;
    check_node(&node).map_err(|f| {
        Fault::Store(StoreError::invalid(
            RecordKind::Node.logical(node.id()),
            f.rule,
            f.detail,
        ))
    })?;
    let Some((idx, mut rec)) = find_node(txn, node.id().as_str())? else {
        return Ok(None);
    };
    let mut bundle = read_bundle(txn, &rec)?;
    let old = from_text::<Node>(logical, &bundle.node)?;
    if shape(&old) != shape(&node) {
        return Ok(None);
    }
    let new_rev = rev::rev(&node);
    let changed = rec.rev != new_rev.as_str();
    bundle.rev = new_rev.to_string();
    bundle.node = encode(&node);
    rec.rev = new_rev.to_string();
    txn.put_node(idx, &mut rec, &bundle)?;
    edit.drop.push((logical.to_owned(), Rule::UnknownKey));
    edit.add.extend(warnings);
    marks_of(&node, &bundle, edit)?;
    Ok(Some(changed))
}

/// The `mark_target` diagnostics of a node, from the node and the amendments in its bundle.
fn marks_of(node: &Node, bundle: &Bundle, edit: &mut DiagEdit) -> Result<(), Fault> {
    let amendments = bundle
        .amendments
        .iter()
        .map(|(id, text)| from_text::<Amendment>(&RecordKind::Amendment.logical(id), text))
        .collect::<Result<Vec<_>, _>>()?;
    let file = RecordKind::Node.logical(node.id());
    edit.drop.push((file, Rule::MarkTarget));
    edit.add
        .extend(mark_diagnostics_of(node, &removed_items(amendments.iter())));
    Ok(())
}

fn refresh_comment(
    txn: &mut Txn,
    comment: Comment,
    stem: &str,
    logical: &str,
    warnings: Vec<Diagnostic>,
    edit: &mut DiagEdit,
) -> Result<Option<bool>, Fault> {
    check_stem(logical, stem, comment.id.as_str())?;
    edit.drop.push((logical.to_owned(), Rule::UnknownKey));
    edit.add.extend(warnings);
    if let Some((idx, mut rec)) = find_node(txn, comment.node_id.as_str())? {
        let mut bundle = read_bundle(txn, &rec)?;
        insert_sorted(
            &mut bundle.comments,
            comment.id.to_string(),
            encode(&comment),
        );
        txn.put_node(idx, &mut rec, &bundle)?;
    }
    Ok(Some(false))
}

fn refresh_amendment(
    txn: &mut Txn,
    amendment: Amendment,
    stem: &str,
    logical: &str,
    warnings: Vec<Diagnostic>,
    edit: &mut DiagEdit,
) -> Result<Option<bool>, Fault> {
    check_stem(logical, stem, amendment.id.as_str())?;
    edit.drop.push((logical.to_owned(), Rule::UnknownKey));
    edit.add.extend(warnings);
    let named: BTreeSet<&NodeId> = amendment.changes.iter().map(|c| &c.node_id).collect();
    for id in named {
        let Some((idx, mut rec)) = find_node(txn, id.as_str())? else {
            continue;
        };
        let mut bundle = read_bundle(txn, &rec)?;
        insert_sorted(
            &mut bundle.amendments,
            amendment.id.to_string(),
            encode(&amendment),
        );
        txn.put_node(idx, &mut rec, &bundle)?;
        let node = from_text::<Node>(&RecordKind::Node.logical(id), &bundle.node)?;
        marks_of(&node, &bundle, edit)?;
    }
    Ok(Some(false))
}

/// The files that differ from the snapshot, with no lock: the directories listed and each file's signature
/// compared with the one the snapshot holds, by the comparison every read path makes. A file that
/// is listed and not held, or held and not listed, differs.
fn sweep(
    img: &mut impl Image,
    fs: &dyn Fs,
    root: &Path,
) -> Result<BTreeSet<(RecordKind, String)>, Fault> {
    let mut listing: BTreeMap<(u8, String), (RecordKind, FileStat)> = BTreeMap::new();
    for kind in [RecordKind::Node, RecordKind::Comment, RecordKind::Amendment] {
        let (names, stats) = listed_files(fs, root, kind)?;
        for (name, stat) in names.into_iter().zip(stats) {
            listing.insert((kind_byte(kind), name), (kind, stat));
        }
    }
    let mut changed = BTreeSet::new();
    let mut check = |rec: FileRec| match listing.remove(&(kind_byte(rec.kind), rec.name.clone())) {
        Some((_, stat)) if kept(&rec.stat, rec.racy, &stat) => {}
        _ => {
            changed.insert((rec.kind, rec.name));
        }
    };
    let (base, n, extra, extra_n) = (
        img.meta().files_off,
        img.meta().files_n,
        img.meta().extra_off,
        img.meta().extra_n,
    );
    let mut i = 0;
    while i < n {
        let k = CHUNK.min(n - i);
        for b in img
            .read(base + i * big(FILE_REC), small(k) * FILE_REC)?
            .chunks(FILE_REC)
        {
            check(FileRec::decode(b).ok_or(Fault::Invalid("a file record is cut short"))?);
        }
        i += k;
    }
    if extra_n > 0 {
        for b in img.read(extra, small(extra_n) * FILE_REC)?.chunks(FILE_REC) {
            check(FileRec::decode(b).ok_or(Fault::Invalid("a file record is cut short"))?);
        }
    }
    // What is listed and was not held is new.
    changed.extend(
        listing
            .into_iter()
            .map(|((_, name), (kind, _))| (kind, name)),
    );
    Ok(changed)
}

/// The writer's step after a write: the files it wrote are brought into the snapshot, or the whole
/// snapshot is published when the change is of a shape only a store can publish. The lock is held.
/// The files are read through `std`, like the git stamp, so the calls a write counts through its `Fs`
/// stay the campaign's own.
///
/// # Errors
/// As [`publish_full`].
pub(crate) fn publish_written(
    store: &mut Store,
    files: &BTreeSet<(RecordKind, String)>,
) -> Result<(), StoreError> {
    let at_ms = unix_ms(SystemTime::now());
    let grace = store.options.snapshot_grace;
    let snap = Snap::create(&store.root).map_err(|e| io_error(".rdm/snapshot", &e))?;
    let mut pool = std::mem::take(&mut store.pool);
    let outcome = Txn::open(&snap, &mut pool, grace)
        .and_then(|txn| commit_outcome(txn, &crate::fs::RealFs, &store.root, files, None));
    store.pool = pool;
    match outcome {
        Ok(Outcome::Done | Outcome::Nothing) => Ok(()),
        Err(Fault::Store(e)) => Err(e),
        Ok(Outcome::NeedFull) | Err(_) => publish_full(store, at_ms),
    }
}

// ---------------------------------------------------------------------------------------------
// The reader

/// An answer, and whether it may lag the files: `stale` is set only when another process held the
/// writer lock for longer than the reader would wait for it to bring the snapshot up to the files
/// (the campaign's `lock_timeout`), and the reader answered from the snapshot as it was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer<T> {
    pub value: T,
    pub stale: bool,
}

/// What a call needs the snapshot to be fresh about.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    /// The files the answer was made from, checked by their signatures.
    Files,
    /// [`Scope::Files`], and a history file the answer lacks may exist: only a listing shows a new
    /// comment or amendment file, so a gap, an unarmed watcher or a moved git stamp is looked into
    /// as for the tree.
    History,
    /// The whole tree: a git operation or a gap in what the OS reported is looked into.
    Tree,
}

enum Mode {
    Snapshot(Box<Live>),
    Fallback(Box<CachedCampaign>),
}

/// How a reader opens a store of its own and takes the lock.
struct Config {
    fs: Arc<dyn Fs + Send + Sync>,
    lock_timeout: Duration,
    grace: Duration,
    durability: Durability,
}

/// Reads a campaign from its shared snapshot, with no store of its own.
///
/// Every call returns an owned value. A call about one node (`node`, `rev`, `amendments_of`,
/// `comments_of`) is exact: it compares the signature of each file it was made from with the one
/// the snapshot holds, and brings the snapshot up to a file that differs. A call about the tree
/// (`tree_rev`, `subtree_rev`, `children`, `diagnostics`) also looks into what the OS reported and
/// the git stamp, and after a gap or a moved stamp checks every file. Where the snapshot is
/// missing or unusable the reader answers from a store of its own, as
/// [`ReadPath::Notify`] would.
pub struct SnapshotReader {
    root: PathBuf,
    slug: Name,
    cfg: Config,
    mode: Mode,
    git: Option<GitStamp>,
    watch: Watch,
    /// Since when changes may have been missed: set by a gap, a moved git stamp, a republish that
    /// could not be made, or the opening of the reader (the time before its watcher was armed);
    /// cleared once every file was checked against the snapshot after it.
    unknown_since: Option<u64>,
    /// The last time this reader found the files equal to the snapshot, with no lock, and what it
    /// is known about the git stamp then. The snapshot is not changed by it.
    swept: Option<Swept>,
    /// Set while the reader answers from a store of its own after it failed to get back to the
    /// snapshot (unwritable, unpublishable, given up): the git stamp then. It tries again only when
    /// the watcher reports, a gap is raised or the git stamp moves, not on every call.
    parked: Option<[Option<FileStat>; 2]>,
    stats: ReaderStats,
    /// Why the snapshot was last given up for a store of the reader's own.
    why: Option<&'static str>,
}

impl SnapshotReader {
    /// Opens the campaign at `root`. With no usable snapshot the reader builds a store, publishes
    /// the whole snapshot from it and lets the store go; if it cannot publish it keeps the store.
    ///
    /// # Errors
    /// As [`CachedCampaign::open`], when a store has to be built.
    pub fn open(
        root: impl Into<PathBuf>,
        slug: &Name,
        options: Options,
    ) -> Result<Self, StoreError> {
        let root = root.into();
        let cfg = Config {
            fs: Arc::clone(&options.fs),
            lock_timeout: options.lock_timeout,
            grace: options.snapshot_grace,
            durability: options.durability,
        };
        // The watcher and the stamp are armed before the snapshot is read, so a change in between is
        // seen twice and never zero times.
        let armed = unix_ms(SystemTime::now());
        let watch = Watch::arm(&root);
        let git = GitStamp::find(&root);
        let (mode, built) = match Live::open(&root) {
            Ok(live) => (Mode::Snapshot(Box::new(live)), false),
            Err(_) => Self::obtain(&root, slug, &cfg)?,
        };
        let mut reader = Self {
            slug: slug.clone(),
            mode,
            root,
            cfg,
            git,
            watch,
            // The snapshot may predate this reader: what changed since it was swept, before the
            // watcher was armed, nothing will report.
            unknown_since: Some(armed),
            swept: None,
            parked: None,
            stats: ReaderStats::default(),
            why: None,
        };
        reader.stats.full_publishes += u64::from(built);
        reader.resume()?;
        Ok(reader)
    }

    /// A usable snapshot for an opener that found none (missing, of another layout or hash,
    /// unreadable): by the lock, so that one process builds it and the others, which hold no store
    /// while they wait, read what it published. The opener that gets the lock looks again before it
    /// builds. An opener waits in slices of the lock wait for as long as [`OPEN_WAITS`] of them:
    /// the lock has no staleness rule (the kernel releases it when its holder dies, so a held lock
    /// is a live process), and a build takes 4 to 440 s. One that cannot get a usable snapshot at
    /// all (the wait ran out, the lock cannot be taken, the snapshot cannot be written) answers from
    /// a store of its own, exact and a gigabyte at 16 000 x 10x. Returns whether this opener built.
    fn obtain(root: &Path, slug: &Name, cfg: &Config) -> Result<(Mode, bool), StoreError> {
        let own = |built| -> Result<(Mode, bool), StoreError> {
            let store = CachedCampaign::open(root, slug, Self::store_options(cfg))?;
            Ok((Mode::Fallback(Box::new(store)), built))
        };
        let give_up = Instant::now() + cfg.lock_timeout * OPEN_WAITS;
        loop {
            let began = unix_ms(SystemTime::now());
            match take_lock(root, cfg.lock_timeout, SystemTime::now()) {
                Ok(lock) => {
                    if let Ok(live) = Live::open(root) {
                        return Ok((Mode::Snapshot(Box::new(live)), false));
                    }
                    let mut store = CachedCampaign::open(root, slug, Self::store_options(cfg))?;
                    let published = store.publish_snapshot_held(began).is_ok();
                    drop(lock);
                    return match Live::open(root) {
                        Ok(live) if published => Ok((Mode::Snapshot(Box::new(live)), true)),
                        _ => Ok((Mode::Fallback(Box::new(store)), published)),
                    };
                }
                Err(StoreError::Locked { .. }) => {
                    if let Ok(live) = Live::open(root) {
                        return Ok((Mode::Snapshot(Box::new(live)), false));
                    }
                    if Instant::now() >= give_up {
                        return own(false);
                    }
                }
                Err(_) => return own(false),
            }
        }
    }

    fn store_options(cfg: &Config) -> Options {
        Options {
            durability: cfg.durability,
            lock_timeout: cfg.lock_timeout,
            fs: Arc::clone(&cfg.fs),
            read_path: ReadPath::Snapshot,
            snapshot_grace: cfg.grace,
            ..Options::default()
        }
    }

    /// Leaves the fallback for the snapshot if there is a valid one, or after publishing one.
    fn resume(&mut self) -> Result<(), StoreError> {
        let Mode::Fallback(store) = &mut self.mode else {
            return Ok(());
        };
        if Live::open(&self.root).is_err() && store.publish_snapshot().is_err() {
            self.park();
            return Ok(());
        }
        match Live::open(&self.root) {
            Ok(live) => {
                self.mode = Mode::Snapshot(Box::new(live));
                self.parked = None;
            }
            Err(_) => self.park(),
        }
        Ok(())
    }

    /// The reader stays on its own store until something changes ([`SnapshotReader::retry_due`]).
    fn park(&mut self) {
        self.parked = Some(self.git.as_ref().map_or([None, None], GitStamp::current));
    }

    /// Whether a parked reader should try the snapshot again: the watcher reported, a gap was
    /// raised (an unarmed watcher is one), or the git stamp moved. What it drained is not held, so
    /// it marks itself unknown, as a failed republish does.
    fn retry_due(&mut self) -> bool {
        let Some(parked) = self.parked else {
            return true;
        };
        let polled = self.watch.poll(&self.root);
        let git = self.git.as_ref().map_or([None, None], GitStamp::current);
        let moved = polled.lost || !polled.names.is_empty() || git != parked;
        if moved {
            self.mark_unknown();
        }
        moved
    }

    /// What this reader did so far.
    #[must_use]
    pub fn stats(&self) -> ReaderStats {
        let own = match &self.mode {
            Mode::Snapshot(l) => l.stats,
            Mode::Fallback(_) => ReaderStats::default(),
        };
        ReaderStats {
            stamp_retries: self.stats.stamp_retries + own.stamp_retries,
            checksum_failures: self.stats.checksum_failures + own.checksum_failures,
            ..self.stats
        }
    }

    /// Drops the watcher and makes arming it fail from now on: a reader that is told nothing by the
    /// OS, so that only the signatures of the files can show it a change.
    #[cfg(feature = "test-support")]
    pub fn refuse_watch(&mut self) {
        self.watch.refuse();
    }

    /// Why the reader last gave the snapshot up for a store of its own, if it did.
    #[must_use]
    pub fn fallback_reason(&self) -> Option<&'static str> {
        self.why
    }

    /// Whether the reader holds a store of its own instead of reading the snapshot.
    #[must_use]
    pub fn is_fallback(&self) -> bool {
        matches!(self.mode, Mode::Fallback(_))
    }

    /// The node `id`.
    ///
    /// # Errors
    /// A file that does not decode fails the call, naming it, as it fails a read of a store.
    pub fn node(&mut self, id: &NodeId) -> Result<Answer<Option<Node>>, StoreError> {
        self.ask(
            Scope::Files,
            |l| l.node(id),
            |s| s.campaign().get(id).cloned(),
        )
    }

    /// The `rev` of the node `id`.
    ///
    /// # Errors
    /// As [`SnapshotReader::node`].
    pub fn rev(&mut self, id: &NodeId) -> Result<Answer<Option<Rev>>, StoreError> {
        self.ask(Scope::Files, |l| l.rev(id), |s| s.rev(id).cloned())
    }

    /// The amendments that name the node `id`, by id; `None` for a node that is not there.
    ///
    /// # Errors
    /// As [`SnapshotReader::node`].
    pub fn amendments_of(
        &mut self,
        id: &NodeId,
    ) -> Result<Answer<Option<Vec<Amendment>>>, StoreError> {
        self.ask(
            Scope::History,
            |l| l.history::<Amendment>(id, RecordKind::Amendment, |b| b.amendments),
            |s| {
                s.campaign().get(id).map(|_| {
                    s.amendments()
                        .values()
                        .filter(|a| a.changes.iter().any(|c| &c.node_id == id))
                        .cloned()
                        .collect()
                })
            },
        )
    }

    /// The comments on the node `id`, by id; `None` for a node that is not there.
    ///
    /// # Errors
    /// As [`SnapshotReader::node`].
    pub fn comments_of(&mut self, id: &NodeId) -> Result<Answer<Option<Vec<Comment>>>, StoreError> {
        self.ask(
            Scope::History,
            |l| l.history::<Comment>(id, RecordKind::Comment, |b| b.comments),
            |s| {
                s.campaign().get(id).map(|_| {
                    s.comments()
                        .values()
                        .filter(|c| &c.node_id == id)
                        .cloned()
                        .collect()
                })
            },
        )
    }

    /// The children of the directory `id`, sorted by `(order, id)`; none for anything else.
    ///
    /// # Errors
    /// As [`SnapshotReader::node`].
    pub fn children(&mut self, id: &NodeId) -> Result<Answer<Vec<NodeId>>, StoreError> {
        self.ask(
            Scope::Tree,
            |l| {
                Ok(Fetched {
                    value: l.children(id)?,
                    files: Vec::new(),
                })
            },
            |s| s.campaign().children(id).to_vec(),
        )
    }

    /// The `SubtreeRev` of the node `id` and its descendants.
    ///
    /// # Errors
    /// As [`SnapshotReader::node`].
    pub fn subtree_rev(&mut self, id: &NodeId) -> Result<Answer<Option<SubtreeRev>>, StoreError> {
        self.ask(
            Scope::Tree,
            |l| {
                Ok(Fetched {
                    value: l.subtree_rev(id)?,
                    files: Vec::new(),
                })
            },
            |s| s.subtree_rev(id),
        )
    }

    /// The `tree_rev` of the nodes.
    ///
    /// # Errors
    /// As [`SnapshotReader::node`].
    pub fn tree_rev(&mut self) -> Result<Answer<TreeRev>, StoreError> {
        self.ask(
            Scope::Tree,
            |l| {
                Ok(Fetched {
                    value: TreeRev::new(l.meta.tree_rev.clone()),
                    files: Vec::new(),
                })
            },
            Store::tree_rev,
        )
    }

    /// Every warning of the files read and the damage between them, sorted as
    /// [`Store::diagnostics`] sorts them.
    ///
    /// # Errors
    /// As [`SnapshotReader::node`].
    pub fn diagnostics(&mut self) -> Result<Answer<Vec<Diagnostic>>, StoreError> {
        self.ask(
            Scope::Tree,
            |l| {
                Ok(Fetched {
                    value: read_diagnostics(l)?,
                    files: Vec::new(),
                })
            },
            Store::diagnostics,
        )
    }

    /// The one fork of the reader: the snapshot where it is usable, a store of the reader's own
    /// where it is not.
    fn ask<T>(
        &mut self,
        scope: Scope,
        snap: impl Fn(&mut Live) -> Result<Fetched<T>, Fault>,
        store: impl Fn(&Store) -> T,
    ) -> Result<Answer<T>, StoreError> {
        if self.is_fallback() && self.retry_due() {
            self.resume()?;
        }
        if !self.is_fallback() {
            match self.answer_from_snapshot(scope, &snap) {
                Ok(answer) => return Ok(answer),
                Err(Fault::Store(e)) => return Err(e),
                Err(Fault::Torn | Fault::Sum) => {
                    self.why = Some("a page or a bundle kept disagreeing with the table");
                    self.give_up_snapshot()?;
                }
                Err(Fault::Invalid(why)) => {
                    self.why = Some(why);
                    self.give_up_snapshot()?;
                }
            }
        }
        self.stats.fallbacks += 1;
        let Mode::Fallback(c) = &mut self.mode else {
            return Err(io_error(".rdm/snapshot", &io::Error::other("no reader")));
        };
        Ok(Answer {
            value: store(c.read()?),
            stale: false,
        })
    }

    fn give_up_snapshot(&mut self) -> Result<(), StoreError> {
        let own = match &self.mode {
            Mode::Snapshot(l) => l.stats,
            Mode::Fallback(_) => return Ok(()),
        };
        self.stats.stamp_retries += own.stamp_retries;
        self.stats.checksum_failures += own.checksum_failures;
        self.mode = Mode::Fallback(Box::new(CachedCampaign::open(
            &self.root,
            &self.slug,
            Self::store_options(&self.cfg),
        )?));
        self.park();
        Ok(())
    }

    fn live(&mut self) -> Result<&mut Live, Fault> {
        match &mut self.mode {
            Mode::Snapshot(l) => Ok(l),
            Mode::Fallback(_) => Err(Fault::Invalid("no snapshot")),
        }
    }

    fn answer_from_snapshot<T>(
        &mut self,
        scope: Scope,
        snap: &impl Fn(&mut Live) -> Result<Fetched<T>, Fault>,
    ) -> Result<Answer<T>, Fault> {
        let mut stale = false;
        // A republish and one more read; a second republish inside a call means the files are
        // changing under it faster than it can follow, and the answer is the newest it could make.
        for round in 0..2 {
            let fetched = self.live()?.attempt(snap)?;
            let began = Instant::now();
            let (looked, swept) = match self.check(scope, &fetched.files) {
                Ok(checked) => checked,
                Err(e) => {
                    // What was drained from the watcher is lost with the error.
                    self.mark_unknown();
                    return Err(e);
                }
            };
            if round == 0 {
                self.stats.calls += 1;
                self.stats.check_ns +=
                    u64::try_from(began.elapsed().as_nanos()).unwrap_or(u64::MAX);
            }
            if looked.files.is_empty() {
                self.note_swept(swept);
                return Ok(Answer {
                    value: fetched.value,
                    stale,
                });
            }
            let done = self.republish(&looked.files, swept);
            if !matches!(done, Ok(true)) {
                // What was drained from the watcher is not held for later: the next call about
                // the tree or the history looks at every file instead.
                self.mark_unknown();
            }
            if !done? {
                self.stats.stale_answers += 1;
                return Ok(Answer {
                    value: fetched.value,
                    stale: true,
                });
            }
            self.note_swept(swept);
            stale = false;
            if round == 1 {
                return Ok(Answer {
                    value: self.live()?.attempt(snap)?.value,
                    stale,
                });
            }
        }
        Err(Fault::Invalid("unreachable"))
    }

    /// What the call's scope and its own files say differ from the snapshot, and the sweep that
    /// found some of it, if one was due.
    fn check(
        &mut self,
        scope: Scope,
        files: &[(RecordKind, String)],
    ) -> Result<(Looked, Option<Swept>), Fault> {
        let mut looked = self.looked_into(scope)?;
        for (kind, name) in files {
            if self.differs(*kind, name)? {
                looked.files.insert((*kind, name.clone()));
            }
        }
        let swept = if looked.sweep {
            Some(self.sweep_unlocked(&mut looked.files)?)
        } else {
            None
        };
        Ok((looked, swept))
    }

    /// Changes may have been missed from now on: the next call about the tree or the history
    /// checks every file.
    fn mark_unknown(&mut self) {
        self.unknown_since.get_or_insert(unix_ms(SystemTime::now()));
    }

    /// Records a sweep that every file was brought up to, so the next call does not make it again.
    fn note_swept(&mut self, swept: Option<Swept>) {
        let newer = |s: &Swept| self.swept.is_none_or(|old| old.at_ms < s.at_ms);
        if let Some(s) = swept.filter(newer) {
            self.swept = Some(s);
        }
    }

    /// What the OS and the git stamp say: files to look at, and whether every file must be checked.
    fn looked_into(&mut self, scope: Scope) -> Result<Looked, Fault> {
        let polled = self.watch.poll(&self.root);
        if polled.lost {
            self.mark_unknown();
        }
        let mut files = BTreeSet::new();
        for (kind, name) in polled.names {
            match self.differs(kind, &name) {
                Ok(true) => {
                    files.insert((kind, name));
                }
                Ok(false) => {}
                Err(e) => {
                    self.mark_unknown();
                    return Err(e);
                }
            }
        }
        if scope != Scope::Files {
            let (mut swept, mut held) = {
                let live = self.live()?;
                (live.meta.swept_ms, live.meta.git)
            };
            if let Some(own) = self.swept.filter(|o| o.at_ms > swept) {
                (swept, held) = (own.at_ms, own.git);
            }
            if self.git.as_ref().is_some_and(|g| g.current() != held) {
                self.mark_unknown();
            }
            if let Some(since) = self.unknown_since {
                if swept > since {
                    self.unknown_since = None;
                } else {
                    return Ok(Looked { files, sweep: true });
                }
            }
        }
        Ok(Looked {
            files,
            sweep: false,
        })
    }

    /// Checks every file against the snapshot with no lock, and adds the ones that differ to
    /// `files`. Returns when it began and the git stamp then.
    ///
    /// A writer part-way through a change shows up as a difference, and a difference is looked at
    /// again under the lock by [`SnapshotReader::republish`], where the writer is not running.
    fn sweep_unlocked(
        &mut self,
        files: &mut BTreeSet<(RecordKind, String)>,
    ) -> Result<Swept, Fault> {
        let swept = Swept {
            at_ms: unix_ms(SystemTime::now()),
            git: self.git.as_ref().map_or([None, None], GitStamp::current),
        };
        let (fs, root) = (Arc::clone(&self.cfg.fs), self.root.clone());
        let listed = self.live()?.attempt_here(&|l| sweep(l, &*fs, &root))?;
        for (kind, name) in listed {
            if self.differs(kind, &name)? {
                files.insert((kind, name));
            }
        }
        Ok(swept)
    }

    /// Whether the file's signature, or failing that its bytes, differ from what the snapshot
    /// holds. A file in neither the snapshot nor the directory is no change. A signature that moved
    /// with the same bytes is a change only once the file is old enough to be kept: the republish
    /// that takes it only rewrites the record, which stops every later call reading the file.
    fn differs(&mut self, kind: RecordKind, name: &str) -> Result<bool, Fault> {
        let path = kind.dir_path(&self.root).join(name);
        let stat = match self.cfg.fs.stat(&path) {
            Ok(s) => Some(s),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(Fault::Store(io_error(&kind.logical_of_file(name), &e))),
        };
        let known = self.live()?.attempt_here(&|l| find_file(l, kind, name))?;
        let (stat, loc) = match (stat, known) {
            (None, None) => return Ok(false),
            (Some(stat), Some(loc)) => (stat, loc),
            (None, Some(_)) | (Some(_), None) => return Ok(true),
        };
        if kept(&loc.rec.stat, loc.rec.racy, &stat) {
            return Ok(false);
        }
        // A signature that moved is not yet a change: the bytes decide.
        match self.cfg.fs.read(&path) {
            Ok(bytes) if digest(&bytes) != loc.rec.digest => Ok(true),
            Ok(_) => Ok(!is_racy(stat.mtime, SystemTime::now())),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(true),
            Err(e) => Err(Fault::Store(io_error(&kind.logical_of_file(name), &e))),
        }
    }

    /// Takes the lock and brings the snapshot up to `files`, which are looked at again under it
    /// (another process may have done it while this one waited); a change of shape is published in
    /// full from a store built under the same lock, by this process alone. Returns whether it was
    /// done: `false` when the lock stayed with another process for the wait.
    fn republish(
        &mut self,
        files: &BTreeSet<(RecordKind, String)>,
        swept: Option<Swept>,
    ) -> Result<bool, Fault> {
        let wait = self.cfg.lock_timeout;
        let began = unix_ms(SystemTime::now());
        let lock = match take_lock(&self.root, wait, SystemTime::now()) {
            Ok(l) => l,
            Err(StoreError::Locked { .. }) => return Ok(false),
            Err(e) => return Err(Fault::Store(e)),
        };
        let (root, grace) = (self.root.clone(), self.cfg.grace);
        let fs = Arc::clone(&self.cfg.fs);
        let outcome = {
            let live = self.live()?;
            if !live.snap.writable {
                return Err(Fault::Invalid("the snapshot is read only"));
            }
            let done = Txn::open(&live.snap, &mut live.pool, grace)
                .and_then(|txn| commit_outcome(txn, &*fs, &root, files, swept));
            live.generation = 0;
            done
        };
        match outcome {
            Ok(Outcome::Done) => {
                self.stats.republishes += 1;
                Ok(true)
            }
            Ok(Outcome::Nothing) => Ok(true),
            Err(Fault::Store(e)) => Err(Fault::Store(e)),
            Ok(Outcome::NeedFull) | Err(_) => self.publish_in_full(&lock, began),
        }
    }

    /// A store is built, the whole snapshot published from it, and the store dropped, all under
    /// the lock the caller holds: the processes that need the same publish wait for this one.
    fn publish_in_full(&mut self, _held: &WriterLock, began: u64) -> Result<bool, Fault> {
        let mut store =
            CachedCampaign::open(&self.root, &self.slug, Self::store_options(&self.cfg))?;
        store.publish_snapshot_held(began)?;
        self.stats.full_publishes += 1;
        self.live()?.generation = 0;
        Ok(true)
    }
}

/// What the OS and the git stamp said: the files to look at, and whether every file must be
/// checked.
struct Looked {
    files: BTreeSet<(RecordKind, String)>,
    sweep: bool,
}

/// When the snapshot was last swept, in ms since the epoch, as it records it. For the guard that
/// it is the time the sweep began.
///
/// # Errors
/// `Io` if the snapshot cannot be read.
#[cfg(feature = "test-support")]
pub fn swept_ms_of(root: &Path) -> io::Result<u64> {
    Live::open(root)
        .map(|live| live.meta.swept_ms)
        .map_err(|_| io::Error::other("no readable snapshot"))
}

/// Overwrites the hash fingerprint of the snapshot with one a build with another hash would have
/// written. For the guard that such a snapshot is rebuilt, not read.
///
/// # Errors
/// `Io` if the snapshot cannot be written.
#[cfg(feature = "test-support")]
pub fn plant_foreign_hash(root: &Path) -> io::Result<()> {
    let snap = Snap::open(root)?;
    write_at(&snap.file, &(!fingerprint()).to_le_bytes(), FINGERPRINT_AT)
}

/// A torn write of the page that holds the bundle of node `id`, as a writer that died half-way
/// through rewriting it would leave it: a new stamp, and the first half of the bytes garbled. For
/// the torn-read guard.
///
/// # Errors
/// `Io` if the snapshot cannot be read or written, or holds no such node.
#[cfg(feature = "test-support")]
pub fn plant_torn_page(root: &Path, id: &NodeId) -> io::Result<()> {
    fn bad<T>(_: T) -> io::Error {
        io::Error::other("no such node in the snapshot")
    }
    let mut live = Live::open(root).map_err(bad)?;
    let (rec, _) = live.bundle(id).map_err(bad)?.ok_or_else(|| bad(()))?;
    let slot = live
        .table
        .get(small(rec.off / CAP))
        .copied()
        .ok_or_else(|| bad(()))?;
    let snap = Snap::open(root)?;
    write_at(
        &snap.file,
        &(slot.stamp + 1_000_000).to_le_bytes(),
        slot.phys * PAGE,
    )?;
    write_at(
        &snap.file,
        &vec![0xA5; small(CAP / 2)],
        slot.phys * PAGE + HEAD,
    )
}
