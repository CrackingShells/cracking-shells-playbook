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
    let store = match from {
        Supply::Open(slug, options) => {
            opened = CachedCampaign::open(root, slug, options)?;
            &mut opened
        }
        Supply::Held(store) => store,
    };
    if let Err(e) = store.publish_snapshot_to(&side, began) {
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
