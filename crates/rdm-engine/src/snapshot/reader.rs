//! The reader: one fork between the snapshot and a store of its own.

use super::format::*;
use super::live::*;
use super::publish::*;
use super::rebuild::*;
use super::txn::*;
use super::*;

// ---------------------------------------------------------------------------------------------
// The reader

/// An answer, and whether it may lag the files: `stale` is set only when another process held the
/// writer lock, or was rebuilding the snapshot, when the reader found a file to bring the snapshot
/// up to, and the reader answered from the snapshot as it was. A reader never waits for the lock: a
/// writer in the middle of a change publishes it to the snapshot itself.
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

/// What the file at `.rdm/snapshot` is, against the one a reader holds.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Replaced {
    /// The same file.
    No,
    /// Another file: it was opened.
    Reopened,
    /// No file at the path, or none that can be opened: the held image goes on answering, stale,
    /// until a rebuild installs one.
    Missing,
}

/// What the rebuilds of one reader cost it, by how it got its store up to the files.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RebuildStats {
    /// The campaign was opened whole: the first rebuild this reader made.
    pub opens: u64,
    /// The store was brought up through the journal and the watcher: only changed files read.
    pub journal: u64,
    /// The journal could not say (a gap): the node check, reading only what differs.
    pub node_checks: u64,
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
/// missing or unusable the reader answers from a store of its own.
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
    /// Files this reader found different from the snapshot and could not bring up to it because
    /// another process held the lock: the next call looks at them again. At most [`PENDING_MAX`];
    /// past it the reader marks itself unknown instead, and a sweep covers them.
    pending: BTreeSet<(RecordKind, String)>,
    /// Set while the reader answers from a store of its own after it failed to get back to the
    /// snapshot (unwritable, unpublishable, given up): the git stamp then. It tries again only when
    /// the watcher reports, a gap is raised or the git stamp moves, not on every call.
    parked: Option<[Option<FileStat>; 2]>,
    stats: ReaderStats,
    /// How often the snapshot was opened again: tells a call that a newer file was installed while
    /// it ran, even when the generation is the same number.
    opened: u64,
    /// What the last look at the file at `.rdm/snapshot` found, kept for the rest of the call: the
    /// id is read once per call, not once per file that differs.
    id_seen: Option<Replaced>,
    /// Rebuilds dropped in a row: the hold-off grows with it, so a rename that is always refused
    /// does not become a rebuild on every call.
    drops: u32,
    /// While a rebuild is under way in another process, until when repairs are left alone.
    held_off_until: Option<Instant>,
    /// Why the snapshot was last given up for a store of the reader's own.
    why: Option<&'static str>,
    /// The store this reader rebuilds from, kept between its rebuilds so that a stale snapshot is
    /// brought up through the journal and not by opening the campaign again.
    kept: Kept,
}

impl SnapshotReader {
    /// Opens the campaign at `root`. With no usable snapshot the reader rebuilds it (or waits for
    /// the process that does) and lets the store go; if it cannot, it keeps the store.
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
        let (mode, built) = Self::obtain(&root, slug, &cfg)?;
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
            pending: BTreeSet::new(),
            parked: None,
            stats: ReaderStats::default(),
            held_off_until: None,
            id_seen: None,
            drops: 0,
            opened: 0,
            why: None,
            kept: Kept::default(),
        };
        reader.stats.full_publishes += u64::from(built);
        reader.resume()?;
        Ok(reader)
    }

    /// A usable snapshot for an opener that found none (missing, of another layout or hash,
    /// unreadable): rebuilt off the lock by one process, the builder. An opener that finds another
    /// process building looks again every [`OPEN_POLL`], holding no store: it waits for a result
    /// only the builder can give, and the builder's death frees the builder lock, so the opener
    /// then builds. It takes no writer lock and waits for none. One that cannot get a usable
    /// snapshot at all (the rebuild was dropped or failed, the snapshot cannot be written) answers
    /// from a store of its own, exact and a gigabyte at 16 000 x 10x. Returns whether this opener
    /// built.
    fn obtain(root: &Path, slug: &Name, cfg: &Config) -> Result<(Mode, bool), StoreError> {
        let own = || -> Result<Mode, StoreError> {
            let store = CachedCampaign::open(root, slug, Self::store_options(cfg))?;
            Ok(Mode::Fallback(Box::new(store)))
        };
        loop {
            if let Ok(live) = Live::open(root) {
                return Ok((Mode::Snapshot(Box::new(live)), false));
            }
            let from = Supply::Open(slug, Self::store_options(cfg));
            match rebuild(root, cfg.lock_timeout, from) {
                Ok(Built::Swapped) => {
                    return Ok(match Live::open(root) {
                        Ok(live) => (Mode::Snapshot(Box::new(live)), true),
                        Err(_) => (own()?, true),
                    });
                }
                Ok(Built::Busy) => std::thread::sleep(OPEN_POLL),
                Ok(Built::Dropped) | Err(_) => return Ok((own()?, false)),
            }
        }
    }

    fn store_options(cfg: &Config) -> Options {
        Options {
            durability: cfg.durability,
            lock_timeout: cfg.lock_timeout,
            fs: Arc::clone(&cfg.fs),
            snapshot_grace: cfg.grace,
            ..Options::default()
        }
    }

    /// Leaves the fallback for the snapshot if there is a valid one, or after rebuilding one from
    /// the store it holds.
    fn resume(&mut self) -> Result<(), StoreError> {
        let Mode::Fallback(store) = &mut self.mode else {
            return Ok(());
        };
        if Live::open(&self.root).is_err() {
            let built = rebuild(&self.root, self.cfg.lock_timeout, Supply::Held(store));
            match built {
                Ok(Built::Swapped) => self.stats.full_publishes += 1,
                Ok(Built::Dropped | Built::Busy) | Err(_) => {}
            }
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

    /// How this reader's rebuilds got their store: opened whole (the first), brought up through
    /// the journal (O(changes)), or by the node check after a gap.
    #[must_use]
    pub fn rebuild_stats(&self) -> RebuildStats {
        RebuildStats {
            opens: self.kept.opens,
            journal: self.kept.journal,
            node_checks: self.kept.node_checks,
        }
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

    /// As [`crate::cache::CachedCampaign::await_delivery`], for the watcher of this reader.
    ///
    /// # Errors
    /// The marker cannot be written, or was not reported within ten seconds.
    #[cfg(feature = "delivery")]
    pub fn await_delivery(&mut self) -> Result<(), String> {
        self.watch.await_delivery(&self.root)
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
        self.id_seen = None;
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
        // The fallback holds a store and a watcher of its own: the one this reader kept between
        // rebuilds goes, so a reader never holds two of each.
        self.kept.store = None;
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
            let held = (self.opened, self.live()?.generation);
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
                // The check found a snapshot newer than the one the answer was made from (a
                // writer published its change meanwhile): answer from the newer one.
                if round == 0 && (self.opened, self.live()?.generation) != held {
                    continue;
                }
                return Ok(Answer {
                    value: fetched.value,
                    stale,
                });
            }
            let done = self.republish(&looked.files, swept);
            match done {
                Ok(true) => {}
                // The lock is another process's, a writer in the middle of its change: the files
                // are kept for the next call, which looks at them again.
                Ok(false) => self.defer(looked.files),
                // What was drained from the watcher is not held for later: the next call about
                // the tree or the history looks at every file instead.
                Err(_) => self.mark_unknown(),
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
        for (kind, name) in std::mem::take(&mut self.pending) {
            if self.differs(kind, &name)? {
                looked.files.insert((kind, name));
            }
        }
        let swept = if looked.sweep {
            Some(self.sweep_unlocked(&mut looked.files)?)
        } else {
            None
        };
        Ok((looked, swept))
    }

    /// Keeps files that differ from the snapshot for the next call, or, when they would be more
    /// than [`PENDING_MAX`], marks changes as possibly missed.
    fn defer(&mut self, files: BTreeSet<(RecordKind, String)>) {
        self.pending.extend(files);
        if self.pending.len() > PENDING_MAX {
            self.pending.clear();
            self.mark_unknown();
        }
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
        // A sweep that began after the time since which changes may have been missed has covered
        // it. Left set, a later `mark_unknown` would keep the older time, and the next call would
        // take this sweep for one that began after the new gap.
        if swept.is_some_and(|s| self.unknown_since.is_some_and(|since| s.at_ms > since)) {
            self.unknown_since = None;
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
    ///
    /// A difference is looked at once more against the newest snapshot: the writer that made the
    /// change publishes it to the snapshot itself, and a change it has published is not one.
    ///
    /// Before the newest generation is asked, the file at `.rdm/snapshot` is checked to be the one
    /// held: a replaced file (a rebuild installed, `.rdm` deleted and made again) is opened again.
    fn differs(&mut self, kind: RecordKind, name: &str) -> Result<bool, Fault> {
        if !self.differs_at(kind, name, false)? {
            return Ok(false);
        }
        if self.follow_replaced(false)? == Replaced::Reopened {
            return self.differs_at(kind, name, false);
        }
        self.differs_at(kind, name, true)
    }

    /// Opens `.rdm/snapshot` again if the file at the path is not the one held, and marks the
    /// reader unknown: what changed since the file was swept, nothing reported. A path with no
    /// file that opens is [`Replaced::Missing`], not a fault: the reader goes on with the image it
    /// holds and a repair rebuilds. The path is read once per call unless `fresh`, which a patch
    /// under the lock is.
    fn follow_replaced(&mut self, fresh: bool) -> Result<Replaced, Fault> {
        if let Some(seen) = self.id_seen.filter(|_| !fresh) {
            return Ok(if seen == Replaced::Reopened {
                Replaced::No
            } else {
                seen
            });
        }
        let held = self.live()?.snap.id;
        let seen = match Snap::peek_id(&self.root) {
            Ok(id) if id == held => Replaced::No,
            Ok(_) if self.reopen().is_ok() => {
                event(Event::Reopen);
                self.mark_unknown();
                Replaced::Reopened
            }
            _ => {
                self.mark_unknown();
                Replaced::Missing
            }
        };
        self.id_seen = Some(if seen == Replaced::Reopened {
            Replaced::No
        } else {
            seen
        });
        Ok(seen)
    }

    /// Opens `.rdm/snapshot` again, keeping what the old view counted.
    fn reopen(&mut self) -> Result<(), Fault> {
        let live = Live::open(&self.root)?;
        let old = std::mem::replace(self.live()?, live).stats;
        self.stats.stamp_retries += old.stamp_retries;
        self.stats.checksum_failures += old.checksum_failures;
        self.opened += 1;
        Ok(())
    }

    /// [`SnapshotReader::differs`] against the generation held, or with `newest`, the newest one.
    fn differs_at(&mut self, kind: RecordKind, name: &str, newest: bool) -> Result<bool, Fault> {
        let path = kind.dir_path(&self.root).join(name);
        let stat = match self.cfg.fs.stat(&path) {
            Ok(s) => Some(s),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(Fault::Store(io_error(&kind.logical_of_file(name), &e))),
        };
        let find = |l: &mut Live| find_file(l, kind, name);
        let known = if newest {
            self.live()?.attempt(&find)?
        } else {
            self.live()?.attempt_here(&find)?
        };
        let known = known.filter(|l| !l.rec.gone);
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

    /// Brings the snapshot up to `files`, which are looked at again under the patch lock (another
    /// process may have done it meanwhile). The lock is tried once and never waited for: a reader
    /// does not stand in the way of a writer, or queue behind it. A change of shape is not built
    /// under it: the lock is let go and the snapshot is rebuilt off it (see [`rebuild`]). Returns
    /// whether it was done: `false` when the lock is another process's, or another process is
    /// rebuilding (repairs are left alone for [`BUILD_HOLDOFF`]), or the rebuild was dropped
    /// (repairs are left alone for longer after each drop in a row).
    fn republish(
        &mut self,
        files: &BTreeSet<(RecordKind, String)>,
        swept: Option<Swept>,
    ) -> Result<bool, Fault> {
        if self.held_off_until.is_some_and(|t| Instant::now() < t) {
            return Ok(false);
        }
        // A node file created or deleted is a change of shape, which a patch cannot make: it is
        // seen here from the stats, so the files are never read under the lock only to find it.
        if self.shape_changed(files)? {
            return self.rebuild_and_follow();
        }
        let lock = match take(
            &self.root,
            Role::Patch,
            self.cfg.lock_timeout,
            SystemTime::now(),
        ) {
            Ok(l) => l,
            Err(StoreError::Locked { .. }) => return Ok(false),
            Err(e) => return Err(Fault::Store(e)),
        };
        // The one invariant of the snapshot: under the lock a publisher writes only to the file
        // that is at the path now, so a file a rebuild replaced is opened again before the patch,
        // and with no file at the path there is nothing to patch: the snapshot is rebuilt.
        if self.follow_replaced(true)? == Replaced::Missing {
            drop(lock);
            return self.rebuild_and_follow();
        }
        let (root, grace) = (self.root.clone(), self.cfg.grace);
        let fs = Arc::clone(&self.cfg.fs);
        let outcome = {
            let live = self.live()?;
            if !live.snap.writable {
                return Err(Fault::Invalid("the snapshot is read only"));
            }
            let done = Txn::open(&live.snap, &mut live.pool, grace)
                .and_then(|txn| commit_outcome(txn, &*fs, &root, files, swept, Source::Reader));
            live.generation = 0;
            done
        };
        drop(lock);
        match outcome {
            Ok(Outcome::Done) => {
                self.stats.republishes += 1;
                Ok(true)
            }
            Ok(Outcome::Nothing) => Ok(true),
            Err(Fault::Store(e)) => Err(Fault::Store(e)),
            Ok(Outcome::NeedFull) | Err(_) => self.rebuild_and_follow(),
        }
    }

    /// Whether a node file in `files` exists on disk and not in the newest snapshot, or the other
    /// way round: a node created, deleted or moved. One stat per node file, no read.
    fn shape_changed(&mut self, files: &BTreeSet<(RecordKind, String)>) -> Result<bool, Fault> {
        for (kind, name) in files.iter().filter(|(k, _)| *k == RecordKind::Node) {
            let on_disk = match self.cfg.fs.stat(&kind.dir_path(&self.root).join(name)) {
                Ok(_) => true,
                Err(e) if e.kind() == io::ErrorKind::NotFound => false,
                Err(e) => return Err(Fault::Store(io_error(&kind.logical_of_file(name), &e))),
            };
            let find = |l: &mut Live| find_file(l, *kind, name);
            let held = self.live()?.attempt(&find)?.is_some_and(|l| !l.rec.gone);
            if on_disk != held {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Rebuilds the snapshot off the lock and opens the file installed. `false` when another
    /// process is rebuilding or the rebuild was dropped.
    fn rebuild_and_follow(&mut self) -> Result<bool, Fault> {
        let from = Supply::Keep(&mut self.kept, &self.slug, Self::store_options(&self.cfg));
        match rebuild(&self.root, self.cfg.lock_timeout, from)? {
            Built::Swapped => {
                self.stats.full_publishes += 1;
                self.drops = 0;
                self.reopen()?;
                self.id_seen = Some(Replaced::No);
                Ok(true)
            }
            Built::Busy => {
                self.held_off_until = Some(Instant::now() + BUILD_HOLDOFF);
                Ok(false)
            }
            Built::Dropped => {
                self.drops += 1;
                let wait = BUILD_HOLDOFF * 2u32.pow(self.drops.min(MAX_DROP_DOUBLINGS));
                self.held_off_until = Some(Instant::now() + wait);
                Ok(false)
            }
        }
    }
}

/// What the OS and the git stamp said: the files to look at, and whether every file must be
/// checked.
struct Looked {
    files: BTreeSet<(RecordKind, String)>,
    sweep: bool,
}
