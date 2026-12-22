//! The campaign store (`store.md`): opens a campaign from disk into the pure
//! [`rdm_schema::campaign::Campaign`] model, validates it, computes revisions, keeps the reverse
//! link index, and applies every primitive through ordered writes under the writer lock. It is
//! not opened or written to directly outside the crate: the one public handle is
//! [`crate::cache::CachedCampaign`], whose `read` hands out a revalidated `&Store`.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use rdm_schema::campaign::{Campaign, Diagnostic, node_file};
use rdm_schema::error::{Rule, StoreError};
use rdm_schema::ids::{AmendmentId, CommentId, Name, NodeId, OpId, Rev, SubtreeRev, TreeRev};
use rdm_schema::stored::{Amendment, ChangeOp, Comment, Node};
use rdm_schema::visits::{VisitKind, visit};

use crate::cache::Entries;
use crate::fs::{Durability, FileStat, Fs, RealFs};
use crate::ids::{IdRng, OsRng, UlidMint};
use crate::journal::Journal;
use crate::layout::RecordKind;
use crate::rev::Revisions;
use rdm_schema::links::{Record, RecordRef, Referrer, ReverseIndex};
use rdm_schema::validate::check_node;

/// The file system of one handle, which makes each directory once: a write calls `create_dir_all`
/// for the directories it publishes into (the record directories, the temporary and intent
/// directories) and every such call after the first on the same path is a system call that finds
/// the directory there. This remembers the paths it made or found and skips them.
///
/// A directory removed outside is found out by the operation that needed it: a `write_new`, a
/// `rename`, a `rename_new` or a `hard_link` that fails with `NotFound` makes the parent of its
/// target again and runs that one operation once more. The cache therefore never turns a write
/// into a failure: at worst it costs the retry.
struct KnownDirs {
    inner: Arc<dyn Fs + Send + Sync>,
    known: std::sync::Mutex<BTreeSet<PathBuf>>,
}

impl KnownDirs {
    fn new(inner: Arc<dyn Fs + Send + Sync>) -> Self {
        Self {
            inner,
            known: std::sync::Mutex::new(BTreeSet::new()),
        }
    }

    fn known(&self) -> std::sync::MutexGuard<'_, BTreeSet<PathBuf>> {
        // A set of paths cannot be left half updated: a poisoned lock is still a good set.
        self.known
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// `op`, and once more after the parent of `target` is made when it failed with `NotFound`.
    fn healing<T>(&self, target: &Path, op: impl Fn() -> io::Result<T>) -> io::Result<T> {
        match op() {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let Some(parent) = target.parent() else {
                    return Err(e);
                };
                self.known().remove(parent);
                self.create_dir_all(parent)?;
                op()
            }
            done => done,
        }
    }
}

impl Fs for KnownDirs {
    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        if self.known().contains(path) {
            return Ok(());
        }
        self.inner.create_dir_all(path)?;
        self.known().insert(path.to_path_buf());
        Ok(())
    }
    fn write_new(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        self.healing(path, || self.inner.write_new(path, bytes))
    }
    fn sync_file(&self, path: &Path, tier: Durability) -> io::Result<()> {
        self.inner.sync_file(path, tier)
    }
    fn sync_dir(&self, path: &Path, tier: Durability) -> io::Result<()> {
        self.inner.sync_dir(path, tier)
    }
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.healing(to, || self.inner.rename(from, to))
    }
    fn hard_link(&self, original: &Path, link: &Path) -> io::Result<()> {
        self.healing(link, || self.inner.hard_link(original, link))
    }
    fn rename_new(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.healing(to, || self.inner.rename_new(from, to))
    }
    fn remove_file(&self, path: &Path) -> io::Result<()> {
        self.inner.remove_file(path)
    }
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.inner.read(path)
    }
    fn list_dir(&self, path: &Path) -> io::Result<Vec<String>> {
        self.inner.list_dir(path)
    }
    fn stat(&self, path: &Path) -> io::Result<FileStat> {
        self.inner.stat(path)
    }
    fn list_dir_stat(&self, path: &Path) -> io::Result<Vec<(String, FileStat)>> {
        self.inner.list_dir_stat(path)
    }
}

/// How a store runs. Every field has a default; tests replace the generator, the clock and the
/// file system.
pub struct Options {
    /// Sync tier of every publish (`store.md`, §Durability).
    pub durability: Durability,
    /// How long a writer waits for the lock before it fails with `Locked`.
    pub lock_timeout: Duration,
    /// The file system every read and write goes through. A `RecordingFs` logs the writes.
    pub fs: Arc<dyn Fs + Send + Sync>,
    /// Draws the random parts of the ULIDs the store mints.
    pub rng: Box<dyn IdRng + Send>,
    /// The wall clock, for the instants the store stamps.
    pub clock: Box<dyn Fn() -> SystemTime + Send + Sync>,
    /// How long a page of the snapshot that a newer one replaced is left alone before it is
    /// written again: a reader that was slow to read it must find its stamp changed, not new bytes
    /// under the old one (`store.md`, §Snapshot). Zero is for the torn-read guard.
    pub snapshot_grace: Duration,
    /// How many nodes a campaign can gain, after its snapshot was last published in full, before
    /// the next create publishes in full again: the room left behind the node records.
    pub snapshot_slack: u64,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            durability: Durability::default(),
            lock_timeout: Duration::from_secs(5),
            fs: Arc::new(RealFs),
            rng: Box::new(OsRng),
            clock: Box::new(SystemTime::now),
            snapshot_grace: Duration::from_secs(2),
            snapshot_slack: 1024,
        }
    }
}

/// Everything read from the files of one campaign, and what is derived from it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct State {
    pub(crate) campaign: Campaign,
    pub(crate) comments: BTreeMap<CommentId, Comment>,
    pub(crate) amendments: BTreeMap<AmendmentId, Amendment>,
    pub(crate) revisions: Revisions,
    /// The warnings of each file the codec read (`unknown_key`), by file.
    pub(crate) file_diags: BTreeMap<String, Vec<Diagnostic>>,
    /// The references of the comments and the amendments; those of the nodes are the campaign's.
    pub(crate) reverse: ReverseIndex,
    pub(crate) ops: OpIndex,
    pub(crate) marks: Marks,
}

/// A record that carries an `op_id`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum OpRef {
    Amendment(AmendmentId),
    Comment(CommentId),
    /// A node with a `History.op_id` entry.
    History(NodeId),
}

/// Maps an `op_id` to the records that carry it (`store.md`, §Cache): amendments, comments and
/// `History.op_id` entries. Built on open and kept in step by write-through.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OpIndex {
    by_op: BTreeMap<OpId, BTreeSet<OpRef>>,
    /// The op ids each node's history holds, so a replaced node drops its old entries.
    by_node: BTreeMap<NodeId, Vec<OpId>>,
}

impl OpIndex {
    /// The records that carry `op`.
    #[must_use]
    pub fn records(&self, op: &OpId) -> Option<&BTreeSet<OpRef>> {
        self.by_op.get(op)
    }

    fn add(&mut self, op: &OpId, r: OpRef) {
        self.by_op.entry(op.clone()).or_default().insert(r);
    }

    pub(crate) fn add_amendment(&mut self, a: &Amendment) {
        if let Some(op) = &a.op_id {
            self.add(op, OpRef::Amendment(a.id.clone()));
        }
    }

    pub(crate) fn add_comment(&mut self, c: &Comment) {
        if let Some(op) = &c.op_id {
            self.add(op, OpRef::Comment(c.id.clone()));
        }
    }

    fn remove(&mut self, op: &OpId, r: &OpRef) {
        if let Some(set) = self.by_op.get_mut(op) {
            set.remove(r);
            if set.is_empty() {
                self.by_op.remove(op);
            }
        }
    }

    pub(crate) fn remove_amendment(&mut self, a: &Amendment) {
        if let Some(op) = &a.op_id {
            self.remove(op, &OpRef::Amendment(a.id.clone()));
        }
    }

    pub(crate) fn remove_comment(&mut self, c: &Comment) {
        if let Some(op) = &c.op_id {
            self.remove(op, &OpRef::Comment(c.id.clone()));
        }
    }

    /// Replaces what the history of node `id` contributes; `None`: the node is gone.
    pub(crate) fn replace_node(&mut self, id: &NodeId, node: Option<&Node>) {
        for op in self.by_node.remove(id).unwrap_or_default() {
            if let Some(set) = self.by_op.get_mut(&op) {
                set.remove(&OpRef::History(id.clone()));
                if set.is_empty() {
                    self.by_op.remove(&op);
                }
            }
        }
        let Some(Node::Leaf(leaf)) = node else { return };
        let mut ops: Vec<OpId> = leaf
            .history
            .iter()
            .filter_map(|h| h.op_id.clone())
            .collect();
        ops.sort();
        ops.dedup();
        for op in &ops {
            self.add(op, OpRef::History(id.clone()));
        }
        if !ops.is_empty() {
            self.by_node.insert(id.clone(), ops);
        }
    }
}

/// A node as a change leaves it: the record, its `rev`, and the warnings of its file.
#[derive(Debug)]
pub(crate) struct NodeAfter {
    pub(crate) node: Node,
    pub(crate) rev: Rev,
    pub(crate) diags: Vec<Diagnostic>,
}

/// What a change did to the records, as they are after it: a record, with the warnings of its
/// file, or `None` for one that is gone. What a write did and what another writer did are the same
/// thing to [`State::apply`].
#[derive(Debug, Default)]
pub(crate) struct Changes {
    pub(crate) nodes: Vec<(NodeId, Option<NodeAfter>)>,
    pub(crate) comments: Vec<(CommentId, Option<Warned<Comment>>)>,
    pub(crate) amendments: Vec<(AmendmentId, Option<Warned<Amendment>>)>,
}

/// A history record with the warnings of its file.
pub(crate) type Warned<T> = (T, Vec<Diagnostic>);

/// The structure of a change, handed to the revisions with the before-images: the nodes that left,
/// and those that changed parent or kind. Nothing to do for a change that only rewrote records in
/// place. O(touched d), and no campaign is rebuilt. `before` holds what each node of `puts` and
/// `deletes` was, `after` is the campaign with the change made.
fn restructure<'a>(
    revisions: &mut Revisions,
    after: &'a Campaign,
    before: &'a BTreeMap<NodeId, Option<Node>>,
    deletes: &'a [NodeId],
    puts: impl Iterator<Item = &'a Node> + Clone,
) {
    let moved = |n: &Node| {
        before
            .get(n.id())
            .and_then(Option::as_ref)
            .is_some_and(|old| {
                old.parent_id() != n.parent_id()
                    || std::mem::discriminant(old) != std::mem::discriminant(n)
            })
    };
    if deletes.is_empty() && !puts.clone().any(moved) {
        return;
    }
    revisions.restructure(after, before, deletes, puts.map(Node::id));
}

impl State {
    /// Every record that points at `target`: the nodes' references from the campaign, then the
    /// comments' and the amendments' (`RecordRef` orders the nodes first, so the run stays sorted).
    pub(crate) fn referrers(&self, target: &NodeId) -> impl Iterator<Item = &Referrer> {
        self.campaign
            .refs()
            .referrers(target)
            .iter()
            .chain(self.reverse.referrers(target))
    }

    /// The one place the derived views follow a change: the campaign, the revisions, the reverse
    /// index, the op index and the file diagnostics, in O(changes). `prior` is `Some` when the
    /// caller has already put the change into the campaign (a write: its ops ran on it) and holds
    /// the before-images of the nodes it changed; with `None` the change is another writer's, the
    /// campaign is patched here and what the views already hold is skipped. A record that breaks a
    /// rule of its own fails the call before anything is changed, as a build of the same files would.
    ///
    /// # Errors
    /// `Invalid`, naming the node file, as [`Campaign::open`] would.
    pub(crate) fn apply(
        &mut self,
        changes: Changes,
        prior: Option<&BTreeMap<NodeId, Option<Node>>>,
    ) -> Result<(), StoreError> {
        crate::span!(crate::span::COMPUTE, "refresh.apply");
        for a in changes.nodes.iter().filter_map(|(_, a)| a.as_ref()) {
            check_node(&a.node)
                .map_err(|f| StoreError::invalid(node_file(a.node.id()), f.rule, f.detail))?;
        }
        let outside = prior.is_none();
        let mut puts: Vec<NodeAfter> = Vec::new();
        let mut deletes: Vec<NodeId> = Vec::new();
        for (id, after) in changes.nodes {
            match after {
                Some(a) => {
                    let held = self
                        .file_diags
                        .get(&RecordKind::Node.logical(&id))
                        .map_or(&[][..], Vec::as_slice);
                    let same = self.campaign.get(&id) == Some(&a.node)
                        && self.revisions.revs.get(&id) == Some(&a.rev)
                        && held == a.diags;
                    if !(outside && same) {
                        puts.push(a);
                    }
                }
                None => {
                    if !outside || self.campaign.get(&id).is_some() {
                        deletes.push(id);
                    }
                }
            }
        }
        let own;
        let before = match prior {
            Some(before) => before,
            None => {
                let mut before = BTreeMap::new();
                for id in puts.iter().map(|a| a.node.id()).chain(&deletes) {
                    before.insert(id.clone(), self.campaign.get(id).cloned());
                }
                for a in &puts {
                    self.campaign.insert(a.node.clone());
                }
                for id in &deletes {
                    self.campaign.remove(id);
                }
                own = before;
                &own
            }
        };
        restructure(
            &mut self.revisions,
            &self.campaign,
            before,
            &deletes,
            puts.iter().map(|a| &a.node),
        );
        for a in puts {
            let id = a.node.id().clone();
            self.revisions.set(&self.campaign, &id, a.rev);
            self.ops.replace_node(&id, Some(&a.node));
            self.marks.set_node(&a.node);
            self.set_file_diags(RecordKind::Node.logical(&id), a.diags);
        }
        for id in &deletes {
            self.ops.replace_node(id, None);
            self.marks.by_node.remove(id);
            self.file_diags.remove(&RecordKind::Node.logical(id));
        }
        for (id, after) in changes.comments {
            let held = self.comments.get(&id);
            if outside
                && held == after.as_ref().map(|(c, _)| c)
                && self.diags_of(RecordKind::Comment, &id)
                    == after.as_ref().map_or(&[][..], |(_, d)| d)
            {
                continue;
            }
            if let Some(old) = self.comments.remove(&id) {
                self.ops.remove_comment(&old);
            }
            let file = RecordKind::Comment.logical(&id);
            match after {
                Some((c, diags)) => {
                    self.reverse
                        .replace_record(RecordRef::Comment(id), Some(&Record::Comment(&c)));
                    self.ops.add_comment(&c);
                    self.comments.insert(c.id.clone(), c);
                    self.set_file_diags(file, diags);
                }
                None => {
                    self.reverse.replace_record(RecordRef::Comment(id), None);
                    self.file_diags.remove(&file);
                }
            }
        }
        for (id, after) in changes.amendments {
            let held = self.amendments.get(&id);
            if outside
                && held == after.as_ref().map(|(a, _)| a)
                && self.diags_of(RecordKind::Amendment, &id)
                    == after.as_ref().map_or(&[][..], |(_, d)| d)
            {
                continue;
            }
            let old = self.amendments.remove(&id);
            if let Some(old) = &old {
                self.ops.remove_amendment(old);
            }
            self.marks.replace_amendment(
                &self.campaign,
                old.as_ref(),
                after.as_ref().map(|(a, _)| a),
            );
            let file = RecordKind::Amendment.logical(&id);
            match after {
                Some((a, diags)) => {
                    self.reverse
                        .replace_record(RecordRef::Amendment(id), Some(&Record::Amendment(&a)));
                    self.ops.add_amendment(&a);
                    self.amendments.insert(a.id.clone(), a);
                    self.set_file_diags(file, diags);
                }
                None => {
                    self.reverse.replace_record(RecordRef::Amendment(id), None);
                    self.file_diags.remove(&file);
                }
            }
        }
        Ok(())
    }

    fn diags_of(&self, kind: RecordKind, id: &impl std::fmt::Display) -> &[Diagnostic] {
        self.file_diags
            .get(&kind.logical(id))
            .map_or(&[][..], Vec::as_slice)
    }

    fn set_file_diags(&mut self, file: String, diags: Vec<Diagnostic>) {
        if diags.is_empty() {
            self.file_diags.remove(&file);
        } else {
            self.file_diags.insert(file, diags);
        }
    }
}

/// The `(node id, item id)` pairs that `amendments` removed: a mark may still name one of them.
pub(crate) fn removed_items<'a>(
    amendments: impl Iterator<Item = &'a Amendment>,
) -> BTreeSet<(String, String)> {
    amendments
        .inspect(|_| visit(VisitKind::State))
        .flat_map(|a| &a.changes)
        .filter(|c| c.op == ChangeOp::Remove)
        .filter_map(|c| {
            Some((
                c.node_id.to_string(),
                c.item_id.as_ref()?.as_str().to_owned(),
            ))
        })
        .collect()
}

/// The `mark_target` diagnostics of one node, given what the amendments removed, sorted. Depends
/// on the node and on the amendments that name it, nothing else. Reads the typed record: a node
/// with no marks costs nothing.
pub(crate) fn mark_diagnostics_of(
    node: &Node,
    removed: &BTreeSet<(String, String)>,
) -> Vec<Diagnostic> {
    let id = node.id().to_string();
    marks_of_node(node, |target| {
        removed.contains(&(id.clone(), target.to_owned()))
    })
}

fn marks_of_node(node: &Node, removed: impl Fn(&str) -> bool) -> Vec<Diagnostic> {
    let (preconditions, success_gates, marks) = match node {
        Node::Directory(d) => (&d.preconditions, &d.success_gates, &d.marks),
        Node::Leaf(l) => (&l.preconditions, &l.success_gates, &l.marks),
    };
    let mut out = Vec::new();
    for (i, mark) in marks.iter().enumerate() {
        let target = mark.criterion_id.as_str();
        let held = preconditions
            .iter()
            .chain(success_gates)
            .any(|c| c.id.as_str() == target);
        if !held && !removed(target) {
            out.push(Diagnostic {
                file: RecordKind::Node.logical(&node.id()),
                rule: Rule::MarkTarget,
                detail: format!(
                    "/marks/{i} names the criterion {target}, which the file does not hold"
                ),
            });
        }
    }
    out.sort();
    out
}

/// The `mark_target` diagnostics of the campaign, kept per node and in step with the nodes and the
/// amendments, so that [`Store::diagnostics`] reads them and computes nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Marks {
    /// The diagnostics of each node that has any, sorted.
    by_node: BTreeMap<NodeId, Vec<Diagnostic>>,
    /// How many amendments removed each `(node, item)`: a count, so that an amendment another
    /// writer rewrites or removes undoes exactly what it did.
    removed: BTreeMap<(NodeId, String), u32>,
}

impl Marks {
    pub(crate) fn build<'a>(
        campaign: &Campaign,
        amendments: impl Iterator<Item = &'a Amendment>,
    ) -> Self {
        let mut me = Self::default();
        for a in amendments {
            me.count(a, true);
        }
        for node in campaign.nodes() {
            me.set_node(node);
        }
        me
    }

    /// Adds (`up`) or takes away the removals `a` made.
    fn count(&mut self, a: &Amendment, up: bool) {
        for c in &a.changes {
            let (ChangeOp::Remove, Some(item)) = (&c.op, &c.item_id) else {
                continue;
            };
            let key = (c.node_id.clone(), item.as_str().to_owned());
            if up {
                *self.removed.entry(key).or_default() += 1;
            } else if let Some(n) = self.removed.get_mut(&key) {
                *n -= 1;
                if *n == 0 {
                    self.removed.remove(&key);
                }
            }
        }
    }

    /// The diagnostics of a node, sorted; empty when it has none.
    pub(crate) fn of(&self, id: &NodeId) -> &[Diagnostic] {
        self.by_node.get(id).map_or(&[], Vec::as_slice)
    }

    fn set_node(&mut self, node: &Node) {
        let id = node.id().clone();
        let diags = marks_of_node(node, |t| {
            self.removed.contains_key(&(id.clone(), t.to_owned()))
        });
        if diags.is_empty() {
            self.by_node.remove(&id);
        } else {
            self.by_node.insert(id, diags);
        }
    }

    /// Swaps the removals of `old` for those of `new`, and recomputes the nodes they name.
    fn replace_amendment(
        &mut self,
        campaign: &Campaign,
        old: Option<&Amendment>,
        new: Option<&Amendment>,
    ) {
        let mut named: BTreeSet<NodeId> = BTreeSet::new();
        for (a, up) in [(old, false), (new, true)] {
            if let Some(a) = a {
                self.count(a, up);
                named.extend(a.changes.iter().map(|c| c.node_id.clone()));
            }
        }
        for id in named {
            match campaign.get(&id) {
                Some(node) => self.set_node(node),
                None => {
                    self.by_node.remove(&id);
                }
            }
        }
    }
}

/// An open campaign.
pub struct Store {
    pub(crate) root: PathBuf,
    pub(crate) options: Options,
    pub(crate) ulids: UlidMint,
    pub(crate) state: State,
    /// The decoded files the state is built from, with the signature of each.
    pub(crate) entries: Entries,
    /// What the last recovery did, kept until the next one.
    pub(crate) last_recovered: Option<crate::write::Recovered>,
    /// The publish-form marker was seen or written: no later lock looks for it again.
    pub(crate) publish_form_seen: bool,
    /// The pages of the snapshot this handle replaced lately.
    pub(crate) pool: crate::snapshot::Pool,
    /// The change journal of the campaign (`.rdm/journal`), derived data a write appends to.
    pub(crate) journal: Journal,
    /// What the state is known to hold, in the journal's terms; `None` when that is not known.
    pub(crate) baseline: Option<Baseline>,
    /// What this handle's writes did on the journal path, for a guard that must not hear the
    /// other handles of the process.
    pub(crate) counts: crate::lock::observe::Counts,
    /// A journal append failed and no later one has worked: the journal does not say what the
    /// writes since did, so the first append that works drops it first.
    pub(crate) poisoned: bool,
}

/// A point of the change journal the state of a store holds everything up to: the sequence number
/// of the last write whose files were read (`None`: there was no journal), and the stats of the
/// three record directories at that time, in the order node, comment, amendment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Baseline {
    pub(crate) seq: Option<u64>,
    pub(crate) dirs: [Option<FileStat>; 3],
}

/// How many record directories a write stats (`dir_stats`): the node, comment and amendment ones.
pub const RECORD_DIRS: usize = 3;

/// The stats of the record directories, in the order node, comment, amendment; `None` for
/// one that is not there. Each stat is a `load_file.stat` span, like the stat of a record file, so
/// that the profile's span hits and `CountingFs`'s calls count the same stats.
pub(crate) fn dir_stats(fs: &dyn Fs, root: &Path) -> [Option<FileStat>; RECORD_DIRS] {
    [RecordKind::Node, RecordKind::Comment, RecordKind::Amendment]
        .map(|kind| crate::cache::stat_counted(fs, &kind.dir_path(root)).ok())
}

/// NTFS stamps a directory with a 1 ms tick: a create that follows another inside it leaves the
/// stat unchanged. A stat a baseline or a journal record keeps is taken after the directories'
/// modification times are more than [`TICK`] old, so no later change can share their tick (option
/// B of the journal's probe). Other file systems stamp finely and wait for nothing.
pub(crate) fn settled_dir_stats(fs: &dyn Fs, root: &Path) -> [Option<FileStat>; RECORD_DIRS] {
    dir_stats_after_tick(fs, root, cfg!(windows), SystemTime::now, || {
        std::thread::sleep(Duration::from_millis(1))
    })
}

/// How close to now a directory's modification time may be for a later change to share its tick.
const TICK: Duration = Duration::from_millis(2);

/// Whether a stat taken at `now` may share its tick with a later change: some directory was
/// modified less than [`TICK`] ago.
fn within_tick(stats: &[Option<FileStat>; RECORD_DIRS], now: SystemTime) -> bool {
    stats
        .iter()
        .flatten()
        .any(|d| now.duration_since(d.mtime).is_ok_and(|age| age < TICK))
}

/// [`settled_dir_stats`] with the clock, the pause and whether the file system ticks given, so
/// that the decision is driven on every OS: up to eight pauses, and the stats are taken again
/// after each.
fn dir_stats_after_tick(
    fs: &dyn Fs,
    root: &Path,
    ticks: bool,
    now: impl Fn() -> SystemTime,
    pause: impl Fn(),
) -> [Option<FileStat>; RECORD_DIRS] {
    let mut stats = dir_stats(fs, root);
    if !ticks {
        return stats;
    }
    crate::span!(crate::span::IO, "run.tick_wait");
    for _ in 0..8 {
        if !within_tick(&stats, now()) {
            break;
        }
        pause();
        #[cfg(feature = "test-support")]
        TICK_PAUSES.set(TICK_PAUSES.get() + 1);
        stats = dir_stats(fs, root);
    }
    stats
}

#[cfg(feature = "test-support")]
thread_local! {
    static TICK_PAUSES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// How many pauses the tick waits of this thread have made. Each pause makes the three directory
/// stats again, so on NTFS the stats of a write depend on how soon after its last effect it
/// stats: a count that is time and not size, which a test of cost subtracts (`tests/op_cost.rs`).
#[cfg(feature = "test-support")]
#[must_use]
pub fn tick_pauses() -> u64 {
    TICK_PAUSES.get()
}

pub(crate) fn io_error(file: &str, e: &io::Error) -> StoreError {
    StoreError::Io {
        file: file.to_owned(),
        message: e.to_string(),
    }
}

impl Store {
    /// Opens the campaign at `root`, given the slug its caller knows it by: the root is the
    /// parentless node that carries it. Errors as [`crate::cache::CachedCampaign::open`].
    pub(crate) fn open(
        root: impl Into<PathBuf>,
        slug: &Name,
        mut options: Options,
    ) -> Result<Self, StoreError> {
        let root = root.into();
        options.fs = Arc::new(KnownDirs::new(Arc::clone(&options.fs)));
        // A root that is not a directory is refused here: reading it as an empty campaign would
        // let the first write create the whole path, and a typo would leave a stray tree.
        options.fs.list_dir(&root).map_err(|e| io_error(".", &e))?;
        let journal = Journal::open(&root);
        // The journal's position and the directories' stats are taken before the first walk, so a
        // write between them and the walk is seen again by the first write and never missed.
        let baseline = Baseline {
            seq: journal.position().map(|p| p.seq),
            dirs: settled_dir_stats(&*options.fs, &root),
        };
        let mut entries = Entries::default();
        // The git stamp is taken before the first walk, so an operation between the walk and the
        // first read is seen.
        entries.watch_git(&root);
        entries.arm_watch(&root);
        entries.revalidate(&*options.fs, &root)?;
        let state = entries.build(slug)?;
        Ok(Self {
            root,
            options,
            ulids: UlidMint::default(),
            state,
            entries,
            last_recovered: None,
            publish_form_seen: false,
            pool: crate::snapshot::Pool::default(),
            journal,
            baseline: Some(baseline),
            counts: crate::lock::observe::Counts::default(),
            poisoned: false,
        })
    }

    /// Revalidates the entries against the files and rebuilds the derived views if any changed:
    /// afterwards the store holds what a fresh [`Store::open`] would hold.
    ///
    /// # Errors
    /// As [`Store::open`]: a file that does not decode fails it, naming the file.
    pub(crate) fn refresh(&mut self) -> Result<(), StoreError> {
        self.entries
            .revalidate_notified(&*self.options.fs, &self.root)?;
        self.rebuild_if_stale()
    }

    /// [`Store::refresh`] with the writer lock held: a build of the views is counted
    /// ([`Store::settle_views_locked`]).
    ///
    /// # Errors
    /// As [`Store::refresh`].
    pub(crate) fn refresh_locked(&mut self) -> Result<(), StoreError> {
        self.entries
            .revalidate_notified(&*self.options.fs, &self.root)?;
        self.settle_views_locked()
    }

    /// The revalidation of the full snapshot publish: the node check on macOS, where FSEvents
    /// delivers late, and [`Store::refresh`] elsewhere. A write does not run it: it drains its
    /// watcher after the barrier (`Store::validate_reads`).
    ///
    /// # Errors
    /// As [`Store::refresh`].
    pub(crate) fn refresh_for_write(&mut self, locked: bool) -> Result<(), StoreError> {
        if cfg!(target_os = "macos") {
            self.entries
                .revalidate_nodes(&*self.options.fs, &self.root)?;
            return if locked {
                self.settle_views_locked()
            } else {
                self.rebuild_if_stale()
            };
        }
        if locked {
            self.refresh_locked()
        } else {
            self.refresh()
        }
    }

    /// [`Store::refresh`] with every file verified (`read_verified`).
    ///
    /// # Errors
    /// As [`Store::refresh`].
    pub(crate) fn refresh_verified(&mut self) -> Result<(), StoreError> {
        self.entries.verify_all(&*self.options.fs, &self.root)?;
        self.rebuild_if_stale()
    }

    /// Brings the views up to the entries by applying what changed ([`State::apply`]), when the
    /// change is known. `false`: it is not, and the views are untouched. Nothing here is O(n).
    pub(crate) fn apply_pending(&mut self) -> Result<bool, StoreError> {
        if !self.entries.is_stale() {
            return Ok(true);
        }
        let Some(changes) = self.entries.changes() else {
            return Ok(false);
        };
        self.state.apply(changes, None)?;
        self.entries.applied();
        Ok(true)
    }

    /// Off the writer lock: the views are applied, or built when the change is unknown.
    pub(crate) fn rebuild_if_stale(&mut self) -> Result<(), StoreError> {
        if !self.apply_pending()? {
            self.build_views()?;
        }
        Ok(())
    }

    /// Under the writer lock: the views are applied, and built only for a change nobody named (a
    /// watcher that overflowed, a gap) that both catch-ups off the lock left. The build finishes
    /// the write rather than refusing it, and is counted. Every build of the views while the lock
    /// is held goes through here: a write's settle, the recovery, the full snapshot publish.
    pub(crate) fn settle_views_locked(&mut self) -> Result<(), StoreError> {
        if !self.apply_pending()? {
            self.counts.event(crate::lock::observe::Event::LockedBuild);
            self.build_views()?;
        }
        Ok(())
    }

    fn build_views(&mut self) -> Result<(), StoreError> {
        let slug = self.state.campaign.slug().clone();
        self.state = self.entries.build(&slug)?;
        Ok(())
    }

    /// The `mark_target` diagnostics of a node, from the marks the state keeps.
    pub(crate) fn node_marks(&self, id: &NodeId) -> &[Diagnostic] {
        self.state.marks.of(id)
    }

    /// What this handle's writes did on the journal path (`lock-trace` only).
    #[cfg(feature = "lock-trace")]
    #[must_use]
    pub fn journal_counts(&self) -> crate::lock::observe::Counts {
        self.counts
    }

    /// The campaign root directory.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The model: nodes, tree, validated set. Like every accessor of a `Store`, it answers with
    /// the state as of the last revalidation. The only way to a `Store` outside the crate is
    /// [`crate::cache::CachedCampaign::read`], which revalidates first (I10).
    #[must_use]
    pub fn campaign(&self) -> &Campaign {
        &self.state.campaign
    }

    /// Every warning of the files read, and the damage between them, sorted by
    /// `(file, rule, detail)`.
    #[must_use]
    pub fn diagnostics(&self) -> Vec<Diagnostic> {
        crate::span!(crate::span::COMPUTE, "store.diagnostics");
        let mut all: Vec<Diagnostic> = self
            .state
            .file_diags
            .values()
            .flatten()
            .inspect(|_| visit(VisitKind::State))
            .cloned()
            .collect();
        all.extend(self.state.campaign.diagnostics().cloned());
        all.extend(self.state.marks.by_node.values().flatten().cloned());
        // Three sorted runs: the sort is a merge of them.
        all.sort();
        all
    }

    /// The op index: which records carry each `op_id` (`store.md`, §Cache).
    #[must_use]
    pub fn ops(&self) -> &OpIndex {
        &self.state.ops
    }

    /// The reverse link index, built whole from the three kinds of record: O(n), for comparison.
    /// The store keeps the references of the nodes in the campaign and those of the comments and
    /// amendments in a [`State`] index of their own; [`Store::referrers`] reads both.
    #[must_use]
    #[cfg(feature = "test-support")]
    pub fn reverse(&self) -> ReverseIndex {
        ReverseIndex::build(
            &self.state.campaign,
            &self.state.comments.values().cloned().collect::<Vec<_>>(),
            &self.state.amendments.values().cloned().collect::<Vec<_>>(),
        )
    }

    /// Every record that points at `target`, ordered by `(from, at)`: the nodes, then the comments,
    /// then the amendments.
    pub fn referrers(&self, target: &NodeId) -> impl Iterator<Item = &Referrer> {
        self.state.referrers(target)
    }

    /// The comments read, by id.
    #[must_use]
    pub fn comments(&self) -> &BTreeMap<CommentId, Comment> {
        &self.state.comments
    }

    /// The amendments read, by id.
    #[must_use]
    pub fn amendments(&self) -> &BTreeMap<AmendmentId, Amendment> {
        &self.state.amendments
    }

    /// The `rev` of a node as read.
    #[must_use]
    pub fn rev(&self, id: &NodeId) -> Option<&Rev> {
        self.state.revisions.revs.get(id)
    }

    /// The `tree_rev` of the nodes as read.
    #[must_use]
    pub fn tree_rev(&self) -> TreeRev {
        self.state.revisions.tree()
    }

    /// The `SubtreeRev` of a node and its descendants; `None` for a node that is not loaded.
    #[must_use]
    pub fn subtree_rev(&self, id: &NodeId) -> Option<SubtreeRev> {
        self.state.revisions.subtree(id, &self.state.campaign)
    }
}

#[cfg(test)]
mod tick_tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn a_directory_changed_within_a_tick_is_waited_for_and_one_changed_before_is_not() {
        // Bug caught: a baseline or record stat taken inside the tick of the last change, which
        // NTFS cannot tell from a later one. The clock is faked, so this runs on every OS.
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir(root.join("nodes")).unwrap();
        let stat = dir_stats(&crate::fs::RealFs, root)[0].unwrap();
        let pauses = Cell::new(0_u32);
        let at = |after: Duration| move || stat.mtime + after;
        let run = |ticks, after| {
            pauses.set(0);
            dir_stats_after_tick(&crate::fs::RealFs, root, ticks, at(after), || {
                pauses.set(pauses.get() + 1);
            });
            pauses.get()
        };
        #[cfg(feature = "test-support")]
        let before = super::tick_pauses();
        assert_eq!(
            run(true, Duration::from_millis(1)),
            8,
            "young for the whole wait"
        );
        #[cfg(feature = "test-support")]
        assert_eq!(super::tick_pauses() - before, 8, "each pause is counted");
        assert_eq!(run(true, Duration::from_millis(3)), 0, "older than a tick");
        assert_eq!(
            run(false, Duration::from_millis(1)),
            0,
            "a file system that does not tick"
        );
    }
}
