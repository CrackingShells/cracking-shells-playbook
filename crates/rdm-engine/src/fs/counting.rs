//! `CountingFs`: an `Fs` wrapper that counts and times every call, the way `RecordingFs<F>` wraps an
//! inner `Fs` to log it. Moved from `rdm-bench` so that the engine's own tests count with the same type (behind `delivery`).
//!
//! Every method of the `Fs` trait is counted: its calls (a failed call is a call), the time spent
//! in them (ns, wall time from `Instant`) and the bytes read or written.
//!
//! The writer lock bypasses `Fs` (`lock.rs` calls `std::fs` directly), so its calls are not counted.
//!
//! It also keeps the **journal** of the run: the path of every call that can change the file system
//! under the campaign (`create_dir_all`, `write_new`, `rename`, `hard_link`, `remove_file`), recorded
//! before the call so that a call that fails after creating something is covered, and the paths the
//! harness changes through `std::fs` itself, which register with [`CountingFs::touch`]. The restore of
//! a working copy (`matrix.rs`) is driven by it. `reset` clears the counters and not the journal: the
//! journal spans a cell's `prepare` as well as its iterations.

use std::fs::File;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use super::{Durability, FileStat, Fs, RealFs};

/// Calls, time and bytes of one `Fs` method.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MethodCount {
    /// Number of calls.
    pub calls: u64,
    /// Time spent in the calls, in ns.
    pub ns: u64,
    /// Bytes read or written by the calls.
    pub bytes: u64,
    /// Entries returned by the calls (`list_dir`); not a column of `stages.csv`.
    pub items: u64,
}

/// The counts of every `Fs` method.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SyscallCounts {
    pub create_dir_all: MethodCount,
    pub write_new: MethodCount,
    pub sync_file: MethodCount,
    pub sync_dir: MethodCount,
    pub rename: MethodCount,
    pub hard_link: MethodCount,
    pub remove_file: MethodCount,
    pub read: MethodCount,
    pub list_dir: MethodCount,
    pub stat: MethodCount,
}

impl SyscallCounts {
    /// Every method with its name, in the order of the `Fs` trait: the names `stages.csv` uses for
    /// its system-call rows.
    #[must_use]
    pub fn rows(&self) -> [(&'static str, MethodCount); 10] {
        [
            ("create_dir_all", self.create_dir_all),
            ("write_new", self.write_new),
            ("sync_file", self.sync_file),
            ("sync_dir", self.sync_dir),
            ("rename", self.rename),
            ("hard_link", self.hard_link),
            ("remove_file", self.remove_file),
            ("read", self.read),
            ("list_dir", self.list_dir),
            ("stat", self.stat),
        ]
    }
}

/// The live counters of one method. Relaxed atomics: a count needs no ordering with another, and
/// a `snapshot` is read after the threads it counts have joined.
#[derive(Debug, Default)]
struct Counter {
    calls: AtomicU64,
    ns: AtomicU64,
    bytes: AtomicU64,
    items: AtomicU64,
}

impl Counter {
    fn add(&self, started: Instant, bytes: u64, items: u64) {
        // `try_from` saturates: a wrapped time would be a wrong number, a saturated one is not.
        let ns = u64::try_from(started.elapsed().as_nanos()).unwrap_or(u64::MAX);
        self.calls.fetch_add(1, Ordering::Relaxed);
        self.ns.fetch_add(ns, Ordering::Relaxed);
        self.bytes.fetch_add(bytes, Ordering::Relaxed);
        self.items.fetch_add(items, Ordering::Relaxed);
    }

    fn load(&self) -> MethodCount {
        MethodCount {
            calls: self.calls.load(Ordering::Relaxed),
            ns: self.ns.load(Ordering::Relaxed),
            bytes: self.bytes.load(Ordering::Relaxed),
            items: self.items.load(Ordering::Relaxed),
        }
    }

    fn clear(&self) {
        self.calls.store(0, Ordering::Relaxed);
        self.ns.store(0, Ordering::Relaxed);
        self.bytes.store(0, Ordering::Relaxed);
        self.items.store(0, Ordering::Relaxed);
    }

    /// Run `call` and count it, with the bytes `moved` reports for a successful result.
    fn time<T>(
        &self,
        call: impl FnOnce() -> io::Result<T>,
        moved: impl FnOnce(&T) -> u64,
    ) -> io::Result<T> {
        self.time_items(call, moved, |_| 0)
    }

    /// As [`Counter::time`], also counting the entries `listed` reports for a successful result.
    fn time_items<T>(
        &self,
        call: impl FnOnce() -> io::Result<T>,
        moved: impl FnOnce(&T) -> u64,
        listed: impl FnOnce(&T) -> u64,
    ) -> io::Result<T> {
        let started = Instant::now();
        let result = call();
        self.add(
            started,
            result.as_ref().map_or(0, moved),
            result.as_ref().map_or(0, listed),
        );
        result
    }
}

/// One counter per `Fs` method.
#[derive(Debug, Default)]
struct Counters {
    create_dir_all: Counter,
    write_new: Counter,
    sync_file: Counter,
    sync_dir: Counter,
    rename: Counter,
    hard_link: Counter,
    remove_file: Counter,
    read: Counter,
    list_dir: Counter,
    stat: Counter,
}

/// The paths a run changed, in the order it changed them, and optionally the file they are also
/// appended to (one `write` per path, not synced), so that a process that dies leaves its journal
/// for the parent to restore from.
#[derive(Debug, Default)]
pub struct Journal {
    paths: Mutex<Vec<PathBuf>>,
    sink: Mutex<Option<File>>,
}

impl Journal {
    fn record(&self, path: &Path) {
        self.paths
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(path.to_path_buf());
        let mut sink = self
            .sink
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(file) = sink.as_mut() {
            // A journal that cannot be written is not allowed to stop a run: the checkpoint is the
            // proof, and it does not trust the journal.
            let _ = writeln!(file, "{}", path.display());
        }
    }
}

/// Counts and times every call to `inner`.
#[derive(Debug, Default)]
pub struct CountingFs<F: Fs = RealFs> {
    inner: F,
    counters: Counters,
    journal: Journal,
}

impl CountingFs<RealFs> {
    /// Count the real file system.
    #[must_use]
    pub fn new() -> Self {
        Self::over(RealFs)
    }
}

impl<F: Fs> CountingFs<F> {
    /// Count `inner`.
    #[must_use]
    pub fn over(inner: F) -> Self {
        Self {
            inner,
            counters: Counters::default(),
            journal: Journal::default(),
        }
    }

    /// Register a path the harness is about to change through `std::fs` itself.
    pub fn touch(&self, path: &Path) {
        self.journal.record(path);
    }

    /// The paths changed since the last [`CountingFs::take_journal`], in order, and clear them.
    pub fn take_journal(&self) -> Vec<PathBuf> {
        std::mem::take(
            &mut *self
                .journal
                .paths
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        )
    }

    /// The paths changed since the last [`CountingFs::take_journal`], without clearing them.
    pub fn journal_paths(&self) -> Vec<PathBuf> {
        self.journal
            .paths
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Also append every path to `file` as it is recorded.
    pub fn journal_to(&self, file: File) {
        *self
            .journal
            .sink
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(file);
    }

    /// The counts so far.
    #[must_use]
    pub fn snapshot(&self) -> SyscallCounts {
        let c = &self.counters;
        SyscallCounts {
            create_dir_all: c.create_dir_all.load(),
            write_new: c.write_new.load(),
            sync_file: c.sync_file.load(),
            sync_dir: c.sync_dir.load(),
            rename: c.rename.load(),
            hard_link: c.hard_link.load(),
            remove_file: c.remove_file.load(),
            read: c.read.load(),
            list_dir: c.list_dir.load(),
            stat: c.stat.load(),
        }
    }

    /// Zero every count, so what follows is counted from here: a cell resets after its `prepare`
    /// and compares the first iteration alone with its signature.
    pub fn reset(&self) {
        let c = &self.counters;
        c.create_dir_all.clear();
        c.write_new.clear();
        c.sync_file.clear();
        c.sync_dir.clear();
        c.rename.clear();
        c.hard_link.clear();
        c.remove_file.clear();
        c.read.clear();
        c.list_dir.clear();
        c.stat.clear();
    }
}

/// A length as a `u64`: it always fits, and a saturated count is not a wrapped one.
fn len_u64(len: usize) -> u64 {
    u64::try_from(len).unwrap_or(u64::MAX)
}

impl<F: Fs> Fs for CountingFs<F> {
    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        self.journal.record(path);
        self.counters
            .create_dir_all
            .time(|| self.inner.create_dir_all(path), |()| 0)
    }

    fn write_new(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        self.journal.record(path);
        self.counters.write_new.time(
            || self.inner.write_new(path, bytes),
            |()| len_u64(bytes.len()),
        )
    }

    fn sync_file(&self, path: &Path, tier: Durability) -> io::Result<()> {
        self.counters
            .sync_file
            .time(|| self.inner.sync_file(path, tier), |()| 0)
    }

    fn sync_dir(&self, path: &Path, tier: Durability) -> io::Result<()> {
        self.counters
            .sync_dir
            .time(|| self.inner.sync_dir(path, tier), |()| 0)
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.journal.record(from);
        self.journal.record(to);
        self.counters
            .rename
            .time(|| self.inner.rename(from, to), |()| 0)
    }

    /// Counted as a `rename` (the one call that publishes a new record, where the platform has the
    /// exclusive rename) and journaled like it. A platform without it answers `Unsupported`: the
    /// attempt moved nothing, so it is no `rename` (the hard link that follows is the effect).
    fn rename_new(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.journal.record(from);
        self.journal.record(to);
        let started = Instant::now();
        let result = self.inner.rename_new(from, to);
        if !matches!(&result, Err(e) if e.kind() == io::ErrorKind::Unsupported) {
            self.counters.rename.add(started, 0, 0);
        }
        result
    }

    fn hard_link(&self, original: &Path, link: &Path) -> io::Result<()> {
        self.journal.record(link);
        self.counters
            .hard_link
            .time(|| self.inner.hard_link(original, link), |()| 0)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        self.journal.record(path);
        self.counters
            .remove_file
            .time(|| self.inner.remove_file(path), |()| 0)
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.counters
            .read
            .time(|| self.inner.read(path), |bytes| len_u64(bytes.len()))
    }

    fn list_dir(&self, path: &Path) -> io::Result<Vec<String>> {
        self.counters.list_dir.time_items(
            || self.inner.list_dir(path),
            |_| 0,
            |names| len_u64(names.len()),
        )
    }

    /// A listing whose metadata comes with it is one `list_dir` and no `stat`: forwarded to the
    /// inner file system, so what is timed is what the inner one really does. On Windows that is
    /// the enumeration carrying the metadata (`RealFs`); elsewhere the trait's default body runs
    /// through this wrapper, so its `list_dir` and its one `stat` per file are counted as they
    /// are made.
    #[cfg(windows)]
    fn list_dir_stat(&self, path: &Path) -> io::Result<Vec<(String, FileStat)>> {
        self.counters.list_dir.time_items(
            || self.inner.list_dir_stat(path),
            |_| 0,
            |names| len_u64(names.len()),
        )
    }

    fn stat(&self, path: &Path) -> io::Result<FileStat> {
        self.counters.stat.time(|| self.inner.stat(path), |_| 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file system with no exclusive rename, as Windows' is: everything the real one does, and
    /// `rename_new` as the trait's default, `Unsupported`.
    struct NoExclusiveRename;

    impl Fs for NoExclusiveRename {
        fn create_dir_all(&self, path: &Path) -> io::Result<()> {
            RealFs.create_dir_all(path)
        }
        fn write_new(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
            RealFs.write_new(path, bytes)
        }
        fn sync_file(&self, path: &Path, tier: Durability) -> io::Result<()> {
            RealFs.sync_file(path, tier)
        }
        fn sync_dir(&self, path: &Path, tier: Durability) -> io::Result<()> {
            RealFs.sync_dir(path, tier)
        }
        fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
            RealFs.rename(from, to)
        }
        fn hard_link(&self, original: &Path, link: &Path) -> io::Result<()> {
            RealFs.hard_link(original, link)
        }
        fn remove_file(&self, path: &Path) -> io::Result<()> {
            RealFs.remove_file(path)
        }
        fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
            RealFs.read(path)
        }
        fn list_dir(&self, path: &Path) -> io::Result<Vec<String>> {
            RealFs.list_dir(path)
        }
        fn stat(&self, path: &Path) -> io::Result<FileStat> {
            RealFs.stat(path)
        }
    }

    fn renames(fs: &CountingFs<impl Fs>) -> u64 {
        fs.snapshot()
            .rows()
            .iter()
            .find(|(name, _)| *name == "rename")
            .map_or(0, |(_, c)| c.calls)
    }

    /// Guard: an exclusive rename the platform refuses as `Unsupported` performs no effect, so it is
    /// no `rename` of a signature, on every OS. The hard link that follows is the publish.
    #[test]
    fn a_refused_exclusive_rename_is_not_counted_as_a_rename() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let (a, b) = (dir.path().join("a"), dir.path().join("b"));
        std::fs::write(&a, b"x").expect("a file");
        let fs = CountingFs::over(NoExclusiveRename);
        let refused = fs.rename_new(&a, &b).expect_err("no exclusive rename here");
        assert_eq!(refused.kind(), io::ErrorKind::Unsupported);
        assert_eq!(renames(&fs), 0, "the refusal is not a rename");
        assert!(a.exists() && !b.exists(), "and nothing moved");
    }

    #[test]
    fn an_exclusive_rename_that_happens_is_one_rename() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let (a, b) = (dir.path().join("a"), dir.path().join("b"));
        std::fs::write(&a, b"x").expect("a file");
        let fs = CountingFs::new();
        match fs.rename_new(&a, &b) {
            Ok(()) => assert_eq!(renames(&fs), 1),
            // Windows, or a volume without the flag: no effect, no count.
            Err(e) => {
                assert_eq!(e.kind(), io::ErrorKind::Unsupported);
                assert_eq!(renames(&fs), 0);
            }
        }
    }
}
