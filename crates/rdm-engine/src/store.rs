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

use rdm_schema::campaign::{Campaign, Diagnostic};
use rdm_schema::error::{Rule, StoreError};
use rdm_schema::ids::{AmendmentId, CommentId, Name, NodeId, OpId, Rev, SubtreeRev, TreeRev};
use rdm_schema::stored::{Amendment, ChangeOp, Comment, Node};

use crate::cache::Entries;
use crate::fs::{Durability, Fs, RealFs};
use crate::ids::{IdRng, OsRng, UlidMint};
use crate::layout::RecordKind;
use crate::links::ReverseIndex;
use crate::rev;

/// How a handle makes sure its cached view still equals the files on each read. Chosen when the
/// handle opens. Temporary: it exists so each candidate read path can be run through the same
/// oracle, and the pruning step of the redesign deletes it with the paths that lose.
#[allow(clippy::exhaustive_enums)] // EXHAUSTIVE: matched in `Store::refresh` and `ReadPath::name`
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReadPath {
    /// Lists the three directories and stats every file (today's path).
    #[default]
    Full,
    /// Lists the three directories and checks only the node files, by the signature their listing
    /// reports, confirmed by a stat where the listing may lag. A history file already known is
    /// trusted by its name, and verified in full when a git operation is seen and by
    /// [`crate::cache::CachedCampaign::read_verified`] (`store.md`, §Cache).
    CheckNodes,
    /// Asks the OS which files changed and reads only those, with [`ReadPath::CheckNodes`]'s check
    /// as the fallback on any gap in what the OS reported (overflow, a burst, a record directory
    /// appearing, an error, a watcher that is not armed). A change made outside the handle is seen
    /// at the next read, except on macOS, where FSEvents delivers it tens of milliseconds after the change,
    /// longer behind a bulk change (`store.md`, §Cache).
    Notify,
    /// [`ReadPath::Notify`]'s reads, and after each write one step more under the lock: the snapshot
    /// file `.rdm/snapshot` is brought up to the files, so that [`crate::snapshot::SnapshotReader`]s
    /// in other processes answer from it with no store of their own (`store.md`, §Snapshot).
    Snapshot,
}

impl ReadPath {
    /// Every variant, in declaration order: the oracle tests run once per element.
    ///
    /// The compiler does not check that a variant is listed here: `name` and `Store::refresh` must
    /// handle every variant, but `ALL` is a plain list. A variant left out is never run by the
    /// oracle and never parsed by [`ReadPath::from_name`].
    pub const ALL: &'static [Self] = &[Self::Full, Self::CheckNodes, Self::Notify, Self::Snapshot];

    /// The name the bench writes in its CSV and takes on its command line. Exhaustive, so a new
    /// variant has to be named.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::CheckNodes => "check_nodes",
            Self::Notify => "notify",
            Self::Snapshot => "snapshot",
        }
    }

    /// Whether reads under this setting ask the OS which files changed.
    #[must_use]
    pub const fn notifies(self) -> bool {
        matches!(self, Self::Notify | Self::Snapshot)
    }

    /// The variant of [`ReadPath::ALL`] called `name`, if any.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|p| p.name() == name)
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
    /// How a read revalidates the cache (see [`ReadPath`]).
    pub read_path: ReadPath,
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
            read_path: ReadPath::default(),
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
    pub(crate) revs: BTreeMap<NodeId, Rev>,
    /// The warnings of each file the codec read (`unknown_key`), by file.
    pub(crate) file_diags: BTreeMap<String, Vec<Diagnostic>>,
    pub(crate) reverse: ReverseIndex,
    pub(crate) ops: OpIndex,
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

/// The `(node id, item id)` pairs that `amendments` removed: a mark may still name one of them.
pub(crate) fn removed_items<'a>(
    amendments: impl Iterator<Item = &'a Amendment>,
) -> BTreeSet<(String, String)> {
    amendments
        .flat_map(|a| &a.changes)
        .filter(|c| c.op == ChangeOp::Remove)
        .filter_map(|c| {
            let item = serde_json::to_value(c.item_id.as_ref()?).ok()?;
            Some((c.node_id.to_string(), item.as_str()?.to_owned()))
        })
        .collect()
}

/// The `mark_target` diagnostics of one node, given what the amendments removed. Depends on the node
/// and on the amendments that name it, nothing else.
pub(crate) fn mark_diagnostics_of(
    node: &Node,
    removed: &BTreeSet<(String, String)>,
) -> Vec<Diagnostic> {
    let value = serde_json::to_value(node).unwrap_or(serde_json::Value::Null);
    let held: BTreeSet<&str> = ["preconditions", "success_gates"]
        .iter()
        .filter_map(|k| value.get(*k).and_then(serde_json::Value::as_array))
        .flatten()
        .filter_map(|c| c.get("id").and_then(serde_json::Value::as_str))
        .collect();
    let marks = value.get("marks").and_then(serde_json::Value::as_array);
    let mut out = Vec::new();
    for (i, mark) in marks.into_iter().flatten().enumerate() {
        let target = mark
            .get("criterion_id")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        if !held.contains(target) && !removed.contains(&(node.id().to_string(), target.to_owned()))
        {
            out.push(Diagnostic {
                file: RecordKind::Node.logical(&node.id()),
                rule: Rule::MarkTarget,
                detail: format!(
                    "/marks/{i} names the criterion {target}, which the file does not hold"
                ),
            });
        }
    }
    out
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
    /// The pages of the snapshot this handle replaced lately, under [`ReadPath::Snapshot`].
    pub(crate) pool: crate::snapshot::Pool,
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
        options: Options,
    ) -> Result<Self, StoreError> {
        let root = root.into();
        // A root that is not a directory is refused here: reading it as an empty campaign would
        // let the first write create the whole path, and a typo would leave a stray tree.
        options.fs.list_dir(&root).map_err(|e| io_error(".", &e))?;
        let mut entries = Entries::default();
        // The git stamp is taken before the first walk, so an operation between the walk and the
        // first read is seen.
        if options.read_path != ReadPath::Full {
            entries.watch_git(&root);
        }
        if options.read_path.notifies() {
            entries.arm_watch(&root);
        }
        entries.revalidate(&*options.fs, &root)?;
        let state = entries.build(slug)?;
        Ok(Self {
            root,
            options,
            ulids: UlidMint::default(),
            state,
            entries,
            last_recovered: None,
            pool: crate::snapshot::Pool::default(),
        })
    }

    /// Revalidates the entries against the files and rebuilds the derived views if any changed:
    /// afterwards the store holds what a fresh [`Store::open`] would hold.
    ///
    /// # Errors
    /// As [`Store::open`]: a file that does not decode fails it, naming the file.
    pub(crate) fn refresh(&mut self) -> Result<(), StoreError> {
        // The one place the read path forks: each setting is one arm calling one `Entries` method.
        match self.options.read_path {
            ReadPath::Full => self.entries.revalidate(&*self.options.fs, &self.root)?,
            ReadPath::CheckNodes => self
                .entries
                .revalidate_nodes(&*self.options.fs, &self.root)?,
            ReadPath::Notify | ReadPath::Snapshot => self
                .entries
                .revalidate_notified(&*self.options.fs, &self.root)?,
        }
        self.rebuild_if_stale()
    }

    /// The revalidation a write runs under the lock. Under `Notify` on macOS, where FSEvents delivers
    /// late, it is A's check, so the replay and stale checks see every change another process made;
    /// elsewhere it is [`Store::refresh`], which is already exact.
    ///
    /// # Errors
    /// As [`Store::refresh`].
    pub(crate) fn refresh_for_write(&mut self) -> Result<(), StoreError> {
        if cfg!(target_os = "macos") && self.options.read_path.notifies() {
            self.entries
                .revalidate_nodes(&*self.options.fs, &self.root)?;
            return self.rebuild_if_stale();
        }
        self.refresh()
    }

    /// [`Store::refresh`] with every file verified, whatever the read setting (`read_verified`).
    ///
    /// # Errors
    /// As [`Store::refresh`].
    pub(crate) fn refresh_verified(&mut self) -> Result<(), StoreError> {
        self.entries.verify_all(&*self.options.fs, &self.root)?;
        self.rebuild_if_stale()
    }

    fn rebuild_if_stale(&mut self) -> Result<(), StoreError> {
        if self.entries.is_stale() {
            let slug = self.state.campaign.slug().clone();
            self.state = self.entries.build(&slug)?;
        }
        Ok(())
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
        let mut all: Vec<Diagnostic> = self.state.file_diags.values().flatten().cloned().collect();
        all.extend(self.state.campaign.diagnostics().iter().cloned());
        all.extend(self.mark_diagnostics());
        all.sort();
        all
    }

    /// One `mark_target` per mark that names a criterion neither in its file nor in an amendment
    /// that removed it: a mark is a declared id link like a reference.
    fn mark_diagnostics(&self) -> Vec<Diagnostic> {
        let removed = removed_items(self.state.amendments.values());
        self.state
            .campaign
            .nodes()
            .flat_map(|node| mark_diagnostics_of(node, &removed))
            .collect()
    }

    /// The op index: which records carry each `op_id` (`store.md`, §Cache).
    #[must_use]
    pub fn ops(&self) -> &OpIndex {
        &self.state.ops
    }

    /// The reverse link index.
    #[must_use]
    pub fn reverse(&self) -> &ReverseIndex {
        &self.state.reverse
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
        self.state.revs.get(id)
    }

    /// The `tree_rev` of the nodes as read.
    #[must_use]
    pub fn tree_rev(&self) -> TreeRev {
        rev::tree_rev(&self.state.revs)
    }

    /// The `SubtreeRev` of a node and its descendants; `None` for a node that is not loaded.
    #[must_use]
    pub fn subtree_rev(&self, id: &NodeId) -> Option<SubtreeRev> {
        self.state.campaign.get(id)?;
        Some(rev::subtree_rev(
            self.state.campaign.subtree(id),
            &self.state.revs,
        ))
    }
}
