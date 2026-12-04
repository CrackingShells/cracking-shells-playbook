//! `CountingFs`: an `Fs` wrapper that counts and times every call, the way `RecordingFs<F>` wraps an
//! inner `Fs` to log it. Owner: `bench_cells`.
//!
//! Until `bench_cells` fills it in, the wrapper only delegates and `snapshot` returns zeros, so a
//! zero count here means "not counted yet", never "no calls".

use std::io;
use std::path::Path;

use rdm_engine::fs::{Durability, FileStat, Fs, RealFs};

/// Calls, time and bytes of one `Fs` method.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MethodCount {
    /// Number of calls.
    pub calls: u64,
    /// Time spent in the calls, in ns.
    pub ns: u64,
    /// Bytes read or written by the calls.
    pub bytes: u64,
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

/// Counts and times every call to `inner`.
#[derive(Debug, Default)]
pub struct CountingFs<F: Fs = RealFs> {
    inner: F,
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
        Self { inner }
    }

    /// The counts so far.
    #[must_use]
    pub fn snapshot(&self) -> SyscallCounts {
        SyscallCounts::default()
    }
}

impl<F: Fs> Fs for CountingFs<F> {
    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        self.inner.create_dir_all(path)
    }

    fn write_new(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        self.inner.write_new(path, bytes)
    }

    fn sync_file(&self, path: &Path, tier: Durability) -> io::Result<()> {
        self.inner.sync_file(path, tier)
    }

    fn sync_dir(&self, path: &Path, tier: Durability) -> io::Result<()> {
        self.inner.sync_dir(path, tier)
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.inner.rename(from, to)
    }

    fn hard_link(&self, original: &Path, link: &Path) -> io::Result<()> {
        self.inner.hard_link(original, link)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        self.inner.remove_file(path)
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.inner.read(path)
    }

    fn list_dir(&self, path: &Path) -> io::Result<Vec<String>> {
        self.inner.list_dir(path)
    }

    fn stat(&self, path: &Path) -> io::Result<FileStat> {
        self.inner.stat(path)
    }
}
