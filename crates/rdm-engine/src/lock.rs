//! The locks of a campaign, and the one place that takes them (`store.md` §Lock).
//!
//! Advisory whole-file locks taken with `fs4` and released by the kernel when the process dies.
//! A lock file is empty and never read or written. The holder record lives in its own file,
//! because on Windows `LockFileEx` denies other processes read access to the locked file. The
//! record is bytes the caller chose; it is informational and the lock state never depends on it.
//!
//! # Roles
//!
//! Every acquisition inside the crate goes through [`take`], under a [`Role`]. The role fixes the
//! file, the wait and the longest hold, so the model is here and not in the call sites:
//!
//! | role | who | file | wait | longest hold |
//! |:--|:--|:--|:--|:--|
//! | `Writer` | a write, an explicit publish | `.rdm/lock` | up to `lock_timeout` | one write |
//! | `Patch` | a reader bringing named files up to the snapshot | `.rdm/lock` | none | one light patch |
//! | `Swap` | the builder, installing a finished snapshot | `.rdm/lock` | up to [`SWAP_WAIT`] | a rename |
//! | `Builder` | the one reader rebuilding the snapshot | `.rdm/builder.lock` | none | the build |
//!
//! A reader can reach only `Patch` (it never waits), `Swap` (bounded, once per rebuild, by a
//! process that is already rebuilding) and `Builder` (it never waits). The `Builder` lock is not
//! the writer's, so a rebuild blocks no writer; it keeps memory at one transient store.
//!
//! Counters of the locks and of the rebuild path are in [`observe`], behind the `lock-trace`
//! feature, and compile to nothing without it.
//!
//! # Who does what, and when they overlap
//!
//! A writer writes the files, then publishes the pages it touched, root last, under `.rdm/lock`.
//! A reader answers with no lock. When a file differs it takes `Patch`, and a change of shape
//! (a node created, deleted or moved, a record file removed, compaction due) is built off the
//! lock into `.rdm/snapshot.new` and installed by `Swap`.
//!
//! | first \ second | writer | patch | swap | builder |
//! |:--|:--|:--|:--|:--|
//! | writer | the second waits, then `Locked` | the reader's one try loses: stale answer, files kept | waits up to 250 ms, then the build is dropped | no conflict |
//! | patch | the writer waits milliseconds | the second loses, stale answer | as for the writer | no conflict |
//! | swap | the writer waits for a rename | the reader loses, stale answer | one at a time | no conflict |
//! | builder | no conflict | no conflict | no conflict | the second reader answers stale, holds off |
//!
//! The one invariant of the snapshot: under `.rdm/lock`, a publisher writes only to the file that
//! is at `.rdm/snapshot` now. A writer opens the path at each publish; a reader checks the id in
//! the header at the path before it patches, and reopens if the file was replaced.
//!
//! # What a write does under the `Writer` lock (R1 to R5)
//!
//! **R1, the hold costs the write.** Under `.rdm/lock` a write does work in proportion to its own
//! effects plus the changes other writers made since this process last looked, never in the size
//! of the campaign. It validates its read set (R2), plans, applies, appends to the journal and
//! publishes. The node check of the whole campaign is not among them, not even for a batch that
//! presents an `expected_tree_rev`: that write takes the same path as any other.
//!
//! **R2, catch up off the lock, apply the tail under it.** The read set is the files the write
//! touches, the children and ancestors of where it places a node, the roots and the targets of
//! the references it adds. It is validated against the journal (`.rdm/journal`): the handle's held
//! position and the three directories' stats against the journal's header, the records since that
//! position reread, then the files the handle's own watcher names reread (the drain, O(changes),
//! whatever the width of the parent a node is placed in; on macOS a barrier on that same watcher
//! ran before the lock was taken, so the drain has every edit made before the call). A watcher
//! that cannot vouch (not armed) keeps the forced reread of the read set. A position the
//! journal cannot answer (a record ring that wrapped, a torn or poisoned journal, a lost watcher,
//! a moved git stamp, an outside change the journal does not record) is a `Gap`: the write releases
//! the lock, catches up off it (the node check, in `run.catch_up`) from a position and the stats
//! recorded before the pass, retakes it and applies the tail since that position: the files the
//! journal names are reread and the views follow them in O(changes), so other writers' journaled
//! writes are no gap. If that is a gap again it repeats once; the next catch-up is made under the
//! lock (`journal.retries`), and the write goes on from the state it establishes without validating
//! again, so a write that keeps being overtaken ends, and `Locked` comes only from the lock-wait
//! timeout. Each is counted, as `journal.fallbacks` and `journal.retries` in
//! [`observe`].
//!
//! **R3, waiters are served in order.** Not this leaf's, and not yet true: the lock is a plain
//! `take` with backoff, so a waiter can be overtaken, and a write that caught up retakes it the
//! same way, its timeout running from there. R3 comes with `fair_lock`.
//!
//! **R4, a reader's answer never waits on a write.** Unchanged: the roles and holds above. The
//! journal is read by no reader.
//!
//! **R5, a writer holds no whole store.** Not this leaf's: the shared snapshot and the undo log of
//! the write are what a writer holds; what the snapshot publish still allocates under the lock is
//! counted apart in `op_cost` (`EXPECTED_ALLOC`).
//!
//! The journal is appended after a write's effects and before its intent record is removed; a
//! recovery that redoes an intent record appends too. It is derived data: deleting it makes every
//! holder take one catch-up, and a write that caught up with a change the journal never recorded
//! deletes it, so that the header's stats do not hide the change from others. On Windows the
//! directories' timestamps tick coarsely, so a write waits out the tick (`run.tick_wait`) before
//! it takes the stats it puts in the header.

use crate::fs::{Fs, RealFs};
use crate::layout;
use std::fmt;
use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

pub mod observe;

use rdm_schema::error::{LockHolder, StoreError};

use crate::clock::rfc3339;
use crate::codec::json_bytes;
use crate::store::io_error;

/// What the writer-lock takes of this thread cost since [`take_writer_times`] was last called.
///
/// Summed over every take of the role `Writer`, so a write that takes the lock more than once
/// (a retake after catching up off the lock) is one record: the `hold_ns` is what other writers
/// waited for, `hold_max_ns` the longest single hold.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WriterTimes {
    /// Locks taken.
    pub takes: u64,
    /// Waits that ran out their timeout and took nothing.
    pub refused: u64,
    /// Time spent waiting to take it, refused waits included, in ns.
    pub wait_ns: u64,
    /// Time held, summed over the takes, in ns.
    pub hold_ns: u64,
    /// The longest single hold, in ns.
    pub hold_max_ns: u64,
}

thread_local! {
    static WRITER_TIMES: std::cell::Cell<WriterTimes> = const { std::cell::Cell::new(WriterTimes {
        takes: 0, refused: 0, wait_ns: 0, hold_ns: 0, hold_max_ns: 0,
    }) };
}

fn ns_of(d: Duration) -> u64 {
    u64::try_from(d.as_nanos()).unwrap_or(u64::MAX)
}

/// The wait and hold of the writer locks this thread took since the last call, and starts the
/// count over. It is what a write's lock cost, for a caller that wants the series (the bench);
/// the engine never reads it.
///
/// It is cheap enough for the shipped build: two clock reads per take (the wait's end is the
/// hold's start) and a few additions in a thread-local, nothing on a read, which takes no writer
/// lock. Measured on the Mac against a build without it (release, 1.6k nodes x 10, 5 runs per arm,
/// arms interleaved): the write p50 was 30.3 ms with it and 31.0 ms without, a difference smaller
/// than the spread of either arm (27 to 33 ms); the reads per second of a window with one writer were
/// 31 257 and 31 224, a spread of 3.6 % per arm. The other hosts' numbers are in
/// `__reports__/rdm_write_path/leaves/concurrency_probe/report.md`.
#[must_use]
pub fn take_writer_times() -> WriterTimes {
    WRITER_TIMES.with(std::cell::Cell::take)
}

/// Where the writer lock of this thread was taken or let go, for [`hold_probe`].
#[cfg(feature = "test-support")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoldEdge {
    /// The `Writer` lock was just taken, before the holder record is written.
    Taken,
    /// The `Writer` lock is about to be released, after its holder record was removed.
    Released,
    /// A write that caught up with the lock released is about to retake it: the views are
    /// current, nothing is held, and whatever another handle commits now is the write's to
    /// apply at the retake.
    Retaking,
    /// A write made its catch-up under the lock and recorded the position the directories stand
    /// at: whatever lands now is concurrent with the write and not owed to it.
    CaughtUpLocked,
}

#[cfg(feature = "test-support")]
type Probe = Box<dyn FnMut(HoldEdge)>;

#[cfg(feature = "test-support")]
thread_local! {
    static HOLD_PROBE: std::cell::RefCell<Option<Probe>> = const { std::cell::RefCell::new(None) };
}

/// Calls `f` at each edge of the `Writer` hold of this thread until it is replaced with `None`: what a
/// test counts between the two edges is what the write did under the lock. Only with `test-support`:
/// the product build has no probe, and [`edge`] is empty there.
#[cfg(feature = "test-support")]
pub fn hold_probe(f: Option<Probe>) {
    HOLD_PROBE.with(|p| *p.borrow_mut() = f);
}

#[cfg(feature = "test-support")]
fn edge(at: HoldEdge) {
    // `try_borrow_mut`: a probe that itself takes a lock must not find the cell borrowed.
    HOLD_PROBE.with(|p| {
        if let Ok(mut probe) = p.try_borrow_mut()
            && let Some(f) = probe.as_mut()
        {
            f(at);
        }
    });
}

/// The write is between its catch-up and its retake ([`HoldEdge::Retaking`]).
#[cfg(feature = "test-support")]
pub(crate) fn retaking() {
    edge(HoldEdge::Retaking);
}

/// Nothing: the product build has no probe.
#[cfg(not(feature = "test-support"))]
#[inline(always)]
pub(crate) fn retaking() {}

/// The write has made its catch-up under the lock ([`HoldEdge::CaughtUpLocked`]).
#[cfg(feature = "test-support")]
pub(crate) fn caught_up_locked() {
    edge(HoldEdge::CaughtUpLocked);
}

/// Nothing: the product build has no probe.
#[cfg(not(feature = "test-support"))]
#[inline(always)]
pub(crate) fn caught_up_locked() {}

fn record_writer(f: impl FnOnce(&mut WriterTimes)) {
    WRITER_TIMES.with(|c| {
        let mut t = c.get();
        f(&mut t);
        c.set(t);
    });
}

const FIRST_BACKOFF: Duration = Duration::from_millis(5);
const MAX_BACKOFF: Duration = Duration::from_millis(50);
/// How long the builder waits for `.rdm/lock` to install a finished snapshot.
pub const SWAP_WAIT: Duration = Duration::from_millis(250);

/// What a process does with a lock: the table of the module doc.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Role {
    Writer,
    Patch,
    Swap,
    Builder,
}

impl Role {
    /// The name in the holder record.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Role::Writer => "writer",
            Role::Patch => "patch",
            Role::Swap => "swap",
            Role::Builder => "builder",
        }
    }

    /// The lock file and the holder record of the role.
    fn files(self, root: &Path) -> (PathBuf, PathBuf) {
        match self {
            Role::Builder => (
                layout::builder_lock_path(root),
                layout::builder_holder_path(root),
            ),
            _ => (layout::lock_path(root), layout::holder_path(root)),
        }
    }

    /// The lock file as an error names it.
    fn logical(self) -> &'static str {
        match self {
            Role::Builder => layout::BUILDER_LOCK_NAME,
            _ => layout::LOCK_NAME,
        }
    }

    fn wait(self, lock_timeout: Duration) -> Duration {
        match self {
            Role::Writer => lock_timeout,
            Role::Swap => SWAP_WAIT,
            Role::Patch | Role::Builder => Duration::ZERO,
        }
    }
}

/// Takes the lock of `role` on the campaign at `root`, naming this process and the role in the
/// holder record. `lock_timeout` is the writer's wait.
///
/// # Errors
/// `Locked` when the wait of the role ran out, `Io` when the lock cannot be taken.
pub(crate) fn take(
    root: &Path,
    role: Role,
    lock_timeout: Duration,
    now: SystemTime,
) -> Result<Lock, StoreError> {
    let holder = LockHolder {
        pid: std::process::id(),
        host: std::env::var("HOSTNAME")
            .or_else(|_| std::env::var("COMPUTERNAME"))
            .unwrap_or_else(|_| "unknown".to_owned()),
        since: rfc3339(now),
        role: role.name().to_owned(),
    };
    match Lock::acquire_as(root, role, role.wait(lock_timeout), &json_bytes(&holder)) {
        Ok(lock) => Ok(lock),
        // A holder record that is garbage is an unknown holder, never a failure.
        Err(LockError::Busy { holder }) => Err(StoreError::Locked {
            holder: holder.and_then(|b| serde_json::from_slice(&b).ok()),
        }),
        Err(LockError::Io(e)) => Err(io_error(role.logical(), &e)),
    }
}

/// Why a lock was not acquired.
#[derive(Debug)]
#[non_exhaustive]
pub enum LockError {
    /// Another process held the lock for the whole wait of the role. `holder` is the bytes of
    /// `.rdm/holder.json` as read (`None` when absent or unreadable). They may be garbage, or
    /// the previous holder's record: the caller parses them and treats a failure as unknown.
    Busy { holder: Option<Vec<u8>> },
    /// The lock file could not be opened or locked.
    Io(io::Error),
}

impl fmt::Display for LockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LockError::Busy {
                holder: Some(bytes),
            } => write!(
                f,
                "the campaign is locked by another process ({} byte holder record)",
                bytes.len()
            ),
            LockError::Busy { holder: None } => {
                write!(f, "the campaign is locked by an unknown process")
            }
            LockError::Io(err) => write!(f, "cannot take the campaign lock: {err}"),
        }
    }
}

impl std::error::Error for LockError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            LockError::Io(err) => Some(err),
            LockError::Busy { .. } => None,
        }
    }
}

/// A held lock, in the role it was taken in. Dropping it removes the holder record and releases the
/// lock.
#[derive(Debug)]
pub struct Lock {
    file: Option<File>,
    holder_path: PathBuf,
    held: observe::Held,
    /// When a `Writer` lock was taken, for [`take_writer_times`]; `None` for the other roles.
    took: Option<Instant>,
}

impl Lock {
    /// Take the lock of the campaign at `root` as a writer, waiting up to `timeout`, then record
    /// `holder_record` in `.rdm/holder.json`.
    ///
    /// Tries at once, then backs off from 5 ms doubling to 50 ms. At the timeout nothing has
    /// changed and `LockError::Busy` carries the current holder record. Writing the record is
    /// best effort: the lock is held even if the advisory file cannot be written.
    pub fn acquire(
        root: &Path,
        timeout: Duration,
        holder_record: &[u8],
    ) -> Result<Lock, LockError> {
        Self::acquire_as(root, Role::Writer, timeout, holder_record)
    }

    /// [`Lock::acquire`] on the files of `role`, counted under it.
    fn acquire_as(
        root: &Path,
        role: Role,
        timeout: Duration,
        holder_record: &[u8],
    ) -> Result<Lock, LockError> {
        crate::span!(crate::span::IO, "lock.acquire");
        let (lock_path, holder_path) = role.files(root);
        // Opened for writing only so that it can be created; its bytes are never touched.
        let open = || {
            OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(&lock_path)
        };
        // `.rdm` is made only when the open says it is not there: a store that has been written to
        // before pays no `create_dir` per acquire. `create_dir`, not `create_dir_all`: a missing
        // root is an error and creates nothing.
        let file = match open() {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                layout::make_rdm_dir(root).map_err(LockError::Io)?;
                open().map_err(LockError::Io)?
            }
            opened => opened.map_err(LockError::Io)?,
        };

        let waited = observe::Waited::start();
        let began = Instant::now();
        let deadline = began + timeout;
        let mut backoff = FIRST_BACKOFF;
        loop {
            // The trait method by its full name: std's inherent `File::try_lock` (Rust 1.89)
            // would otherwise shadow it on newer toolchains.
            match fs4::FileExt::try_lock(&file) {
                Ok(()) => break,
                Err(fs4::TryLockError::Error(err)) => return Err(LockError::Io(err)),
                Err(fs4::TryLockError::WouldBlock) => {
                    let left = deadline.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        waited.refused(role);
                        if role == Role::Writer {
                            let wait = ns_of(began.elapsed());
                            record_writer(|t| {
                                t.refused += 1;
                                t.wait_ns = t.wait_ns.saturating_add(wait);
                            });
                        }
                        return Err(LockError::Busy {
                            holder: RealFs.read(&holder_path).ok(),
                        });
                    }
                    std::thread::sleep(backoff.min(left));
                    backoff = (backoff * 2).min(MAX_BACKOFF);
                }
            }
        }

        // The end of the wait and the start of the hold: the holder record below is under the lock.
        let took = (role == Role::Writer).then(Instant::now);
        if let Some(took) = took {
            let wait = ns_of(took.saturating_duration_since(began));
            record_writer(|t| t.wait_ns = t.wait_ns.saturating_add(wait));
        }
        #[cfg(feature = "test-support")]
        if took.is_some() {
            edge(HoldEdge::Taken);
        }
        waited.taken(role);
        // Best effort, in place: one open that truncates and one write. A reader that meets it
        // half written parses garbage, which is an unknown holder; no crash makes it wrong for
        // long, because the next take rewrites it, so it needs neither a temporary file, a rename
        // nor an fsync.
        let _ = std::fs::write(&holder_path, holder_record);
        Ok(Lock {
            file: Some(file),
            holder_path,
            held: observe::Held::begin(role),
            took,
        })
    }

    /// Remove the holder record, then release the lock.
    pub fn release(mut self) {
        self.release_inner();
    }

    fn release_inner(&mut self) {
        if let Some(file) = self.file.take() {
            self.held.end();
            let _ = RealFs.remove_file(&self.holder_path);
            if let Some(took) = self.took.take() {
                #[cfg(feature = "test-support")]
                edge(HoldEdge::Released);
                let hold = ns_of(took.elapsed());
                record_writer(|t| {
                    t.takes += 1;
                    t.hold_ns = t.hold_ns.saturating_add(hold);
                    t.hold_max_ns = t.hold_max_ns.max(hold);
                });
            }
            let _ = fs4::FileExt::unlock(&file);
        }
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        self.release_inner();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn campaign() -> tempfile::TempDir {
        tempfile::tempdir().expect("a temporary directory")
    }

    const MS: Duration = Duration::from_millis(1);

    /// The record is written into the file that is there, not into a temporary file renamed over
    /// it: a second name of the holder file (a hard link) sees the new bytes, and no temporary
    /// directory is made.
    #[test]
    fn the_holder_record_is_written_in_place_with_no_temporary_file() {
        let dir = campaign();
        layout::make_rdm_dir(dir.path()).expect(".rdm");
        let holder = layout::holder_path(dir.path());
        std::fs::write(&holder, b"old").expect("an old record");
        let alias = dir.path().join("alias");
        std::fs::hard_link(&holder, &alias).expect("a second name");
        let lock = Lock::acquire(dir.path(), Duration::from_secs(1), b"new").expect("the lock");
        assert_eq!(std::fs::read(&alias).expect("alias"), b"new");
        assert!(
            !layout::tmp_dir(dir.path()).exists(),
            "a temporary directory was made"
        );
        lock.release();
    }

    #[test]
    fn a_writer_take_records_its_hold_and_nothing_else_is_recorded() {
        let dir = campaign();
        let _ = take_writer_times();
        let lock = Lock::acquire(dir.path(), Duration::from_secs(1), b"x").expect("the lock");
        std::thread::sleep(40 * MS);
        lock.release();
        let t = take_writer_times();
        assert_eq!((t.takes, t.refused), (1, 0));
        assert!(t.hold_ns >= 40_000_000, "hold {}", t.hold_ns);
        assert_eq!(t.hold_max_ns, t.hold_ns);
        // The role decides: a patch lock is not a write's hold.
        let patch = Lock::acquire_as(dir.path(), Role::Patch, Duration::ZERO, b"x").expect("patch");
        drop(patch);
        assert_eq!(take_writer_times(), WriterTimes::default());
    }

    #[cfg(feature = "test-support")]
    #[test]
    fn the_hold_probe_sees_a_writers_take_and_release_around_what_is_done_under_it_and_no_other_role()
     {
        use std::{cell::RefCell, rc::Rc};
        let dir = campaign();
        let seen = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&seen);
        hold_probe(Some(Box::new(move |edge| log.borrow_mut().push(edge))));
        let lock = Lock::acquire(dir.path(), Duration::from_secs(1), b"x").expect("the lock");
        assert_eq!(
            *seen.borrow(),
            [HoldEdge::Taken],
            "taken, and not yet released"
        );
        lock.release();
        assert_eq!(*seen.borrow(), [HoldEdge::Taken, HoldEdge::Released]);
        seen.borrow_mut().clear();
        drop(Lock::acquire_as(dir.path(), Role::Patch, Duration::ZERO, b"x").expect("patch"));
        assert!(seen.borrow().is_empty(), "a patch lock is no write's hold");
        hold_probe(None);
        drop(Lock::acquire(dir.path(), Duration::from_secs(1), b"x").expect("the lock"));
        assert!(seen.borrow().is_empty(), "a removed probe sees nothing");
        let _ = take_writer_times();
    }

    #[test]
    fn a_refused_wait_is_recorded_and_the_holds_of_two_takes_are_summed() {
        let dir = campaign();
        let _ = take_writer_times();
        let holder = Lock::acquire(dir.path(), Duration::from_secs(1), b"x").expect("the lock");
        let refused = Lock::acquire(dir.path(), 60 * MS, b"x");
        assert!(matches!(refused, Err(LockError::Busy { .. })));
        holder.release();
        let first = take_writer_times();
        assert_eq!((first.takes, first.refused), (1, 1));
        assert!(first.wait_ns >= 60_000_000, "wait {}", first.wait_ns);
        for pause in [30, 20] {
            let lock = Lock::acquire(dir.path(), Duration::from_secs(1), b"x").expect("lock");
            std::thread::sleep(pause * MS);
            lock.release();
        }
        let both = take_writer_times();
        assert_eq!(both.takes, 2);
        assert!(both.hold_ns >= 50_000_000 && both.hold_max_ns < both.hold_ns);
        assert!(both.hold_max_ns >= 30_000_000, "the longest, not the last");
    }
}
