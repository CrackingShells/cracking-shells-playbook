//! The hot cache (`store.md`, §Cache): the decoded files of a campaign kept in memory, one entry
//! per file with the signature it had when it was read, revalidated against the directory on
//! every read and brought up to date by every write.
//!
//! The cache is never the source of truth. Every read starts with a revalidation, so a cached
//! read equals a cold read made at that moment (I10), and every write revalidates once more
//! after it has taken the lock and recovered, so the replay check and the stale check never see
//! a state older than the lock.

use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, BTreeSet};
use std::hash::Hasher;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use rdm_schema::campaign::{Campaign, Diagnostic};
use rdm_schema::error::StoreError;
use rdm_schema::ids::{AmendmentId, CommentId, Name, NodeId, Rev};
use rdm_schema::ops::{
    BatchOp, CommentOp, Commented, CreateOp, DeleteOp, Deleted, OpResult, Receipt, RelocateOp,
    ReplaceOp, Request, Written,
};
use rdm_schema::stored::{Amendment, Comment, Node};
use rdm_schema::visits::{VisitKind, visit, visit_n};

use crate::codec::{Stored, decode};
use crate::fs::{FileStat, Fs};
use crate::gitstamp::GitStamp;
use crate::layout::{RecordKind, check_stem};
use crate::rev::{self, Revisions};
use crate::store::{Changes, Marks, NodeAfter, OpIndex, Options, State, Store, io_error};
use crate::watch::{Delivered, Watch};
use crate::write::Recovered;
use rdm_schema::links::{Record, ReverseIndex};

/// A file whose modification time is not older than this when it was read is read again on every
/// validation until a read finds it old enough (git's racily-clean rule). It covers FAT (2 s) and
/// HFS+ (1 s); APFS and NTFS are finer, but the rule does not depend on that.
pub(crate) const RACY_WINDOW: Duration = Duration::from_secs(2);

/// Whether a file with this modification time, read at `read_at`, could still be changed again
/// within the same timestamp tick. A modification time in the future is also racy.
pub(crate) fn is_racy(mtime: SystemTime, read_at: SystemTime) -> bool {
    read_at
        .duration_since(mtime)
        .map_or(true, |age| age < RACY_WINDOW)
}

/// Whether a file whose signature was recorded as `recorded` (and `racy` then) is unchanged now that
/// it is statted as `now`: the one comparison every read path makes, so a racy entry is never kept.
pub(crate) fn kept(recorded: &FileStat, racy: bool, now: &FileStat) -> bool {
    !racy && recorded == now
}

/// A deterministic fingerprint of a file's bytes, to tell a re-read that found nothing new from
/// one that found a change. Not a security boundary.
pub(crate) fn digest(bytes: &[u8]) -> u64 {
    let mut h = DefaultHasher::new();
    h.write(bytes);
    h.finish()
}

/// [`digest`], exposed to `rdm-bench`'s digest ceiling (P3) in profile builds only, so the ceiling
/// times the cache's own hash rather than a copy that could diverge. The default build's surface is
/// unchanged.
#[cfg(feature = "profile")]
#[must_use]
pub fn digest_for_bench(bytes: &[u8]) -> u64 {
    digest(bytes)
}

/// One decoded file and what a revalidation compares it with.
#[derive(Debug, Clone)]
pub(crate) struct Entry<T, A = ()> {
    record: T,
    /// What is derived from the record once and kept with it: a node's `rev`.
    aux: A,
    /// The signature statted before the file was read, so a change made during the read shows up
    /// on the next validation.
    stat: FileStat,
    racy: bool,
    digest: u64,
    /// The warnings the codec made reading this file (`unknown_key`).
    diags: Vec<Diagnostic>,
}

/// The entries of one directory by file name, which sort as the listing does: a revalidation walks
/// the listing and the table together in one ordered pass. A B-tree, so that an entry lands at the
/// same cost wherever its name sorts (a sorted `Vec` shifts every row after it).
///
/// It remembers the names whose entry was put or taken since the views last settled
/// ([`Entries::changes`]).
#[derive(Debug)]
struct Table<T, A = ()> {
    rows: BTreeMap<String, Entry<T, A>>,
    touched: BTreeSet<String>,
    /// Whether a put or take is recorded in `touched`. Off until the derived views are first built
    /// ([`Entries::applied`]): the open's walk puts every file of the campaign, and nobody applies
    /// what it names (the views are built whole), so recording it would be a second index of the
    /// whole campaign.
    tracking: bool,
}

/// Calls `f` for each row of `t`, in name order, counting each as a visit.
fn walk_rows<T, A>(t: &Table<T, A>, f: &mut impl FnMut(&str, &FileStat, bool, u64)) {
    for (name, e) in &t.rows {
        visit(VisitKind::State);
        f(name, &e.stat, e.racy, e.digest);
    }
}

impl<T, A> Default for Table<T, A> {
    fn default() -> Self {
        Self {
            rows: BTreeMap::new(),
            touched: BTreeSet::new(),
            tracking: false,
        }
    }
}

impl<T, A> Table<T, A> {
    fn get(&self, name: &str) -> Option<&Entry<T, A>> {
        self.rows.get(name)
    }

    fn put(&mut self, name: String, entry: Entry<T, A>) {
        if self.tracking {
            self.touched.insert(name.clone());
        }
        self.rows.insert(name, entry);
    }

    /// Puts rows already in name order into a table that holds none.
    fn put_sorted(&mut self, rows: Vec<(String, Entry<T, A>)>) {
        if self.tracking {
            self.touched.extend(rows.iter().map(|(n, _)| n.clone()));
        }
        self.rows = rows.into_iter().collect();
    }

    fn take(&mut self, name: &str) -> bool {
        let gone = self.rows.remove(name).is_some();
        if gone && self.tracking {
            self.touched.insert(name.to_owned());
        }
        gone
    }

    /// A re-read that found the bytes the entry holds: only its signature moves, and nothing
    /// changed for the views.
    fn restat(&mut self, name: &str, stat: FileStat, racy: bool) {
        if let Some(e) = self.rows.get_mut(name) {
            e.stat = stat;
            e.racy = racy;
        }
    }

    fn values(&self) -> impl Iterator<Item = &Entry<T, A>> {
        self.rows.values().inspect(|_| visit(VisitKind::State))
    }
}

/// The entries of the three directories of a campaign, and the generation they belong to.
#[derive(Debug, Default)]
pub(crate) struct Entries {
    nodes: Table<Node, Rev>,
    comments: Table<Comment>,
    amendments: Table<Amendment>,
    /// Bumped whenever any entry changes.
    generation: u64,
    /// The generation the derived views of the store were built from.
    built: u64,
    /// The names of the entries are in `touched` of each table since the views last settled; this
    /// says that the set is not the whole of what changed (a write-through that could not stat its
    /// file): the views are built, not applied ([`Entries::changes`]).
    unknown: bool,
    /// The git stamp of the campaign's repository; `None` when the campaign is in no repository.
    git: Option<GitStamp>,
    /// A git operation was seen and its full verification of the history has not completed.
    verify_pending: bool,
    /// What the OS reports changed; `None` until armed.
    watch: Option<Watch>,
    /// The files the watcher reported to a write ([`Entries::settle_for_write`]) or to a read
    /// ([`Entries::poll_gap`]) that no read has taken yet: the next read rereads them.
    reported: BTreeSet<(RecordKind, String)>,
    /// The last drain of a write ([`Entries::settle_for_write`]) found a loss or a git move, or the
    /// watcher is not armed: it cannot vouch. It stands for every pass of that write
    /// ([`Entries::unvouched`]), which an unarmed watcher would say again at each.
    unvouched: bool,
    /// A test drops what the watcher reports ([`CachedCampaign::deafen_watch`]).
    #[cfg(feature = "test-support")]
    deaf: bool,
    /// A deaf watcher reports one loss, the next time a write polls it
    /// ([`CachedCampaign::lose_watch`]).
    #[cfg(feature = "test-support")]
    lose: bool,
}

/// The file names of a directory, sorted, as the file system lists them: a missing directory has
/// none.
fn listed_raw(fs: &dyn Fs, root: &Path, record: RecordKind) -> Result<Vec<String>, StoreError> {
    match fs.list_dir(&record.dir_path(root)) {
        Ok(names) => Ok(names),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(io_error(record.dir(), &e)),
    }
}

/// The file names of a directory that a loader reads: `<id>.json` and no other, sorted.
fn listed(fs: &dyn Fs, root: &Path, record: RecordKind) -> Result<Vec<String>, StoreError> {
    let mut names = listed_raw(fs, root, record)?;
    names.retain(|n| record.is_record_file(n));
    Ok(names)
}

/// [`listed`] with the signature the listing reports for each name, in two parallel vectors.
fn listed_with_stat(
    fs: &dyn Fs,
    root: &Path,
    record: RecordKind,
) -> Result<(Vec<String>, Vec<FileStat>), StoreError> {
    let dir = record.dir();
    match fs.list_dir_stat(&record.dir_path(root)) {
        Ok(rows) => Ok(rows
            .into_iter()
            .filter(|(n, _)| record.is_record_file(n))
            .unzip()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok((Vec::new(), Vec::new())),
        Err(e) => Err(io_error(dir, &e)),
    }
}

/// The files a loader reads in the directory of `record`, sorted, each with the signature the
/// listing reports: what the snapshot's sweep compares with the signatures it holds.
pub(crate) fn listed_files(
    fs: &dyn Fs,
    root: &Path,
    record: RecordKind,
) -> Result<(Vec<String>, Vec<FileStat>), StoreError> {
    listed_with_stat(fs, root, record)
}

/// How one directory's files are judged on a revalidation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Check {
    /// Every listed file is statted (today's path).
    Stat,
    /// The signature comes from the listing; a file whose listed signature equals its entry's and
    /// whose entry is not racy is kept without a call, any other is confirmed by one stat in
    /// `load_file` (the listing's metadata can lag a rename-published file).
    Listing,
    /// A name already in the table is trusted with no call; a new name is read, a missing one is
    /// dropped (the history files under the narrowed promise).
    Name,
}

/// What a directory of the campaign holds: its kind, which file names it reads, and how a record
/// of it gives its id and what is kept with it.
struct Dir<T, A> {
    record: RecordKind,
    id_of: fn(&T) -> String,
    aux_of: fn(&T) -> A,
}

const NODES: Dir<Node, Rev> = Dir {
    record: RecordKind::Node,
    id_of: node_id_of,
    aux_of: rev::rev,
};
const COMMENTS: Dir<Comment, ()> = Dir {
    record: RecordKind::Comment,
    id_of: |c| c.id.to_string(),
    aux_of: |_| (),
};
const AMENDMENTS: Dir<Amendment, ()> = Dir {
    record: RecordKind::Amendment,
    id_of: |a| a.id.to_string(),
    aux_of: |_| (),
};

/// What looking at one file found.
enum Loaded<T, A> {
    /// The file is gone: listed and then removed or renamed before it was statted or read.
    Gone,
    /// The signature is unchanged and the entry is clean: nothing was read.
    Kept,
    /// The file was read again and holds the bytes the entry holds: only its signature moves.
    Same(FileStat, bool),
    /// A new or changed record.
    New(Entry<T, A>),
}

/// One stat, as the `load_file.stat` span: the single site of the stats the engine makes outside a
/// write (a record file's, the record directories'), so that the profile's hits and the calls of
/// `CountingFs` count the same stats.
pub(crate) fn stat_counted(fs: &dyn Fs, path: &Path) -> io::Result<FileStat> {
    crate::span!(crate::span::IO, "load_file.stat");
    fs.stat(path)
}

/// Looks at one file: stat, and read it again unless its entry is clean and its signature
/// unchanged (`force` reads regardless, for the files a write touches). A file that is gone is
/// absent and never an `Io` error (`store.md`, §Cache, revalidation step 4).
fn load_file<T: Stored, A>(
    fs: &dyn Fs,
    path: &Path,
    kind: &Dir<T, A>,
    name: &str,
    prev: Option<&Entry<T, A>>,
    read_at: SystemTime,
    force: bool,
) -> Result<Loaded<T, A>, StoreError> {
    crate::span!(crate::span::CALL, "load_file");
    let file = kind.record.logical_of_file(name);
    let stat = match stat_counted(fs, path) {
        Ok(s) => s,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Loaded::Gone),
        Err(e) => return Err(io_error(&file, &e)),
    };
    if !force
        && let Some(e) = prev
        && kept(&e.stat, e.racy, &stat)
    {
        return Ok(Loaded::Kept);
    }
    let bytes = {
        crate::span!(let mut read = crate::span::IO, "load_file.read");
        let bytes = match fs.read(path) {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Loaded::Gone),
            Err(e) => return Err(io_error(&file, &e)),
        };
        read.add_bytes(bytes.len());
        bytes
    };
    let sum = {
        crate::span!(
            crate::span::COMPUTE,
            "load_file.digest",
            bytes = bytes.len()
        );
        digest(&bytes)
    };
    let racy = is_racy(stat.mtime, read_at);
    if prev.is_some_and(|e| e.digest == sum) {
        return Ok(Loaded::Same(stat, racy));
    }
    let decoded = {
        crate::span!(
            crate::span::COMPUTE,
            "load_file.decode",
            bytes = bytes.len()
        );
        decode::<T>(&file, &bytes)?
    };
    let stem = RecordKind::id_of_file(name).unwrap_or(name);
    let held = (kind.id_of)(&decoded.value);
    check_stem(&file, stem, &held)?;
    let aux = {
        crate::span!(crate::span::COMPUTE, "load_file.rev");
        (kind.aux_of)(&decoded.value)
    };
    Ok(Loaded::New(Entry {
        record: decoded.value,
        aux,
        stat,
        racy,
        digest: sum,
        diags: decoded.diagnostics,
    }))
}

/// Revalidates one directory's entries in one ordered walk over the sorted listing and the sorted
/// table. Returns whether anything changed. A file that does not decode is reported for itself and
/// is not cached: the entry it replaces is dropped so the next validation reads it again.
fn sync_kind<T: Stored, A>(
    fs: &dyn Fs,
    root: &Path,
    kind: &Dir<T, A>,
    check: Check,
    read_at: SystemTime,
    table: &mut Table<T, A>,
) -> Result<bool, StoreError> {
    crate::span!(crate::span::IO, "sync_kind");
    let (names, listed_stats) = match check {
        Check::Listing => listed_with_stat(fs, root, kind.record)?,
        Check::Name => {
            let mut names = listed_raw(fs, root, kind.record)?;
            // The usual read finds the names it holds: nothing to load, drop or check. A name that is
            // not the next one held is tested for the id syntax, by the predicate of the filter below,
            // and a stray one (a `.DS_Store`, another writer's temp file) is passed over, so it costs
            // one test and does not send the read through the filter and the merge.
            visit_n(VisitKind::State, names.len() + table.rows.len());
            let mut held = table.rows.keys().peekable();
            let unchanged = names.iter().all(|n| {
                if held.peek() == Some(&n) {
                    held.next();
                    true
                } else {
                    !kind.record.is_record_file(n)
                }
            }) && held.peek().is_none();
            if unchanged {
                return Ok(false);
            }
            names.retain(|n| kind.record.is_record_file(n));
            (names, Vec::new())
        }
        Check::Stat => (listed(fs, root, kind.record)?, Vec::new()),
    };
    let mut path = kind.record.dir_path(root);
    // The merge-join of the sorted listing with the table's ordered iterator: one cursor over
    // each, advanced in lockstep, so the walk is O(listed + held). What it decides is collected
    // and applied after the walk, which holds the table borrowed.
    let cold = table.rows.is_empty();
    let mut puts: Vec<(String, Entry<T, A>)> = Vec::new();
    let mut restats: Vec<(&str, FileStat, bool)> = Vec::new();
    let mut gone: Vec<String> = Vec::new();
    let mut failed: Option<(&str, StoreError)> = None;
    {
        let mut held = table.rows.iter().peekable();
        'listed: for (at, name) in names.iter().enumerate() {
            visit(VisitKind::State);
            // The rows held before this name are no longer listed.
            while let Some((n, _)) = held.next_if(|(n, _)| n.as_str() < name.as_str()) {
                visit(VisitKind::State);
                gone.push(n.clone());
            }
            let entry = held
                .next_if(|(n, _)| n.as_str() == name.as_str())
                .map(|(_, e)| e);
            let trusted = entry.is_some()
                && match check {
                    Check::Stat => false,
                    Check::Name => true,
                    Check::Listing => entry.is_some_and(|e| {
                        listed_stats
                            .get(at)
                            .is_some_and(|l| kept(&e.stat, e.racy, l))
                    }),
                };
            if trusted {
                continue 'listed;
            }
            path.push(name);
            let loaded = load_file(fs, &path, kind, name, entry, read_at, false);
            path.pop();
            match loaded {
                Err(e) => {
                    failed = Some((name, e));
                    break 'listed;
                }
                Ok(Loaded::Gone) => {
                    if entry.is_some() {
                        gone.push(name.clone());
                    }
                }
                Ok(Loaded::Kept) => {}
                Ok(Loaded::Same(stat, racy)) => restats.push((name, stat, racy)),
                Ok(Loaded::New(e)) => puts.push((name.clone(), e)),
            }
        }
        if failed.is_none() {
            for (n, _) in held {
                visit(VisitKind::State);
                gone.push(n.clone());
            }
        }
    }
    let changed = !gone.is_empty() || !puts.is_empty();
    for name in &gone {
        table.take(name);
    }
    for (name, stat, racy) in restats {
        table.restat(name, stat, racy);
    }
    // A table that held nothing (the open's walk) is built in one pass from the sorted names: a
    // B-tree built from sorted rows costs far less than the same rows put one by one.
    if cold {
        table.put_sorted(puts);
    } else {
        for (name, entry) in puts {
            table.put(name, entry);
        }
    }
    if let Some((name, e)) = failed {
        table.take(name);
        return Err(e);
    }
    Ok(changed)
}

/// Reads one file of a table from the disk whatever its entry says, and says whether the entry
/// changed. A file that is gone is dropped; one that does not decode is dropped and fails.
fn reread_file<T: Stored, A>(
    fs: &dyn Fs,
    root: &Path,
    kind: &Dir<T, A>,
    table: &mut Table<T, A>,
    name: &str,
    read_at: SystemTime,
) -> Result<bool, StoreError> {
    if !kind.record.is_record_file(name) {
        return Ok(false);
    }
    let path = kind.record.dir_path(root).join(name);
    match load_file(fs, &path, kind, name, table.get(name), read_at, true) {
        Err(e) => {
            table.take(name);
            Err(e)
        }
        Ok(Loaded::Gone) => Ok(table.take(name)),
        Ok(Loaded::Kept) => Ok(false),
        Ok(Loaded::Same(stat, racy)) => {
            table.restat(name, stat, racy);
            Ok(false)
        }
        Ok(Loaded::New(entry)) => {
            table.put(name.to_owned(), entry);
            Ok(true)
        }
    }
}

fn node_id_of(n: &Node) -> String {
    n.id().to_string()
}

impl Entries {
    /// Revalidates every entry against the directories: list, stat, read what differs.
    ///
    /// On an error the entries that were read stay, the one that failed is dropped, and the
    /// generation is bumped, so the next call starts from the files again.
    pub(crate) fn revalidate(&mut self, fs: &dyn Fs, root: &Path) -> Result<(), StoreError> {
        self.walk(fs, root, [Check::Stat; 3])
    }

    /// The node check, the gap fallback of a read: the node files by listing and signature, the
    /// history files by name; but when the git stamp moved, or a verification it started has not
    /// completed, today's full [`Entries::revalidate`] once (the history guard).
    pub(crate) fn revalidate_nodes(&mut self, fs: &dyn Fs, root: &Path) -> Result<(), StoreError> {
        if self.git.as_mut().is_some_and(GitStamp::moved) {
            self.verify_pending = true;
        }
        if self.verify_pending {
            return self.verify_all(fs, root);
        }
        self.walk(fs, root, [Check::Listing, Check::Name, Check::Name])
    }

    /// Verifies every file against its signature, as [`Entries::revalidate`] does, and takes the git
    /// stamp first so an operation that lands during the pass is seen by the next read. It stays pending until a pass
    /// completes.
    pub(crate) fn verify_all(&mut self, fs: &dyn Fs, root: &Path) -> Result<(), StoreError> {
        if let Some(git) = self.git.as_mut() {
            git.moved();
        }
        self.verify_pending = true;
        self.revalidate(fs, root)?;
        self.verify_pending = false;
        Ok(())
    }

    /// The git stamp as last seen, before the files it guards were read; `[None, None]` when the
    /// campaign is in no repository.
    pub(crate) fn git_seen(&self) -> [Option<FileStat>; 2] {
        self.git.as_ref().map_or([None, None], GitStamp::seen)
    }

    /// Arms the git stamp of the campaign at `root`, before the first walk.
    pub(crate) fn watch_git(&mut self, root: &Path) {
        self.git = GitStamp::find(root);
    }

    /// Arms the watcher on the campaign at `root`, before the first
    /// walk, so a change between arming and the walk is seen twice and never zero times.
    pub(crate) fn arm_watch(&mut self, root: &Path) {
        self.watch = Some(Watch::arm(root));
    }

    /// The revalidation of a read: the files the OS reported changed are read again,
    /// and nothing else is looked at. Any gap in the report (`watch/mod.rs`) runs the node check
    /// ([`Entries::revalidate_nodes`]) instead. The git stamp is read on every read: with a healthy
    /// watcher a move runs the node walk once, and a move together with a gap sets `verify_pending`, so
    /// the node check verifies the history in full.
    pub(crate) fn revalidate_notified(
        &mut self,
        fs: &dyn Fs,
        root: &Path,
    ) -> Result<(), StoreError> {
        let gap = self.poll_gap(root);
        let result = self.reread_reported(fs, root).and_then(|_| {
            if gap {
                self.revalidate_nodes(fs, root)
            } else {
                Ok(())
            }
        });
        if result.is_err()
            && let Some(watch) = self.watch.as_mut()
        {
            watch.unsettled();
        }
        result
    }

    /// The drain of a catch-up that has the journal to name what the watcher missed: the files the
    /// watcher reported are read again, and `false` says it cannot vouch (a gap, an unarmed
    /// watcher, a moved git stamp), so the caller does the node check instead.
    pub(crate) fn drain_for_journal(
        &mut self,
        fs: &dyn Fs,
        root: &Path,
    ) -> Result<bool, StoreError> {
        // The barrier of a write, not the read's bare poll: on macOS the stream delivers late, and
        // an in-place edit by another process that it has not reported yet is in neither the journal
        // nor `reported`, which the node check this catch-up replaces would have found. After the
        // barrier the drain has every edit made before the call; a marker that cannot be made or
        // was not reported in time is a gap, and the caller does the node check. Elsewhere the
        // barrier waits for nothing.
        let proof = self.barrier_for_write(root);
        let gap = self.drain(root, |watch, root| watch.poll_delivered(root, proof));
        self.reread_reported(fs, root)?;
        Ok(!gap)
    }

    /// Reads again the files the last drain kept from the watcher, and forgets them. A read
    /// that fails leaves the next read to run the node check, so a file that does not decode keeps
    /// failing it.
    ///
    /// Answers the files it read again, for the caller that brings the derived views up to them
    /// (`Store::apply_pending`).
    pub(crate) fn reread_reported(
        &mut self,
        fs: &dyn Fs,
        root: &Path,
    ) -> Result<BTreeSet<(RecordKind, String)>, StoreError> {
        let names = std::mem::take(&mut self.reported);
        if names.is_empty() {
            return Ok(names);
        }
        let result = self.reread(fs, root, &names);
        if result.is_err()
            && let Some(watch) = self.watch.as_mut()
        {
            watch.unsettled();
        }
        result.map(|()| names)
    }

    /// The barrier of a write, run before it takes the writer lock (`store.md`, §Cache): the
    /// stream has reported everything changed before this call when it returns. It gives the proof
    /// [`Entries::settle_for_write`] needs, so the drain cannot come first.
    pub(crate) fn barrier_for_write(&mut self, root: &Path) -> Delivered {
        self.watch
            .as_mut()
            .map_or_else(Delivered::unwatched, |w| w.barrier(root))
    }

    /// The one drain of a write, under the writer lock, on the watcher its barrier ran on
    /// ([`Entries::barrier_for_write`]): under the lock, so that what an outside edit does between
    /// the drain and the publish is the hold's length and not the lock wait's too. A write never
    /// calls [`Entries::poll_gap`], which is the read's, without the barrier. The files the drain
    /// named wait in `reported` for the reread in `validate_reads`, and whether the watcher could
    /// vouch is [`Entries::unvouched`].
    pub(crate) fn settle_for_write(&mut self, root: &Path, proof: Delivered) {
        debug_assert!(
            self.watch.is_some() || proof.is_unwatched(),
            "a barrier ran on a watcher this handle no longer has"
        );
        crate::lock::observe::drained();
        self.unvouched = self.drain(root, |watch, root| watch.poll_delivered(root, proof));
    }

    /// What [`Entries::settle_for_write`] found: whether the watcher could vouch for the write's
    /// reads. It stays the same across the passes of one write.
    pub(crate) fn unvouched(&self) -> bool {
        self.unvouched
    }

    /// Reads what the watcher and the git stamp say, for a write that cannot name the files that
    /// changed from them: whether the node check is due (the watcher lost events, is not armed, or
    /// the git stamp moved; a move together with a loss also sets `verify_pending`, so the check
    /// verifies the history in full). The files the watcher did report are kept for the next read. The gap is cleared here, so the caller that sees `true` runs
    /// [`Entries::revalidate_nodes`] itself.
    ///
    /// A watcher that is not armed says "gap" for ever, so a caller that has just run the node
    /// check cannot take a gap for news.
    fn poll_gap(&mut self, root: &Path) -> bool {
        self.drain(root, Watch::poll)
    }

    /// The drain both callers share: `poll` is the watcher's own, with the barrier's proof or without.
    fn drain(
        &mut self,
        root: &Path,
        poll: impl FnOnce(&mut Watch, &Path) -> crate::watch::Polled,
    ) -> bool {
        let moved = self.git.as_mut().is_some_and(GitStamp::moved);
        let Some(watch) = self.watch.as_mut() else {
            self.verify_pending |= moved;
            return true;
        };
        let polled = poll(watch, root);
        #[cfg(feature = "test-support")]
        let polled = if self.deaf {
            crate::watch::Polled {
                lost: std::mem::take(&mut self.lose),
                ..crate::watch::Polled::default()
            }
        } else {
            polled
        };
        self.verify_pending |= moved && polled.lost;
        self.reported.extend(polled.names);
        polled.lost || moved
    }

    fn walk(&mut self, fs: &dyn Fs, root: &Path, checks: [Check; 3]) -> Result<(), StoreError> {
        crate::span!(crate::span::CALL, "entries.revalidate");
        // One instant for the whole pass, taken before the first stat.
        let read_at = SystemTime::now();
        let mut changed = false;
        let [nodes, comments, amendments] = checks;
        let result = (|| {
            changed |= sync_kind(fs, root, &NODES, nodes, read_at, &mut self.nodes)?;
            changed |= sync_kind(fs, root, &COMMENTS, comments, read_at, &mut self.comments)?;
            changed |= sync_kind(
                fs,
                root,
                &AMENDMENTS,
                amendments,
                read_at,
                &mut self.amendments,
            )?;
            Ok(())
        })();
        // A failure part-way may have changed entries before it: count them.
        if changed || result.is_err() {
            self.generation += 1;
        }
        result
    }

    /// Reads the node files of `ids` from the disk whatever their entries say: the files a write
    /// touches are judged against the disk and never against a signature (`store.md`, write
    /// algorithm step 3.2). A file that is gone is dropped.
    pub(crate) fn reread_nodes(
        &mut self,
        fs: &dyn Fs,
        root: &Path,
        ids: &BTreeSet<NodeId>,
    ) -> Result<(), StoreError> {
        let files = ids
            .iter()
            .map(|id| (RecordKind::Node, RecordKind::Node.file_name(id)))
            .collect();
        self.reread(fs, root, &files)
    }

    /// [`Entries::reread_nodes`] for any files of the three directories, named: the files the OS
    /// reported changed. A name that is not `<id>.json` of its directory is passed over.
    pub(crate) fn reread(
        &mut self,
        fs: &dyn Fs,
        root: &Path,
        files: &BTreeSet<(RecordKind, String)>,
    ) -> Result<(), StoreError> {
        let read_at = SystemTime::now();
        let mut changed = false;
        let mut failed = None;
        for (record, name) in files {
            let step = match record {
                RecordKind::Node => reread_file(fs, root, &NODES, &mut self.nodes, name, read_at),
                RecordKind::Comment => {
                    reread_file(fs, root, &COMMENTS, &mut self.comments, name, read_at)
                }
                RecordKind::Amendment => {
                    reread_file(fs, root, &AMENDMENTS, &mut self.amendments, name, read_at)
                }
            };
            match step {
                Ok(c) => changed |= c,
                Err(e) => {
                    changed = true;
                    failed = Some(e);
                    break;
                }
            }
        }
        if changed {
            self.generation += 1;
        }
        failed.map_or(Ok(()), Err)
    }

    /// Calls `f` for each file of `record`, in name order, with its signature, whether it is racy
    /// and the digest of its bytes: what the snapshot keeps to tell later that a file changed.
    pub(crate) fn each_file(
        &self,
        record: RecordKind,
        mut f: impl FnMut(&str, &FileStat, bool, u64),
    ) {
        match record {
            RecordKind::Node => walk_rows(&self.nodes, &mut f),
            RecordKind::Comment => walk_rows(&self.comments, &mut f),
            RecordKind::Amendment => walk_rows(&self.amendments, &mut f),
        }
    }

    /// Whether the derived views lag the entries.
    pub(crate) fn is_stale(&self) -> bool {
        self.generation != self.built
    }

    /// Drops the entry of a path, so the next validation reads it. The watcher of the `Notify`
    /// setting is told of the path as if the OS had reported it, because it reads nothing else.
    pub(crate) fn forget(&mut self, path: &str) {
        let Some((record, name)) = RecordKind::from_logical(path) else {
            return;
        };
        let gone = match record {
            RecordKind::Node => self.nodes.take(name),
            RecordKind::Comment => self.comments.take(name),
            RecordKind::Amendment => self.amendments.take(name),
        };
        if let Some(watch) = self.watch.as_mut() {
            watch.reported(record, name);
        }
        if gone {
            self.generation += 1;
        }
    }

    /// Files changed that the watcher cannot have been told of yet, by this handle's own doing (a
    /// recovery that redid a write): the next read runs the node check.
    pub(crate) fn changed_unreported(&mut self) {
        if let Some(watch) = self.watch.as_mut() {
            watch.unsettled();
        }
    }

    /// Builds the derived views from the entries: the campaign, its revisions, the reverse index,
    /// the op index and the diagnostics of the files.
    pub(crate) fn build(&mut self, slug: &Name) -> Result<State, StoreError> {
        crate::span!(crate::span::COMPUTE, "entries.build");
        visit_n(
            VisitKind::State,
            self.nodes.rows.len() + self.comments.rows.len() + self.amendments.rows.len(),
        );
        let opened = {
            crate::span!(crate::span::COMPUTE, "entries.build.campaign");
            Campaign::open(
                self.nodes
                    .values()
                    .map(|e| e.record.clone())
                    .collect::<Vec<_>>(),
                slug,
            )?
        };
        let campaign = opened.campaign;
        let revs = {
            crate::span!(crate::span::COMPUTE, "entries.build.revs");
            self.nodes
                .values()
                .map(|e| (e.record.id().clone(), e.aux.clone()))
                .collect()
        };
        let comments: BTreeMap<CommentId, Comment> = {
            crate::span!(crate::span::COMPUTE, "entries.build.comments");
            self.comments
                .values()
                .map(|e| (e.record.id.clone(), e.record.clone()))
                .collect()
        };
        let amendments: BTreeMap<AmendmentId, Amendment> = {
            crate::span!(crate::span::COMPUTE, "entries.build.amendments");
            self.amendments
                .values()
                .map(|e| (e.record.id.clone(), e.record.clone()))
                .collect()
        };
        let file_diags = {
            crate::span!(crate::span::COMPUTE, "entries.build.file_diags");
            let mut file_diags: BTreeMap<String, Vec<Diagnostic>> = BTreeMap::new();
            let all = self
                .nodes
                .values()
                .flat_map(|e| &e.diags)
                .chain(self.comments.values().flat_map(|e| &e.diags))
                .chain(self.amendments.values().flat_map(|e| &e.diags));
            for d in all {
                file_diags
                    .entry(d.file.clone())
                    .or_default()
                    .push(d.clone());
            }
            file_diags
        };
        let reverse = {
            crate::span!(crate::span::COMPUTE, "entries.build.reverse");
            // The references of the nodes are the campaign's own (`Campaign::refs`): this index
            // holds those of the comments and the amendments.
            ReverseIndex::from_records(
                comments
                    .values()
                    .map(Record::Comment)
                    .chain(amendments.values().map(Record::Amendment)),
            )
        };
        let ops = {
            crate::span!(crate::span::COMPUTE, "entries.build.ops");
            let mut ops = OpIndex::default();
            amendments.values().for_each(|a| ops.add_amendment(a));
            comments.values().for_each(|c| ops.add_comment(c));
            campaign
                .nodes()
                .for_each(|n| ops.replace_node(n.id(), Some(n)));
            ops
        };
        self.applied();
        let revisions = Revisions::build(revs, &campaign);
        let marks = Marks::build(&campaign, amendments.values());
        Ok(State {
            campaign,
            comments,
            amendments,
            revisions,
            file_diags,
            reverse,
            ops,
            marks,
        })
    }

    /// Write-through of a node file the writer has published. `read_at` is the instant taken
    /// before the write began, so the entry is racy and is read once more within the window.
    /// Returns whether the file could be statted.
    pub(crate) fn wrote_node(
        &mut self,
        at: &Published<'_>,
        node: &Node,
        text: &str,
        rev: Rev,
        diags: Vec<Diagnostic>,
    ) -> bool {
        let name = RecordKind::Node.file_name(&node.id());
        let Some(stat) = self.stat_written(at, RecordKind::Node, &name) else {
            self.nodes.take(&name);
            return false;
        };
        self.nodes.put(
            name,
            Entry {
                record: node.clone(),
                aux: rev,
                racy: is_racy(stat.mtime, at.began),
                stat,
                digest: digest(text.as_bytes()),
                diags,
            },
        );
        true
    }

    /// Write-through of a comment file.
    pub(crate) fn wrote_comment(
        &mut self,
        at: &Published<'_>,
        comment: &Comment,
        text: &str,
    ) -> bool {
        let name = RecordKind::Comment.file_name(&comment.id);
        let Some(stat) = self.stat_written(at, RecordKind::Comment, &name) else {
            self.comments.take(&name);
            return false;
        };
        self.comments.put(
            name,
            Entry {
                record: comment.clone(),
                aux: (),
                racy: is_racy(stat.mtime, at.began),
                stat,
                digest: digest(text.as_bytes()),
                diags: Vec::new(),
            },
        );
        true
    }

    /// Write-through of an amendment file.
    pub(crate) fn wrote_amendment(
        &mut self,
        at: &Published<'_>,
        amendment: &Amendment,
        text: &str,
    ) -> bool {
        let name = RecordKind::Amendment.file_name(&amendment.id);
        let Some(stat) = self.stat_written(at, RecordKind::Amendment, &name) else {
            self.amendments.take(&name);
            return false;
        };
        self.amendments.put(
            name,
            Entry {
                record: amendment.clone(),
                aux: (),
                racy: is_racy(stat.mtime, at.began),
                stat,
                digest: digest(text.as_bytes()),
                diags: Vec::new(),
            },
        );
        true
    }

    fn stat_written(&self, at: &Published<'_>, record: RecordKind, name: &str) -> Option<FileStat> {
        at.fs.stat(&record.dir_path(at.root).join(name)).ok()
    }

    /// Write-through of a deleted node file.
    pub(crate) fn deleted_node(&mut self, id: &NodeId) {
        self.nodes.take(&RecordKind::Node.file_name(id));
    }

    /// The derived views were updated in step with the entries: they belong to the generation.
    /// With `false` (a file could not be statted) they are left stale and rebuilt next time.
    pub(crate) fn settle(&mut self, in_step: bool) {
        self.generation += 1;
        if in_step {
            self.applied();
        } else {
            self.unknown = true;
        }
    }

    /// The derived views hold the entries as they are: nothing is left to apply.
    pub(crate) fn applied(&mut self) {
        self.nodes.touched.clear();
        self.comments.touched.clear();
        self.amendments.touched.clear();
        self.nodes.tracking = true;
        self.comments.tracking = true;
        self.amendments.tracking = true;
        self.unknown = false;
        self.built = self.generation;
    }

    /// What changed in the entries since the views last settled, as the records now are: the
    /// after-image of each name touched, `None` for a name whose file is gone. `None` for a change
    /// that cannot be named (a write-through that failed to stat its file, a file not named after
    /// its record): the caller builds the views. Takes nothing, so a failed apply leaves the names
    /// for the next try.
    pub(crate) fn changes(&self) -> Option<Changes> {
        if self.unknown {
            return None;
        }
        let stem = RecordKind::id_of_file;
        let mut ch = Changes::default();
        for name in &self.nodes.touched {
            let id = NodeId::parse(stem(name)?).ok()?;
            let after = match self.nodes.get(name) {
                None => None,
                Some(e) if e.record.id() == &id => Some(NodeAfter {
                    node: e.record.clone(),
                    rev: e.aux.clone(),
                    diags: e.diags.clone(),
                }),
                Some(_) => return None,
            };
            ch.nodes.push((id, after));
        }
        for name in &self.comments.touched {
            let id = CommentId::parse(stem(name)?).ok()?;
            let after = match self.comments.get(name) {
                None => None,
                Some(e) if e.record.id == id => Some((e.record.clone(), e.diags.clone())),
                Some(_) => return None,
            };
            ch.comments.push((id, after));
        }
        for name in &self.amendments.touched {
            let id = AmendmentId::parse(stem(name)?).ok()?;
            let after = match self.amendments.get(name) {
                None => None,
                Some(e) if e.record.id == id => Some((e.record.clone(), e.diags.clone())),
                Some(_) => return None,
            };
            ch.amendments.push((id, after));
        }
        Some(ch)
    }
}

/// Where a write-through stats the files it published, and the instant the entries it makes
/// count as read at: taken before the write began, so each entry is racy.
pub(crate) struct Published<'a> {
    pub(crate) fs: &'a dyn Fs,
    pub(crate) root: &'a Path,
    pub(crate) began: SystemTime,
}

/// A campaign held in memory by a long-lived process: reads are served from decoded entries
/// revalidated against the files, writes go through to the files and into the entries.
///
/// `read` returns what a cold open would return at that moment: the same campaign,
/// revisions, reverse index, diagnostics and op index. A write returns only after its files are
/// published, so a cold reader that starts after the return sees them.
pub struct CachedCampaign {
    store: Store,
}

impl CachedCampaign {
    /// Opens the campaign at `root` and reads every file once.
    ///
    /// # Errors
    /// A per-file fault refuses the open, naming the file: `Invalid` (an unparsable file, a
    /// malformed id, `file_id_mismatch`, a rule of the node itself), `NewerFormat`, or `Io`.
    /// Damage between files loads, and is in [`Store::diagnostics`]. A `root` that is not a
    /// directory is `Io` (file `.`), and nothing is created.
    pub fn open(
        root: impl Into<PathBuf>,
        slug: &Name,
        options: Options,
    ) -> Result<Self, StoreError> {
        crate::span!(crate::span::CALL, "cached.open");
        Ok(Self {
            store: Store::open(root, slug, options)?,
        })
    }

    /// Revalidates every entry against the files and returns the store, which then holds what a
    /// cold open would hold now. It takes `&mut self`, so readers of one handle are serialized:
    /// a server shares the handle behind a mutex (a read costs one revalidation, milliseconds). A file that does not decode fails the read, naming that file,
    /// and is not cached: the next read tries it again.
    ///
    /// # Errors
    /// As [`CachedCampaign::open`].
    pub fn read(&mut self) -> Result<&Store, StoreError> {
        crate::span!(crate::span::CALL, "cached.read");
        self.store.refresh()?;
        Ok(&self.store)
    }

    /// As [`CachedCampaign::read`], and every file is verified against its signature: a read
    /// trusts the history files by name until a git operation is seen, so this is the read that sees a value-changing rewrite of one now.
    /// `read_verified()?.diagnostics()` is the verified diagnostics.
    ///
    /// # Errors
    /// As [`CachedCampaign::read`].
    pub fn read_verified(&mut self) -> Result<&Store, StoreError> {
        self.store.refresh_verified()?;
        Ok(&self.store)
    }

    /// The view as of the last [`CachedCampaign::read`], without revalidating. Exposed to the
    /// redesign's ceiling cells in profile builds only, so they time a read with its check removed
    /// on the store's own handle; the default build's surface is unchanged. It is not a read: it
    /// may lag the files by any amount.
    #[cfg(feature = "profile")]
    #[must_use]
    pub fn read_unchecked_for_bench(&self) -> &Store {
        &self.store
    }

    /// Raises `gap` on the watcher, as if the OS had reported it.
    #[cfg(feature = "test-support")]
    pub fn inject_gap(&mut self, gap: crate::watch::Gap) {
        if let Some(w) = self.store.entries.watch.as_mut() {
            w.inject(gap);
        }
    }

    /// Drops the watcher, and makes arming it fail from now on: an
    /// open that cannot arm.
    #[cfg(feature = "test-support")]
    pub fn refuse_watch(&mut self) {
        if let Some(w) = self.store.entries.watch.as_mut() {
            w.refuse();
        }
    }

    /// Keeps the watcher armed and drops everything it reports from now on, losses included: the
    /// reads and the writes of this handle have only the journal, the directory stats and the
    /// files' own stats to tell them what others changed.
    #[cfg(feature = "test-support")]
    pub fn deafen_watch(&mut self) {
        self.store.entries.deaf = true;
    }

    /// Recreates the journal as the engine does when it drops one (an outside change that no
    /// record names, a failed append): unreadable now, a new generation at the next append.
    #[cfg(feature = "test-support")]
    pub fn forget_journal(&self) -> bool {
        self.store.forget_journal()
    }

    /// The deaf watcher reports one loss at the next write, as an overflow of the OS's queue
    /// would: the write must run the node check and cannot take what it reads for complete.
    #[cfg(feature = "test-support")]
    pub fn lose_watch(&mut self) {
        self.store.entries.lose = true;
    }

    /// The barrier a write runs before it takes the lock gives up at once, as if the marker were
    /// never reported (macOS): the write must take the catch-up.
    #[cfg(all(target_os = "macos", feature = "test-support"))]
    pub fn stall_delivery(&mut self) {
        if let Some(w) = self.store.entries.watch.as_mut() {
            w.set_delivery_timeout(std::time::Duration::ZERO);
        }
    }

    /// Waits until the watcher has reported a marker file written in the root now, and with it
    /// every change made before: a test that must read after the OS has delivered waits here, not
    /// for a fixed time. Nothing the next read would take is taken.
    ///
    /// # Errors
    /// The marker cannot be written, or was not reported within ten seconds.
    #[cfg(feature = "delivery")]
    pub fn await_delivery(&mut self) -> Result<(), String> {
        let root = self.store.root().to_path_buf();
        self.store
            .entries
            .watch
            .as_mut()
            .map_or(Ok(()), |w| w.await_delivery(&root))
    }

    /// Whether the handle holds an armed watcher.
    #[cfg(feature = "test-support")]
    #[must_use]
    pub fn watching(&self) -> bool {
        self.store.entries.watch.as_ref().is_some_and(Watch::armed)
    }

    /// Publishes the whole campaign to the shared snapshot `.rdm/snapshot` under the writer lock,
    /// after reading it again.
    ///
    /// # Errors
    /// `Locked`, `Io`, and as [`CachedCampaign::read`].
    pub fn publish_snapshot(&mut self) -> Result<(), StoreError> {
        crate::span!(crate::span::CALL, "cached.publish_snapshot");
        self.store.publish_snapshot()
    }

    /// Publishes the whole campaign to `path`, after reading it again, with no lock: a rebuild
    /// writes a side file that is renamed over `.rdm/snapshot` later.
    pub(crate) fn publish_snapshot_to(
        &mut self,
        path: &Path,
        at_ms: u64,
        caught_up: bool,
    ) -> Result<(), StoreError> {
        self.store
            .publish_snapshot_to(path, at_ms, caught_up, false)
    }

    /// Brings the store up to the files by what the journal and the watcher name, in O(changes):
    /// `false` when they cannot say (a gap, a journal that wrapped or was recreated, no position,
    /// a directory that moved), and the caller does the node check. The reader that holds this
    /// store across rebuilds ([`crate::snapshot`]) calls it before it publishes.
    ///
    /// # Errors
    /// `Io`, `Invalid` as a read.
    pub(crate) fn catch_up_from_journal(&mut self) -> Result<bool, StoreError> {
        self.store.catch_up_from_journal()
    }

    /// [`CachedCampaign::catch_up_from_journal`] for a test that stalls the barrier.
    ///
    /// # Errors
    /// As the catch-up.
    #[cfg(feature = "test-support")]
    pub fn catch_up_for_test(&mut self) -> Result<bool, StoreError> {
        self.catch_up_from_journal()
    }

    /// What the last recovery did.
    #[must_use]
    pub fn last_recovered(&self) -> Option<&Recovered> {
        self.store.last_recovered()
    }

    /// Recovery on request: takes the writer lock, removes the stray temporary files, redoes every
    /// intent record left by an interrupted write, and reads the campaign again. Every write does
    /// this on its own on taking the lock; a reader that wants the settled state calls it.
    ///
    /// # Errors
    /// `Locked`, `NewerFormat` for an intent record newer than this binary, `Invalid` when a
    /// create finds other bytes where it must create a file, `Io`.
    pub fn recover(&mut self) -> Result<Recovered, StoreError> {
        crate::span!(crate::span::CALL, "cached.recover");
        self.store.recover()
    }

    /// Replaces one node file if its current `rev` is `expected_rev` (I4). It cannot change
    /// `id`, `name`, `parent_id` or `order`; a content edit needs a note and writes an amendment.
    ///
    /// # Errors
    /// `Stale`, `Locked`, `NotFound`, `Invalid` with the rule that is broken, `Io`.
    pub fn replace(&mut self, req: Request<ReplaceOp>) -> Result<Receipt<Written>, StoreError> {
        crate::span!(crate::span::CALL, "cached.replace");
        self.store.replace(req)
    }

    /// Writes a new node file. The caller minted the ids in `node`; `node.order` is not read, the
    /// store sets it from `position` (default last) and rebalances the siblings when a key grows
    /// past the limit.
    ///
    /// # Errors
    /// `Locked`, `Invalid` with the rule that is broken (`duplicate_id`, `parent_missing`,
    /// `parent_not_directory`, `name_collision`, `root_count`, `root_name_mismatch`,
    /// `unvalidated_node`, `position_not_sibling`, `note_required`, a shape rule), `Io`.
    pub fn create(&mut self, req: Request<CreateOp>) -> Result<Receipt<Written>, StoreError> {
        crate::span!(crate::span::CALL, "cached.create");
        self.store.create(req)
    }

    /// Renames or moves one node: one node file and one amendment, no id changes.
    ///
    /// # Errors
    /// `Stale`, `Locked`, `NotFound`, `Invalid` (`nothing_to_do`, `parent_missing`,
    /// `parent_not_directory`, `cycle`, `name_collision`, `position_not_sibling`,
    /// `root_delete_or_move`, `unvalidated_node`, `note_required`), `Io`.
    pub fn move_node(&mut self, req: Request<RelocateOp>) -> Result<Receipt<Written>, StoreError> {
        crate::span!(crate::span::CALL, "cached.move_node");
        self.store.move_node(req)
    }

    /// Removes a node and every descendant if the `SubtreeRev` matches. The amendment, with the
    /// snapshot of the removed nodes, is written before the first node file is removed.
    ///
    /// # Errors
    /// `Stale`, `Locked`, `NotFound`, `Invalid` (`root_delete_or_move`, `note_required`,
    /// `expected_rev_required`), `Io`.
    pub fn delete_subtree(
        &mut self,
        req: Request<DeleteOp>,
    ) -> Result<Receipt<Deleted>, StoreError> {
        crate::span!(crate::span::CALL, "cached.delete_subtree");
        self.store.delete_subtree(req)
    }

    /// Writes one comment file. It has no revision and never conflicts.
    ///
    /// # Errors
    /// `Locked`, `NotFound` for a missing node, `Invalid` (`note_forbidden`), `Io`.
    pub fn comment(&mut self, req: Request<CommentOp>) -> Result<Receipt<Commented>, StoreError> {
        crate::span!(crate::span::CALL, "cached.comment");
        self.store.comment(req)
    }

    /// Applies the ops in order as one transaction: each is checked against the state the
    /// earlier ones produced, the whole result is checked once, and either everything is
    /// written or nothing. `dry_run` runs every check and writes nothing.
    ///
    /// # Errors
    /// The first failing op as `InBatch { index, source }`; `Stale` for a stale
    /// `expected_tree_rev`; `Locked`; `Io`.
    pub fn batch(&mut self, req: Request<BatchOp>) -> Result<Receipt<Vec<OpResult>>, StoreError> {
        crate::span!(crate::span::CALL, "cached.batch");
        self.store.batch(req)
    }
}

#[cfg(all(test, feature = "test-support"))]
mod sites {
    use std::time::UNIX_EPOCH;

    use rdm_schema::visits::take as visits_taken;

    use super::{Entry, FileStat, Table};

    fn entry() -> Entry<(), ()> {
        Entry {
            record: (),
            aux: (),
            stat: FileStat {
                identity: 0,
                mtime: UNIX_EPOCH,
                size: 0,
                ctime: None,
            },
            racy: false,
            digest: 0,
            diags: Vec::new(),
        }
    }

    fn table(rows: usize) -> Table<(), ()> {
        let mut t = Table::default();
        for i in 0..rows {
            t.put(format!("r{:05}", i + 1), entry());
        }
        t
    }

    #[test]
    fn each_file_counts_the_rows_it_walks() {
        let t = table(40);
        let _ = visits_taken();
        let mut seen = 0;
        super::walk_rows(&t, &mut |_, _, _, _| seen += 1);
        assert_eq!((seen, visits_taken().state), (40, 40));
    }

    #[test]
    fn an_insert_and_a_remove_anywhere_cost_no_walk_of_the_table() {
        // Bug caught: a table that keeps its rows in one sorted array shifts every row after an
        // insert at the front, which a state visit would count.
        let mut t = table(500);
        let _ = visits_taken();
        t.put("a-first".to_owned(), entry());
        assert!(t.take("a-first"));
        assert!(!t.take("absent"));
        let seen = visits_taken();
        assert_eq!(seen.state, 0);
    }
}
