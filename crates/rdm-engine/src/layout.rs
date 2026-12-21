//! Where the store keeps its own files (`store.md`, §Layout): the `.rdm/` scratch directory of a
//! campaign and the names under it.
//!
//! Two kinds of spelling live here and nowhere else. A **path** is a place on the file system,
//! built from the campaign root. A **logical name** is the `/`-joined text that appears in a
//! `StoreError` (its `file`) and in the effects of an intent record, the same on every platform.
//! A logical record name becomes a path in one function, [`record_path`]. The directory names of
//! the campaign records and their `.json` suffix are spelled only by [`RecordKind`].

use std::path::{Path, PathBuf};

use rdm_schema::error::{Rule, StoreError};
use rdm_schema::ids::{AmendmentId, CommentId, NodeId};

const RDM_DIR: &str = ".rdm";
const TMP_DIR: &str = "tmp";
const INTENT_DIR: &str = "intent";
const LOCK_FILE: &str = "lock";
const HOLDER_FILE: &str = "holder.json";
/// The names of the side files of a rebuild start with this, then the builder's tag.
pub(crate) const SNAPSHOT_BUILD_PREFIX: &str = "snapshot.new.";
const BUILDER_LOCK_FILE: &str = "builder.lock";
const BUILDER_HOLDER_FILE: &str = "builder.json";
const SNAPSHOT_FILE: &str = "snapshot";
/// The name of the change journal under `.rdm/` (`journal.rs`): a ring of the records the last
/// writes changed, so a writer reads what others changed instead of scanning the campaign.
pub(crate) const JOURNAL_FILE: &str = "journal";
const GITIGNORE_FILE: &str = ".gitignore";
/// The marker of the publish form of the record files, one link of the layout version chain: the
/// name carries the form, so a later form is another name and a working directory marked with an
/// older one is migrated again. Form 1 published a new record by hard link, whose later unlink
/// macOS does not report (`store.md`, §Notification); form 2 is a record that came by rename,
/// which is reported. It is written when the engine makes `.rdm/` ([`make_rdm_dir`]), or, in a
/// `.rdm/` that was there before, last, by the first writer that republished every record file by
/// rename (`write.rs`, `migrate_publish_form`).
pub(crate) const PUBLISH_FORM_MARKER_FILE: &str = "publish-form.2";
const RECORD_EXT: &str = ".json";
const NODES_DIR: &str = "nodes";
const COMMENTS_DIR: &str = "_comments";
const AMENDMENTS_DIR: &str = "_amendments";

/// The logical names of the scratch files and directories, for the `file` of an error.
pub(crate) const LOCK_NAME: &str = ".rdm/lock";
pub(crate) const BUILDER_LOCK_NAME: &str = ".rdm/builder.lock";
pub(crate) const GITIGNORE_NAME: &str = ".rdm/.gitignore";
pub(crate) const PUBLISH_FORM_MARKER_NAME: &str = ".rdm/publish-form.2";
pub(crate) const TMP_NAME: &str = ".rdm/tmp";
pub(crate) const INTENT_NAME: &str = ".rdm/intent";

/// `.rdm/`, the directory of everything the store writes that is not a campaign record.
pub(crate) fn rdm_dir(root: &Path) -> PathBuf {
    root.join(RDM_DIR)
}

/// Makes `.rdm/` if it is missing, the one place the store does, and when it makes it writes the
/// publish-form marker ([`PUBLISH_FORM_MARKER_FILE`]) at once, before any record is published: a
/// directory this engine started has no record published by hard link, so a fresh clone, a new
/// worktree and a copy without `.rdm/` never migrate. Only a `.rdm/` that existed before this
/// engine, without the marker, does. A crash between the mkdir and the marker costs a harmless
/// migration later, and so does a marker that cannot be written (it is best effort). A missing
/// root is an error and creates nothing.
///
/// # Errors
/// The error of the `mkdir`, other than the directory being there.
pub(crate) fn make_rdm_dir(root: &Path) -> std::io::Result<()> {
    match std::fs::create_dir(rdm_dir(root)) {
        Ok(()) => {
            let _ = std::fs::write(publish_form_marker_path(root), b"2\n");
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(e),
    }
}

/// `.rdm/<name>`: the marker directory a write's barrier makes and removes within milliseconds
/// (`Watch::await_delivery`). Private, so that nothing that lists the campaign sees it.
#[cfg(target_os = "macos")]
pub(crate) fn delivery_marker_path(root: &Path, name: &str) -> PathBuf {
    rdm_dir(root).join(name)
}

/// The name of [`rdm_dir`], for the watcher that must tell an event under it from one under a
/// record directory.
#[cfg(target_os = "macos")]
pub(crate) const RDM_DIR_NAME: &str = RDM_DIR;

/// `.rdm/tmp/`: where a file is staged before it is published. Outside the directories the loader
/// reads, and on the file system of the records.
pub(crate) fn tmp_dir(root: &Path) -> PathBuf {
    rdm_dir(root).join(TMP_DIR)
}

/// `.rdm/intent/`: the redo records.
pub(crate) fn intent_dir(root: &Path) -> PathBuf {
    rdm_dir(root).join(INTENT_DIR)
}

/// `.rdm/lock`: the empty file the writer lock is taken on.
pub(crate) fn lock_path(root: &Path) -> PathBuf {
    rdm_dir(root).join(LOCK_FILE)
}

/// `.rdm/snapshot`: the shared snapshot of the campaign (`snapshot.rs`), derived data that can be
/// deleted at any time.
pub(crate) fn snapshot_path(root: &Path) -> PathBuf {
    rdm_dir(root).join(SNAPSHOT_FILE)
}

/// `.rdm/journal`: the change journal, derived data that can be deleted at any time.
pub(crate) fn journal_path(root: &Path) -> PathBuf {
    rdm_dir(root).join(JOURNAL_FILE)
}

/// `.rdm/publish-form.2`: present once every record file of the working directory was republished by
/// rename ([`PUBLISH_FORM_MARKER_FILE`]).
pub(crate) fn publish_form_marker_path(root: &Path) -> PathBuf {
    rdm_dir(root).join(PUBLISH_FORM_MARKER_FILE)
}

/// `.rdm/holder.json`: the informational record of who holds the lock.
pub(crate) fn holder_path(root: &Path) -> PathBuf {
    rdm_dir(root).join(HOLDER_FILE)
}

/// `.rdm/builder.lock`: the lock of the one reader that rebuilds the snapshot, apart from the
/// writer lock so that a rebuild blocks no writer.
pub(crate) fn builder_lock_path(root: &Path) -> PathBuf {
    rdm_dir(root).join(BUILDER_LOCK_FILE)
}

/// `.rdm/builder.json`: the informational record of who holds the builder lock.
pub(crate) fn builder_holder_path(root: &Path) -> PathBuf {
    rdm_dir(root).join(BUILDER_HOLDER_FILE)
}

/// `.rdm/snapshot.new.<tag>`: the snapshot one builder is writing, renamed over `.rdm/snapshot` when
/// whole. Not in `.rdm/tmp`, which a writer's recovery empties.
pub(crate) fn snapshot_build_path(root: &Path, tag: &str) -> PathBuf {
    rdm_dir(root).join(format!("{SNAPSHOT_BUILD_PREFIX}{tag}"))
}

/// `.rdm/.gitignore`: holds `*`, so the repository needs no entry of its own.
pub(crate) fn gitignore_path(root: &Path) -> PathBuf {
    rdm_dir(root).join(GITIGNORE_FILE)
}

/// The file name of the intent record `<ulid>`: `<ulid>.json`.
pub(crate) fn intent_file_name(ulid: &str) -> String {
    format!("{ulid}{RECORD_EXT}")
}

/// The ULID an entry of `.rdm/intent/` is named after, if it is named `<something>.json`.
pub(crate) fn intent_ulid(file_name: &str) -> Option<&str> {
    file_name.strip_suffix(RECORD_EXT)
}

/// The path of the intent record `<ulid>`.
pub(crate) fn intent_record(root: &Path, ulid: &str) -> PathBuf {
    intent_dir(root).join(intent_file_name(ulid))
}

/// The logical name of the intent record `<ulid>`: `.rdm/intent/<ulid>.json`.
pub(crate) fn intent_record_name(ulid: &str) -> String {
    format!("{INTENT_NAME}/{}", intent_file_name(ulid))
}

/// The logical name of a file in `.rdm/tmp/`.
pub(crate) fn tmp_file_name(name: &str) -> String {
    format!("{TMP_NAME}/{name}")
}

/// The path of a campaign record given its logical name: `/`-separated, relative to the campaign
/// root. The one place a logical name becomes a path.
pub(crate) fn record_path(root: &Path, logical: &str) -> PathBuf {
    let mut path = root.to_path_buf();
    path.extend(logical.split('/'));
    path
}

/// The refusal of a record whose file is not named after the id it holds: the same for the cache
/// and the snapshot. `file` is the logical name; `stem` the name's id and `held` the id inside.
pub(crate) fn check_stem(file: &str, stem: &str, held: &str) -> Result<(), StoreError> {
    if stem == held {
        return Ok(());
    }
    Err(StoreError::invalid(
        file,
        Rule::FileIdMismatch,
        format!("the file is named {stem} and holds the id {held}"),
    ))
}

/// The three kinds of record a campaign directory holds. Owns the name of the directory of each
/// and the `.json` suffix of its files, so no other module spells either.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RecordKind {
    Node,
    Comment,
    Amendment,
}

impl RecordKind {
    /// The directory of this kind under the campaign root.
    pub(crate) const fn dir(self) -> &'static str {
        match self {
            RecordKind::Node => NODES_DIR,
            RecordKind::Comment => COMMENTS_DIR,
            RecordKind::Amendment => AMENDMENTS_DIR,
        }
    }

    /// The kind whose directory is named `dir`.
    pub(crate) fn from_dir(dir: &str) -> Option<RecordKind> {
        [RecordKind::Node, RecordKind::Comment, RecordKind::Amendment]
            .into_iter()
            .find(|k| k.dir() == dir)
    }

    /// The directory of this kind under `root`.
    pub(crate) fn dir_path(self, root: &Path) -> PathBuf {
        root.join(self.dir())
    }

    /// The file name of the record `id`: `<id>.json`.
    pub(crate) fn file_name(self, id: &impl std::fmt::Display) -> String {
        format!("{id}{RECORD_EXT}")
    }

    /// The id a file name of this directory is named after, if it is `<something>.json`.
    pub(crate) fn id_of_file(file_name: &str) -> Option<&str> {
        file_name.strip_suffix(RECORD_EXT)
    }

    /// Whether `file_name` is a file a loader reads in this directory: `<id>.json`, with an id of
    /// this kind. The one place the id syntax of each kind is chosen.
    pub(crate) fn is_record_file(self, file_name: &str) -> bool {
        RecordKind::id_of_file(file_name).is_some_and(|id| match self {
            RecordKind::Node => NodeId::is_valid(id),
            RecordKind::Comment => CommentId::is_valid(id),
            RecordKind::Amendment => AmendmentId::is_valid(id),
        })
    }

    /// The logical name of a file of this directory: `<dir>/<file name>`.
    pub(crate) fn logical_of_file(self, file_name: &str) -> String {
        format!("{}/{file_name}", self.dir())
    }

    /// The logical name of the record `id`: `<dir>/<id>.json`.
    pub(crate) fn logical(self, id: &impl std::fmt::Display) -> String {
        self.logical_of_file(&self.file_name(id))
    }

    /// Splits a logical name `<dir>/<file name>` into its kind and file name.
    pub(crate) fn from_logical(logical: &str) -> Option<(RecordKind, &str)> {
        let (dir, file_name) = logical.split_once('/')?;
        Some((RecordKind::from_dir(dir)?, file_name))
    }
}
