//! Rebuilding the snapshot off the writer lock: the one path of a change of shape, of an opener
//! that finds no snapshot, and of a reader that fell back to a store of its own.
//!
//! One reader at a time holds the builder lock (no wait; the others answer from the snapshot as it
//! is). It writes the whole snapshot into `.rdm/snapshot.new` with no lock, so writers go on, then
//! takes the writer lock for the rename alone. Nothing is validated at the swap beyond what the
//! lock gives, no writer mid-write and an atomic rename: the file installed is the disk as the
//! build began, and what was written during it differs from its records by signature, which the
//! ordinary repair of every reader patches. A check that no writer published since the build began
//! could not hold: a build of 4 to 440 s meets a write a second every time.

use super::*;

/// How a rebuild ended.
pub(super) enum Built {
    /// The new file is at `.rdm/snapshot`.
    Swapped,
    /// Another process holds the builder lock.
    Busy,
    /// The swap was refused (the writer lock stayed busy, or the rename failed): the side file is
    /// gone and the next difference starts again.
    Dropped,
}

/// The store a rebuild is made from.
pub(super) enum Supply<'a> {
    /// Open one, once the builder lock is held: a reader that is refused it holds no store.
    Open(&'a Name, Options),
    /// The store of a reader that fell back to one, read again before it is written.
    Held(&'a mut CachedCampaign),
    /// The store a reader keeps across rebuilds: opened once, by the first rebuild this reader
    /// makes, and brought up to the files by the journal afterwards (O(changes)), never opened
    /// again unless it is lost.
    Keep(&'a mut Kept, &'a Name, Options),
}

/// The store of a reader that rebuilds, kept between its rebuilds, and what each rebuild cost.
#[derive(Default)]
pub(super) struct Kept {
    pub(super) store: Option<Box<CachedCampaign>>,
    /// Rebuilds that opened the whole campaign (the first one).
    pub(super) opens: u64,
    /// Rebuilds that caught up through the journal and the watcher: only the changed files read.
    pub(super) journal: u64,
    /// Rebuilds the journal could not vouch for (a gap): the node check, then only what differs.
    pub(super) node_checks: u64,
}

/// # Errors
/// As [`CachedCampaign::open`] and [`CachedCampaign::publish_snapshot_to`].
pub(super) fn rebuild(
    root: &Path,
    lock_timeout: Duration,
    from: Supply,
) -> Result<Built, StoreError> {
    let _builder = match take(root, Role::Builder, lock_timeout, SystemTime::now()) {
        Ok(lock) => lock,
        Err(StoreError::Locked { .. }) => {
            event(Event::BuildBusy);
            return Ok(Built::Busy);
        }
        Err(e) => return Err(e),
    };
    let began = unix_ms(SystemTime::now());
    // Whoever holds the builder lock is the only builder: a side file found now belongs to a dead
    // or superseded one (a `kill -9`, an `.rdm` deleted mid-build).
    remove_side_files(root);
    let side = layout::snapshot_build_path(
        root,
        &format!("{}-{}", std::process::id(), unix_nanos(SystemTime::now())),
    );
    let mut opened;
    let (store, caught_up) = match from {
        Supply::Open(slug, options) => {
            opened = CachedCampaign::open(root, slug, options)?;
            (&mut opened, false)
        }
        Supply::Held(store) => (store, false),
        Supply::Keep(kept, slug, options) => {
            let first = kept.store.is_none();
            if first {
                kept.store = Some(Box::new(CachedCampaign::open(root, slug, options)?));
                kept.opens += 1;
            }
            let Some(store) = kept.store.as_deref_mut() else {
                let _ = std::fs::remove_file(&side);
                return Ok(Built::Dropped);
            };
            let caught = first || store.catch_up_from_journal()?;
            if !first {
                if caught {
                    kept.journal += 1;
                } else {
                    kept.node_checks += 1;
                }
            }
            (store, caught)
        }
    };
    if let Err(e) = store.publish_snapshot_to(&side, began, caught_up) {
        let _ = std::fs::remove_file(&side);
        return Err(e);
    }
    let swapped = take(root, Role::Swap, lock_timeout, SystemTime::now())
        .ok()
        .map(|_swap| std::fs::rename(&side, layout::snapshot_path(root)));
    if matches!(swapped, Some(Ok(()))) {
        event(Event::BuildSwapped);
        return Ok(Built::Swapped);
    }
    event(Event::BuildDropped);
    let _ = std::fs::remove_file(&side);
    Ok(Built::Dropped)
}

fn remove_side_files(root: &Path) {
    let Ok(entries) = std::fs::read_dir(layout::rdm_dir(root)) else {
        return;
    };
    for entry in entries.flatten() {
        if entry
            .file_name()
            .to_string_lossy()
            .starts_with(layout::SNAPSHOT_BUILD_PREFIX)
        {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}
