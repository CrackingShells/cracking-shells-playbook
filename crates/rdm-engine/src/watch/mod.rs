//! What the OS reports changed under a campaign: the watcher of a read
//! (`store.md`, §Cache).
//!
//! One surface for three backends. A backend is armed on the campaign root and its three record
//! directories, non-recursively where the OS allows (`Backend::open`), and is drained at the read
//! (`Backend::drain`), which moves what it holds into a [`Reported`]: the names of the record files
//! that changed, and the gaps, the reasons that set may not be the set of changed files. Everything
//! else is shared here: which events count, the gap rules, when a backend is armed again, and what
//! a read is told ([`Polled`]). The three backends:
//!
//! - macOS: `notify` over FSEvents. The stream delivers on its own thread, so the callback fills a
//!   mutex-guarded [`Reported`] and the drain reads one atomic. FSEvents delivers tens of
//!   milliseconds after the change, longer behind a bulk change (`store.md`, §Cache).
//! - Linux: `rustix` over inotify, read without blocking at the drain. No thread, no mutex.
//! - Windows: `ReadDirectoryChangesW`, overlapped, with a no-wait completion check at the drain. No
//!   thread, no mutex.
//!
//! On Linux and Windows the kernel queues the event with the operation, so a drain at the read has
//! every change made before it.

use std::collections::BTreeSet;
use std::io;
use std::mem;
use std::path::Path;

use crate::layout::RecordKind;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
use linux::Backend;
#[cfg(target_os = "macos")]
use macos::Backend;
#[cfg(windows)]
use windows::Backend;

/// A platform with no backend: the watcher never arms, and every read is the node check.
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
struct Backend;

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
impl Backend {
    fn open(_root: &Path) -> io::Result<Self> {
        Err(io::ErrorKind::Unsupported.into())
    }

    fn drain(&mut self, _out: &mut Reported) {}
}

/// More distinct names than this reported between two reads make a [`Gap::Burst`]: rereading them
/// would cost about what the node check costs. Kept at 2 048: on the Mac and on dlb2 a reread of k names
/// is 110 to 220 ms cheaper than the node check at every k from 1 to 15 199 (every leaf of a 16 000 x 10x
/// campaign), and on Windows (bic-msi) it is cheaper at eight of nine k and level at k = 2 048
/// (+46 ms on a 10.5 s read, inside the run-to-run spread), so no k was found where the node check wins
/// on any host (`data/` of the leaf `store_b_notifications`). 2 048 names hold about 200 KB per handle.
pub(crate) const BURST: usize = 2_048;

/// A reason the names reported may not be the files changed. Each one makes the next read run A's
/// check.
#[allow(clippy::exhaustive_enums)] // EXHAUSTIVE: matched in `Gap::bit`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gap {
    /// The OS lost events: an inotify queue overflow, FSEvents `MustScanSubDirs`, a Windows
    /// zero-length completion or `ERROR_NOTIFY_ENUM_DIR`.
    Overflow,
    /// More than [`BURST`] distinct names since the last read.
    Burst,
    /// The backend failed, or a watched directory went.
    Error,
    /// A record directory appeared, went or was renamed: its files cannot have been watched
    /// before, so the watch is armed again and the directory is listed.
    Directory,
}

impl Gap {
    const fn bit(self) -> u8 {
        match self {
            Self::Overflow => 1,
            Self::Burst => 2,
            Self::Error => 4,
            Self::Directory => 8,
        }
    }
}

/// What a backend watches: the campaign root, for the record directories appearing and going, and
/// each record directory, for the files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    Root,
    Record(RecordKind),
}

#[cfg(any(target_os = "linux", windows))]
impl Place {
    /// The places of a backend that arms each directory itself.
    pub(crate) const ALL: [Self; 4] = [
        Self::Root,
        Self::Record(RecordKind::Node),
        Self::Record(RecordKind::Comment),
        Self::Record(RecordKind::Amendment),
    ];

    pub(crate) fn path(self, root: &Path) -> std::path::PathBuf {
        match self {
            Self::Root => root.to_path_buf(),
            Self::Record(kind) => kind.dir_path(root),
        }
    }
}

/// What the backends have reported and the read has not taken yet.
#[derive(Debug, Default)]
pub(crate) struct Reported {
    names: BTreeSet<(RecordKind, String)>,
    gaps: u8,
    /// The name of the marker file a waiter wrote and has not yet seen reported; `None` unless a
    /// wait is under way.
    #[cfg(feature = "delivery")]
    expected: Option<String>,
    /// The expected marker was reported, and the waiter has not taken that yet.
    #[cfg(feature = "delivery")]
    delivered: bool,
}

impl Reported {
    /// Arms (or, with `None`, disarms) the wait for a marker.
    #[cfg(feature = "delivery")]
    pub(crate) fn expect(&mut self, name: Option<&str>) {
        self.expected = name.map(str::to_owned);
        self.delivered = false;
    }

    pub(crate) fn gap(&mut self, gap: Gap) {
        self.gaps |= gap.bit();
        if gap == Gap::Burst {
            self.names.clear();
        }
    }

    /// An event for the entry `name` of `place`. A record file is kept by name when it can be one
    /// (`<something>.json`; the id syntax is tested when it is read); a directory entry of the root
    /// matters only when it is a record directory.
    pub(crate) fn entry(&mut self, place: Place, name: &str, is_dir: bool) {
        match place {
            Place::Root => {
                #[cfg(feature = "delivery")]
                if self.expected.as_deref() == Some(name) {
                    self.expected = None;
                    self.delivered = true;
                }
                if is_dir && RecordKind::from_dir(name).is_some() {
                    self.gap(Gap::Directory);
                }
            }
            Place::Record(kind) => {
                if self.gaps & Gap::Burst.bit() != 0 || RecordKind::id_of_file(name).is_none() {
                    return;
                }
                self.names.insert((kind, name.to_owned()));
                if self.names.len() > BURST {
                    self.gap(Gap::Burst);
                }
            }
        }
    }

    /// Takes what `other` holds, which is left empty: the drain of a backend that fills its own
    /// [`Reported`] from another thread.
    #[cfg(target_os = "macos")]
    pub(crate) fn absorb(&mut self, other: &mut Self) {
        self.gaps |= mem::take(&mut other.gaps);
        #[cfg(feature = "delivery")]
        {
            self.delivered |= mem::take(&mut other.delivered);
        }
        if self.gaps & Gap::Burst.bit() != 0 {
            other.names.clear();
        }
        for (kind, name) in mem::take(&mut other.names) {
            self.entry(Place::Record(kind), &name, false);
        }
    }
}

/// What a read is told.
#[derive(Debug, Default)]
pub(crate) struct Polled {
    /// The record files reported changed since the last read. Empty when `lost`.
    pub(crate) names: BTreeSet<(RecordKind, String)>,
    /// A gap was raised, the watcher was not armed, or the last read failed: the read runs A's
    /// check, and the set of changed names is not known.
    pub(crate) lost: bool,
}

/// The watcher of one handle: owned by its `Entries`, so dropping the handle drops the backend and
/// its OS resources.
pub(crate) struct Watch {
    /// How the backend is armed; tests replace it.
    arm: fn(&Path) -> io::Result<Backend>,
    backend: Option<Backend>,
    reported: Reported,
    /// A check or a reread failed after the gap was cleared: the next read runs the node check again.
    unsettled: bool,
}

impl std::fmt::Debug for Watch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Watch")
            .field("armed", &self.backend.is_some())
            .finish_non_exhaustive()
    }
}

impl Watch {
    /// Arms the watcher on the campaign at `root`. A backend that cannot start leaves it unarmed:
    /// every read then runs the node check, and tries to arm again first.
    pub(crate) fn arm(root: &Path) -> Self {
        let arm: fn(&Path) -> io::Result<Backend> = Backend::open;
        Self {
            arm,
            backend: arm(root).ok(),
            reported: Reported::default(),
            unsettled: false,
        }
    }

    /// Drains the backend and says what the read must do. Every gap is cleared here, before the
    /// check it causes runs, so a change or a gap that lands during the check is seen by the next
    /// read.
    pub(crate) fn poll(&mut self, root: &Path) -> Polled {
        let mut lost = mem::take(&mut self.unsettled);
        #[cfg(feature = "lock-trace")]
        {
            crate::probe_p1::add(0, 1);
            crate::probe_p1::add(1, u64::from(lost));
            crate::probe_p1::add(2, u64::from(self.backend.is_none()));
        }
        if self.backend.is_none() {
            // Events before it armed are unaccounted for.
            self.backend = (self.arm)(root).ok();
            lost = true;
        }
        let Some(backend) = self.backend.as_mut() else {
            return Polled {
                names: BTreeSet::new(),
                lost,
            };
        };
        backend.drain(&mut self.reported);
        let gaps = mem::take(&mut self.reported.gaps);
        #[cfg(feature = "lock-trace")]
        {
            for (slot, gap) in [(3, Gap::Overflow), (4, Gap::Burst), (5, Gap::Error), (6, Gap::Directory)] {
                crate::probe_p1::add(slot, u64::from(gaps & gap.bit() != 0));
            }
            crate::probe_p1::add(7, self.reported.names.len() as u64);
        }
        if gaps != 0 {
            lost = true;
            // The watches may no longer hold after these two: arm again before the check, with the
            // old handles closed first, because a watched directory that was deleted stays pending
            // (and cannot be created again) until the last handle on it closes (Windows).
            if gaps & (Gap::Error.bit() | Gap::Directory.bit()) != 0 {
                self.backend = None;
                self.backend = (self.arm)(root).ok();
            }
        }
        let names = mem::take(&mut self.reported.names);
        Polled {
            names: if lost { BTreeSet::new() } else { names },
            lost,
        }
    }

    /// The file `name` of `record` changed by this handle's own doing: it is read at the next read, as
    /// if the OS had reported it.
    pub(crate) fn reported(&mut self, record: RecordKind, name: &str) {
        self.reported.entry(Place::Record(record), name, false);
    }

    /// The read failed after it took what `poll` reported: the next read runs the node check again, so a
    /// file that does not decode keeps failing it.
    pub(crate) fn unsettled(&mut self) {
        self.unsettled = true;
    }

    /// Raises `gap` as if the OS had reported it.
    #[cfg(feature = "test-support")]
    pub(crate) fn inject(&mut self, gap: Gap) {
        self.reported.gap(gap);
    }

    /// Drops the backend, and makes arming fail from now on.
    #[cfg(feature = "test-support")]
    pub(crate) fn refuse(&mut self) {
        self.arm = |_| Err(io::ErrorKind::PermissionDenied.into());
        self.backend = None;
    }

    /// Creates a marker directory in the root of the campaign and waits until the OS has reported it, so
    /// that every change made before it has been delivered too: a stream delivers in order. Nothing
    /// a read has not taken is taken, and an unarmed watcher has nothing to wait for. The marker is
    /// expected only during the wait, so the report of its removal leaves nothing behind.
    ///
    /// # Errors
    /// The marker cannot be created, or it was not reported within ten seconds.
    #[cfg(feature = "delivery")]
    pub(crate) fn await_delivery(&mut self, root: &Path) -> Result<(), String> {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        if self.backend.is_none() {
            return Ok(());
        }
        let name = format!(
            ".delivery-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        self.expect(Some(&name));
        let marker = root.join(&name);
        let result = match std::fs::create_dir(&marker) {
            Err(e) => Err(format!("{}: {e}", marker.display())),
            Ok(()) => {
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
                loop {
                    if let Some(backend) = self.backend.as_mut() {
                        backend.drain(&mut self.reported);
                    }
                    if mem::take(&mut self.reported.delivered) {
                        break Ok(());
                    }
                    if std::time::Instant::now() >= deadline {
                        break Err(format!(
                            "the watcher of {} did not report {name} within 10 s",
                            root.display()
                        ));
                    }
                    std::thread::sleep(std::time::Duration::from_millis(2));
                }
            }
        };
        self.expect(None);
        let _ = std::fs::remove_dir(&marker);
        result
    }

    /// Arms the wait for a marker on the stream's own side too (macOS: its events cross to the
    /// reader through a [`Reported`] of their own).
    #[cfg(feature = "delivery")]
    fn expect(&mut self, name: Option<&str>) {
        self.reported.expect(name);
        #[cfg(target_os = "macos")]
        if let Some(backend) = self.backend.as_ref() {
            backend.expect(name);
        }
    }

    #[cfg(feature = "test-support")]
    pub(crate) fn armed(&self) -> bool {
        self.backend.is_some()
    }
}

/// The tests of the backends count the OS resources of the process, so they take turns.
#[cfg(test)]
pub(crate) static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());
