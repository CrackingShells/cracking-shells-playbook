//! Plants and counters for the guards: a torn page and a foreign hash, written the way the failure
//! would, and how a handle published.

use super::format::*;
use super::live::*;
use super::*;

/// Overwrites the hash fingerprint of the snapshot with one a build with another hash would have
/// written. For the guard that such a snapshot is rebuilt, not read.
///
/// # Errors
/// `Io` if the snapshot cannot be written.
#[cfg(feature = "test-support")]
pub fn plant_foreign_hash(root: &Path) -> io::Result<()> {
    let snap = Snap::open(root)?;
    write_at(&snap.file, &(!fingerprint()).to_le_bytes(), FINGERPRINT_AT)
}

/// Writes layout 3, the layout of the release before this one, into the header, as a snapshot
/// left by it would have. A literal, so that the guard still plants an old layout whatever
/// `LAYOUT` is. For the guard that such a snapshot is rebuilt, not read.
///
/// # Errors
/// `Io` if the snapshot cannot be written.
#[cfg(feature = "test-support")]
pub fn plant_old_layout(root: &Path) -> io::Result<()> {
    let snap = Snap::open(root)?;
    write_at(&snap.file, &3u32.to_le_bytes(), 8)
}

/// A torn write of the page that holds the bundle of node `id`, as a writer that died half-way
/// through rewriting it would leave it: a new stamp, and the first half of the bytes garbled. For
/// the torn-read guard.
///
/// # Errors
/// `Io` if the snapshot cannot be read or written, or holds no such node.
#[cfg(feature = "test-support")]
pub fn plant_torn_page(root: &Path, id: &NodeId) -> io::Result<()> {
    fn bad<T>(_: T) -> io::Error {
        io::Error::other("no such node in the snapshot")
    }
    let mut live = Live::open(root).map_err(bad)?;
    let (rec, _) = live.bundle(id).map_err(bad)?.ok_or_else(|| bad(()))?;
    let slot = live
        .table
        .get(small(rec.off / CAP))
        .copied()
        .ok_or_else(|| bad(()))?;
    let snap = Snap::open(root)?;
    write_at(
        &snap.file,
        &(slot.stamp + 1_000_000).to_le_bytes(),
        slot.phys * PAGE,
    )?;
    write_at(
        &snap.file,
        &vec![0xA5; small(CAP / 2)],
        slot.phys * PAGE + HEAD,
    )
}

/// How many writes this handle published in place and in full, for the guard that a structural
/// write is patched into the snapshot and not rebuilt (the answers are the same either way).
#[cfg(feature = "test-support")]
#[must_use]
pub fn publishes(store: &Store) -> (u64, u64) {
    (store.pool.light, store.pool.full)
}
