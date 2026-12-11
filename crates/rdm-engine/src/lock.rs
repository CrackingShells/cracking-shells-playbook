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

use crate::fs::{Durability, Fs, RealFs, atomic_replace};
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
        // `create_dir`, not `create_dir_all`: a missing root is an error and creates nothing.
        match std::fs::create_dir(layout::rdm_dir(root)) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(LockError::Io(e)),
        }
        let (lock_path, holder_path) = role.files(root);
        // Opened for writing only so that it can be created; its bytes are never touched.
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock_path)
            .map_err(LockError::Io)?;

        let waited = observe::Waited::start();
        let deadline = Instant::now() + timeout;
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
                        return Err(LockError::Busy {
                            holder: RealFs.read(&holder_path).ok(),
                        });
                    }
                    std::thread::sleep(backoff.min(left));
                    backoff = (backoff * 2).min(MAX_BACKOFF);
                }
            }
        }

        waited.taken(role);
        let _ = atomic_replace(
            &RealFs,
            &holder_path,
            &layout::tmp_dir(root),
            holder_record,
            Durability::Process,
        );
        Ok(Lock {
            file: Some(file),
            holder_path,
            held: observe::Held::begin(role),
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
            let _ = fs4::FileExt::unlock(&file);
        }
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        self.release_inner();
    }
}
