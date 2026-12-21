//! The write cells (P2): create, replace, move, comment, delete of a subtree of 10 and a batch of
//! 10, each at the `Process` and `Fsync` tiers; and the cells the write-path battery adds at the
//! `Process` tier: a directory of `FANOUT` nodes moved and renamed (C1, the subtree term), batches of
//! 1, 10 and 100 (C2a, the k sweep), and a batch of 10 refused or run dry (C2b, the cost of a write
//! that writes nothing).
//!
//! One handle writes to the run copy, through `CachedCampaign` and the nodes and header a real
//! producer writes (the generator's own builders). Every write is one call of the store; the
//! iteration is that call, and its time is the refresh, the checks, the plan and the publish.
//!
//! **The calls of one write**, derived from `write.rs` and `publish.rs` and held to the counts of
//! a real write by the signature test, are the same at both tiers (a sync is a call whatever its
//! tier does): the lock bypasses `Fs`; then `.rdm/.gitignore` is read, `.rdm/tmp` and
//! `.rdm/intent` are listed, the three record directories are listed and every file is statted;
//! each touched node file is statted and read (one that does not exist yet is only statted); each
//! effect is published (`put`, `create` or `del`); an intent record brackets two effects or more;
//! and each file written is statted once for the write-through.

use std::hint::black_box;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use rdm_engine::cache::CachedCampaign;
use rdm_engine::ids::{OsRng, mint_id};
use rdm_engine::store::Options;
use rdm_schema::error::{Rule, StoreError};
use rdm_schema::ids::{Name, NodeId, Rev, SubtreeRev};
use rdm_schema::ops::{
    BatchOp, CommentOp, CreateOp, DeleteOp, Op, OpResult, RelocateOp, ReplaceOp, Request,
};
use rdm_schema::stored::Node;

use super::{Action, Calls, PathDef, Shape, State, no_step, read, store_error, wrong_state};
use crate::countingfs::CountingFs;
use crate::generator::{FANOUT, SLUG, dir_node, leaf_node, producer_header};

/// The kinds of write of P2 and of the write-path battery.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Create,
    /// A create whose store reads a clock past the newest ULID of the master's history: every id
    /// it mints sorts after all of them, the end of the sorted tables.
    CreateTail,
    /// A create whose store reads a clock at the middle of the master's ULID range: every id it
    /// mints sorts into the middle of the sorted tables, where a sorted array shifts half its rows.
    CreateSkew,
    Replace,
    Move,
    Comment,
    Delete,
    Batch,
    /// A batch of 1 replace.
    Batch1,
    /// A batch of 100 replaces.
    Batch100,
    /// A directory holding a subtree of `FANOUT` nodes moves to another parent.
    MoveDir,
    /// The same directory is renamed.
    RenameDir,
    /// A batch of 10 whose last op breaks a structural rule: refused, nothing written.
    Refused,
    /// A batch of 10 run with `dry_run`: planned, nothing written.
    DryRun,
}

impl Kind {
    /// Where the clock of the store that writes is set, among the ULIDs of the history it holds
    /// (`None`: the wall clock, which today lies inside the range the masters were generated over).
    const fn clock(self) -> Option<ClockAt> {
        match self {
            Self::CreateTail => Some(ClockAt::Tail),
            Self::CreateSkew => Some(ClockAt::Skew),
            _ => None,
        }
    }

    /// Replaces in the batch of a kind; 0 for a kind that is no batch.
    const fn batch_size(self) -> usize {
        match self {
            Self::Batch | Self::Refused | Self::DryRun => TEN,
            Self::Batch1 => 1,
            Self::Batch100 => 100,
            _ => 0,
        }
    }
}

/// Where a cell's clock stands in the range of the ULIDs the master's history holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ClockAt {
    /// A day past the newest.
    Tail,
    /// Half way between the oldest and the newest.
    Skew,
}

const ULID_ALPHABET: &str = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// The millisecond clock of a ULID: its first ten characters. `None` for a name that is not one.
fn ulid_ms(stem: &str) -> Option<u64> {
    if stem.len() != 26 {
        return None;
    }
    stem.chars().take(10).try_fold(0_u64, |acc, c| {
        let digit = u64::try_from(ULID_ALPHABET.find(c)?).ok()?;
        Some((acc << 5) | digit)
    })
}

/// The oldest and the newest ULID instants (in ms) among the comments and amendments of the
/// campaign at `dir`; `None` for a campaign with no history.
fn history_range(dir: &Path) -> Option<(u64, u64)> {
    let mut range: Option<(u64, u64)> = None;
    for sub in ["_amendments", "_comments"] {
        let Ok(entries) = std::fs::read_dir(dir.join(sub)) else {
            continue;
        };
        for e in entries.flatten() {
            let name = e.file_name();
            let stem = name.to_str().and_then(|n| n.strip_suffix(".json"));
            if let Some(ms) = stem.and_then(ulid_ms) {
                range = Some(range.map_or((ms, ms), |(lo, hi)| (lo.min(ms), hi.max(ms))));
            }
        }
    }
    range
}

/// A store clock that reads `at` in the history's range when it is made, and goes on from there
/// at the pace of the wall clock.
fn clock_at(dir: &Path, at: ClockAt) -> io::Result<Box<dyn Fn() -> SystemTime + Send + Sync>> {
    let (lo, hi) = history_range(dir)
        .ok_or_else(|| io::Error::other("the campaign has no history to set a clock in"))?;
    let start = match at {
        ClockAt::Tail => hi + 86_400_000,
        ClockAt::Skew => lo + (hi - lo) / 2,
    };
    let origin = std::time::Instant::now();
    Ok(Box::new(move || {
        SystemTime::UNIX_EPOCH + Duration::from_millis(start) + origin.elapsed()
    }))
}

/// Leaves a batch replaces, and nodes of a deleted subtree: the "10" of the cell names.
const TEN: usize = 10;

/// State of a write cell: the handle that writes, and what its kind writes to.
pub struct Write {
    handle: CachedCampaign,
    kind: Kind,
    /// The campaign the handle is on.
    dir: PathBuf,
    /// Counts the writes made, for the retry key and the names each one needs.
    writes: u64,
    /// The directory every created node and every subtree lives under.
    scratch: NodeId,
    /// The leaf a replace or a move edits, a comment is left on, with its current `rev`.
    target: Option<(Node, Rev)>,
    /// The leaves a batch replaces, with their current `rev`.
    leaves: Vec<(Node, Rev)>,
    /// The directory of `FANOUT` nodes a move or a rename acts on, with its current `rev`, and the two
    /// parents a move alternates between.
    moved: Option<(NodeId, Rev)>,
    parents: [NodeId; 2],
    /// The subtrees of 10 nodes made ready for the deletes, and the next one to delete.
    subtrees: Vec<(NodeId, SubtreeRev)>,
    next: usize,
    /// The counted file system of the handle: the journal of what `prepare` wrote.
    fs: Arc<CountingFs>,
}

/// How far into the past `prepare` stamps the files it wrote: older than the cache's racily-clean
/// window (2 s) with room to spare, so the handle settles at once instead of waiting the window out.
const BACKDATE: Duration = Duration::from_secs(10);

/// Stamp every record file the journal says this cell's `prepare` wrote with a time [`BACKDATE`] in
/// the past, journaling each stamp, and settle the handle: the reads that follow make the cache take
/// the new mtimes, and none is made after. If a file still reads again, the window is waited out as
/// before. A write cell measures a writer's steady state: the iterations write fresh files, which
/// are racy as they are written; only the state `prepare` leaves is aged, as 2 s of waiting would.
///
/// The first read after the stamps is a verified one: on macOS a write refreshes by the per-node
/// check of the files, and a read of the handle sees the stamps only when FSEvents reports them, so
/// a quiet read would end the settle before the handle holds the new mtimes and the first write
/// would read the files again.
fn settle_aged(write: &mut Write) -> io::Result<()> {
    backdate(write, 0)?;
    write.handle.read_verified().map_err(store_error)?;
    if read::settle_now(&mut write.handle, &write.fs)? {
        Ok(())
    } else {
        read::settle(&mut write.handle, &write.fs)
    }
}

/// Stamp the record files the journal holds from entry `from` on into the past, journaling each stamp.
fn backdate(write: &Write, from: usize) -> io::Result<()> {
    let past = SystemTime::now() - BACKDATE;
    let rdm = write.dir.join(".rdm");
    let mut seen = std::collections::BTreeSet::new();
    for path in write.fs.journal_paths().into_iter().skip(from) {
        if !path.starts_with(&write.dir) || path.starts_with(&rdm) || !seen.insert(path.clone()) {
            continue;
        }
        if std::fs::metadata(&path).is_ok_and(|m| m.is_file()) {
            write.fs.touch(&path);
            std::fs::File::options()
                .write(true)
                .open(&path)
                .and_then(|f| f.set_modified(past))?;
        }
    }
    Ok(())
}

/// Give the handle of a write cell back to the session, at its tier.
pub(super) fn give_back(def: &PathDef, write: Write) {
    // A store whose clock the cell set is not the session's: the next cell opens its own.
    if write.kind.clock().is_some() {
        return;
    }
    super::give_shared(&write.dir, def.durability.unwrap_or_default(), write.handle);
}

impl Write {
    /// The retry key of the next write: unique in the run copy, which the generator's keys
    /// (`gen-...`) are not.
    fn op_id(&mut self, what: &str) -> String {
        self.writes += 1;
        format!("bench-{what}-{}", self.writes)
    }
}

/// A node id no other node has, with overwhelming probability: a collision would fail the write
/// as a `duplicate_id`, never pass silently.
fn fresh_id() -> io::Result<NodeId> {
    mint_id(&mut OsRng, |_: &NodeId| false).map_err(io::Error::other)
}

/// Replace the `goal` of a node with text that has never been its goal.
fn edit(node: &mut Node, text: String) {
    match node {
        Node::Directory(d) => d.goal = text,
        Node::Leaf(l) => l.goal = text,
    }
}

fn prepare(
    kind: Kind,
    def: &PathDef,
    dir: &Path,
    fs: &Arc<CountingFs>,
    iterations: u32,
) -> io::Result<(State, Shape)> {
    let tier = def.durability.unwrap_or_default();
    let mut handle = match kind.clock() {
        None => read::settled_handle(dir, fs, tier)?,
        Some(at) => {
            let slug = Name::parse(SLUG).map_err(io::Error::other)?;
            let options = Options {
                clock: clock_at(dir, at)?,
                ..super::options(fs, tier)
            };
            let mut handle = CachedCampaign::open(dir, &slug, options).map_err(store_error)?;
            super::delivered(&mut handle, dir)?;
            read::settle(&mut handle, fs)?;
            handle
        }
    };
    let (root, leaves) = {
        let store = handle.read().map_err(store_error)?;
        let campaign = store.campaign();
        let root = campaign
            .root()
            .cloned()
            .ok_or_else(|| io::Error::other("the campaign has no root"))?;
        let want = kind.batch_size().max(TEN);
        let leaves: Vec<(Node, Rev)> = campaign
            .nodes()
            .filter(|n| matches!(n, Node::Leaf(_)))
            .filter_map(|n| Some((n.clone(), store.rev(n.id())?.clone())))
            .take(want)
            .collect();
        (root, leaves)
    };
    if leaves.len() < kind.batch_size().max(TEN) {
        return Err(io::Error::other(format!(
            "the campaign has fewer than {} leaves",
            kind.batch_size().max(TEN)
        )));
    }
    let mut write = Write {
        handle,
        kind,
        dir: dir.to_path_buf(),
        writes: 0,
        scratch: fresh_id()?,
        target: leaves.first().cloned(),
        leaves: if kind.batch_size() > 0 {
            leaves.into_iter().take(kind.batch_size()).collect()
        } else {
            Vec::new()
        },
        moved: None,
        parents: [fresh_id()?, fresh_id()?],
        subtrees: Vec::new(),
        next: 0,
        fs: Arc::clone(fs),
    };
    // The first write also makes `.rdm/`, its `.gitignore` and the scratch directory every create
    // and delete works under; it is not a measured one.
    let op = write.op_id("scratch");
    let scratch = dir_node(write.scratch.clone(), "bench-scratch", Some(&root));
    write
        .handle
        .create(Request {
            header: producer_header(&op, Some("scratch")),
            op: CreateOp {
                node: scratch,
                position: None,
            },
        })
        .map_err(store_error)?;
    let mut roots = Vec::new();
    if matches!(kind, Kind::MoveDir | Kind::RenameDir) {
        // The two parents the directory moves between, and the directory itself, FANOUT nodes in all.
        for (n, id) in write.parents.clone().into_iter().enumerate() {
            let op = write.op_id("parent");
            let parent = dir_node(id, &format!("bench-parent-{n}"), Some(&write.scratch));
            write
                .handle
                .create(Request {
                    header: producer_header(&op, Some("parent")),
                    op: CreateOp {
                        node: parent,
                        position: None,
                    },
                })
                .map_err(store_error)?;
        }
        roots.push(subtree(&mut write, 0, FANOUT)?);
    }
    if kind == Kind::Delete {
        // One subtree for each iteration the run will make, the tuned count and not the row's.
        for i in 0..iterations {
            roots.push(subtree(&mut write, i, TEN)?);
        }
    }
    settle_aged(&mut write)?;
    if kind == Kind::Delete {
        take_subtree_revs(&mut write, roots)?;
    } else if let Some(id) = roots.pop() {
        let rev = write
            .handle
            .read()
            .map_err(store_error)?
            .rev(&id)
            .cloned()
            .ok_or_else(|| io::Error::other("the directory to move has no revision"))?;
        write.moved = Some((id, rev));
    }
    Ok((State::Write(Box::new(write)), read::shape_of(dir)?))
}

/// The revision of each new subtree, read once the batches that made them have settled.
fn take_subtree_revs(write: &mut Write, roots: Vec<NodeId>) -> io::Result<()> {
    if roots.is_empty() {
        return Ok(());
    }
    let store = write.handle.read().map_err(store_error)?;
    let revs: Vec<(NodeId, SubtreeRev)> = roots
        .into_iter()
        .filter_map(|id| Some((id.clone(), store.subtree_rev(&id)?)))
        .collect();
    write.subtrees.extend(revs);
    Ok(())
}

/// Make the subtrees a delete cell needs once the run knows its count: `total` iterations in all,
/// warm-up included, of which one was made on the subtree `prepare` built. Untimed.
///
/// # Errors
///
/// The store's error.
pub(super) fn extend(state: &mut State, total: u32) -> io::Result<()> {
    let State::Write(write) = state else {
        return Ok(());
    };
    let have = u32::try_from(write.subtrees.len()).map_err(io::Error::other)?;
    if write.kind != Kind::Delete || total <= have {
        return Ok(());
    }
    // Only what this call writes is aged. The first iteration's delete was written a moment ago, and
    // the iterations after it re-read it while it is inside the racily-clean window, as a real run
    // does: backdating it would hide that read.
    let mark = write.fs.journal_paths().len();
    let mut roots = Vec::new();
    for i in have..total {
        roots.push(subtree(write, i, TEN)?);
    }
    backdate(write, mark)?;
    // A verified read and one more take the new mtimes into the cache (see `settle_aged`); the file
    // of the first iteration is racy and is read again each time, so there is no read-free read to
    // wait for. Untimed, uncounted.
    write.handle.read_verified().map_err(store_error)?;
    write.handle.read().map_err(store_error)?;
    take_subtree_revs(write, roots)
}

/// Create one directory of `size` nodes: itself and `size - 1` leaves, in one batch. Returns its id.
fn subtree(write: &mut Write, i: u32, size: usize) -> io::Result<NodeId> {
    let root = fresh_id()?;
    let name = |what: &str, n: usize| format!("{what}-{i}-{n}");
    let mut ops = vec![Op::Create(CreateOp {
        node: dir_node(root.clone(), &name("sub", 0), Some(&write.scratch)),
        position: None,
    })];
    for n in 1..size {
        ops.push(Op::Create(CreateOp {
            node: leaf_node(fresh_id()?, &name("leaf", n), &root),
            position: None,
        }));
    }
    let op = write.op_id("subtree");
    write
        .handle
        .batch(Request {
            header: producer_header(&op, Some("subtree")),
            op: BatchOp {
                expected_tree_rev: None,
                ops,
                dry_run: false,
            },
        })
        .map_err(store_error)?;
    Ok(root)
}

macro_rules! prepare_kind {
    ($name:ident, $kind:expr) => {
        fn $name(
            def: &PathDef,
            dir: &Path,
            fs: &Arc<CountingFs>,
            iterations: u32,
        ) -> io::Result<(State, Shape)> {
            prepare($kind, def, dir, fs, iterations)
        }
    };
}
prepare_kind!(prepare_create, Kind::Create);
prepare_kind!(prepare_create_tail, Kind::CreateTail);
prepare_kind!(prepare_create_skew, Kind::CreateSkew);
prepare_kind!(prepare_replace, Kind::Replace);
prepare_kind!(prepare_move, Kind::Move);
prepare_kind!(prepare_comment, Kind::Comment);
prepare_kind!(prepare_delete, Kind::Delete);
prepare_kind!(prepare_batch, Kind::Batch);
prepare_kind!(prepare_batch_1, Kind::Batch1);
prepare_kind!(prepare_batch_100, Kind::Batch100);
prepare_kind!(prepare_move_dir, Kind::MoveDir);
prepare_kind!(prepare_rename_dir, Kind::RenameDir);
prepare_kind!(prepare_refused, Kind::Refused);
prepare_kind!(prepare_dry_run, Kind::DryRun);

fn create(_: &PathDef, state: &mut State) -> io::Result<()> {
    let State::Write(w) = state else {
        return Err(wrong_state("write create"));
    };
    let op = w.op_id("create");
    let node = leaf_node(fresh_id()?, &format!("created-{}", w.writes), &w.scratch);
    let receipt = w
        .handle
        .create(Request {
            header: producer_header(&op, Some("create")),
            op: CreateOp {
                node,
                position: None,
            },
        })
        .map_err(store_error)?;
    black_box(receipt);
    Ok(())
}

fn replace(_: &PathDef, state: &mut State) -> io::Result<()> {
    let State::Write(w) = state else {
        return Err(wrong_state("write replace"));
    };
    let op = w.op_id("replace");
    let n = w.writes;
    let (node, rev) = w
        .target
        .as_mut()
        .ok_or_else(|| io::Error::other("no leaf to replace"))?;
    edit(node, format!("goal of write {n}"));
    let receipt = w
        .handle
        .replace(Request {
            header: producer_header(&op, Some("replace")),
            op: ReplaceOp {
                expected_rev: Some(rev.clone()),
                node: node.clone(),
            },
        })
        .map_err(store_error)?;
    rev.clone_from(&receipt.result.rev);
    black_box(receipt);
    Ok(())
}

fn move_node(_: &PathDef, state: &mut State) -> io::Result<()> {
    let State::Write(w) = state else {
        return Err(wrong_state("write move"));
    };
    let op = w.op_id("move");
    let name = Name::parse(&format!("moved-{}", w.writes)).map_err(io::Error::other)?;
    let (node, rev) = w
        .target
        .as_mut()
        .ok_or_else(|| io::Error::other("no leaf to move"))?;
    let receipt = w
        .handle
        .move_node(Request {
            header: producer_header(&op, Some("move")),
            op: RelocateOp {
                id: node.id().clone(),
                expected_rev: Some(rev.clone()),
                parent_id: None,
                name: Some(name),
                position: None,
            },
        })
        .map_err(store_error)?;
    rev.clone_from(&receipt.result.rev);
    black_box(receipt);
    Ok(())
}

fn comment(_: &PathDef, state: &mut State) -> io::Result<()> {
    let State::Write(w) = state else {
        return Err(wrong_state("write comment"));
    };
    let op = w.op_id("comment");
    let text = vec![format!("comment {}", w.writes)];
    let (node, _) = w
        .target
        .as_ref()
        .ok_or_else(|| io::Error::other("no leaf to comment on"))?;
    let receipt = w
        .handle
        .comment(Request {
            header: producer_header(&op, None),
            op: CommentOp {
                node_id: node.id().clone(),
                text,
            },
        })
        .map_err(store_error)?;
    black_box(receipt);
    Ok(())
}

fn delete(_: &PathDef, state: &mut State) -> io::Result<()> {
    let State::Write(w) = state else {
        return Err(wrong_state("write delete"));
    };
    let op = w.op_id("delete");
    let (id, rev) = w
        .subtrees
        .get(w.next)
        .cloned()
        .ok_or_else(|| io::Error::other("every prepared subtree is deleted"))?;
    w.next += 1;
    let receipt = w
        .handle
        .delete_subtree(Request {
            header: producer_header(&op, Some("delete")),
            op: DeleteOp {
                id,
                expected_subtree_rev: Some(rev),
            },
        })
        .map_err(store_error)?;
    black_box(receipt);
    Ok(())
}

/// The replaces of a batch: each leaf of the cell gets a goal it has never had.
fn replaces(w: &mut Write) -> Vec<Op> {
    let n = w.writes;
    w.leaves
        .iter()
        .map(|(node, rev)| {
            let mut node = node.clone();
            edit(&mut node, format!("goal of write {n}"));
            Op::Replace(ReplaceOp {
                expected_rev: Some(rev.clone()),
                node,
            })
        })
        .collect()
}

fn batch(_: &PathDef, state: &mut State) -> io::Result<()> {
    let State::Write(w) = state else {
        return Err(wrong_state("write batch"));
    };
    let op = w.op_id("batch");
    let ops = replaces(w);
    let receipt = w
        .handle
        .batch(Request {
            header: producer_header(&op, Some("batch")),
            op: BatchOp {
                expected_tree_rev: None,
                ops,
                dry_run: false,
            },
        })
        .map_err(store_error)?;
    // The cell holds the nodes it wrote, as the store now has them.
    let n = w.writes;
    for ((node, rev), result) in w.leaves.iter_mut().zip(&receipt.result) {
        if let OpResult::Written(written) = result {
            edit(node, format!("goal of write {n}"));
            rev.clone_from(&written.rev);
        }
    }
    black_box(receipt);
    Ok(())
}

/// A batch of 10 that `dry_run` plans and checks and does not write. The cell's nodes stay as they are.
fn dry_run(_: &PathDef, state: &mut State) -> io::Result<()> {
    let State::Write(w) = state else {
        return Err(wrong_state("write dry run"));
    };
    let op = w.op_id("dryrun");
    let ops = replaces(w);
    let receipt = w
        .handle
        .batch(Request {
            header: producer_header(&op, Some("dryrun")),
            op: BatchOp {
                expected_tree_rev: None,
                ops,
                dry_run: true,
            },
        })
        .map_err(store_error)?;
    black_box(receipt);
    Ok(())
}

/// A batch of 10 whose last op creates a node with the name of a sibling: refused as `name_collision`
/// at op 9, nothing written. Any other outcome is an error of the cell, so a refusal that stopped
/// refusing, or one that failed for another reason, never gets timed.
fn refused(_: &PathDef, state: &mut State) -> io::Result<()> {
    let State::Write(w) = state else {
        return Err(wrong_state("write refused"));
    };
    let op = w.op_id("refused");
    let mut ops = replaces(w);
    let (first, _) = w
        .leaves
        .first()
        .ok_or_else(|| io::Error::other("no leaf to collide with"))?;
    let twin = leaf_node(fresh_id()?, first.name().as_str(), parent_of(first)?);
    ops.push(Op::Create(CreateOp {
        node: twin,
        position: None,
    }));
    let last = ops.len() - 1;
    let outcome = w.handle.batch(Request {
        header: producer_header(&op, Some("refused")),
        op: BatchOp {
            expected_tree_rev: None,
            ops,
            dry_run: false,
        },
    });
    match outcome {
        Err(StoreError::InBatch { index, source })
            if index == last
                && matches!(
                    *source,
                    StoreError::Invalid {
                        rule: Rule::NameCollision,
                        ..
                    }
                ) =>
        {
            Ok(())
        }
        Err(other) => Err(io::Error::other(format!(
            "the batch was refused for another reason: {other}"
        ))),
        Ok(receipt) => {
            black_box(receipt);
            Err(io::Error::other(
                "the batch that must be refused was written",
            ))
        }
    }
}

fn parent_of(node: &Node) -> io::Result<&NodeId> {
    node.parent_id()
        .ok_or_else(|| io::Error::other("the leaf has no parent"))
}

/// Move the directory to the other of its two parents, or rename it.
fn relocate_dir(state: &mut State, rename: bool) -> io::Result<()> {
    let State::Write(w) = state else {
        return Err(wrong_state("write move of a directory"));
    };
    let op = w.op_id("movedir");
    let n = w.writes;
    let name = Name::parse(&format!("moved-dir-{n}")).map_err(io::Error::other)?;
    let parent = w.parents.get(usize::from(n % 2 == 0)).cloned();
    let (id, rev) = w
        .moved
        .as_mut()
        .ok_or_else(|| io::Error::other("no directory to move"))?;
    let receipt = w
        .handle
        .move_node(Request {
            header: producer_header(&op, Some("movedir")),
            op: RelocateOp {
                id: id.clone(),
                expected_rev: Some(rev.clone()),
                parent_id: if rename { None } else { parent },
                name: rename.then_some(name),
                position: None,
            },
        })
        .map_err(store_error)?;
    rev.clone_from(&receipt.result.rev);
    black_box(receipt);
    Ok(())
}

fn move_dir(_: &PathDef, state: &mut State) -> io::Result<()> {
    relocate_dir(state, false)
}

fn rename_dir(_: &PathDef, state: &mut State) -> io::Result<()> {
    relocate_dir(state, true)
}

/// The row's action for a kind of write.
pub(super) const fn action(kind: Kind) -> Action {
    let (prepare, iterate): (super::Prepare, super::Step) = match kind {
        Kind::Create => (prepare_create, create),
        Kind::CreateTail => (prepare_create_tail, create),
        Kind::CreateSkew => (prepare_create_skew, create),
        Kind::Replace => (prepare_replace, replace),
        Kind::Move => (prepare_move, move_node),
        Kind::Comment => (prepare_comment, comment),
        Kind::Delete => (prepare_delete, delete),
        Kind::Batch => (prepare_batch, batch),
        Kind::Batch1 => (prepare_batch_1, batch),
        Kind::Batch100 => (prepare_batch_100, batch),
        Kind::MoveDir => (prepare_move_dir, move_dir),
        Kind::RenameDir => (prepare_rename_dir, rename_dir),
        Kind::Refused => (prepare_refused, refused),
        Kind::DryRun => (prepare_dry_run, dry_run),
    };
    Action {
        prepare,
        arm: no_step,
        probe: iterate,
        iterate,
    }
}

// The calls of each part of a write, counted from `write.rs`, `publish.rs`, `fs.rs` and `intent.rs`.

/// `.rdm/.gitignore` is read; `.rdm/tmp` and `.rdm/intent` are listed by the recovery; the three
/// record directories are listed by the refresh.
const PROLOGUE: Calls = Calls {
    read: 1,
    list_dir: 5,
    ..Calls::NONE
};
/// `publish::create`: the bytes are staged and synced, then published by the exclusive rename (`Fs::rename_new`: one `rename`, the temporary
/// name goes with it) where the platform has it, macOS and Linux, and elsewhere by hard link
/// followed by the unlink of the temporary name; both directories are synced.
const CREATE_EFFECT: Calls = if cfg!(any(target_os = "macos", target_os = "linux")) {
    Calls {
        write_new: 1,
        sync_file: 1,
        rename: 1,
        sync_dir: 2,
        ..Calls::NONE
    }
} else {
    Calls {
        write_new: 1,
        sync_file: 1,
        hard_link: 1,
        remove_file: 1,
        sync_dir: 2,
        ..Calls::NONE
    }
};
/// `publish::put`: staged, synced, renamed over the target, both directories synced.
const PUT_EFFECT: Calls = Calls {
    write_new: 1,
    sync_file: 1,
    rename: 1,
    sync_dir: 2,
    ..Calls::NONE
};
/// `publish::del`: the file is unlinked and its directory synced.
const DEL_EFFECT: Calls = Calls {
    remove_file: 1,
    sync_dir: 1,
    ..Calls::NONE
};
/// `intent::begin` (its own check, a `put` of the record) and `intent::complete`, whenever a write
/// has two effects or more.
const INTENT: Calls = Calls {
    read: 1,
    write_new: 1,
    sync_file: 1,
    rename: 1,
    remove_file: 1,
    sync_dir: 3,
    ..Calls::NONE
};

/// What a kind of write touches and writes.
struct Plan {
    /// Node files that exist and are statted and read.
    touched: u64,
    /// Node files that do not exist yet and are only statted.
    missing: u64,
    /// `create` effects: the new nodes, the comment and the amendment.
    creates: u64,
    /// `put` effects: the replaced nodes.
    puts: u64,
    /// `del` effects: the removed nodes.
    dels: u64,
    /// Files statted after the write, one for each file written (not for a removed one).
    stats_after: u64,
    /// Directories the write makes that its handle has not made yet: the handle makes each once
    /// (`store::KnownDirs`), and the cell's `prepare` has written through it, so only a directory
    /// that no earlier write of the handle put a file in is made here: the comments' directory
    /// of a comment cell.
    fresh_dirs: u64,
}

fn write_calls(shape: &Shape, plan: &Plan) -> Calls {
    let effects = plan.creates + plan.puts + plan.dels;
    let mut calls = PROLOGUE
        .plus(Calls {
            stat: shape.files() + plan.touched + plan.missing + plan.stats_after,
            read: plan.touched,
            create_dir_all: plan.fresh_dirs,
            ..Calls::NONE
        })
        .plus(CREATE_EFFECT.times(plan.creates))
        .plus(PUT_EFFECT.times(plan.puts))
        .plus(DEL_EFFECT.times(plan.dels));
    if effects >= 2 {
        calls = calls.plus(INTENT);
    }
    calls
}

/// A new leaf: its file and its amendment are created; the parent is read, the new file is not
/// there to read.
pub(super) fn create_calls(shape: &Shape) -> Calls {
    write_calls(
        shape,
        &Plan {
            touched: 1,
            missing: 1,
            creates: 2,
            puts: 0,
            dels: 0,
            stats_after: 2,
            fresh_dirs: 0,
        },
    )
}

/// A content edit: the node is put and an amendment is created.
pub(super) fn replace_calls(shape: &Shape) -> Calls {
    write_calls(
        shape,
        &Plan {
            touched: 1,
            missing: 0,
            creates: 1,
            puts: 1,
            dels: 0,
            stats_after: 2,
            fresh_dirs: 0,
        },
    )
}

/// A rename: the node is put and an amendment is created; the node and its parent are read.
pub(super) fn move_calls(shape: &Shape) -> Calls {
    write_calls(
        shape,
        &Plan {
            touched: 2,
            missing: 0,
            creates: 1,
            puts: 1,
            dels: 0,
            stats_after: 2,
            fresh_dirs: 0,
        },
    )
}

/// A comment: one file is created, with no amendment and no intent record, in a directory the
/// handle has not made yet.
pub(super) fn comment_calls(shape: &Shape) -> Calls {
    write_calls(
        shape,
        &Plan {
            touched: 1,
            missing: 0,
            creates: 1,
            puts: 0,
            dels: 0,
            stats_after: 1,
            fresh_dirs: 1,
        },
    )
}

/// A subtree of 10: its 10 nodes and the parent are read, the 10 are removed, one amendment is
/// created.
pub(super) fn delete_calls(shape: &Shape) -> Calls {
    write_calls(
        shape,
        &Plan {
            touched: 11,
            missing: 0,
            creates: 1,
            puts: 0,
            dels: 10,
            stats_after: 1,
            fresh_dirs: 0,
        },
    )
}

/// A batch of `k` edits: `k` nodes are read and put, one amendment is created for all of them.
fn batch_k_calls(shape: &Shape, k: u64) -> Calls {
    write_calls(
        shape,
        &Plan {
            touched: k,
            missing: 0,
            creates: 1,
            puts: k,
            dels: 0,
            stats_after: k + 1,
            fresh_dirs: 0,
        },
    )
}

/// A batch of 10 edits.
pub(super) fn batch_calls(shape: &Shape) -> Calls {
    batch_k_calls(shape, 10)
}

/// A batch of 1 edit.
pub(super) fn batch_1_calls(shape: &Shape) -> Calls {
    batch_k_calls(shape, 1)
}

/// A batch of 100 edits.
pub(super) fn batch_100_calls(shape: &Shape) -> Calls {
    batch_k_calls(shape, 100)
}

/// A directory moved to another parent: the directory is put and an amendment is created; the
/// directory and both parents are read.
pub(super) fn move_dir_calls(shape: &Shape) -> Calls {
    write_calls(
        shape,
        &Plan {
            touched: 3,
            missing: 0,
            creates: 1,
            puts: 1,
            dels: 0,
            stats_after: 2,
            fresh_dirs: 0,
        },
    )
}

/// A directory renamed: the same effects; the directory and its parent are read.
pub(super) fn rename_dir_calls(shape: &Shape) -> Calls {
    write_calls(
        shape,
        &Plan {
            touched: 2,
            missing: 0,
            creates: 1,
            puts: 1,
            dels: 0,
            stats_after: 2,
            fresh_dirs: 0,
        },
    )
}

/// A batch of 10 that is refused or run dry: the nodes are read and checked, and nothing is
/// published: no effect, no intent record, no file to stat afterwards.
pub(super) fn writes_nothing_calls(shape: &Shape) -> Calls {
    write_calls(
        shape,
        &Plan {
            touched: 11,
            missing: 0,
            creates: 0,
            puts: 0,
            dels: 0,
            stats_after: 0,
            fresh_dirs: 0,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cells::registry;
    use crate::generator::{Spec, generate};

    #[test]
    fn a_delete_cell_makes_the_subtrees_the_run_needs_and_no_more() {
        let root = tempfile::tempdir().expect("a scratch directory");
        let dir = root.path().join("campaign");
        let spec = Spec {
            nodes: 160,
            history: 1,
            seed: 9,
        };
        generate(&spec, &dir).expect("a campaign");
        // A new campaign is racy for the cache's 2 s window; a run copy of a master is not.
        std::thread::sleep(Duration::from_secs(3));
        let def = registry()
            .into_iter()
            .map(|c| c.def())
            .find(|d| d.name == "write_delete_subtree_10_process")
            .expect("the cell");
        let fs = Arc::new(CountingFs::new());
        let (mut state, _) = (def.action.prepare)(def, &dir, &fs, 1).expect("prepares");
        let held = |state: &State| match state {
            State::Write(w) => w.subtrees.len(),
            _ => usize::MAX,
        };
        assert_eq!(held(&state), 1, "an adaptive run starts with one");
        (def.action.iterate)(def, &mut state).expect("the first iteration");
        extend(&mut state, 5).expect("extends");
        assert_eq!(held(&state), 5, "the count the rule decided");
        // The first iteration's delete was written just now and is not aged: the iterations that
        // follow re-read it while it is racy, as a real run does.
        let newest_amendment = std::fs::read_dir(dir.join("_amendments"))
            .expect("amendments")
            .filter_map(Result::ok)
            .filter_map(|e| e.metadata().ok()?.modified().ok())
            .max()
            .expect("an amendment");
        assert!(
            newest_amendment
                .elapsed()
                .is_ok_and(|age| age < Duration::from_secs(2)),
            "the write of the first iteration keeps its mtime"
        );
        extend(&mut state, 3).expect("extends");
        assert_eq!(held(&state), 5, "a smaller count makes none");
        // Everything prepare wrote is older than the generator's own files (3 s): no file waits the
        // racily-clean window out.
        let newest = std::fs::read_dir(dir.join("nodes"))
            .expect("nodes")
            .filter_map(Result::ok)
            .filter_map(|e| e.metadata().ok()?.modified().ok())
            .max()
            .expect("a node");
        assert!(
            newest
                .elapsed()
                .is_ok_and(|age| age >= Duration::from_secs(3)),
            "the prepared files are stamped into the past"
        );
    }
}
