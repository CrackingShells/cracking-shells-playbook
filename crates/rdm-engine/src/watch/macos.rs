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
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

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
    /// Woken, with `reported`'s mutex, when a delivery reports the marker a barrier waits for.
    arrived: Condvar,
}

impl Shared {
    fn deliver(&self, root: &Path, event: notify::Result<Event>) {
        let arrived = {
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
            reported.delivered
        };
        self.seq.fetch_add(1, Ordering::Release);
        if arrived {
            // The waiter tests `delivered` under the mutex, so a wake-up cannot be lost.
            self.arrived.notify_all();
        }
    }
}

impl Shared {
    /// Sleeps until the stream's thread has reported the marker [`Backend::expect`] armed, or
    /// `timeout` has passed; says whether it was reported.
    fn wait_delivered(&self, timeout: Duration) -> bool {
        let held = self.reported.lock().unwrap_or_else(PoisonError::into_inner);
        let (mut held, _) = self
            .arrived
            .wait_timeout_while(held, timeout, |r| !r.delivered)
            .unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut held.delivered)
    }
}

/// Files an event under a record directory by name. At root level, a record directory that comes,
/// goes or is renamed is a [`Gap::Directory`], and so is any event kind but a data or metadata
/// change, because FSEvents may carry no file or directory flag (`Create(Other)`, `Remove(Other)`).
/// The root itself removed or renamed is a [`Gap::Error`], as on Linux and Windows. The marker a
/// barrier armed, made in `.rdm/`, is taken before anything else there is dropped. Everything else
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
            } else if dir == crate::layout::RDM_DIR_NAME {
                // The marker of a barrier, if this is the one a waiter armed. Before the drop of
                // everything else under `.rdm/`.
                reported.marker(file);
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
    pub(super) fn expect(&self, name: Option<&str>) {
        self.shared
            .reported
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .expect(name);
    }

    /// See [`Shared::wait_delivered`].
    pub(super) fn wait_delivered(&self, timeout: Duration) -> bool {
        self.shared.wait_delivered(timeout)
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

    /// The barrier sleeps on the condition variable and is woken by the stream's own delivery of the
    /// marker, not by a poll; one that is never reported gives up at its timeout. Seen red with the
    /// `notify_all` of `Shared::deliver` removed: the wait then ends only at its timeout.
    #[test]
    fn the_barrier_wakes_when_the_stream_reports_its_marker() {
        let shared = Arc::new(Shared::default());
        shared
            .reported
            .lock()
            .unwrap()
            .expect(Some(".delivery-1-1"));
        let stream = std::thread::spawn({
            let shared = Arc::clone(&shared);
            move || {
                std::thread::sleep(Duration::from_millis(50));
                let event = Event::new(EventKind::Create(CreateKind::Folder))
                    .add_path(PathBuf::from("/campaign/.rdm/.delivery-1-1"));
                shared.deliver(Path::new("/campaign"), Ok(event));
            }
        });
        let began = std::time::Instant::now();
        assert!(
            shared.wait_delivered(Duration::from_secs(5)),
            "the marker was not reported"
        );
        assert!(
            began.elapsed() < Duration::from_secs(2),
            "woken only by the timeout"
        );
        stream.join().unwrap();
        // Nothing is armed now: a wait for a marker that never comes ends at its timeout.
        assert!(!shared.wait_delivered(Duration::from_millis(20)));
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
