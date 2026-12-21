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
    #[cfg(any(target_os = "macos", feature = "delivery"))]
    expected: Option<String>,
    /// The expected marker was reported, and the waiter has not taken that yet.
    #[cfg(any(target_os = "macos", feature = "delivery"))]
    delivered: bool,
}

impl Reported {
    /// Arms (or, with `None`, disarms) the wait for a marker.
    #[cfg(any(target_os = "macos", feature = "delivery"))]
    pub(crate) fn expect(&mut self, name: Option<&str>) {
        self.expected = name.map(str::to_owned);
        self.delivered = false;
    }

    /// The entry `name` of a directory the marker may be in was reported: the wait ends if it is the
    /// marker it armed.
    #[cfg(any(target_os = "macos", feature = "delivery"))]
    pub(crate) fn marker(&mut self, name: &str) {
        if self.expected.as_deref() == Some(name) {
            self.expected = None;
            self.delivered = true;
        }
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
                // Linux and Windows watch the root itself, so the marker of a test or the bench is
                // there; macOS makes it in `.rdm/` (`Watch::await_delivery`), which `classify` reads.
                #[cfg(all(not(target_os = "macos"), feature = "delivery"))]
                self.marker(name);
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
        if self.gaps & Gap::Burst.bit() != 0 {
            other.names.clear();
        }
        for (kind, name) in mem::take(&mut other.names) {
            self.entry(Place::Record(kind), &name, false);
        }
    }
}

/// Proof that the barrier of a write ran on a watcher ([`Watch::barrier`]): [`Watch::poll_delivered`]
/// takes it by value, so a write cannot drain before the barrier, and cannot drain twice on one.
/// Only [`Watch::barrier`] makes one for a watcher, and it is for that watcher: a stream orders its
/// own events and no other's, so a drain on a different watcher is a `debug_assert` failure. A handle
/// with no watcher has nothing to wait for and nothing to drain, and says so ([`Delivered::unwatched`]).
#[derive(Debug)]
#[must_use = "a barrier is run to be followed by the drain it proves"]
pub(crate) struct Delivered {
    watcher: Option<u64>,
}

impl Delivered {
    /// For a handle that has no watcher.
    pub(crate) const fn unwatched() -> Self {
        Self { watcher: None }
    }

    /// Whether this is [`Delivered::unwatched`].
    pub(crate) const fn is_unwatched(&self) -> bool {
        self.watcher.is_none()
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
    /// Which watcher this is, for the proof a barrier gives ([`Delivered`]).
    id: u64,
    /// How the backend is armed; tests replace it.
    arm: fn(&Path) -> io::Result<Backend>,
    backend: Option<Backend>,
    reported: Reported,
    /// A check or a reread failed after the gap was cleared: the next read runs the node check again.
    unsettled: bool,
    /// How long the barrier waits for its marker.
    #[cfg(target_os = "macos")]
    delivery_timeout: std::time::Duration,
}

impl std::fmt::Debug for Watch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Watch")
            .field("armed", &self.backend.is_some())
            .finish_non_exhaustive()
    }
}

/// Whether `name` is the engine's private directory (`.rdm/`), as `classify` meets it under the
/// campaign root: the name is the layout's, taken from `rdm_dir` of an empty root.
#[cfg(target_os = "macos")]
pub(crate) fn is_private_dir(name: &str) -> bool {
    crate::layout::rdm_dir(Path::new("")) == Path::new(name)
}

impl Watch {
    /// Arms the watcher on the campaign at `root`. A backend that cannot start leaves it unarmed:
    /// every read then runs the node check, and tries to arm again first.
    pub(crate) fn arm(root: &Path) -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let arm: fn(&Path) -> io::Result<Backend> = Backend::open;
        Self {
            id: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            arm,
            backend: arm(root).ok(),
            reported: Reported::default(),
            unsettled: false,
            #[cfg(target_os = "macos")]
            delivery_timeout: DELIVERY_TIMEOUT,
        }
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

    /// The drain of a write, taken under the writer lock: [`Watch::poll`], on the watcher whose
    /// barrier gave `proof` (`store.md`, §Cache). The proof is the order, enforced by the types: a
    /// drain taken before the barrier misses what the OS delivers late.
    pub(crate) fn poll_delivered(&mut self, root: &Path, proof: Delivered) -> Polled {
        debug_assert_eq!(
            proof.watcher,
            Some(self.id),
            "the barrier ran on another watcher: its stream does not order this one's events"
        );
        self.poll(root)
    }

    /// The barrier of a write, run before it takes the lock (`store.md`, §Cache). macOS delivers
    /// late, so a drain taken at once misses an outside edit made just before the call. This waits
    /// until the stream has reported a marker made now, and the stream delivers in order, so the
    /// drain after it, on this same watcher, has every edit made before the call began. A marker
    /// that cannot be made or was not reported in time is a [`Gap::Error`]: the drain sends the write
    /// to the catch-up. Elsewhere the kernel queues an event with the operation, and there is
    /// nothing to wait for. An OS that turns out to deliver late plugs its wait in here, and every
    /// write has it.
    pub(crate) fn barrier(&mut self, root: &Path) -> Delivered {
        #[cfg(target_os = "macos")]
        if self.deliver(root).is_err() {
            self.reported.gap(Gap::Error);
        }
        #[cfg(not(target_os = "macos"))]
        let _ = root;
        Delivered {
            watcher: Some(self.id),
        }
    }

    /// Creates a marker directory in `.rdm/`, the engine's private directory, and waits until the
    /// stream has reported it, so that every change made before it has been delivered too: a stream
    /// delivers in order. The wait is a condition variable the stream's thread wakes, on the mutex it
    /// fills the report under. Nothing a read has not taken is taken, and an unarmed watcher has
    /// nothing to wait for. The marker is expected only during the wait, so the report of its
    /// removal leaves nothing behind, other handles ignore it (`classify` takes only the marker it
    /// armed for), and nobody who lists the campaign sees it.
    ///
    /// Both the barrier of a write and the wait of a reader (a test or the bench, to start
    /// delivered) make `.rdm/` through [`crate::layout::make_rdm_dir`], and neither removes it: a
    /// reader that removed a `.rdm/` it made could remove it between a writer's `make_rdm_dir`
    /// (which found it there) and the writer's lock `open`, which then failed with ENOENT, and a
    /// bare `create_dir` would leave no publish-form marker, so the next write on macOS would
    /// migrate every record file, O(n). What stays is what `make_rdm_dir` writes, no more: the
    /// bench's manifest does not count a `.rdm/` that holds only it.
    ///
    /// # Errors
    /// The marker cannot be created, or it was not reported within ten seconds.
    #[cfg(target_os = "macos")]
    fn deliver(&mut self, root: &Path) -> Result<(), String> {
        let Some(backend) = self.backend.as_ref() else {
            return Ok(());
        };
        let name = marker_name();
        let marker = crate::layout::rdm_dir(root).join(&name);
        backend.expect(Some(&name));
        let made = crate::layout::make_rdm_dir(root).and_then(|()| std::fs::create_dir(&marker));
        let result = match made {
            Err(e) => Err(format!("{}: {e}", marker.display())),
            Ok(()) => {
                if backend.wait_delivered(self.delivery_timeout) {
                    Ok(())
                } else {
                    Err(format!(
                        "the watcher of {} did not report {name} within {:?}",
                        root.display(),
                        self.delivery_timeout
                    ))
                }
            }
        };
        backend.expect(None);
        let _ = std::fs::remove_dir(&marker);
        result
    }

    /// [`Watch::deliver`] for a test or the bench, which only read.
    ///
    /// # Errors
    /// The marker cannot be created, or it was not reported within ten seconds.
    #[cfg(all(target_os = "macos", feature = "delivery"))]
    pub(crate) fn await_delivery(&mut self, root: &Path) -> Result<(), String> {
        self.deliver(root)
    }

    /// As the macOS one, polled: Linux and Windows have no thread to wake us, and only the tests
    /// and the bench ask.
    ///
    /// # Errors
    /// The marker cannot be created, or it was not reported within ten seconds.
    #[cfg(all(not(target_os = "macos"), feature = "delivery"))]
    pub(crate) fn await_delivery(&mut self, root: &Path) -> Result<(), String> {
        if self.backend.is_none() {
            return Ok(());
        }
        let name = marker_name();
        self.reported.expect(Some(&name));
        let marker = root.join(&name);
        let result = match std::fs::create_dir(&marker) {
            Err(e) => Err(format!("{}: {e}", marker.display())),
            Ok(()) => {
                let deadline = std::time::Instant::now() + DELIVERY_TIMEOUT;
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
        self.reported.expect(None);
        let _ = std::fs::remove_dir(&marker);
        result
    }

    /// Makes the barrier give up after `timeout` instead of ten seconds.
    #[cfg(all(target_os = "macos", feature = "test-support"))]
    pub(crate) fn set_delivery_timeout(&mut self, timeout: std::time::Duration) {
        self.delivery_timeout = timeout;
    }

    #[cfg(feature = "test-support")]
    pub(crate) fn armed(&self) -> bool {
        self.backend.is_some()
    }
}

/// How long a barrier waits for its marker.
#[cfg(any(target_os = "macos", feature = "delivery"))]
const DELIVERY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// A name for a marker no other handle or process makes.
#[cfg(any(target_os = "macos", feature = "delivery"))]
fn marker_name() -> String {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    format!(
        ".delivery-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    )
}

/// The tests of the backends count the OS resources of the process, so they take turns.
#[cfg(test)]
pub(crate) static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(all(test, feature = "delivery"))]
mod tests {
    use super::*;

    /// A marker another handle made and removed is no record file and no record directory: this
    /// handle's reported set is as it was, whichever OS reports it. Seen red with the root's
    /// directory arm of `Reported::entry` raising `Gap::Directory` for any directory name.
    #[test]
    fn another_handles_marker_leaves_the_reported_set_unchanged() {
        let _turn = SERIAL
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let dir = tempfile::tempdir().unwrap();
        for sub in ["nodes", "_comments", "_amendments"] {
            std::fs::create_dir(dir.path().join(sub)).unwrap();
        }
        let mut mine = Watch::arm(dir.path());
        let mut theirs = Watch::arm(dir.path());
        // What the stream reports of the directories made a moment ago is not what is tested.
        mine.await_delivery(dir.path()).unwrap();
        let _ = mine.poll(dir.path());
        for _ in 0..3 {
            theirs.await_delivery(dir.path()).unwrap();
        }
        // Mine has delivered the markers when it has delivered one of its own, which comes after.
        mine.await_delivery(dir.path()).unwrap();
        let polled = mine.poll(dir.path());
        assert!(!polled.lost, "another handle's marker raised a gap");
        assert!(
            polled.names.is_empty(),
            "another handle's marker was reported as a record"
        );
    }

    /// A wait for the delivery that only reads, on macOS, makes `.rdm/` as a write does and leaves
    /// it: holding the publish-form marker and nothing else (no barrier marker). A reader that
    /// removed it again raced a writer's `make_rdm_dir` and lock `open` (ENOENT), and a bare
    /// `create_dir` left no marker, so the next write migrated every record. Seen red with the
    /// wait's `.rdm/` made by a bare `create_dir`. Linux and Windows wait on a marker in the root
    /// and make no `.rdm/`: the campaign is as it was.
    #[test]
    fn a_read_only_wait_for_delivery_leaves_only_the_publish_form_marker() {
        let _turn = SERIAL
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let dir = tempfile::tempdir().unwrap();
        for sub in ["nodes", "_comments", "_amendments"] {
            std::fs::create_dir(dir.path().join(sub)).unwrap();
        }
        let mut watch = Watch::arm(dir.path());
        watch.await_delivery(dir.path()).unwrap();
        let names = |at: &Path| {
            let mut v: Vec<_> = std::fs::read_dir(at)
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            v.sort();
            v
        };
        if cfg!(target_os = "macos") {
            assert_eq!(
                names(dir.path()),
                [".rdm", "_amendments", "_comments", "nodes"]
            );
            assert_eq!(
                names(&crate::layout::rdm_dir(dir.path())),
                [crate::layout::PUBLISH_FORM_MARKER_FILE]
            );
        } else {
            assert_eq!(names(dir.path()), ["_amendments", "_comments", "nodes"]);
        }
    }

    /// A write's drain names a file edited in place just before the call, whichever OS: the barrier
    /// runs, then the drain with its proof. Fifty rounds, each an edit and a call with nothing
    /// between them, because macOS delivers late and a drain taken first misses the edit some of the
    /// time. Seen red on macOS with the barrier left out, the drain a bare `Watch::poll`.
    #[test]
    fn a_write_drain_names_the_file_edited_in_place_just_before_it() {
        use std::io::{Seek, Write};
        let _turn = SERIAL
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let dir = tempfile::tempdir().unwrap();
        for sub in ["nodes", "_comments", "_amendments"] {
            std::fs::create_dir(dir.path().join(sub)).unwrap();
        }
        let file = RecordKind::Node.dir_path(dir.path()).join("n1.json");
        std::fs::write(&file, b"{\"v\":0}").unwrap();
        let mut watch = Watch::arm(dir.path());
        for round in 0..50_u8 {
            // What the setup reported is not what is tested: take it, after the stream is up to date.
            let proof = watch.barrier(dir.path());
            watch.poll_delivered(dir.path(), proof);
            let mut f = std::fs::OpenOptions::new().write(true).open(&file).unwrap();
            f.seek(std::io::SeekFrom::Start(5)).unwrap();
            f.write_all(&[b'0' + round % 10]).unwrap();
            drop(f);
            let proof = watch.barrier(dir.path());
            let polled = watch.poll_delivered(dir.path(), proof);
            assert!(!polled.lost, "round {round}: the watcher lost events");
            assert!(
                polled
                    .names
                    .contains(&(RecordKind::Node, "n1.json".to_owned())),
                "round {round}: the edit made just before the call was not named"
            );
        }
    }
}
