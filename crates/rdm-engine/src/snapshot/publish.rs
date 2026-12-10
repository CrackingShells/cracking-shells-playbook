//! Publishing the whole store, and bringing the snapshot up to named files without a store.

use super::format::*;
use super::txn::*;
use super::*;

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

pub(super) enum Outcome {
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
pub(super) struct Swept {
    pub(super) at_ms: u64,
    pub(super) git: [Option<FileStat>; 2],
}

/// The diagnostics a changed record file takes over from the old ones.
struct DiagEdit {
    /// `(file, rule)` pairs whose diagnostics are dropped before the new ones are added.
    drop: Vec<(String, Rule)>,
    add: Vec<Diagnostic>,
}

/// [`refresh_files`], and the commit of what it wrote.
pub(super) fn commit_outcome(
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
        if !kind.is_record_file(name) {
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
pub(super) fn sweep(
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
