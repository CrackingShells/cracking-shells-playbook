//! Publishing the whole store, and bringing the snapshot up to named files without a store.

use super::format::*;
use super::txn::*;
use super::*;

// ---------------------------------------------------------------------------------------------
// Publishing the whole store

/// Writes the whole snapshot from a store that equals the files: the first one of a campaign, a
/// republish after a change of shape, and a rebuild by a reader. It is written to `path`: the live
/// snapshot under the lock, or the side file of a rebuild. `at_ms` is when the store began to be brought up to the files: the snapshot says it was
/// swept then, not when it was finished.
///
/// # Errors
/// `Io` when the snapshot file cannot be written.
pub(crate) fn publish_full(store: &mut Store, at_ms: u64, path: &Path) -> Result<(), StoreError> {
    let git = store.entries.git_seen();
    let grace = store.options.snapshot_grace;
    let snap = Snap::create(path).map_err(|e| io_error(".rdm/snapshot", &e))?;
    let mut pool = std::mem::take(&mut store.pool);
    let done = write_full(&snap, &mut pool, grace, store, git, at_ms);
    pool.full += u64::from(done.is_ok());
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
        let Some(rev) = state.revisions.revs.get(node.id()) else {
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
                gone: false,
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
    // Room behind the records for the nodes created since: not written, so it costs no page until
    // a create reaches it.
    txn.meta.nodes_cap = txn.meta.nodes_n + store.options.snapshot_slack;
    let nodes: Vec<u8> = recs.iter().flat_map(NodeRec::encode).collect();
    txn.write(at, &nodes)?;
    txn.meta.heap_end = at + txn.meta.nodes_cap * big(NODE_REC);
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
    /// The change is of a shape only a full publish can take: a node created, deleted, moved or
    /// renamed by a reader (the writer patches those), a record file other than a node removed, a
    /// snapshot that needs compacting, or no room left for another node.
    NeedFull,
}

/// Who brings the snapshot up to the files: a reader, which holds no store and so cannot derive
/// the diagnostics a change of shape moves, or the writer, which does.
#[derive(Clone, Copy)]
pub(super) enum Source<'a> {
    Reader,
    Writer(&'a Store),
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
    source: Source,
) -> Result<Outcome, Fault> {
    match refresh_files(&mut txn, fs, root, files, swept, source)? {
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
    source: Source,
) -> Result<Outcome, Fault> {
    let mut edit = DiagEdit {
        drop: Vec::new(),
        add: Vec::new(),
    };
    let mut revs_changed = false;
    // A node created, deleted or moved: the cross-file diagnostics may have changed.
    let mut shaped = false;
    let (mut adds, mut removes) = (Vec::new(), BTreeSet::new());
    let mut spliced = false;
    let wanted: Vec<(RecordKind, &str)> = files
        .iter()
        .filter(|(kind, name)| kind.is_record_file(name))
        .map(|(kind, name)| (*kind, name.as_str()))
        .collect();
    let locs = {
        crate::span!(crate::span::IO, "snapshot.find_files");
        find_files(txn, &wanted)?
    };
    for ((kind, name), loc) in wanted.iter().zip(locs) {
        let (kind, name) = (*kind, *name);
        // Nodes come first in the set, and comments and amendments look their node up.
        if kind != RecordKind::Node && !spliced {
            if !txn.splice_nodes(&adds, &removes)? {
                return Ok(Outcome::NeedFull);
            }
            spliced = true;
        }
        let logical = kind.logical_of_file(name);
        let path = kind.dir_path(root).join(name);
        let read_at = SystemTime::now();
        let known = loc.as_ref().filter(|l| !l.rec.gone);
        let (stat, bytes) = match (fs.stat(&path), fs.read(&path)) {
            (Ok(s), Ok(b)) => (s, b),
            (Err(e), _) | (_, Err(e)) if e.kind() == io::ErrorKind::NotFound => {
                let Some(held) = known else {
                    continue;
                };
                let (Source::Writer(_), RecordKind::Node) = (source, kind) else {
                    return Ok(Outcome::NeedFull);
                };
                let id = RecordKind::id_of_file(name).unwrap_or(name);
                if let Some((_, rec)) = find_node(txn, id)? {
                    txn.meta.garbage += u64::from(rec.cap);
                    removes.insert(id.to_owned());
                }
                let gone = FileRec {
                    gone: true,
                    ..held.rec.clone()
                };
                txn.write(held.addr, &gone.encode())?;
                edit.drop.push((logical.clone(), Rule::UnknownKey));
                edit.drop.push((logical, Rule::MarkTarget));
                (revs_changed, shaped) = (true, true);
                continue;
            }
            (Err(e), _) | (_, Err(e)) => return Err(Fault::Store(io_error(&logical, &e))),
        };
        let sum = digest(&bytes);
        let racy = is_racy(stat.mtime, read_at);
        if let Some(held) = known {
            if held.rec.digest == sum {
                if !kept(&held.rec.stat, held.rec.racy, &stat) {
                    let rec = FileRec {
                        stat,
                        racy,
                        ..held.rec.clone()
                    };
                    txn.write(held.addr, &rec.encode())?;
                }
                continue;
            }
            if kind != RecordKind::Node {
                return Ok(Outcome::NeedFull);
            }
        } else if kind == RecordKind::Node && matches!(source, Source::Reader) {
            return Ok(Outcome::NeedFull);
        }
        let stem = RecordKind::id_of_file(name).unwrap_or(name);
        let rec = FileRec {
            kind,
            name: name.to_owned(),
            stat,
            racy,
            gone: false,
            digest: sum,
        };
        let refreshed = match (kind, source) {
            (RecordKind::Node, Source::Writer(store)) if known.is_none() => {
                let d = decode::<Node>(&logical, &bytes)?;
                let made = (stem, logical.as_str(), d.diagnostics);
                create_node(txn, store, d.value, made, &mut adds, &mut edit)?
            }
            (RecordKind::Node, _) => {
                let d = decode::<Node>(&logical, &bytes)?;
                let store = match source {
                    Source::Writer(store) => Some(store),
                    Source::Reader => None,
                };
                refresh_node(
                    txn,
                    d.value,
                    stem,
                    &logical,
                    d.diagnostics,
                    &mut edit,
                    store,
                )?
            }
            (RecordKind::Comment, _) => {
                let d = decode::<Comment>(&logical, &bytes)?;
                refresh_comment(txn, d.value, stem, &logical, d.diagnostics, &mut edit)?
            }
            (RecordKind::Amendment, _) => {
                let d = decode::<Amendment>(&logical, &bytes)?;
                let store = match source {
                    Source::Writer(store) => Some(store),
                    Source::Reader => None,
                };
                refresh_amendment(
                    txn,
                    d.value,
                    stem,
                    &logical,
                    d.diagnostics,
                    &mut edit,
                    store,
                )?
            }
        };
        let Some((changed_rev, reshaped)) = refreshed else {
            return Ok(Outcome::NeedFull);
        };
        revs_changed |= changed_rev;
        shaped |= reshaped;
        match &loc {
            Some(at) => txn.write(at.addr, &rec.encode())?,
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
    if !spliced && !txn.splice_nodes(&adds, &removes)? {
        return Ok(Outcome::NeedFull);
    }
    if txn.writes == 0 {
        return Ok(Outcome::Nothing);
    }
    // A change of shape moves the cross-file diagnostics, which only the writer can say: its
    // campaign holds them already. Every other diagnostic is of one file (its unknown keys, its
    // marks), and the files of the plan replace theirs.
    let cross_file = match source {
        Source::Writer(store) if shaped => {
            Some(store.campaign().diagnostics().cloned().collect::<Vec<_>>())
        }
        _ => None,
    };
    if cross_file.is_some() || !edit.drop.is_empty() || !edit.add.is_empty() {
        crate::span!(crate::span::COMPUTE, "snapshot.diagnostics_edit");
        let mut list = read_diagnostics(txn)?;
        let before = list.clone();
        if let Some(campaign) = cross_file {
            list.retain(|d| matches!(d.rule, Rule::UnknownKey | Rule::MarkTarget));
            list.extend(campaign);
        }
        list.retain(|d| !edit.drop.iter().any(|(f, r)| *f == d.file && *r == d.rule));
        // A node and an amendment of one plan each add the node's marks: once is enough.
        let mut added = edit.add;
        added.sort();
        added.dedup();
        list.extend(added);
        list.sort();
        if list != before {
            txn.put_diagnostics(&list)?;
        }
    }
    if revs_changed {
        txn.meta.tree_rev = match source {
            Source::Writer(store) => store.tree_rev().to_string(),
            Source::Reader => {
                crate::span!(crate::span::COMPUTE, "snapshot.tree_rev");
                let mut revs: BTreeMap<NodeId, Rev> = BTreeMap::new();
                scan_nodes(txn, |r| {
                    let id =
                        NodeId::parse(&r.id).map_err(|_| Fault::Invalid("a node id is garbled"))?;
                    revs.insert(id, Rev::new(r.rev));
                    Ok(())
                })?;
                rev::tree_rev(&revs).to_string()
            }
        };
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

/// A node file the snapshot does not hold: its bundle is appended to the heap and its record
/// queued in `adds` for the one splice. The comments and amendments that already name the id (a
/// node created again after a delete) come from the store. `None` when the snapshot holds the id
/// already, which only a full publish can reconcile.
fn create_node(
    txn: &mut Txn,
    store: &Store,
    node: Node,
    (stem, logical, warnings): (&str, &str, Vec<Diagnostic>),
    adds: &mut Vec<NodeRec>,
    edit: &mut DiagEdit,
) -> Result<Option<(bool, bool)>, Fault> {
    check_node_file(&node, stem, logical)?;
    if find_node(txn, node.id().as_str())?.is_some() {
        return Ok(None);
    }
    let id = node.id();
    let new_rev = rev::rev(&node);
    let mut bundle = Bundle {
        rev: new_rev.to_string(),
        node: encode(&node),
        ..Bundle::default()
    };
    for referrer in store.referrers(id) {
        match &referrer.from {
            RecordRef::Comment(c) => {
                if let Some(c) = store.comments().get(c).filter(|c| c.node_id == *id) {
                    insert_sorted(&mut bundle.comments, c.id.to_string(), encode(c));
                }
            }
            RecordRef::Amendment(a) => {
                let named = |a: &&Amendment| a.changes.iter().any(|c| c.node_id == *id);
                if let Some(a) = store.amendments().get(a).filter(named) {
                    insert_sorted(&mut bundle.amendments, a.id.to_string(), encode(a));
                }
            }
            RecordRef::Node(_) => {}
        }
    }
    let bytes = bundle.encode();
    let (off, cap) = txn.append(&bytes)?;
    let mut rec = node_rec(&node, &new_rev);
    rec.off = off;
    rec.cap = cap;
    rec.len = u32::try_from(bytes.len()).map_err(|_| Fault::Invalid("a bundle is too large"))?;
    adds.push(rec);
    file_diagnostics(&node, &bundle, logical, warnings, edit, Some(store))?;
    Ok(Some((true, true)))
}

/// `Some((rev changed, shape changed))`, or `None` when only a full publish can take the change:
/// a change of shape (parent, name, order, kind, references) is patched into the record by the
/// writer, which then replaces the cross-file diagnostics with those of its campaign.
fn refresh_node(
    txn: &mut Txn,
    node: Node,
    stem: &str,
    logical: &str,
    warnings: Vec<Diagnostic>,
    edit: &mut DiagEdit,
    store: Option<&Store>,
) -> Result<Option<(bool, bool)>, Fault> {
    let writer = store.is_some();
    check_node_file(&node, stem, logical)?;
    let Some((idx, mut rec)) = find_node(txn, node.id().as_str())? else {
        return Ok(None);
    };
    let mut bundle = read_bundle(txn, &rec)?;
    let old = from_text::<Node>(logical, &bundle.node)?;
    let reshaped = shape(&old) != shape(&node);
    if reshaped && !writer {
        return Ok(None);
    }
    let new_rev = rev::rev(&node);
    let changed = rec.rev != new_rev.as_str();
    bundle.rev = new_rev.to_string();
    bundle.node = encode(&node);
    let fresh = node_rec(&node, &new_rev);
    (rec.parent, rec.order, rec.is_dir, rec.rev) =
        (fresh.parent, fresh.order, fresh.is_dir, fresh.rev);
    txn.put_node(idx, &mut rec, &bundle)?;
    file_diagnostics(&node, &bundle, logical, warnings, edit, store)?;
    Ok(Some((changed, reshaped)))
}

/// The refusals of a node file: not named after its id, or not a node the store would write.
fn check_node_file(node: &Node, stem: &str, logical: &str) -> Result<(), Fault> {
    check_stem(logical, stem, node.id().as_str())?;
    check_node(node).map_err(|f| {
        Fault::Store(StoreError::invalid(
            RecordKind::Node.logical(node.id()),
            f.rule,
            f.detail,
        ))
    })
}

/// The diagnostics of one node file that the new ones replace: its `unknown_key` warnings and its
/// `mark_target`s.
fn file_diagnostics(
    node: &Node,
    bundle: &Bundle,
    logical: &str,
    warnings: Vec<Diagnostic>,
    edit: &mut DiagEdit,
    store: Option<&Store>,
) -> Result<(), Fault> {
    edit.drop.push((logical.to_owned(), Rule::UnknownKey));
    edit.add.extend(warnings);
    marks_of(node, bundle, edit, store)
}

/// The `mark_target` diagnostics of a node. The writer reads them from the marks its state keeps
/// ([`Store::node_marks`]); a reader holds no state and derives them, by the same function, from
/// the node and the amendments in its bundle.
fn marks_of(
    node: &Node,
    bundle: &Bundle,
    edit: &mut DiagEdit,
    store: Option<&Store>,
) -> Result<(), Fault> {
    let file = RecordKind::Node.logical(node.id());
    edit.drop.push((file.clone(), Rule::MarkTarget));
    if let Some(store) = store {
        edit.add.extend(store.node_marks(node.id()).iter().cloned());
        return Ok(());
    }
    let amendments = bundle
        .amendments
        .iter()
        .map(|(id, text)| from_text::<Amendment>(&RecordKind::Amendment.logical(id), text))
        .collect::<Result<Vec<_>, _>>()?;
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
) -> Result<Option<(bool, bool)>, Fault> {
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
    Ok(Some((false, false)))
}

fn refresh_amendment(
    txn: &mut Txn,
    amendment: Amendment,
    stem: &str,
    logical: &str,
    warnings: Vec<Diagnostic>,
    edit: &mut DiagEdit,
    store: Option<&Store>,
) -> Result<Option<(bool, bool)>, Fault> {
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
        marks_of(&node, &bundle, edit, store)?;
    }
    Ok(Some((false, false)))
}

/// The files that differ from the snapshot, with no lock: the directories listed and each file's signature
/// compared with the one the snapshot holds, by the comparison every read path makes. A file that
/// is listed and not held (or gone), or held and not listed, differs.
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
        Some((_, stat)) if !rec.gone && kept(&rec.stat, rec.racy, &stat) => {}
        None if rec.gone => {}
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
    let snap = Snap::create(&layout::snapshot_path(&store.root))
        .map_err(|e| io_error(".rdm/snapshot", &e))?;
    let mut pool = std::mem::take(&mut store.pool);
    let outcome = Txn::open(&snap, &mut pool, grace).and_then(|txn| {
        let source = Source::Writer(&*store);
        commit_outcome(txn, &crate::fs::RealFs, &store.root, files, None, source)
    });
    pool.light += u64::from(matches!(outcome, Ok(Outcome::Done)));
    store.pool = pool;
    match outcome {
        Ok(Outcome::Done | Outcome::Nothing) => Ok(()),
        Err(Fault::Store(e)) => Err(e),
        Ok(Outcome::NeedFull) | Err(_) => {
            publish_full(store, at_ms, &layout::snapshot_path(&store.root))
        }
    }
}
