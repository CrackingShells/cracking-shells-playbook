//! The write algorithm (`store.md`, §Write order) and the primitives built on it.
//!
//! Every primitive runs the same steps under the writer lock: recover, read the campaign from
//! disk, replay a known `op_id`, check revisions and structure, build every after-image, apply
//! the effects in the order of the three rules, and bring the in-memory state up to date from
//! what was written. A single operation is a batch of one.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::time::SystemTime;

use rdm_schema::campaign::{Campaign, Diagnostic, Inverse, TreeRead};
use rdm_schema::diff::{diff, is_state};
use rdm_schema::error::{Current, Rule, StoreError};
use rdm_schema::ids::{AmendmentId, CommentId, Name, NodeId, OpId, OrderKey, Rev};
use rdm_schema::links::{LINKS, OnDelete, Record, RecordRef};
use rdm_schema::ops::{
    BatchOp, CommentOp, Commented, CreateOp, DeleteOp, Deleted, Header, Op, OpResult, Position,
    Receipt, RelocateOp, ReplaceOp, Request, Written,
};
use rdm_schema::scope::is_structural;
use rdm_schema::stored::{Amendment, Change, ChangeOp, Comment, Node};
use rdm_schema::validate::check_node;
use rdm_schema::visits::{VisitKind, visit, visit_n};
use rdm_schema::{FORMAT_VERSION, version_string};
use serde_json::Value;

use crate::cache::Published;
use crate::clock::{rfc3339, unix_ms};
use crate::codec::{decode, encode, json_value};
use crate::fs::Fs;
use crate::intent::{self, Intent, IntentEffect, Pending};
use crate::journal::Since;
use crate::layout::{self, RecordKind};
use crate::lock::{Lock, Role, take};
use crate::order::{MAX_KEY_LEN, between, spread};
use crate::publish;
use crate::rev::{self, Revisions};
use crate::store::{Baseline, OpRef, State, Store, dir_stats, io_error, settled_dir_stats};
use crate::watch::Delivered;
use std::sync::Arc;

fn request_fault(rule: Rule, detail: impl Into<String>) -> StoreError {
    StoreError::invalid_request(rule, detail)
}

fn node_fault(id: &NodeId, rule: Rule, detail: impl Into<String>) -> StoreError {
    StoreError::invalid(RecordKind::Node.logical(id), rule, detail)
}

fn not_found(id: &NodeId) -> StoreError {
    StoreError::NotFound {
        target: RecordRef::Node(id.clone()),
    }
}

/// Sets the stamp of an after-image: a write always writes the current version.
fn stamp(node: &mut Node) {
    let v = version_string(FORMAT_VERSION);
    match node {
        Node::Directory(d) => d.schema_version = v,
        Node::Leaf(l) => l.schema_version = v,
    }
}

/// What an existing target of a `Create` effect means to [`Store::apply_effect`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExistingCreate {
    /// A live write: the file is somebody else's, so the create is a `duplicate_id` collision.
    Collision,
    /// A recovery: the interrupted run may have written the file already. A put or a create whose
    /// destination holds these bytes is skipped, and a create over other bytes stops recovery.
    Resume,
}

/// Who appends to the journal.
#[derive(Clone, Copy)]
enum Appended {
    /// A recovery, redoing an interrupted write.
    Recovered,
    /// A write whose state was validated; `outside` is whether the catch-up found a change the
    /// journal had not recorded.
    Written { outside: bool },
}

/// What [`Store::validate_reads`] found.
enum Validated {
    /// The state holds what the write reads.
    Valid,
    /// The journal cannot say what changed (`outside: false`), or a change it did not record was
    /// seen (`outside: true`): the caller catches up with the lock released.
    Gap { outside: bool },
    /// The files read changed the entries, so the derived views lag them: the caller rebuilds
    /// them with the lock released (R2), never here.
    Stale,
}

/// How many times a write catches up (`Store::catch_up`) with the lock released before it does the
/// rest under the lock (`Store::catch_up_locked`): it takes the lock once, and once more after each
/// catch-up, so at most `MAX_CATCH_UPS + 1` takes.
pub const MAX_CATCH_UPS: u8 = 2;

/// The state a write keeps between its passes at the lock (R2): the lock itself, which a pass
/// that catches up releases, the instant its holder record names at every take, the baseline
/// recorded before that pass, and the count of passes.
struct Passes {
    lock: Option<Lock>,
    /// The proof of the write's barrier, until the first pass drains with it.
    delivered: Option<Delivered>,
    /// The one reading of the store's clock a write makes for its lock ([`Store::lock_at`]).
    at: std::time::SystemTime,
    baseline: Option<Baseline>,
    made: u8,
    /// The write did its catch-up under the lock (`Store::catch_up_locked`).
    locked: bool,
    /// A change the journal did not record was met (`Validated::Gap { outside: true }`).
    outside: bool,
}

/// What a recovery did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Recovered {
    /// Intent records redone to the end and removed, oldest first.
    pub redone: Vec<String>,
    /// Records that did not decode and were removed.
    pub undecodable: Vec<String>,
    /// Stray files removed from `.rdm/tmp/`.
    pub stray_temp_files: usize,
}

/// The state a request is applied to: a copy of the campaign as read from disk that each op of
/// the batch changes in turn, with the record of what the ops did.
struct Working {
    /// What each mutator undid, oldest first: replayed newest first it restores the campaign.
    undo: Vec<Inverse>,
    /// Every node the batch changed, as it was before the first change (`None`: it did not
    /// exist). The nodes a plan rewrites, and the parents a delete read, come from here.
    before: BTreeMap<NodeId, Option<Node>>,
    /// Whether the campaign had a validated root before the batch.
    root_before: bool,
    /// Nodes created by this batch, in creation order (parents first).
    created: Vec<NodeId>,
    changes: Vec<Change>,
    /// The comments the ops add: the id minted for each, the node it is on, its text.
    comments: Vec<(CommentId, NodeId, Vec<String>)>,
    results: Vec<OpResult>,
    /// A create, relocate or delete was applied: the batch needs a note.
    structural: bool,
    snapshot: serde_json::Map<String, Value>,
    /// The nodes the ops removed, deepest first, in the order they are unlinked.
    removed: Vec<NodeId>,
}

impl Working {
    /// Applies `node` to the campaign and logs its inverse. O(log n + k + d + r).
    fn insert(&mut self, campaign: &mut Campaign, node: Node) {
        let inverse = campaign.insert(node);
        self.record(inverse);
    }

    /// Removes `id` and its subtree from the campaign, logs the inverse, and returns the ids
    /// removed in pre-order.
    fn remove_subtree(&mut self, campaign: &mut Campaign, id: &NodeId) -> Vec<NodeId> {
        let (removed, inverse) = campaign.remove_subtree(id);
        self.record(inverse);
        removed
    }

    fn record(&mut self, inverse: Inverse) {
        for (id, prior) in inverse.entries() {
            self.before
                .entry(id.clone())
                .or_insert_with(|| prior.clone());
        }
        self.undo.push(inverse);
    }
}

/// Everything a validated request will write, in the order it is written.
struct Plan {
    effects: Vec<IntentEffect>,
    puts: Vec<Node>,
    creates: Vec<Node>,
    deletes: Vec<NodeId>,
    comments: Vec<Comment>,
    amendment: Option<Amendment>,
}

impl Store {
    fn fs(&self) -> &dyn Fs {
        &*self.options.fs
    }

    fn now(&self) -> std::time::SystemTime {
        (self.options.clock)()
    }

    fn ulid(&mut self) -> String {
        let ms = unix_ms((self.options.clock)());
        self.ulids.mint(ms, &mut *self.options.rng)
    }

    /// A minted ULID as the id type of a record. The minter builds 26 characters of the ULID
    /// alphabet, which always parse.
    fn mint<T, E: std::fmt::Debug>(&mut self, parse: impl FnOnce(&str) -> Result<T, E>) -> T {
        parse(&self.ulid()).expect("a minted ULID is well formed")
    }

    /// Takes the writer lock, naming the holder in the record it leaves.
    fn lock(&self) -> Result<Lock, StoreError> {
        self.lock_at(self.now())
    }

    /// [`Store::lock`], with the instant the holder record names given. A write that retakes the
    /// lock after a catch-up names the instant it read once, so the number of readings of the
    /// store's clock is the same for every write: what a catch-up does depends on what the OS
    /// reported, and a clock that counts its readings (the generator's) would otherwise stamp the
    /// same write differently from one run to the next.
    fn lock_at(&self, at: std::time::SystemTime) -> Result<Lock, StoreError> {
        take(&self.root, Role::Writer, self.options.lock_timeout, at)
    }

    /// [`Store::lock_migrated_at`], at the clock's reading now.
    fn lock_migrated(&mut self) -> Result<Lock, StoreError> {
        let at = self.now();
        self.lock_migrated_at(at)
    }

    /// [`Store::lock_at`], then the migration to the current publish form if the working directory
    /// has not got it. Every writer of a record, and a recovery, takes the lock through here.
    fn lock_migrated_at(&mut self, at: std::time::SystemTime) -> Result<Lock, StoreError> {
        let lock = self.lock_at(at)?;
        // The republished files have the bytes the cache holds under another identity, so no read
        // is wrong while the watcher has not told of it, and the next write's node check sees it.
        self.migrate_publish_form()?;
        Ok(lock)
    }

    /// The one-time migration of a working directory to the publish form 2
    /// ([`layout::PUBLISH_FORM_MARKER_FILE`]), under the writer lock just taken. macOS reports
    /// the unlink of a file only if it came by rename (an `Fs::rename_new`, or a replace), and a
    /// record published by hard link by an older engine is not: a handle opened before its removal
    /// would list it forever. So every record file is republished by replace-by-rename of its own
    /// bytes, which gives it a new inode, and the marker is written last. A crash leaves no marker
    /// and the next writer redoes it, each replace being atomic and of identical content, so a
    /// reader never sees a torn file. Readers never write, so a reader-only handle opened before
    /// any writer migrated still misses the removal of a legacy node (`store.md`, Notification).
    /// Other platforms report every unlink and need none.
    fn migrate_publish_form(&mut self) -> Result<(), StoreError> {
        if !cfg!(target_os = "macos") {
            return Ok(());
        }
        // The lock bypasses `Fs` (`lock.rs`), and so does this check: it is a stat of one name per
        // write, no row of the signature of a write.
        if self.publish_form_seen {
            return Ok(());
        }
        let marker = layout::publish_form_marker_path(&self.root);
        if std::fs::symlink_metadata(&marker).is_ok() {
            self.publish_form_seen = true;
            return Ok(());
        }
        let (fs, tier) = (self.fs(), self.options.durability);
        let tmp = layout::tmp_dir(&self.root);
        let mut republished = false;
        for kind in [RecordKind::Node, RecordKind::Comment, RecordKind::Amendment] {
            let dir = kind.dir_path(&self.root);
            let names = match fs.list_dir(&dir) {
                Ok(names) => names,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(io_error(kind.dir(), &e)),
            };
            for name in names.iter().filter(|n| kind.is_record_file(n)) {
                let file = kind.logical_of_file(name);
                let path = dir.join(name);
                let bytes = match fs.read(&path) {
                    Ok(bytes) => bytes,
                    // Gone since the listing: an external removal.
                    Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                    Err(e) => return Err(io_error(&file, &e)),
                };
                // One file at a time, its bytes synced before the rename; the directories are
                // synced once, below, and not once per file, which is what a `put` would do.
                let staged = crate::fs::stage(fs, &tmp, &bytes)
                    .and_then(|staged| {
                        let renamed = fs
                            .sync_file(&staged, tier)
                            .and_then(|()| fs.rename(&staged, &path));
                        if renamed.is_err() {
                            let _ = fs.remove_file(&staged);
                        }
                        renamed
                    })
                    .map_err(|e| io_error(&file, &e));
                staged?;
                republished = true;
            }
            if republished {
                fs.sync_dir(&dir, tier)
                    .map_err(|e| io_error(kind.dir(), &e))?;
            }
        }
        if republished {
            fs.sync_dir(&tmp, tier)
                .map_err(|e| io_error(layout::TMP_NAME, &e))?;
        }
        publish::put(fs, &marker, &tmp, b"2\n", tier)
            .map_err(|e| io_error(layout::PUBLISH_FORM_MARKER_NAME, &e))?;
        self.publish_form_seen = true;
        Ok(())
    }

    /// Brings `.rdm/snapshot` up to the files of this write: after
    /// `commit`, with the lock still held. The snapshot is derived data and the write is
    /// already on disk, so a failure here is not the write's: a reader finds the files it did not
    /// reach by their signatures.
    fn publish_written(&mut self, plan: &Plan) {
        let files: BTreeSet<(RecordKind, String)> = plan
            .effects
            .iter()
            .filter_map(|e| RecordKind::from_logical(e.path()))
            .map(|(kind, name)| (kind, name.to_owned()))
            .collect();
        let _ = crate::snapshot::publish_written(self, &files);
    }

    /// Publishes the whole store to `.rdm/snapshot` under the writer lock, after revalidating it:
    /// the first snapshot of a campaign.
    pub(crate) fn publish_snapshot(&mut self) -> Result<(), StoreError> {
        // No migration here: the snapshot is derived data, no record is published, and a campaign
        // whose files a snapshot publisher leaves alone stays as it was (the bench's pure cells).
        let _lock = self.lock()?;
        self.publish_snapshot_to(
            &layout::snapshot_path(&self.root),
            crate::clock::unix_ms(SystemTime::now()),
        )
    }

    /// Revalidates the store against the files and publishes all of it to `path`. The caller holds
    /// the writer lock when `path` is the live snapshot; a rebuild writes a side file with none.
    /// `at_ms` is when the store began to be brought up to the files, which the snapshot records
    /// as its sweep.
    pub(crate) fn publish_snapshot_to(
        &mut self,
        path: &std::path::Path,
        at_ms: u64,
    ) -> Result<(), StoreError> {
        self.refresh_for_write()?;
        crate::snapshot::publish_full(self, at_ms, path)
    }

    /// Makes sure `.rdm/.gitignore` holds `*`, so the repository needs no entry of its own.
    fn ignore_scratch(&self) -> Result<(), StoreError> {
        let path = layout::gitignore_path(&self.root);
        match self.fs().read(&path) {
            Ok(_) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => publish::put(
                self.fs(),
                &path,
                &layout::tmp_dir(&self.root),
                b"*\n",
                self.options.durability,
            )
            .map_err(|e| io_error(layout::GITIGNORE_NAME, &e)),
            Err(e) => Err(io_error(layout::GITIGNORE_NAME, &e)),
        }
    }

    /// Recovery, under the lock (`store.md`, §Intent and recovery): remove the stray temporary
    /// files, redo every intent record oldest first, remove the records.
    pub(crate) fn recover_locked(&mut self) -> Result<Recovered, StoreError> {
        let fs_owner = Arc::clone(&self.options.fs);
        let fs: &dyn Fs = &*fs_owner;
        let tier = self.options.durability;
        let mut report = Recovered::default();
        let mut stale_checked = false;
        let tmp = layout::tmp_dir(&self.root);
        match fs.list_dir(&tmp) {
            Ok(names) => {
                for name in names {
                    match fs.remove_file(&tmp.join(&name)) {
                        Ok(()) => report.stray_temp_files += 1,
                        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                        Err(e) => return Err(io_error(&layout::tmp_file_name(&name), &e)),
                    }
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(io_error(layout::TMP_NAME, &e)),
        }
        let pending =
            intent::pending(fs, &self.root).map_err(|e| io_error(layout::INTENT_NAME, &e))?;
        for p in pending {
            let file = layout::intent_record_name(p.ulid());
            match p {
                Pending::Newer { found, .. } => {
                    let found = u16::try_from(found).unwrap_or(u16::MAX);
                    return Err(StoreError::NewerFormat {
                        found: (0, found, 0),
                        supported: (
                            0,
                            u16::try_from(intent::INTENT_FORMAT).unwrap_or(u16::MAX),
                            0,
                        ),
                        file,
                    });
                }
                Pending::Undecodable { ulid } => {
                    intent::complete(fs, &self.root, &ulid, tier)
                        .map_err(|e| io_error(&file, &e))?;
                    report.undecodable.push(ulid);
                }
                Pending::Record { ulid, intent }
                    if !intent.effects.iter().all(effect_path_is_ours) =>
                {
                    // A record that names a file outside the campaign's records does not decode.
                    intent::complete(fs, &self.root, &ulid, tier)
                        .map_err(|e| io_error(&file, &e))?;
                    report.undecodable.push(ulid);
                }
                Pending::Record { ulid, intent } => {
                    if !stale_checked {
                        stale_checked = true;
                        // The records appended below carry the directories' stats as they are
                        // now: an outside change the header does not account for would be taken
                        // for accounted. The journal is dropped first, and everyone catches up.
                        if self
                            .journal
                            .position()
                            .is_some_and(|h| h.dir_stats != dir_stats(fs, &self.root))
                        {
                            self.forget_journal();
                        }
                    }
                    for effect in &intent.effects {
                        self.apply_effect(effect, ExistingCreate::Resume)
                            .map_err(|e| name_intent_record(e, &file))?;
                    }
                    // What was redone is recorded before its intent goes: a crash in between
                    // leaves the intent, and the next recovery records it again.
                    self.journal_append(&intent.effects, Appended::Recovered);
                    intent::complete(fs, &self.root, &ulid, tier)
                        .map_err(|e| io_error(&file, &e))?;
                    report.redone.push(ulid);
                }
            }
        }
        Ok(report)
    }

    /// Applies one effect of a plan, live or recovered. A put replaces. A delete skips a file that
    /// is gone. A create over an existing file is what `existing` says.
    fn apply_effect(
        &self,
        effect: &IntentEffect,
        existing: ExistingCreate,
    ) -> Result<(), StoreError> {
        let (fs, tier) = (self.fs(), self.options.durability);
        let tmp = layout::tmp_dir(&self.root);
        let path = effect.path();
        let dest = layout::record_path(&self.root, path);
        let io_err = |e: io::Error| io_error(path, &e);
        let holds = |bytes: &str| fs.read(&dest).is_ok_and(|b| b == bytes.as_bytes());
        match effect {
            IntentEffect::Put { bytes, .. } => {
                if existing == ExistingCreate::Resume && holds(bytes) {
                    return Ok(());
                }
                publish::put(fs, &dest, &tmp, bytes.as_bytes(), tier).map_err(io_err)
            }
            IntentEffect::Create { bytes, .. } => {
                if existing == ExistingCreate::Resume {
                    match fs.read(&dest) {
                        Ok(b) if b == bytes.as_bytes() => return Ok(()),
                        Ok(_) => {
                            return Err(StoreError::invalid(
                                path,
                                Rule::DuplicateId,
                                "recovery found other bytes where it must create a file",
                            ));
                        }
                        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                        Err(e) => return Err(io_err(e)),
                    }
                }
                publish::create(fs, &dest, &tmp, bytes.as_bytes(), tier).map_err(|e| {
                    if e.kind() == io::ErrorKind::AlreadyExists {
                        StoreError::invalid(path, Rule::DuplicateId, "the file already exists")
                    } else {
                        io_err(e)
                    }
                })
            }
            IntentEffect::Del { .. } => publish::del(fs, &dest, tier).map_err(io_err),
        }
    }

    // -----------------------------------------------------------------------------------------
    // The write algorithm

    fn run(
        &mut self,
        header: &Header,
        ops: &[Op],
        expected_tree_rev: Option<&rdm_schema::ids::TreeRev>,
        in_batch: bool,
        dry_run: bool,
    ) -> Result<Receipt<Vec<OpResult>>, StoreError> {
        crate::span!(crate::span::CALL, "store.run");
        let wrap = |index: usize, e: StoreError| {
            if in_batch {
                StoreError::InBatch {
                    index,
                    source: Box::new(e),
                }
            } else {
                e
            }
        };
        // 1. Take the lock. 2. Recover. 3. Validate what the write reads against the journal. The
        // guard releases the lock on every return. A dry run writes nothing, so it takes the plain
        // lock: the migration waits for the first real write.
        // The barrier comes before the lock (macOS; free elsewhere): when it returns, the stream has
        // reported everything changed before this call. Its proof is what the drain, under the
        // lock, needs (`Delivered`), so the order is the compiler's. The drain is under the lock, so
        // an outside edit has only the hold's length to land unseen in, not the lock wait's too.
        let delivered = {
            crate::span!(crate::span::IO, "run.barrier");
            self.entries.barrier_for_write(&self.root)
        };
        let at = self.now();
        let mut passes = Passes {
            lock: Some(self.take_writer(dry_run, at)?),
            at,
            delivered: Some(delivered),
            baseline: None,
            made: 0,
            locked: false,
            outside: false,
        };
        let began = loop {
            // The instant the entries this write publishes count as read at (`store.md`,
            // §Cache).
            let began = std::time::SystemTime::now();
            // The one drain of the write, on the first pass: the later passes keep what it found
            // (`Entries::unvouched`).
            if let Some(proof) = passes.delivered.take() {
                self.entries.settle_for_write(&self.root, proof);
            }
            self.ignore_scratch()?;
            let report = self.recover_locked()?;
            let recovered = !report.redone.is_empty();
            if recovered {
                self.entries.changed_unreported();
            }
            if passes.made == 0 || recovered {
                self.last_recovered = Some(report);
            }
            match self.validate_reads(ops, passes.baseline.as_ref(), recovered)? {
                Validated::Valid => break began,
                Validated::Gap { outside } => {
                    passes.outside |= outside;
                    self.catch_up(&mut passes, dry_run, true)?;
                }
                Validated::Stale => self.catch_up(&mut passes, dry_run, false)?,
            }
            // The catch-up under the lock ends the validation: no writer appends while it is held,
            // and what lands meanwhile is not owed to this write (`catch_up_locked`). What the
            // passes left unread is read here, since the gap sent them past `validate_reads`: the
            // files the first drain named and the read set, which an edit completed before the
            // call may have changed in place (a comment is checked by name only).
            if passes.locked {
                let exact = !self.entries.is_stale();
                let unvouched = self.entries.unvouched();
                self.read_reported(ops, BTreeSet::new(), exact, unvouched, true)?;
                break began;
            }
        };
        // 3.1 Replay.
        if let Some(op_id) = &header.op_id
            && let Some(receipt) = self.replay(op_id, ops)?
        {
            return Ok(receipt);
        }
        // The revision of the whole campaign, when presented.
        if let Some(expected) = expected_tree_rev {
            let current = {
                crate::span!(crate::span::COMPUTE, "run.tree_rev");
                self.tree_rev()
            };
            if *expected != current {
                return Err(StoreError::Stale {
                    current: Current::Tree { tree_rev: current },
                });
            }
        }
        let mut w = Working {
            undo: Vec::new(),
            before: BTreeMap::new(),
            root_before: self.state.campaign.root().is_some(),
            created: Vec::new(),
            changes: Vec::new(),
            comments: Vec::new(),
            results: Vec::new(),
            structural: false,
            snapshot: serde_json::Map::new(),
            removed: Vec::new(),
        };
        self.state.campaign.mark();
        let plan = match self.stage(&mut w, header, ops, in_batch, &wrap) {
            Ok(plan) => plan,
            Err(e) => {
                self.rollback(&mut w);
                return Err(e);
            }
        };
        let outside = passes.outside;
        if dry_run {
            self.rollback(&mut w);
            let tree_rev = {
                crate::span!(crate::span::COMPUTE, "run.tree_rev");
                self.tree_rev()
            };
            return Ok(Receipt {
                result: w.results,
                amendment: None,
                tree_rev,
                replayed: false,
            });
        }
        // 5. Apply. 6. Bring the state up to date from what was written.
        let amendment = plan.amendment.as_ref().map(|a| a.id.clone());
        let applied = {
            crate::span!(crate::span::IO, "run.apply_plan");
            self.apply_plan(&plan, outside)
        };
        if let Err(e) = applied {
            self.rollback(&mut w);
            // Whatever was written is on disk: drop the entries of every path the plan touched,
            // not guessed, and read them again, with the lock released: the rebuild is O(n).
            for effect in &plan.effects {
                self.entries.forget(effect.path());
            }
            if let Some(held) = passes.lock.take() {
                held.release();
            }
            let _ = self.refresh();
            return Err(e);
        }
        {
            crate::span!(crate::span::COMPUTE, "run.commit");
            self.commit(&w, &plan, began);
        }
        {
            crate::span!(crate::span::IO, "run.publish_snapshot");
            self.publish_written(&plan);
        }
        let tree_rev = {
            crate::span!(crate::span::COMPUTE, "run.tree_rev");
            self.tree_rev()
        };
        Ok(Receipt {
            result: w.results,
            amendment,
            tree_rev,
            replayed: false,
        })
    }

    /// The nodes a request reads or rewrites, whose files a write validates (I5): the ones it names,
    /// a deleted node's subtree, and for each place a node takes or leaves what the structural
    /// rules read there (`scope_of`): the parent, its children (siblings), its ancestors, the root
    /// candidates, and the targets of the references the request introduces. The siblings a
    /// rebalance renumbers are the parent's children, so they are in the set, and so is every file
    /// the plan rewrites: a replace rewrites its own node, a relocate and a create rebalance only
    /// under a parent `place` has added, and a replace cannot change `parent_id`, `name` or `order`.
    fn read_set(&self, ops: &[Op]) -> BTreeSet<NodeId> {
        let campaign = &self.state.campaign;
        let mut out = BTreeSet::new();
        let place = |out: &mut BTreeSet<NodeId>, parent: Option<&NodeId>| {
            let Some(parent) = parent else { return };
            out.insert(parent.clone());
            out.extend(campaign.children(parent).iter().cloned());
            let mut at = campaign.parent(parent);
            while let Some(a) = at.filter(|a| out.insert((*a).clone())) {
                at = campaign.parent(a);
            }
        };
        let roots = |out: &mut BTreeSet<NodeId>| {
            out.extend(campaign.root().cloned());
            out.extend(campaign.named_roots().cloned());
        };
        for op in ops {
            match op {
                Op::Replace(r) => {
                    out.insert(r.node.id().clone());
                    out.extend(reference_targets(&r.node));
                }
                Op::Create(c) => {
                    out.insert(c.node.id().clone());
                    out.extend(reference_targets(&c.node));
                    place(&mut out, c.node.parent_id());
                    roots(&mut out);
                }
                Op::Relocate(r) => {
                    out.insert(r.id.clone());
                    place(&mut out, campaign.parent(&r.id));
                    place(&mut out, r.parent_id.as_ref());
                    roots(&mut out);
                }
                Op::Delete(d) => {
                    out.insert(d.id.clone());
                    out.extend(campaign.subtree(&d.id).cloned());
                    place(&mut out, campaign.parent(&d.id));
                }
                Op::Comment(c) => {
                    out.insert(c.node_id.clone());
                }
            }
        }
        out
    }

    /// Takes the writer lock for a write: the plain lock for a dry run, which writes nothing, the
    /// migrating one for a write.
    fn take_writer(
        &mut self,
        dry_run: bool,
        at: std::time::SystemTime,
    ) -> Result<Lock, StoreError> {
        if dry_run {
            self.lock_at(at)
        } else {
            self.lock_migrated_at(at)
        }
    }

    /// I5: brings the state up to what other writers did and reads the files the write reads from
    /// the disk, under the lock, without a pass over the campaign. What other processes changed
    /// comes from the change journal since the position the state holds (`Journal::since`); an
    /// outside create or delete from the three directory stats against the journal's header; an
    /// outside edit of a file the write reads from the forced reread of the read set; a git
    /// operation and a lost watcher from [`Entries::unvouched`]. `recovered` is whether this write
    /// redid an interrupted one first. When the journal cannot say (a
    /// [`Gap`](Validated::Gap)) nothing is read here: the caller catches up with the lock released
    /// (R2). Returns the ids read.
    fn validate_reads(
        &mut self,
        ops: &[Op],
        pass: Option<&Baseline>,
        recovered: bool,
    ) -> Result<Validated, StoreError> {
        crate::span!(crate::span::IO, "run.validate_reads");
        let journal_gap = Validated::Gap { outside: false };
        let outside_gap = Validated::Gap { outside: true };
        let head = self.journal.position();
        let Some(base) = pass.copied().or(self.baseline) else {
            return Ok(journal_gap);
        };
        let (since, expected) = match (base.seq, head) {
            // After a catch-up with nobody writing meanwhile, the directories must stand as they
            // did when it began; the header's stats are those of the last write, which an outside
            // change the catch-up found has left behind.
            (Some(seq), Some(head)) if pass.is_some() && head.seq == seq => {
                (Some((Some(seq), head.seq)), base.dirs)
            }
            (Some(seq), Some(head)) => (Some((Some(seq), head.seq)), head.dir_stats),
            (None, None) => (None, base.dirs),
            // The handle opened before any write made the journal. The watcher, drained after the
            // barrier, names what changed before the call, but FSEvents is not guaranteed to have
            // delivered the files of a writer that released after the barrier and before this
            // lock: its records are in the journal, which is new, so they are all applied, from
            // its first (`Journal::since_start`, O(changes); a ring that has wrapped since is a
            // gap). No node check, which is O(n): the journal names what the watcher missed. Its
            // first `seq` is random (`journal::new_base`), so the records cannot be asked for by a
            // position. Only for generation 0, the journal made where none ever existed: a
            // recreated one (`Journal::forget`, a failed append) does not hold the writes that
            // only the journal before it recorded, and a handle opened before the first cannot tell
            // what they were, so it is a gap. Only the first pass: a retake has a position. Not
            // when this write's
            // recovery redid an interrupted one: its files were written by this handle after the
            // drain, no watcher has named them, and the journal is the one that recovery made, so
            // only the node check finds them.
            (None, Some(head)) if pass.is_none() && !recovered && head.generation == 0 => {
                (Some((None, head.seq)), head.dir_stats)
            }
            _ => {
                return Ok(journal_gap);
            }
        };
        // What the drain at the first pass found (`Entries::settle_for_write`), taken after the
        // barrier on the same watcher, so it names every change made before the call. A watcher
        // that is not armed is a gap for ever, so after the catch-up a gap is not news: it only
        // means the watcher cannot vouch.
        let unvouched = self.entries.unvouched();
        if unvouched && pass.is_none() {
            return Ok(outside_gap);
        }
        let dirs = settled_dir_stats(&*self.options.fs, &self.root);
        if dirs != expected {
            return Ok(outside_gap);
        }
        // The views are exact until the rereads below: only then can they be brought up to the
        // files read, in O(changes), instead of rebuilt.
        let exact = !self.entries.is_stale();
        let mut read = BTreeSet::new();
        if let Some((seq, head_seq)) = since {
            match seq.map_or_else(|| self.journal.since_start(), |seq| self.journal.since(seq)) {
                Since::Gap => {
                    return Ok(journal_gap);
                }
                Since::Changes(files) if !files.is_empty() => {
                    let Some(named) = named_files(&files) else {
                        return Ok(journal_gap);
                    };
                    self.entries.reread(&*self.options.fs, &self.root, &named)?;
                    read = named;
                }
                Since::Changes(_) => {}
            }
            self.baseline = Some(Baseline {
                seq: Some(head_seq),
                dirs,
            });
        } else {
            // The position the dirs were stood against: a journal made since the open is now known.
            self.baseline = Some(Baseline {
                seq: head.map(|h| h.seq),
                dirs,
            });
        }
        self.read_reported(ops, read, exact, unvouched, false)
    }

    /// What the drain of the write named, read again, and, when the watcher could not vouch, the
    /// read set from the disk; the views brought up to it. `read` is what the caller already read
    /// again and applied to the entries, `exact` whether the views were exact before those rereads.
    /// Off the lock a stale view is the answer [`Validated::Stale`], for the caller to catch up
    /// from; under it (`locked`, after [`Store::catch_up_locked`]) the views are rebuilt here, since
    /// no pass follows.
    fn read_reported(
        &mut self,
        ops: &[Op],
        mut read: BTreeSet<(RecordKind, String)>,
        exact: bool,
        unvouched: bool,
        locked: bool,
    ) -> Result<Validated, StoreError> {
        // The files the drain named are read again, and nothing else: O(changes), whatever the
        // width of the parent a node is placed in.
        read.extend(
            self.entries
                .reread_reported(&*self.options.fs, &self.root)?,
        );
        if !unvouched {
            if self.entries.is_stale() && !(exact && self.apply_files(&read)) {
                if !locked {
                    return Ok(Validated::Stale);
                }
                self.rebuild_if_stale()?;
            }
            return Ok(Validated::Valid);
        }
        // The watcher cannot vouch (it is not armed, or the git stamp moved): the files the write
        // reads come from the disk, never from a signature, until the set is closed: what a stale
        // entry said about a subtree can name files the pass before did not read.
        let mut reread = BTreeSet::new();
        loop {
            // The read set is computed from the views: they must hold what was read.
            if self.entries.is_stale() {
                if !locked {
                    return Ok(Validated::Stale);
                }
                self.rebuild_if_stale()?;
            }
            let wanted: BTreeSet<NodeId> =
                self.read_set(ops).difference(&reread).cloned().collect();
            if wanted.is_empty() {
                break;
            }
            self.entries
                .reread_nodes(&*self.options.fs, &self.root, &wanted)?;
            reread.extend(wanted);
        }
        Ok(Validated::Valid)
    }

    /// R2: one pass of catching up, with nothing O(n) under the lock. Records where the journal
    /// and the directories stand, releases the lock, runs the node check when `node_check` (the
    /// journal could not say what changed) and rebuilds the views the entries have left behind,
    /// then retakes the lock, where `validate_reads` applies what the journal recorded meanwhile.
    /// The retake is a plain `take` with backoff, not a queue (R3 comes with `fair_lock`). A pass
    /// is repeated up to [`MAX_CATCH_UPS`] times; the next is made under the lock
    /// ([`Store::catch_up_locked`]), so that a write that is overtaken at every retake still ends.
    fn catch_up(
        &mut self,
        passes: &mut Passes,
        dry_run: bool,
        node_check: bool,
    ) -> Result<(), StoreError> {
        if passes.made == MAX_CATCH_UPS {
            return self.catch_up_locked(passes, node_check);
        }
        passes.made += 1;
        passes.baseline = Some(Baseline {
            seq: self.journal.position().map(|p| p.seq),
            dirs: settled_dir_stats(&*self.options.fs, &self.root),
        });
        if let Some(held) = passes.lock.take() {
            held.release();
        }
        if node_check {
            self.counts
                .event(crate::lock::observe::Event::JournalFallback);
            crate::span!(crate::span::CALL, "run.catch_up");
            self.entries
                .revalidate_nodes(&*self.options.fs, &self.root)?;
        }
        self.rebuild_if_stale()?;
        crate::lock::retaking();
        passes.lock = Some(self.take_writer(dry_run, passes.at)?);
        Ok(())
    }

    /// R1: the catch-up a write makes when [`MAX_CATCH_UPS`] retakes each found more to apply,
    /// done under the lock it holds, as the one pass that cannot be overtaken: optimistic retries
    /// make no progress while others keep writing, and the lock is what ends them (hybrid lock
    /// elision falls back to the lock the same way). What is left is the writes since the last
    /// catch-up, which `validate_reads` applies in O(changes), and the whole campaign only for
    /// what the journal cannot explain (a ring that wrapped, a watcher that lost events, an
    /// outside edit): R1's price for an outside event. Counted as a journal retry. The write
    /// proceeds on the state this establishes, with no second validation (`run`): an edit that
    /// lands during the hold is concurrent with the call, and exactness covers the edits completed
    /// before it began. The write is refused with `Locked` only when the lock itself cannot be had
    /// (`take_writer`).
    fn catch_up_locked(&mut self, passes: &mut Passes, node_check: bool) -> Result<(), StoreError> {
        passes.locked = true;
        self.counts.event(crate::lock::observe::Event::JournalRetry);
        if node_check {
            self.counts
                .event(crate::lock::observe::Event::JournalFallback);
            crate::span!(crate::span::CALL, "run.catch_up");
            self.entries
                .revalidate_nodes(&*self.options.fs, &self.root)?;
        }
        self.rebuild_if_stale()?;
        // No writer appends while the lock is held, so the position is the one the views now
        // hold; an outside edit has the hold's length to land unseen in, as at the first pass.
        passes.baseline = Some(Baseline {
            seq: self.journal.position().map(|p| p.seq),
            dirs: settled_dir_stats(&*self.options.fs, &self.root),
        });
        crate::lock::caught_up_locked();
        Ok(())
    }

    /// Brings the derived views up to the files `files` that were read again, with the views exact
    /// before the rereads, in O(changes): what another writer changed is applied as a write applies
    /// its own (`commit`) and not rebuilt (R2), so a retake that finds writes the journal recorded
    /// meanwhile finds nothing it must catch up with off the lock again. The campaign, the
    /// revisions, the reverse index, the op index and the file diagnostics follow the entries; a
    /// write-through of the entries brings them to the generation. Answers `false`, with the views
    /// as they were, for a change it does not apply (a comment or an amendment rewritten or removed,
    /// a record that breaks a rule of its own, a file that is not named after its id), and the
    /// caller rebuilds.
    fn apply_files(&mut self, files: &BTreeSet<(RecordKind, String)>) -> bool {
        crate::span!(crate::span::COMPUTE, "run.apply_files");
        let st = &self.state;
        let mut puts: Vec<(Node, Rev, Vec<Diagnostic>)> = Vec::new();
        let mut deletes: Vec<NodeId> = Vec::new();
        let mut comments: Vec<Comment> = Vec::new();
        let mut amendments: Vec<Amendment> = Vec::new();
        for (record, name) in files {
            let Some(stem) = RecordKind::id_of_file(name) else {
                return false;
            };
            match record {
                RecordKind::Node => {
                    let Ok(id) = NodeId::parse(stem) else {
                        return false;
                    };
                    let Some((node, rev, diags)) = self.entries.node_entry(name) else {
                        if st.campaign.get(&id).is_some() {
                            deletes.push(id);
                        }
                        continue;
                    };
                    if node.id() != &id || check_node(node).is_err() {
                        return false;
                    }
                    let held = st
                        .file_diags
                        .get(&RecordKind::Node.logical(&id))
                        .map_or(&[][..], Vec::as_slice);
                    if st.campaign.get(&id) != Some(node)
                        || st.revisions.revs.get(&id) != Some(rev)
                        || held != diags
                    {
                        puts.push((node.clone(), rev.clone(), diags.to_vec()));
                    }
                }
                RecordKind::Comment => {
                    let Ok(id) = CommentId::parse(stem) else {
                        return false;
                    };
                    match (self.entries.comment_entry(name), st.comments.get(&id)) {
                        (None, None) => {}
                        (Some((c, diags)), held) if c.id == id && diags.is_empty() => match held {
                            None => comments.push(c.clone()),
                            Some(old) if old == c => {}
                            Some(_) => return false,
                        },
                        _ => return false,
                    }
                }
                RecordKind::Amendment => {
                    let Ok(id) = AmendmentId::parse(stem) else {
                        return false;
                    };
                    match (self.entries.amendment_entry(name), st.amendments.get(&id)) {
                        (None, None) => {}
                        (Some((a, diags)), held) if a.id == id && diags.is_empty() => match held {
                            None => amendments.push(a.clone()),
                            Some(old) if old == a => {}
                            Some(_) => return false,
                        },
                        _ => return false,
                    }
                }
            }
        }
        let st = &mut self.state;
        let mut before: BTreeMap<NodeId, Option<Node>> = BTreeMap::new();
        for id in puts.iter().map(|(n, ..)| n.id()).chain(&deletes) {
            before.insert(id.clone(), st.campaign.get(id).cloned());
        }
        for (node, ..) in &puts {
            st.campaign.insert(node.clone());
        }
        for id in &deletes {
            st.campaign.remove(id);
        }
        restructure(
            &mut st.revisions,
            &st.campaign,
            &before,
            &deletes,
            puts.iter().map(|(n, ..)| n),
        );
        for (n, rev, diags) in puts {
            put_node_views(st, &n, rev, diags);
        }
        for id in &deletes {
            delete_node_views(st, id);
        }
        for c in comments {
            add_comment_views(st, c);
        }
        for a in amendments {
            add_amendment_views(st, a);
        }
        self.entries.settle(true);
        true
    }

    /// Records the files a write changed in the journal, then the stats of the three record
    /// directories: after the effects, before the intent record goes (a crash between the two
    /// leaves an intent that recovery redoes and records again). A journal that cannot be
    /// appended to never fails the write: the held position is dropped, so the next write catches
    /// up, and a journal that could not be made to say so poisons every position until an append
    /// works.
    fn journal_append(&mut self, effects: &[IntentEffect], by: Appended) {
        let fs = Arc::clone(&self.options.fs);
        let files: Vec<(&str, Option<crate::fs::FileStat>)> = effects
            .iter()
            .map(|e| {
                let stat = fs.stat(&layout::record_path(&self.root, e.path())).ok();
                (e.path(), stat)
            })
            .collect();
        // A write whose append failed is in no record: the header the next append writes would
        // carry directory stats that include it, and no other handle would catch it up.
        let after_failure = std::mem::take(&mut self.poisoned);
        if after_failure || matches!(by, Appended::Written { outside: true }) {
            // An outside change was caught up with that the journal never recorded: the header's
            // stats this append is about to write would hide it from every other process.
            // One that cannot be dropped stays poisoned.
            self.poisoned = !self.forget_journal() && after_failure;
        }
        let dirs = settled_dir_stats(&*fs, &self.root);
        match self.journal.append_positioned(&files, dirs) {
            Ok(position) => {
                // A write made on a state that is exact holds its own records; a recovery's
                // records are read back by the next validation.
                if matches!(by, Appended::Written { .. }) {
                    self.baseline = Some(Baseline {
                        seq: Some(position.seq),
                        dirs: position.dir_stats,
                    });
                }
            }
            Err(_) => {
                // A `JournalPoisoned` or any other failure: the journal may not say what this
                // write did, so no position is held on it (others see the stats or the file)
                // and the next append that works drops the journal first.
                self.poisoned = true;
                self.baseline = None;
            }
        }
    }

    /// An outside change the journal did not record was found: the journal is made unreadable (its
    /// generation kept, so that the next one is a new generation), so that every other process,
    /// whose directory stats may by now agree with the header of a later write, takes one catch-up
    /// rather than miss it.
    pub(crate) fn forget_journal(&self) -> bool {
        self.journal.forget()
    }

    /// 3.1: the first outcome of a known `op_id`, with nothing written. The result is rebuilt from
    /// the records, never made up: a request the records cannot answer is `op_id_reused`.
    fn replay(
        &self,
        op_id: &OpId,
        ops: &[Op],
    ) -> Result<Option<Receipt<Vec<OpResult>>>, StoreError> {
        let Some(records) = self.state.ops.records(op_id) else {
            return Ok(None);
        };
        let amendment = records.iter().find_map(|r| match r {
            OpRef::Amendment(id) => self.state.amendments.get(id),
            _ => None,
        });
        let mut comment_ids = records.iter().filter_map(|r| match r {
            OpRef::Comment(id) => Some(id.clone()),
            _ => None,
        });
        let names = |id: &NodeId, kinds: &[ChangeOp]| {
            amendment.is_some_and(|a| {
                a.changes
                    .iter()
                    .any(|c| &c.node_id == id && (kinds.is_empty() || kinds.contains(&c.op)))
            })
        };
        let reused = |what: String| request_fault(Rule::OpIdReused, what);
        let mut results = Vec::new();
        for op in ops {
            let result = match op {
                Op::Create(CreateOp { node, .. }) => {
                    let id = node.id();
                    if !names(id, &[ChangeOp::Add]) {
                        return Err(reused(format!("no record of this `op_id` created {id}")));
                    }
                    self.written(id)?
                }
                Op::Replace(ReplaceOp { node, .. }) => {
                    let id = node.id();
                    if !names(id, &[]) && !records.contains(&OpRef::History(id.clone())) {
                        return Err(reused(format!("no record of this `op_id` edited {id}")));
                    }
                    self.written(id)?
                }
                Op::Relocate(r) => {
                    if !names(&r.id, &[ChangeOp::Rename, ChangeOp::Move]) {
                        return Err(reused(format!("no record of this `op_id` moved {}", r.id)));
                    }
                    self.written(&r.id)?
                }
                Op::Delete(d) => {
                    let in_snapshot = amendment
                        .and_then(|a| a.snapshot.as_ref())
                        .is_some_and(|s| s.contains_key(d.id.as_str()));
                    if !names(&d.id, &[ChangeOp::Remove]) || !in_snapshot {
                        return Err(reused(format!(
                            "no record of this `op_id` removed {}",
                            d.id
                        )));
                    }
                    OpResult::Deleted(self.replayed_delete(&d.id, amendment))
                }
                Op::Comment(_) => match comment_ids.next() {
                    Some(id) => OpResult::Commented(Commented { id }),
                    None => {
                        return Err(reused(
                            "the request names more comments than carry this `op_id`".to_owned(),
                        ));
                    }
                },
            };
            results.push(result);
        }
        Ok(Some(Receipt {
            result: results,
            amendment: amendment.map(|a| a.id.clone()),
            tree_rev: self.tree_rev(),
            replayed: true,
        }))
    }

    /// The current revision of a node a replayed write names; a node that is gone cannot be
    /// answered.
    fn written(&self, id: &NodeId) -> Result<OpResult, StoreError> {
        match self.state.revisions.revs.get(id) {
            Some(rev) => Ok(OpResult::Written(Written {
                id: id.clone(),
                rev: rev.clone(),
            })),
            None => Err(request_fault(
                Rule::OpIdReused,
                format!("{id} is gone: the first result cannot be rebuilt"),
            )),
        }
    }

    /// The nodes a delete removed, read back from the snapshot of its amendment.
    fn replayed_delete(&self, id: &NodeId, amendment: Option<&Amendment>) -> Deleted {
        let mut removed = Vec::new();
        if let Some(snapshot) = amendment.and_then(|a| a.snapshot.as_ref()) {
            let parent_of = |key: &str| -> Option<String> {
                snapshot
                    .get(key)?
                    .get("parent_id")?
                    .as_str()
                    .map(str::to_owned)
            };
            let order_of = |key: &str| -> String {
                snapshot
                    .get(key)
                    .and_then(|v| v.get("order")?.as_str())
                    .unwrap_or("")
                    .to_owned()
            };
            let mut stack = vec![id.to_string()];
            while let Some(k) = stack.pop() {
                if !snapshot.contains_key(&k) || removed.iter().any(|r: &NodeId| r.as_str() == k) {
                    continue;
                }
                if let Ok(n) = NodeId::parse(&k) {
                    removed.push(n);
                }
                visit_n(VisitKind::State, snapshot.len());
                let mut kids: Vec<&String> = snapshot
                    .keys()
                    .filter(|c| parent_of(c).as_deref() == Some(&k))
                    .collect();
                kids.sort_by(|a, b| (order_of(a), a).cmp(&(order_of(b), b)));
                stack.extend(kids.into_iter().rev().cloned());
            }
        }
        Deleted {
            referrers: self.referrers_into(&removed),
            removed,
        }
    }

    /// The `Report`-class referrers outside `removed` that point into it.
    fn referrers_into(&self, removed: &[NodeId]) -> Vec<rdm_schema::links::Referrer> {
        let inside: BTreeSet<&NodeId> = removed.iter().collect();
        let mut out = Vec::new();
        for id in removed {
            for r in self.state.reverse.referrers(id) {
                let outside = !matches!(&r.from, RecordRef::Node(n) if inside.contains(n));
                if outside && LINKS[r.link].on_delete == OnDelete::Report {
                    out.push(r.clone());
                }
            }
        }
        out
    }

    fn apply_op(
        &mut self,
        w: &mut Working,
        header: &Header,
        op: &Op,
        in_batch: bool,
    ) -> Result<(), StoreError> {
        match op {
            Op::Replace(op) => self.op_replace(w, header, op, in_batch),
            Op::Create(op) => {
                op_create(&mut self.state.campaign, &self.state.revisions.revs, w, op)
            }
            Op::Relocate(op) => self.op_relocate(w, op, in_batch),
            Op::Delete(op) => self.op_delete(w, op, in_batch),
            Op::Comment(op) => self.op_comment(w, header, op, in_batch),
        }
    }

    /// The caller's revision of a node, judged against the disk. `None` is allowed only inside a
    /// batch, for a node the same batch created.
    fn check_expected(
        &self,
        w: &Working,
        id: &NodeId,
        expected: Option<&Rev>,
        in_batch: bool,
    ) -> Result<(), StoreError> {
        let created_here = w.created.contains(id);
        match expected {
            None if in_batch && created_here => Ok(()),
            None => Err(request_fault(
                Rule::ExpectedRevRequired,
                "`expected_rev` is required",
            )),
            Some(_) if created_here => Ok(()),
            Some(e) => match self.state.revisions.revs.get(id) {
                Some(current) if current == e => Ok(()),
                Some(current) => Err(StoreError::Stale {
                    current: Current::Node {
                        id: id.clone(),
                        rev: current.clone(),
                    },
                }),
                None => Err(not_found(id)),
            },
        }
    }

    fn op_replace(
        &mut self,
        w: &mut Working,
        header: &Header,
        op: &ReplaceOp,
        in_batch: bool,
    ) -> Result<(), StoreError> {
        let id = op.node.id().clone();
        let current = self
            .state
            .campaign
            .get(&id)
            .ok_or_else(|| not_found(&id))?
            .clone();
        self.check_expected(w, &id, op.expected_rev.as_ref(), in_batch)?;
        if !self.state.campaign.is_validated(&id) {
            return Err(node_fault(
                &id,
                Rule::UnvalidatedNode,
                "the node does not trace back to the root",
            ));
        }
        let mut after = op.node.clone();
        stamp(&mut after);
        if after.name() != current.name()
            || after.parent_id() != current.parent_id()
            || after.order() != current.order()
        {
            return Err(node_fault(
                &id,
                Rule::UseRelocate,
                "a replace cannot change `name`, `parent_id` or `order`",
            ));
        }
        if matches!(after, Node::Leaf(_)) && !self.state.campaign.children(&id).is_empty() {
            return Err(node_fault(
                &id,
                Rule::LeafHasChildren,
                "a node with children cannot become a leaf",
            ));
        }
        check_node(&after).map_err(|f| node_fault(&id, f.rule, f.detail))?;
        introduced_references_exist(&self.state.campaign, Some(&current), &after)?;
        introduced_marks_name_criteria(Some(&current), &after)?;
        let entries = diff(&current, &after);
        if header.note.is_none() && entries.iter().any(|c| !is_state(c)) {
            return Err(request_fault(
                Rule::NoteRequired,
                "a content edit needs a note",
            ));
        }
        w.changes.extend(entries);
        w.insert(&mut self.state.campaign, after.clone());
        w.results.push(OpResult::Written(Written {
            id,
            rev: rev::rev(&after),
        }));
        Ok(())
    }

    /// Applies the ops in place, checks the result and plans it. On an error the campaign is
    /// left as the ops made it: the caller rolls it back.
    fn stage(
        &mut self,
        w: &mut Working,
        header: &Header,
        ops: &[Op],
        in_batch: bool,
        wrap: &dyn Fn(usize, StoreError) -> StoreError,
    ) -> Result<Plan, StoreError> {
        {
            crate::span!(crate::span::COMPUTE, "run.apply");
            for (i, op) in ops.iter().enumerate() {
                self.apply_op(w, header, op, in_batch)
                    .map_err(|e| wrap(i, e))?;
            }
        }
        {
            crate::span!(crate::span::COMPUTE, "run.check_scoped");
            self.check_scoped(w, header).map_err(|e| wrap(0, e))?;
        }
        // 4. Every after-image, the amendment's ULID.
        Ok(self.plan(w, header))
    }

    /// Undoes what the batch did to the campaign, newest first: O(touched).
    fn rollback(&mut self, w: &mut Working) {
        crate::span!(crate::span::COMPUTE, "run.rollback");
        while let Some(inverse) = w.undo.pop() {
            self.state.campaign.undo(inverse);
        }
        w.before.clear();
    }

    /// The checks of the whole result, once all ops are applied. The diagnostics are the ones the
    /// batch changed (`Campaign::diag_delta`), never a scan of all of them.
    fn check_scoped(&self, w: &Working, header: &Header) -> Result<(), StoreError> {
        if let Some(note) = &header.note {
            if note.description.trim().is_empty() {
                return Err(request_fault(
                    Rule::NoteRequired,
                    "the note's description is blank",
                ));
            }
            if w.changes.is_empty() {
                return Err(request_fault(
                    Rule::EmptyEdit,
                    "a note with no change to record",
                ));
            }
        }
        if w.structural && header.note.is_none() {
            return Err(request_fault(
                Rule::NoteRequired,
                "a structure edit needs a note",
            ));
        }
        if let Some(d) = added_defect(&self.state.campaign, w.root_before) {
            return Err(StoreError::invalid(&d.file, d.rule, &d.detail));
        }
        Ok(())
    }

    /// Builds every after-image and the ordered effects: creates parents first, replaces, the
    /// amendment, deletes deepest first.
    fn plan(&mut self, w: &Working, header: &Header) -> Plan {
        crate::span!(crate::span::COMPUTE, "run.plan");
        let campaign = &self.state.campaign;
        // The campaign as it was on disk, for the nodes the batch changed and those it did not.
        let before = |id: &NodeId| match w.before.get(id) {
            Some(prior) => prior.as_ref(),
            None => campaign.get(id),
        };
        let stamped = version_string(FORMAT_VERSION);
        let mut creates = Vec::new();
        for id in &w.created {
            if let Some(n) = campaign.get(id) {
                creates.push(n.clone());
            }
        }
        let mut puts: Vec<Node> = Vec::new();
        for (id, prior) in &w.before {
            if let (Some(old), Some(n)) = (prior, campaign.get(id))
                && old != n
                && !w.created.contains(id)
            {
                puts.push(n.clone());
            }
        }
        // Deepest first along the `parent_id` chain as it is on disk before this write: a node
        // that a batch moved between two deleted subtrees still hangs from its old parent on
        // disk (it is deleted, so it is not rewritten), and the old parent must outlive it. A
        // cycle has no root to start from, so the removed ids themselves are the list. The sort
        // is stable: nodes of one depth keep the order `op_delete` listed them in.
        let mut seen = BTreeSet::new();
        let mut deletes: Vec<NodeId> = w
            .removed
            .iter()
            .filter(|id| before(id).is_some() && seen.insert((*id).clone()))
            .cloned()
            .collect();
        let depths = chain_depths(before, &deletes);
        deletes.sort_by_cached_key(|id| std::cmp::Reverse(depths[id]));
        let ts = rfc3339(self.now());
        let comments: Vec<Comment> = w
            .comments
            .iter()
            .map(|(id, node_id, text)| Comment {
                schema_version: stamped.clone(),
                id: id.clone(),
                node_id: node_id.clone(),
                ts: ts.clone(),
                actor: header.actor.clone(),
                text: text.clone(),
                op_id: header.op_id.clone(),
                extra: serde_json::Map::new(),
            })
            .collect();
        let amendment = header
            .note
            .as_ref()
            .filter(|_| !w.changes.is_empty())
            .map(|note| Amendment {
                schema_version: stamped.clone(),
                id: self.mint(AmendmentId::parse),
                legacy_id: None,
                ts: ts.clone(),
                actor: header.actor.clone(),
                description: note.description.clone(),
                source: note.source.clone(),
                op_id: header.op_id.clone(),
                correction: note.correction.then_some(true),
                changes: w.changes.clone(),
                snapshot: (!w.snapshot.is_empty()).then(|| w.snapshot.clone()),
                extra: serde_json::Map::new(),
            });

        let mut effects = Vec::new();
        {
            crate::span!(crate::span::COMPUTE, "run.encode");
            let text = |n: &Node| encode(n);
            let node_path = |n: &Node| RecordKind::Node.logical(&n.id());
            effects.extend(creates.iter().map(|n| IntentEffect::Create {
                path: node_path(n),
                bytes: text(n),
            }));
            effects.extend(comments.iter().map(|c| IntentEffect::Create {
                path: RecordKind::Comment.logical(&c.id),
                bytes: encode(c),
            }));
            effects.extend(puts.iter().map(|n| IntentEffect::Put {
                path: node_path(n),
                bytes: text(n),
            }));
            if let Some(a) = &amendment {
                effects.push(IntentEffect::Create {
                    path: RecordKind::Amendment.logical(&a.id),
                    bytes: encode(a),
                });
            }
            effects.extend(deletes.iter().map(|id| IntentEffect::Del {
                path: RecordKind::Node.logical(id),
            }));
        }
        Plan {
            effects,
            puts,
            creates,
            deletes,
            comments,
            amendment,
        }
    }

    /// Step 5: publish the intent first when two or more files change, then every effect in
    /// order, then remove the intent.
    fn apply_plan(&mut self, plan: &Plan, outside: bool) -> Result<(), StoreError> {
        let tier = self.options.durability;
        let multi = plan.effects.len() >= 2;
        let intent_ulid = if multi { Some(self.ulid()) } else { None };
        if let Some(ulid) = &intent_ulid {
            crate::span!(crate::span::IO, "apply_plan.intent");
            intent::begin(
                self.fs(),
                &self.root,
                ulid,
                &Intent::new(plan.effects.clone()),
                tier,
            )
            .map_err(|e| io_error(&layout::intent_record_name(ulid), &e))?;
        }
        {
            crate::span!(crate::span::IO, "apply_plan.publish");
            for (done, effect) in plan.effects.iter().enumerate() {
                if let Err(e) = self.apply_effect(effect, ExistingCreate::Collision) {
                    if matches!(e, StoreError::Invalid { .. }) {
                        self.take_back(&plan.effects[..done], intent_ulid.as_deref());
                    }
                    return Err(e);
                }
            }
        }
        self.journal_append(&plan.effects, Appended::Written { outside });
        if let Some(ulid) = &intent_ulid {
            crate::span!(crate::span::IO, "apply_plan.intent");
            intent::complete(self.fs(), &self.root, ulid, tier)
                .map_err(|e| io_error(&layout::intent_record_name(ulid), &e))?;
        }
        Ok(())
    }

    /// A create collided with a file another writer made after the lock was taken: the refusal
    /// leaves no file behind. The creates come first in a plan and nothing else was written, so
    /// the `done` effects are all creates this write made: they are deleted, recorded in the
    /// journal (the directories' stats moved, and the file that collided is one the journal never
    /// recorded, so the journal is dropped first: `forget_journal`) and the intent record goes, so
    /// that a recovery does not redo a refused write. A failure to take back leaves the intent for
    /// the recovery.
    fn take_back(&mut self, done: &[IntentEffect], intent_ulid: Option<&str>) {
        let tier = self.options.durability;
        if !done
            .iter()
            .all(|e| matches!(e, IntentEffect::Create { .. }))
        {
            return;
        }
        for effect in done {
            let dest = layout::record_path(&self.root, effect.path());
            if publish::del(self.fs(), &dest, tier).is_err() {
                return;
            }
        }
        // The collision is itself a change the journal never recorded: the stats it stamps would
        // carry the outside file, so the journal is dropped first and everyone catches up.
        self.journal_append(done, Appended::Written { outside: true });
        if let Some(ulid) = intent_ulid {
            let _ = intent::complete(self.fs(), &self.root, ulid, tier);
        }
    }

    /// Step 6: the cache is updated from what was written, never before it is on disk. The
    /// campaign already holds the after-state (the batch ran in place); the entries get the
    /// written values and a signature statted from the published path, and the derived views are
    /// updated in step.
    fn commit(&mut self, w: &Working, plan: &Plan, began: std::time::SystemTime) {
        let fs = Arc::clone(&self.options.fs);
        let at = Published {
            fs: &*fs,
            root: &self.root,
            began,
        };
        let (st, entries) = (&mut self.state, &mut self.entries);
        let mut in_step = true;
        restructure(
            &mut st.revisions,
            &st.campaign,
            &w.before,
            &plan.deletes,
            plan.puts.iter(),
        );
        for n in plan.creates.iter().chain(&plan.puts) {
            let rev = rev::rev(n);
            let text = encode(n);
            let diags = decode::<Node>(&RecordKind::Node.logical(n.id()), text.as_bytes())
                .map(|d| d.diagnostics)
                .unwrap_or_default();
            put_node_views(st, n, rev.clone(), diags.clone());
            in_step &= entries.wrote_node(&at, n, &text, rev, diags);
        }
        for id in &plan.deletes {
            delete_node_views(st, id);
            entries.deleted_node(id);
        }
        for c in &plan.comments {
            add_comment_views(st, c.clone());
            in_step &= entries.wrote_comment(&at, c, &encode(c));
        }
        if let Some(a) = &plan.amendment {
            add_amendment_views(st, a.clone());
            in_step &= entries.wrote_amendment(&at, a, &encode(a));
        }
        entries.settle(in_step);
    }

    // -----------------------------------------------------------------------------------------
    // The primitives

    /// See [`crate::cache::CachedCampaign::last_recovered`].
    #[must_use]
    pub(crate) fn last_recovered(&self) -> Option<&Recovered> {
        self.last_recovered.as_ref()
    }

    /// See [`crate::cache::CachedCampaign::recover`].
    pub(crate) fn recover(&mut self) -> Result<Recovered, StoreError> {
        let _lock = self.lock_migrated()?;
        self.ignore_scratch()?;
        let report = self.recover_locked()?;
        if !report.redone.is_empty() {
            self.entries.changed_unreported();
        }
        self.refresh()?;
        self.last_recovered = Some(report.clone());
        Ok(report)
    }

    /// See [`crate::cache::CachedCampaign::replace`].
    pub(crate) fn replace(
        &mut self,
        req: Request<ReplaceOp>,
    ) -> Result<Receipt<Written>, StoreError> {
        let one = self.run(&req.header, &[Op::Replace(req.op)], None, false, false)?;
        single(one, |r| match r {
            OpResult::Written(w) => Some(w),
            _ => None,
        })
    }
}

impl Store {
    /// See [`crate::cache::CachedCampaign::create`].
    pub(crate) fn create(
        &mut self,
        req: Request<CreateOp>,
    ) -> Result<Receipt<Written>, StoreError> {
        let one = self.run(&req.header, &[Op::Create(req.op)], None, false, false)?;
        single(one, |r| match r {
            OpResult::Written(w) => Some(w),
            _ => None,
        })
    }

    /// See [`crate::cache::CachedCampaign::move_node`].
    pub(crate) fn move_node(
        &mut self,
        req: Request<RelocateOp>,
    ) -> Result<Receipt<Written>, StoreError> {
        let one = self.run(&req.header, &[Op::Relocate(req.op)], None, false, false)?;
        single(one, |r| match r {
            OpResult::Written(w) => Some(w),
            _ => None,
        })
    }

    /// See [`crate::cache::CachedCampaign::delete_subtree`].
    pub(crate) fn delete_subtree(
        &mut self,
        req: Request<DeleteOp>,
    ) -> Result<Receipt<Deleted>, StoreError> {
        let one = self.run(&req.header, &[Op::Delete(req.op)], None, false, false)?;
        single(one, |r| match r {
            OpResult::Deleted(d) => Some(d),
            _ => None,
        })
    }

    /// See [`crate::cache::CachedCampaign::comment`].
    pub(crate) fn comment(
        &mut self,
        req: Request<CommentOp>,
    ) -> Result<Receipt<Commented>, StoreError> {
        let one = self.run(&req.header, &[Op::Comment(req.op)], None, false, false)?;
        single(one, |r| match r {
            OpResult::Commented(c) => Some(c),
            _ => None,
        })
    }

    /// See [`crate::cache::CachedCampaign::batch`].
    pub(crate) fn batch(
        &mut self,
        req: Request<BatchOp>,
    ) -> Result<Receipt<Vec<OpResult>>, StoreError> {
        let BatchOp {
            expected_tree_rev,
            ops,
            dry_run,
        } = req.op;
        self.run(&req.header, &ops, expected_tree_rev.as_ref(), true, dry_run)
    }

    fn op_relocate(
        &mut self,
        w: &mut Working,
        op: &RelocateOp,
        in_batch: bool,
    ) -> Result<(), StoreError> {
        let id = op.id.clone();
        let current = self
            .state
            .campaign
            .get(&id)
            .ok_or_else(|| not_found(&id))?
            .clone();
        self.check_expected(w, &id, op.expected_rev.as_ref(), in_batch)?;
        if op.name.is_none() && op.parent_id.is_none() && op.position.is_none() {
            return Err(request_fault(
                Rule::NothingToDo,
                "none of `name`, `parent_id`, `position` is given",
            ));
        }
        let is_root = current.parent_id().is_none();
        if is_root {
            if op.parent_id.is_some() || op.position.is_some() {
                return Err(node_fault(
                    &id,
                    Rule::RootDeleteOrMove,
                    "the root takes no parent and no order",
                ));
            }
        } else if !self.state.campaign.is_validated(&id)
            && op.parent_id.is_none()
            && op.position.is_some()
        {
            // A repair is a rename or a move into the validated tree; a new place among the
            // siblings of a node that is not in the tree builds on nothing.
            return Err(node_fault(
                &id,
                Rule::UnvalidatedNode,
                "the node does not trace back to the root",
            ));
        }
        let name = op.name.clone().unwrap_or_else(|| current.name().clone());
        let parent = match (&op.parent_id, current.parent_id()) {
            (Some(p), _) | (None, Some(p)) => Some(p.clone()),
            (None, None) => None,
        };
        let mut order = current.order().cloned();
        if let Some(parent) = &parent {
            let named = op.parent_id.is_some();
            match self.state.campaign.get(parent) {
                None if named => {
                    return Err(node_fault(
                        &id,
                        Rule::ParentMissing,
                        format!("the parent does not exist: {parent}"),
                    ));
                }
                Some(Node::Leaf(_)) if named => {
                    return Err(node_fault(
                        &id,
                        Rule::ParentNotDirectory,
                        format!("the parent is a leaf: {parent}"),
                    ));
                }
                _ => {}
            }
            // A new parent inside the node's own subtree is a `cycle`: the check of the whole
            // result reports it, with the same rule and file.
            if named && !self.state.campaign.is_validated(parent) {
                return Err(node_fault(
                    &id,
                    Rule::UnvalidatedNode,
                    "the new parent does not trace back to the root",
                ));
            }
            // The index of `(parent, name)` groups, not a walk of the siblings: O(group).
            let group = self.state.campaign.named(parent, &name);
            visit_n(VisitKind::State, group.len());
            if group.iter().any(|c| *c != id) {
                return Err(node_fault(
                    &id,
                    Rule::NameCollision,
                    format!("a sibling is already named `{name}`"),
                ));
            }
            if named || op.position.is_some() {
                let position = op.position.clone().unwrap_or(Position::Last);
                order = Some(place(
                    &mut self.state.campaign,
                    w,
                    parent,
                    &position,
                    Some(&id),
                )?);
            }
        } else if name == *self.state.campaign.slug()
            && self.state.campaign.named_roots().any(|n| n != &id)
        {
            return Err(node_fault(
                &id,
                Rule::RootCount,
                "another parentless node already carries this name",
            ));
        }
        // Rebalancing may have rewritten siblings but never the node itself.
        let mut after = self.state.campaign.get(&id).unwrap_or(&current).clone();
        set_place(&mut after, &name, parent.as_ref(), order.as_ref());
        stamp(&mut after);
        if after.name() == current.name()
            && after.parent_id() == current.parent_id()
            && after.order() == current.order()
        {
            return Err(request_fault(
                Rule::NothingToDo,
                "the node already has this name and place",
            ));
        }
        check_node(&after).map_err(|f| node_fault(&id, f.rule, f.detail))?;
        if after.name() != current.name() {
            w.changes.push(Change {
                node_id: id.clone(),
                op: ChangeOp::Rename,
                item_id: None,
                field: None,
                old: Some(Value::String(current.name().to_string())),
                new: Some(Value::String(after.name().to_string())),
                extra: serde_json::Map::new(),
            });
        }
        if after.parent_id() != current.parent_id() || after.order() != current.order() {
            let place = |n: &Node| {
                serde_json::json!({
                    "parent_id": n.parent_id().map(ToString::to_string),
                    "order": n.order().map(|o| o.as_str().to_owned()),
                })
            };
            w.changes.push(Change {
                node_id: id.clone(),
                op: ChangeOp::Move,
                item_id: None,
                field: None,
                old: Some(place(&current)),
                new: Some(place(&after)),
                extra: serde_json::Map::new(),
            });
        }
        w.structural = true;
        w.insert(&mut self.state.campaign, after.clone());
        w.results.push(OpResult::Written(Written {
            id,
            rev: rev::rev(&after),
        }));
        Ok(())
    }

    fn op_delete(
        &mut self,
        w: &mut Working,
        op: &DeleteOp,
        in_batch: bool,
    ) -> Result<(), StoreError> {
        let id = op.id.clone();
        if self.state.campaign.get(&id).is_none() {
            return Err(not_found(&id));
        }
        if self.state.campaign.root() == Some(&id) {
            return Err(node_fault(
                &id,
                Rule::RootDeleteOrMove,
                "the campaign root cannot be deleted",
            ));
        }
        let created_here = w.created.contains(&id);
        match (&op.expected_subtree_rev, created_here) {
            (_, true) => {}
            (None, false) => {
                let why = if in_batch {
                    "`expected_subtree_rev` is required for a node the batch did not create"
                } else {
                    "`expected_subtree_rev` is required"
                };
                return Err(request_fault(Rule::ExpectedRevRequired, why));
            }
            (Some(expected), false) => {
                if !self.state.revisions.revs.contains_key(&id) {
                    return Err(not_found(&id));
                }
                let Some(current) = self.state.revisions.subtree(&id, &self.state.campaign) else {
                    return Err(not_found(&id));
                };
                if &current != expected {
                    return Err(StoreError::Stale {
                        current: Current::Subtree { id, rev: current },
                    });
                }
            }
        }
        let removed: Vec<NodeId> = self.state.campaign.subtree(&id).cloned().collect();
        for n in &removed {
            if let Some(node) = self.state.campaign.get(n) {
                w.snapshot.insert(n.to_string(), json_value(node));
            }
            w.changes.push(Change {
                node_id: n.clone(),
                op: ChangeOp::Remove,
                item_id: None,
                field: None,
                old: None,
                new: None,
                extra: serde_json::Map::new(),
            });
        }
        let referrers = self.referrers_into(&removed);
        let _ = w.remove_subtree(&mut self.state.campaign, &id);
        w.created.retain(|c| !removed.contains(c));
        w.removed.extend(removed.iter().rev().cloned());
        w.structural = true;
        w.results
            .push(OpResult::Deleted(Deleted { removed, referrers }));
        Ok(())
    }
}

/// Builds the node a create writes: the order key comes from the position, never from the node.
fn op_create(
    c: &mut Campaign,
    revs: &BTreeMap<NodeId, Rev>,
    w: &mut Working,
    op: &CreateOp,
) -> Result<(), StoreError> {
    let mut node = op.node.clone();
    stamp(&mut node);
    let id = node.id().clone();
    // An id this batch deleted is still a file on disk, and the plan creates before it deletes:
    // the create would collide with it after earlier effects were published.
    if c.get(&id).is_some() || revs.contains_key(&id) {
        return Err(node_fault(
            &id,
            Rule::DuplicateId,
            "a node with this id exists",
        ));
    }
    match node.parent_id().cloned() {
        None => {
            if c.nodes().next().is_some() {
                return Err(node_fault(
                    &id,
                    Rule::RootCount,
                    "a root is created into an empty campaign",
                ));
            }
            if node.name() != c.slug() {
                return Err(node_fault(
                    &id,
                    Rule::RootNameMismatch,
                    "the root is named like the campaign",
                ));
            }
        }
        Some(parent) => {
            let target = c.get(&parent).ok_or_else(|| {
                node_fault(
                    &id,
                    Rule::ParentMissing,
                    format!("the parent does not exist: {parent}"),
                )
            })?;
            if matches!(target, Node::Leaf(_)) {
                return Err(node_fault(
                    &id,
                    Rule::ParentNotDirectory,
                    format!("the parent is a leaf: {parent}"),
                ));
            }
            if !c.is_validated(&parent) {
                return Err(node_fault(
                    &id,
                    Rule::UnvalidatedNode,
                    "the parent does not trace back to the root",
                ));
            }
            let group = c.named(&parent, node.name());
            visit_n(VisitKind::State, group.len());
            if !group.is_empty() {
                return Err(node_fault(
                    &id,
                    Rule::NameCollision,
                    format!("a sibling is already named `{}`", node.name()),
                ));
            }
            let position = op.position.clone().unwrap_or(Position::Last);
            let key = place(c, w, &parent, &position, None)?;
            let name = node.name().clone();
            set_place(&mut node, &name, Some(&parent), Some(&key));
        }
    }
    check_node(&node).map_err(|f| node_fault(&id, f.rule, f.detail))?;
    introduced_references_exist(&*c, None, &node)?;
    introduced_marks_name_criteria(None, &node)?;
    w.changes.push(Change {
        node_id: id.clone(),
        op: ChangeOp::Add,
        item_id: None,
        field: None,
        old: None,
        new: None,
        extra: serde_json::Map::new(),
    });
    w.created.push(id.clone());
    w.structural = true;
    w.insert(c, node.clone());
    w.results.push(OpResult::Written(Written {
        id,
        rev: rev::rev(&node),
    }));
    Ok(())
}

impl Store {
    fn op_comment(
        &mut self,
        w: &mut Working,
        header: &Header,
        op: &CommentOp,
        in_batch: bool,
    ) -> Result<(), StoreError> {
        if !in_batch && header.note.is_some() {
            return Err(request_fault(
                Rule::NoteForbidden,
                "a comment carries no note",
            ));
        }
        if self.state.campaign.get(&op.node_id).is_none() {
            return Err(not_found(&op.node_id));
        }
        let id = self.mint(CommentId::parse);
        w.comments
            .push((id.clone(), op.node_id.clone(), op.text.clone()));
        w.results.push(OpResult::Commented(Commented { id }));
        Ok(())
    }
}

/// Sets the place fields of a node. A root takes no parent and no order.
fn set_place(node: &mut Node, name: &Name, parent: Option<&NodeId>, order: Option<&OrderKey>) {
    match node {
        Node::Directory(d) => {
            d.name = name.clone();
            d.parent_id = parent.cloned();
            d.order = order.cloned();
        }
        Node::Leaf(l) => {
            l.name = name.clone();
            if let Some(p) = parent {
                l.parent_id = p.clone();
            }
            if let Some(o) = order {
                l.order = o.clone();
            }
        }
    }
}

/// The validated siblings under `parent`, in `(order, id)` order, leaving out `exclude`.
fn siblings(
    campaign: &Campaign,
    parent: &NodeId,
    exclude: Option<&NodeId>,
) -> Vec<(NodeId, String)> {
    visit_n(VisitKind::State, campaign.children(parent).len());
    campaign
        .children(parent)
        .iter()
        .filter(|c| Some(*c) != exclude && campaign.is_validated(c))
        .filter_map(|c| Some((c.clone(), campaign.get(c)?.order()?.as_str().to_owned())))
        .collect()
}

/// The order keys of the validated siblings on either side of `position` under `parent`, leaving
/// out `exclude`. The children are sorted by `(order, id)`, so the ends are found by scanning in
/// from them past the few that do not count, and a named sibling by a binary search: O(log k),
/// whatever the width of the parent.
fn bounds(
    c: &Campaign,
    parent: &NodeId,
    position: &Position,
    exclude: Option<&NodeId>,
) -> Result<(Option<String>, Option<String>), StoreError> {
    let kids = c.children(parent);
    let key_of = |id: &NodeId| c.get(id)?.order().map(|k| k.as_str().to_owned());
    let counts = |id: &NodeId| {
        visit(VisitKind::State);
        Some(id) != exclude && c.is_validated(id) && key_of(id).is_some()
    };
    let at = |target: &NodeId| -> Result<usize, StoreError> {
        let not_sibling = || {
            request_fault(
                Rule::PositionNotSibling,
                format!("{target} is not a sibling under {parent}"),
            )
        };
        let want = (key_of(target).ok_or_else(not_sibling)?, target);
        let i = kids.partition_point(|k| (key_of(k).unwrap_or_default(), k) < want);
        visit_n(VisitKind::State, kids.len().max(1).ilog2() as usize + 1);
        (kids.get(i) == Some(target) && counts(target))
            .then_some(i)
            .ok_or_else(not_sibling)
    };
    let key = |i: usize| kids.get(i).and_then(key_of);
    Ok(match position {
        Position::First => (None, kids.iter().find(|k| counts(k)).and_then(key_of)),
        Position::Last => (kids.iter().rev().find(|k| counts(k)).and_then(key_of), None),
        Position::Before(s) => {
            let i = at(s)?;
            (
                kids[..i].iter().rev().find(|k| counts(k)).and_then(key_of),
                key(i),
            )
        }
        Position::After(s) => {
            let i = at(s)?;
            (
                key(i),
                kids[i + 1..].iter().find(|k| counts(k)).and_then(key_of),
            )
        }
    })
}

/// Resolves a position to an order key. A key past the length limit, or no room between equal
/// neighbours, rewrites every sibling with evenly spread keys first.
fn place(
    c: &mut Campaign,
    w: &mut Working,
    parent: &NodeId,
    position: &Position,
    exclude: Option<&NodeId>,
) -> Result<OrderKey, StoreError> {
    for attempt in 0..2 {
        let (lower, upper) = bounds(&*c, parent, position, exclude)?;
        match between(lower.as_deref(), upper.as_deref()) {
            Ok(k) if k.len() <= MAX_KEY_LEN || attempt == 1 => return Ok(OrderKey::new(k)),
            _ if attempt == 0 => rebalance(c, w, parent, exclude),
            Ok(k) => return Ok(OrderKey::new(k)),
            Err(_) => break,
        }
    }
    Err(request_fault(
        Rule::PositionNotSibling,
        "no order key fits at this position",
    ))
}

/// The files a journal record names, as the record directory and the file name each is read by. The
/// journal names files logically (`nodes/<id>.json`); a name that is not one is a journal that
/// cannot be trusted, so `None` (a gap) and never a skipped name.
fn named_files(files: &[(RecordKind, String)]) -> Option<BTreeSet<(RecordKind, String)>> {
    files
        .iter()
        .map(|(_, logical)| {
            RecordKind::from_logical(logical).map(|(record, name)| (record, name.to_owned()))
        })
        .collect()
}

/// Rewrites the order keys of the validated siblings under `parent` with evenly spread ones; each
/// rewritten key is a `set` of `/order` in the amendment.
fn rebalance(c: &mut Campaign, w: &mut Working, parent: &NodeId, exclude: Option<&NodeId>) {
    let sibs = siblings(&*c, parent, exclude);
    for ((id, old), new) in sibs.iter().zip(spread(sibs.len())) {
        if *old == new {
            continue;
        }
        let Some(node) = c.get(id) else {
            continue;
        };
        let mut node = node.clone();
        let name = node.name().clone();
        let parent_id = node.parent_id().cloned();
        set_place(
            &mut node,
            &name,
            parent_id.as_ref(),
            Some(&OrderKey::new(new.clone())),
        );
        stamp(&mut node);
        w.changes.push(Change {
            node_id: id.clone(),
            op: ChangeOp::Set,
            item_id: None,
            field: Some("/order".to_owned()),
            old: Some(Value::String(old.clone())),
            new: Some(Value::String(new)),
            extra: serde_json::Map::new(),
        });
        w.insert(c, node);
    }
}

/// A mark the write introduces names a criterion the file holds (a declared link, like a
/// reference). Marks already there keep their meaning: a removed criterion stays named by the
/// marks and by the amendment that removed it.
fn introduced_marks_name_criteria(before: Option<&Node>, after: &Node) -> Result<(), StoreError> {
    let value = json_value(after);
    let marks_of = |v: &Value| {
        v.get("marks")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    let old = before.map(|b| marks_of(&json_value(b))).unwrap_or_default();
    let criteria: BTreeSet<&str> = ["preconditions", "success_gates"]
        .iter()
        .filter_map(|k| value.get(*k).and_then(Value::as_array))
        .flatten()
        .filter_map(|c| c.get("id").and_then(Value::as_str))
        .collect();
    for mark in marks_of(&value) {
        if old.contains(&mark) {
            continue;
        }
        let target = mark
            .get("criterion_id")
            .and_then(Value::as_str)
            .unwrap_or("");
        if !criteria.contains(target) {
            return Err(node_fault(
                after.id(),
                Rule::MarkTarget,
                format!("a new mark names a criterion the file does not hold: {target}"),
            ));
        }
    }
    Ok(())
}

/// A recovery that is refused leaves its intent record in place for a person to resolve, so an
/// `Invalid` it raises names that record, not only the node file the record could not write.
fn name_intent_record(error: StoreError, record: &str) -> StoreError {
    match error {
        StoreError::Invalid { file, rule, detail } => StoreError::invalid(
            file,
            rule,
            format!("{detail} (the interrupted write is held in {record})"),
        ),
        other => other,
    }
}

/// A recorded effect may touch only a campaign record: a relative path with no `..`, under
/// `nodes/`, `_amendments/` or `_comments/`.
fn effect_path_is_ours(effect: &IntentEffect) -> bool {
    use std::path::{Component, Path};
    let mut parts = Path::new(effect.path()).components();
    let under = matches!(
        parts.next(),
        Some(Component::Normal(d)) if d.to_str().and_then(RecordKind::from_dir).is_some()
    );
    let rest: Vec<Component> = parts.collect();
    under && !rest.is_empty() && rest.iter().all(|c| matches!(c, Component::Normal(_)))
}

/// How many ancestors each of `ids` has along its `parent_id` chain in `campaign`, counting each
/// node once: a chain that ends at a missing parent stops there (the missing parent counts), and
/// one that comes back on itself (a cycle) stops at the repeat, so every member of a cycle has
/// the cycle's length minus one. A child is always deeper than its parent unless a cycle is in
/// between, which has no order to give. Each node on a walked chain is computed once, so the
/// whole map costs one step per node reached, however many `ids` share a chain.
fn chain_depths<'a>(
    get: impl Fn(&NodeId) -> Option<&'a Node>,
    ids: &[NodeId],
) -> BTreeMap<NodeId, usize> {
    let mut depth: BTreeMap<NodeId, usize> = BTreeMap::new();
    for start in ids {
        // The chain from `start` up to the first node whose depth is known, or whose parent is
        // missing, or that repeats a node of this chain.
        let mut chain: Vec<&NodeId> = Vec::new();
        let mut on_chain: BTreeMap<&NodeId, usize> = BTreeMap::new();
        let mut at = Some(start);
        // The depth of what the chain ends on; `None` when it ends on a cycle.
        let mut below = 0;
        let mut cycle_from = None;
        while let Some(id) = at {
            if let Some(known) = depth.get(id) {
                below = *known + 1;
                break;
            }
            if let Some(&index) = on_chain.get(id) {
                cycle_from = Some(index);
                break;
            }
            on_chain.insert(id, chain.len());
            chain.push(id);
            match get(id).and_then(Node::parent_id) {
                Some(parent) if get(parent).is_none() => {
                    // The missing parent counts as one ancestor and has none of its own.
                    below = 1;
                    break;
                }
                next => at = next,
            }
        }
        if let Some(index) = cycle_from {
            let members = chain.len() - index;
            for id in &chain[index..] {
                depth.insert((*id).clone(), members - 1);
            }
            below = members;
            chain.truncate(index);
        }
        for id in chain.into_iter().rev() {
            depth.insert(id.clone(), below);
            below += 1;
        }
    }
    depth
}

/// An op that is a batch of one returns exactly one result of its own kind.
fn single<R>(
    receipt: Receipt<Vec<OpResult>>,
    pick: impl FnOnce(OpResult) -> Option<R>,
) -> Result<Receipt<R>, StoreError> {
    let Receipt {
        result,
        amendment,
        tree_rev,
        replayed,
    } = receipt;
    let one = result.into_iter().next().and_then(pick);
    match one {
        Some(result) => Ok(Receipt {
            result,
            amendment,
            tree_rev,
            replayed,
        }),
        None => Err(request_fault(
            Rule::NothingToDo,
            "the operation returned no result",
        )),
    }
}

/// A write that sets a link to a node checks the node exists (`dangling_id`); only references
/// the write introduces are checked.
/// The nodes a node's references and its steps' references name.
fn reference_targets(n: &Node) -> BTreeSet<NodeId> {
    let v = json_value(n);
    let mut out = BTreeSet::new();
    let mut take = |refs: Option<&Value>| {
        for r in refs.and_then(Value::as_array).into_iter().flatten() {
            if let Some(id) = r
                .get("node_id")
                .and_then(Value::as_str)
                .and_then(|s| NodeId::parse(s).ok())
            {
                out.insert(id);
            }
        }
    };
    take(v.get("references"));
    for s in v
        .get("steps")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        take(s.get("references"));
    }
    out
}

fn introduced_references_exist(
    campaign: &Campaign,
    before: Option<&Node>,
    after: &Node,
) -> Result<(), StoreError> {
    let old = before.map(reference_targets).unwrap_or_default();
    for t in reference_targets(after) {
        if !old.contains(&t) && campaign.get(&t).is_none() {
            return Err(node_fault(
                after.id(),
                Rule::DanglingId,
                format!("a reference names a node that does not exist: {t}"),
            ));
        }
    }
    Ok(())
}

/// The structural diagnostic a change added, if any: a write never adds a defect, so what is
/// damaged after was damaged before. The pairs of file and rule the change since
/// `Campaign::mark` added more of than it removed, kept when the pair was absent before.
/// O(delta log D).
fn added_defect(campaign: &Campaign, root_before: bool) -> Option<&Diagnostic> {
    let delta = campaign.diag_delta();
    let mut net: BTreeMap<(&str, Rule), i64> = BTreeMap::new();
    for (d, n) in delta.added() {
        *net.entry((d.file.as_str(), d.rule)).or_insert(0) += i64::from(n);
    }
    for (d, n) in delta.removed() {
        *net.entry((d.file.as_str(), d.rule)).or_insert(0) -= i64::from(n);
    }
    // While the campaign has no validated root, renaming a root is the repair of a root defect:
    // the root rules are one family, so a rename that trades `root_count` for
    // `root_name_mismatch` does not add a defect. With a validated root they follow the rule
    // like every other code, so a write cannot take a sound root away.
    let root_family = |r: Rule| matches!(r, Rule::RootCount | Rule::RootNameMismatch);
    delta.added().map(|(d, _)| d).find(|d| {
        if (root_family(d.rule) && !root_before) || !is_structural(d.rule) {
            return false;
        }
        let added = net[&(d.file.as_str(), d.rule)];
        let before = i64::from(campaign.diag_count(&d.file, d.rule)) - added;
        added > 0 && before <= 0
    })
}

/// [`added_defect`] for the guards of the scoped check: the file and rule of the defect a change
/// since `Campaign::mark` added.
#[cfg(feature = "test-support")]
#[doc(hidden)]
#[must_use]
pub fn scoped_defect(campaign: &Campaign, root_before: bool) -> Option<(String, Rule)> {
    added_defect(campaign, root_before).map(|d| (d.file.clone(), d.rule))
}

/// The structure of a change, handed to the revisions with the before-images the batch kept: the
/// nodes that left, and those that changed parent or kind. Nothing to do for a change that only
/// rewrote records in place. O(touched d), and no campaign is rebuilt. `before` holds what each
/// node of `puts` and `deletes` was, `after` is the campaign with the change made. The one test
/// both `commit` (a write's own change) and `apply_files` (another writer's) apply, so they
/// cannot differ on what a move is.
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

/// The derived views of a node record that was written or read again, with the `rev` and the
/// warnings of its file: the revisions, the reverse index, the op index and the file diagnostics.
/// `commit` takes `rev` and `diags` from the bytes it wrote, `apply_files` from the entry it read;
/// the update is this one.
fn put_node_views(st: &mut State, n: &Node, rev: Rev, diags: Vec<Diagnostic>) {
    let id = n.id().clone();
    st.revisions.set(&st.campaign, &id, rev);
    st.reverse
        .replace_record(RecordRef::Node(id.clone()), Some(&Record::Node(n)));
    st.ops.replace_node(&id, Some(n));
    let file = RecordKind::Node.logical(&id);
    if diags.is_empty() {
        st.file_diags.remove(&file);
    } else {
        st.file_diags.insert(file, diags);
    }
}

/// The derived views of a node record that is gone.
fn delete_node_views(st: &mut State, id: &NodeId) {
    st.reverse.replace_record(RecordRef::Node(id.clone()), None);
    st.ops.replace_node(id, None);
    st.file_diags.remove(&RecordKind::Node.logical(id));
}

/// The derived views of a comment that was added.
fn add_comment_views(st: &mut State, c: Comment) {
    st.reverse
        .replace_record(RecordRef::Comment(c.id.clone()), Some(&Record::Comment(&c)));
    st.ops.add_comment(&c);
    st.comments.insert(c.id.clone(), c);
}

/// The derived views of an amendment that was added.
fn add_amendment_views(st: &mut State, a: Amendment) {
    st.reverse.replace_record(
        RecordRef::Amendment(a.id.clone()),
        Some(&Record::Amendment(&a)),
    );
    st.ops.add_amendment(&a);
    st.amendments.insert(a.id.clone(), a);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_journal_name_that_is_not_a_record_file_is_a_gap_and_never_skipped() {
        let record = |logical: &str| (RecordKind::Node, logical.to_owned());
        let good = [record("nodes/a.json"), record("_comments/b.json")];
        assert_eq!(named_files(&good).map(|n| n.len()), Some(2));
        for bad in ["nodes", "notes/a.json", "/a.json", ""] {
            let files = [record("nodes/a.json"), record(bad), record("nodes/c.json")];
            assert_eq!(named_files(&files), None, "{bad:?} among good names");
        }
    }

    /// A directory `n` under `parent`, with the fields a campaign needs and nothing else.
    fn dir(n: u32, name: &str, parent: Option<&NodeId>, order: &str) -> (NodeId, Node) {
        use rdm_schema::ids::{CriterionId, ID_ALPHABET};
        use rdm_schema::stored::{Criterion, Directory, DirectoryKind};
        let digits = ID_ALPHABET.as_bytes();
        let low: String = (0..6)
            .rev()
            .map(|i| char::from(digits[usize::try_from((n >> (5 * i)) % 32).unwrap()]))
            .collect();
        let body = format!("00{low}");
        let id = NodeId::parse(&format!("n_{body}")).unwrap();
        let criterion = |lead: char| Criterion {
            id: CriterionId::parse(&format!("c_{lead}{}", &body[3..])).unwrap(),
            text: "criterion".into(),
            met: false,
            extra: Default::default(),
        };
        let node = Node::Directory(Directory {
            schema_version: version_string(FORMAT_VERSION),
            kind: if parent.is_some() {
                DirectoryKind::Directory
            } else {
                DirectoryKind::Campaign
            },
            name: Name::parse(name).unwrap(),
            order: parent.map(|_| OrderKey::new(order)),
            parent_id: parent.cloned(),
            title: "t".into(),
            context: vec!["c".into()],
            references: vec![],
            goal: "g".into(),
            preconditions: vec![criterion('p')],
            success_gates: vec![criterion('q')],
            gotchas: vec![],
            notes: vec![],
            marks: vec![],
            extra: Default::default(),
            id: id.clone(),
        });
        (id, node)
    }

    /// What `bounds` must say, from the siblings that count in `(order, id)` order: the keys of the
    /// neighbours at `position`, or `None` when the position names no sibling that counts.
    fn model_bounds(
        live: &[(String, NodeId)],
        position: &Position,
    ) -> Option<(Option<String>, Option<String>)> {
        let key = |i: usize| live.get(i).map(|(k, _)| k.clone());
        let at = |s: &NodeId| live.iter().position(|(_, id)| id == s);
        match position {
            Position::First => Some((None, key(0))),
            Position::Last => Some((live.len().checked_sub(1).and_then(key), None)),
            Position::Before(s) => {
                let i = at(s)?;
                Some((i.checked_sub(1).and_then(key), key(i)))
            }
            Position::After(s) => {
                let i = at(s)?;
                Some((key(i), key(i + 1)))
            }
        }
    }

    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig { cases: 64, ..ProptestConfig::default() })]

        /// `bounds` equals a `Vec` ordered by `(order, id)` after any run of creates and moves
        /// under one parent: keys that tie (three letters among up to six children, and the keys
        /// `between` makes), a move that leaves its own node out (`exclude`), children that are not
        /// validated (two share a name), and a position that names no sibling that counts, which is
        /// `PositionNotSibling`. Seen red with the id half of the tie-break reversed in `at`.
        #[test]
        fn bounds_equal_a_vec_ordered_by_order_and_id(
            keys in proptest::collection::vec(0..3_usize, 0..7),
            clash in any::<bool>(),
            steps in proptest::collection::vec((any::<bool>(), 0..4_u8, any::<usize>(), any::<usize>()), 1..10),
        ) {
            let (root, root_node) = dir(1, "demo", None, "");
            let (parent, parent_node) = dir(2, "p", Some(&root), "m");
            let mut nodes = vec![root_node, parent_node];
            // The model: every child with its key and whether it counts (it is validated).
            let mut model: Vec<(String, NodeId, bool)> = Vec::new();
            for (i, k) in keys.iter().enumerate() {
                let n = 10 + u32::try_from(i).unwrap();
                let shared = clash && i < 2 && keys.len() >= 2;
                let name = if shared { "dup".to_owned() } else { format!("c{i}") };
                let order = ["a", "b", "c"][*k];
                let (id, node) = dir(n, &name, Some(&parent), order);
                model.push((order.to_owned(), id, !shared));
                nodes.push(node);
            }
            let mut campaign = Campaign::open(nodes, &Name::parse("demo").unwrap()).unwrap().campaign;
            let mut next = 100;
            for (is_move, kind, pick, mover) in steps {
                model.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
                let counting: Vec<usize> = (0..model.len()).filter(|i| model[*i].2).collect();
                let moved = (is_move && !counting.is_empty()).then(|| counting[mover % counting.len()]);
                let exclude = moved.map(|i| model[i].1.clone());
                // A sibling, or the parent itself, which is no sibling of its own children.
                let named = pick % (model.len() + 1);
                let target = model.get(named).map_or_else(|| parent.clone(), |m| m.1.clone());
                let position = match kind {
                    0 => Position::First,
                    1 => Position::Last,
                    2 => Position::Before(target),
                    _ => Position::After(target),
                };
                let live: Vec<(String, NodeId)> = model
                    .iter()
                    .filter(|m| m.2 && Some(&m.1) != exclude.as_ref())
                    .map(|m| (m.0.clone(), m.1.clone()))
                    .collect();
                let got = bounds(&campaign, &parent, &position, exclude.as_ref());
                let Some(want) = model_bounds(&live, &position) else {
                    prop_assert!(
                        matches!(&got, Err(StoreError::Invalid { rule: Rule::PositionNotSibling, .. })),
                        "{position:?} names no sibling that counts: {got:?}"
                    );
                    continue;
                };
                prop_assert_eq!(got.unwrap(), want.clone(), "{:?} among {:?}", position, live);
                let Ok(key) = between(want.0.as_deref(), want.1.as_deref()) else {
                    continue;
                };
                if let Some(i) = moved {
                    let mut node = campaign.get(&model[i].1).unwrap().clone();
                    let name = node.name().clone();
                    set_place(&mut node, &name, Some(&parent), Some(&OrderKey::new(key.clone())));
                    campaign.insert(node);
                    model[i].0 = key;
                } else {
                    next += 1;
                    let (id, node) = dir(next, &format!("n{next}"), Some(&parent), &key);
                    campaign.insert(node);
                    model.push((key, id, true));
                }
            }
        }
    }
}
