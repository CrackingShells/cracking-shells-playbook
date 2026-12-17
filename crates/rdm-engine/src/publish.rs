//! The three ways the store publishes a file (`store.md`, §Write order, Effects): `put`
//! replaces, `create` never overwrites, `del` unlinks. Each goes through the [`Fs`] trait, so a
//! recording file system sees every effect, and each leaves its directory synced to the tier.

use std::io;
use std::path::Path;

use crate::fs::{Durability, Fs, atomic_replace, stage};

/// `put X`: write the bytes under `tmp_dir`, sync them, rename over `target`, sync the
/// directories.
pub(crate) fn put(
    fs: &dyn Fs,
    target: &Path,
    tmp_dir: &Path,
    bytes: &[u8],
    tier: Durability,
) -> io::Result<()> {
    if let Some(parent) = target.parent() {
        fs.create_dir_all(parent)?;
    }
    atomic_replace(fs, target, tmp_dir, bytes, tier)
}

/// `create X`: the same, but it fails with `AlreadyExists` if `target` exists instead of
/// replacing it. The staged file is published by an exclusive rename ([`Fs::rename_new`]) where
/// the platform has one, so that the OS reports the unlink of the name later: FSEvents reports
/// none for a name made by hard link, and a handle would list the node forever. Windows, and a
/// volume without the rename, publish by hard link and then unlink the temporary name; a volume
/// that refuses hard links gets "check the name is free, then rename" (see [`link_or_rename`]).
pub(crate) fn create(
    fs: &dyn Fs,
    target: &Path,
    tmp_dir: &Path,
    bytes: &[u8],
    tier: Durability,
) -> io::Result<()> {
    if let Some(parent) = target.parent() {
        fs.create_dir_all(parent)?;
    }
    let tmp = stage(fs, tmp_dir, bytes)?;
    let published = fs
        .sync_file(&tmp, tier)
        .and_then(|()| publish_new(fs, &tmp, target));
    // A rename that succeeded took the staged name with it.
    if !matches!(published, Ok(Staged::Consumed)) {
        let _ = fs.remove_file(&tmp);
    }
    published?;
    let parent = target.parent().unwrap_or_else(|| Path::new("."));
    fs.sync_dir(parent, tier)?;
    fs.sync_dir(tmp_dir, tier)
}

/// Whether the staged name is still there after a publish.
enum Staged {
    Consumed,
    Left,
}

/// Publishes `tmp` as `target` without replacing it, by an exclusive rename where there is one.
fn publish_new(fs: &dyn Fs, tmp: &Path, target: &Path) -> io::Result<Staged> {
    // Windows has no exclusive rename (`RealFs` says `Unsupported`): it publishes by hard link.
    match fs.rename_new(tmp, target) {
        Err(e) if e.kind() == io::ErrorKind::Unsupported => {}
        other => return other.map(|()| Staged::Consumed),
    }
    link_or_rename(fs, tmp, target).map(|()| Staged::Left)
}

/// Publishes `tmp` as `target` without replacing it by hard link. A volume that refuses hard links (FAT and
/// exFAT media, some bind and FUSE mounts: `Unsupported` or `PermissionDenied`) gets the
/// fallback of `store.md` (§Windows, Create-only publish): the writer lock is held, so checking
/// that the name is free and then renaming races only an external writer. A name that is taken
/// fails with `AlreadyExists`, as a refused link does on a volume that has them.
fn link_or_rename(fs: &dyn Fs, tmp: &Path, target: &Path) -> io::Result<()> {
    match fs.hard_link(tmp, target) {
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::Unsupported | io::ErrorKind::PermissionDenied
            ) =>
        {
            match fs.stat(target) {
                Ok(_) => Err(io::ErrorKind::AlreadyExists.into()),
                Err(e) if e.kind() == io::ErrorKind::NotFound => fs.rename(tmp, target),
                Err(e) => Err(e),
            }
        }
        other => other,
    }
}

/// `del X`: unlink. A file already gone is skipped.
pub(crate) fn del(fs: &dyn Fs, target: &Path, tier: Durability) -> io::Result<()> {
    match fs.remove_file(target) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    }
    fs.sync_dir(target.parent().unwrap_or_else(|| Path::new(".")), tier)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs::RealFs;

    /// A name another writer made is never replaced and no staged file is left behind, whichever way
    /// the platform publishes (exclusive rename, or hard link). Seen red with the rename replacing.
    #[test]
    fn create_never_replaces_a_name_that_is_taken() {
        let dir = tempfile::tempdir().unwrap();
        let (target, tmp) = (dir.path().join("n.json"), dir.path().join("tmp"));
        std::fs::write(&target, "theirs").unwrap();
        let err = create(&RealFs, &target, &tmp, b"mine", Durability::Process).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&target).unwrap(), b"theirs");
        assert_eq!(
            std::fs::read_dir(&tmp).unwrap().count(),
            0,
            "staged file left"
        );

        std::fs::remove_file(&target).unwrap();
        create(&RealFs, &target, &tmp, b"mine", Durability::Process).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"mine");
        assert_eq!(
            std::fs::read_dir(&tmp).unwrap().count(),
            0,
            "staged file left"
        );
    }
}
