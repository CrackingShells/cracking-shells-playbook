//! The git stamp of the A read setting: the signature of `HEAD` and `index` in the git directory
//! of the campaign's repository (`store.md`, §Cache, the history guard).
//!
//! A git operation that rewrites files in the working tree writes the index too, so a change of
//! this stamp is "a git operation was seen". It is read with `std::fs`, outside [`crate::fs::Fs`],
//! like the writer lock: the git directory is not part of the campaign, and a read's calls through
//! `Fs` stay the campaign's own.

use std::path::{Path, PathBuf};

use crate::fs::{FileStat, file_stat};

/// The git directory of a repository holding the campaign, and what `HEAD` and `index` looked
/// like when last seen.
#[derive(Debug)]
pub(crate) struct GitStamp {
    head: PathBuf,
    index: PathBuf,
    seen: [Option<FileStat>; 2],
}

fn stat_of(path: &Path) -> Option<FileStat> {
    std::fs::metadata(path)
        .and_then(|meta| file_stat(&meta))
        .ok()
}

/// The git directory a `.git` entry names: the entry itself when it is a directory, else the path
/// after `gitdir:` in the file (a worktree or a submodule), read from `base` when relative.
fn git_dir_of(base: &Path, dot_git: &Path) -> Option<PathBuf> {
    let meta = std::fs::metadata(dot_git).ok()?;
    if meta.is_dir() {
        return Some(dot_git.to_path_buf());
    }
    let text = std::fs::read_to_string(dot_git).ok()?;
    let target = text.lines().find_map(|l| l.strip_prefix("gitdir:"))?.trim();
    // `Path::join` keeps an absolute `target` and resolves a relative one against `base`.
    Some(base.join(target))
}

impl GitStamp {
    /// The stamp of the repository that holds `root`, searching `root` and then each parent for a
    /// `.git`; `None` when there is none, which leaves only the on-demand verification.
    pub(crate) fn find(root: &Path) -> Option<Self> {
        // A symlink into a subdirectory of a repository has no `.git` among its plain ancestors:
        // resolve it first, and keep the plain path when it cannot be resolved.
        let root = std::fs::canonicalize(root)
            .or_else(|_| std::path::absolute(root))
            .ok()?;
        let git = root
            .ancestors()
            .find_map(|dir| git_dir_of(dir, &dir.join(".git")))?;
        let (head, index) = (git.join("HEAD"), git.join("index"));
        let seen = [stat_of(&head), stat_of(&index)];
        Some(Self { head, index, seen })
    }

    /// The signature of `HEAD` and `index` as last seen, which is taken before the files it
    /// guards are read.
    pub(crate) fn seen(&self) -> [Option<FileStat>; 2] {
        self.seen
    }

    /// The signature of `HEAD` and `index` now, without moving what was last seen.
    pub(crate) fn current(&self) -> [Option<FileStat>; 2] {
        [stat_of(&self.head), stat_of(&self.index)]
    }

    /// Whether `HEAD` or `index` changed since the last call, and the stamp now taken. A file that
    /// appears or disappears is a change.
    pub(crate) fn moved(&mut self) -> bool {
        let now = [stat_of(&self.head), stat_of(&self.index)];
        let moved = now != self.seen;
        self.seen = now;
        moved
    }
}
