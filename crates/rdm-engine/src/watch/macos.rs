//! The macOS backend: `notify` over FSEvents. The stream runs a thread of its own that calls
//! [`Shared::deliver`], so the events cross to the reader through a mutex-guarded [`Reported`] and
//! one counter; the drain of a read with nothing new is one atomic load.
//!
//! FSEvents reports a change tens of milliseconds after it, longer behind a bulk change
//! (`store.md`, §Cache), so a read made inside that window does not see the change: the bound
//! `store.md` states for changes made outside the handle.

use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use notify::event::ModifyKind;
use notify::{Config, Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

use super::{Gap, Place, Reported};
use crate::layout::RecordKind;

/// What the stream's thread fills and the reader drains.
#[derive(Default)]
struct Shared {
    /// Bumped after every delivery, so a drain with nothing new takes no lock.
    seq: AtomicU64,
    reported: Mutex<Reported>,
}

impl Shared {
    fn deliver(&self, root: &Path, event: notify::Result<Event>) {
        {
            let mut reported = self.reported.lock().unwrap_or_else(PoisonError::into_inner);
            match event {
                Err(_) => reported.gap(Gap::Error),
                Ok(event) => {
                    if event.need_rescan() {
                        reported.gap(Gap::Overflow);
                    }
                    for path in &event.paths {
                        classify(&mut reported, root, &event.kind, path);
                    }
                }
            }
        }
        self.seq.fetch_add(1, Ordering::Release);
    }
}

/// Files an event under a record directory by name. At root level, a record directory that comes,
/// goes or is renamed is a [`Gap::Directory`], and so is any event kind but a data or metadata
/// change, because FSEvents may carry no file or directory flag (`Create(Other)`, `Remove(Other)`).
/// The root itself removed or renamed is a [`Gap::Error`], as on Linux and Windows. Everything else
/// under the root (`.rdm/`, a git directory) is dropped by its parent.
fn classify(reported: &mut Reported, root: &Path, kind: &EventKind, path: &Path) {
    let Ok(rel) = path.strip_prefix(root) else {
        return;
    };
    let mut parts = rel.components().filter_map(|c| match c {
        Component::Normal(p) => p.to_str(),
        _ => None,
    });
    let in_place = matches!(
        kind,
        EventKind::Modify(ModifyKind::Data(_) | ModifyKind::Metadata(_))
    );
    match (parts.next(), parts.next(), parts.next()) {
        (None, ..) => {
            if matches!(
                kind,
                EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(_))
            ) {
                reported.gap(Gap::Error);
            } else if !in_place {
                reported.gap(Gap::Directory);
            }
        }
        (Some(dir), None, _) => {
            if !in_place {
                reported.entry(Place::Root, dir, true);
            }
        }
        (Some(dir), Some(file), None) => {
            if let Some(record) = RecordKind::from_dir(dir) {
                reported.entry(Place::Record(record), file, false);
            }
        }
        _ => {}
    }
}

pub(super) struct Backend {
    shared: Arc<Shared>,
    /// The `seq` the last drain accounted for.
    seen: u64,
    /// Dropping it stops the stream and joins its thread.
    _watcher: RecommendedWatcher,
}

impl Backend {
    pub(super) fn open(root: &Path) -> io::Result<Self> {
        // FSEvents names paths by their real location, so the root is compared by it.
        let root: PathBuf = std::fs::canonicalize(root)?;
        let shared = Arc::new(Shared::default());
        let sink = Arc::clone(&shared);
        let at = root.clone();
        let mut watcher =
            RecommendedWatcher::new(move |event| sink.deliver(&at, event), Config::default())
                .map_err(io::Error::other)?;
        watcher
            .watch(&root, RecursiveMode::Recursive)
            .map_err(io::Error::other)?;
        Ok(Self {
            shared,
            seen: 0,
            _watcher: watcher,
        })
    }

    /// Arms or disarms the wait for a marker in what the stream's thread fills.
    #[cfg(feature = "delivery")]
    pub(super) fn expect(&self, name: Option<&str>) {
        self.shared
            .reported
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .expect(name);
    }

    pub(super) fn drain(&mut self, out: &mut Reported) {
        let seq = self.shared.seq.load(Ordering::Acquire);
        if seq == self.seen {
            return;
        }
        self.seen = seq;
        let mut held = self
            .shared
            .reported
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        out.absorb(&mut held);
    }
}

#[cfg(test)]
mod tests {
    use notify::event::{CreateKind, RemoveKind};

    use super::*;

    /// Dropping the backend stops the stream: its thread ends and the closure that holds the shared
    /// state is dropped, so nobody but the test holds it. Seen red with the backend leaked.
    #[test]
    fn a_dropped_backend_stops_its_stream() {
        let _turn = crate::watch::SERIAL
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let dir = tempfile::tempdir().unwrap();
        let backend = Backend::open(dir.path()).unwrap();
        let shared = Arc::downgrade(&backend.shared);
        drop(backend);
        assert!(
            shared.upgrade().is_none(),
            "the stream's callback still holds the state"
        );
    }

    /// FSEvents may carry no file or directory flag, and the root itself removed is not a record
    /// directory going. Seen red with the `(None, ..)` and `(Some(dir), None, _)` arms reverted.
    #[test]
    fn classify_raises_the_gap_of_a_flagless_event_at_the_root() {
        let root = Path::new("/campaign");
        let rows = [
            (
                EventKind::Create(CreateKind::Other),
                "/campaign/nodes",
                Gap::Directory,
            ),
            (
                EventKind::Remove(RemoveKind::Other),
                "/campaign/nodes",
                Gap::Directory,
            ),
            (
                EventKind::Remove(RemoveKind::Other),
                "/campaign",
                Gap::Error,
            ),
        ];
        for (kind, path, gap) in rows {
            let mut reported = Reported::default();
            classify(&mut reported, root, &kind, Path::new(path));
            assert_eq!(reported.gaps, gap.bit(), "{kind:?} at {path}");
        }
    }
}
