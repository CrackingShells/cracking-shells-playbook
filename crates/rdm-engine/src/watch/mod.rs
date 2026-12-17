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

/// How many entries each record directory (nodes, comments, amendments) holds, as the link count
/// of the directory says. On macOS, where the unlink of a file made by hard link is reported
/// neither as a `Remove` nor in any other event (the probe in `__reports__/rdm_write_path/leaves/
/// watch_removals/`), it is the one sign a node published that way before `Fs::rename_new` was
/// used is gone: a directory on APFS and HFS+ has one link per entry and two of its own. Reading it
/// is one `stat` per directory. Nothing elsewhere: inotify and `ReadDirectoryChangesW` report every
/// unlink.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Links {
    entries: [Option<u64>; 3],
}

impl Links {
    /// The links of the record directories of the campaign at `root` now.
    pub(crate) fn of(root: &Path) -> Self {
        #[cfg(target_os = "macos")]
        {
            use std::os::unix::fs::MetadataExt;
            let kinds = [RecordKind::Node, RecordKind::Comment, RecordKind::Amendment];
            Self {
                entries: kinds.map(|kind| {
                    std::fs::metadata(kind.dir_path(root))
                        .ok()
                        .map(|m| m.nlink().saturating_sub(2))
                }),
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = root;
            Self::default()
        }
    }
}

/// The record directories held open, so that a read asks their link count with `fstat` (a few
/// hundred ns for the three) and not by path (about 1 us each, measured on the 16 000-node
/// master: the cost of the read with nothing to do, 84 ns, is what this must not undo). Opened at
/// each check, which is where a directory that was missing appears (a [`Gap::Directory`]).
#[derive(Debug, Default)]
struct Open {
    #[cfg(target_os = "macos")]
    dirs: [Option<std::fs::File>; 3],
}

impl Open {
    fn of(root: &Path) -> Self {
        #[cfg(target_os = "macos")]
        {
            let kinds = [RecordKind::Node, RecordKind::Comment, RecordKind::Amendment];
            Self {
                dirs: kinds.map(|kind| std::fs::File::open(kind.dir_path(root)).ok()),
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = root;
            Self::default()
        }
    }

    fn links(&self) -> Links {
        #[cfg(target_os = "macos")]
        {
            use std::os::unix::fs::MetadataExt;
            Links {
                entries: self.dirs.each_ref().map(|dir| {
                    dir.as_ref()
                        .and_then(|d| d.metadata().ok())
                        .map(|m| m.nlink().saturating_sub(2))
                }),
            }
        }
        #[cfg(not(target_os = "macos"))]
        Links::default()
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
    /// Per record directory, how many entries it held beyond the ones the cache held when the
    /// last check ran (a stray file); `None` when that is not known to be the link count.
    strays: [Option<u64>; 3],
    open: Open,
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
            strays: [None; 3],
            open: Open::default(),
        }
    }

    /// Takes the entry counts a check of the directories is about to be made against, which
    /// [`Watch::checked`] then compares with what the check found.
    pub(crate) fn links(&self, root: &Path) -> Links {
        if cfg!(target_os = "macos") && self.backend.is_some() {
            Links::of(root)
        } else {
            Links::default()
        }
    }

    /// A check of the directories ran and left the cache holding `held` entries per directory
    /// (nodes, comments, amendments); `before` is the [`Links`] taken before it. A directory
    /// whose link count did not move during the check and holds at least as many entries as the
    /// cache is one where [`Watch::shrunk`] can tell later that files went; any other is not
    /// followed until the next check, which keeps a volume with another link count (exFAT, SMB)
    /// from ever raising it.
    pub(crate) fn checked(&mut self, root: &Path, before: Links, held: [usize; 3]) {
        if !cfg!(target_os = "macos") {
            return;
        }
        self.open = Open::of(root);
        let after = self.open.links();
        for (i, held) in held.into_iter().enumerate() {
            self.strays[i] = match (before.entries[i], after.entries[i]) {
                (Some(b), Some(a)) if b == a => {
                    u64::try_from(held).ok().and_then(|h| a.checked_sub(h))
                }
                _ => None,
            };
        }
    }

    /// Whether a record directory holds fewer entries than the cache does, plus the strays it had:
    /// a file went that the OS did not report. A file that came and was not read yet is the other
    /// way round and is no sign, because the OS reports it.
    pub(crate) fn shrunk(&self, held: [usize; 3]) -> bool {
        if self.backend.is_none() || self.strays.iter().all(Option::is_none) {
            return false;
        }
        let now = self.open.links();
        (0..3).any(|i| match (self.strays[i], now.entries[i]) {
            (Some(strays), Some(entries)) => {
                u64::try_from(held[i]).is_ok_and(|h| entries < h.saturating_add(strays))
            }
            _ => false,
        })
    }

    /// Drains the backend and says what the read must do. Every gap is cleared here, before the
    /// check it causes runs, so a change or a gap that lands during the check is seen by the next
    /// read.
    pub(crate) fn poll(&mut self, root: &Path) -> Polled {
        let mut lost = mem::take(&mut self.unsettled);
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
