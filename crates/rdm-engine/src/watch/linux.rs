//! The Linux backend: inotify read without blocking at the drain, through `rustix`. One instance
//! per handle and one watch per place; no thread and no lock, the reader owns it.

use std::io;
use std::mem::MaybeUninit;
use std::path::Path;

use rustix::fd::OwnedFd;
use rustix::fs::inotify::{self, CreateFlags, ReadFlags, WatchFlags};
use rustix::io::Errno;

use super::{Gap, Place, Reported};

/// The events of a record directory: the entries that come and go and the files written.
const RECORDS: WatchFlags = WatchFlags::CREATE
    .union(WatchFlags::DELETE)
    .union(WatchFlags::MODIFY)
    .union(WatchFlags::ATTRIB)
    .union(WatchFlags::MOVED_FROM)
    .union(WatchFlags::MOVED_TO)
    .union(WatchFlags::DELETE_SELF)
    .union(WatchFlags::MOVE_SELF);

/// The events of the root: record directories that come and go.
const ROOT: WatchFlags = WatchFlags::CREATE
    .union(WatchFlags::DELETE)
    .union(WatchFlags::MOVED_FROM)
    .union(WatchFlags::MOVED_TO)
    .union(WatchFlags::DELETE_SELF)
    .union(WatchFlags::MOVE_SELF);

/// Room for the events of one `read`; a drain reads until the queue is empty.
const BUF: usize = 4096;

pub(super) struct Backend {
    fd: OwnedFd,
    /// The watch descriptor of each place that was watched when this instance was armed.
    watches: Vec<(i32, Place)>,
}

fn errno(e: Errno) -> io::Error {
    e.into()
}

impl Backend {
    /// Arms the root and each record directory that exists. A record directory that does not exist
    /// yet is watched when the root reports it.
    pub(super) fn open(root: &Path) -> io::Result<Self> {
        let fd = inotify::init(CreateFlags::CLOEXEC | CreateFlags::NONBLOCK).map_err(errno)?;
        let mut watches = Vec::with_capacity(Place::ALL.len());
        for place in Place::ALL {
            let flags = if place == Place::Root { ROOT } else { RECORDS };
            match inotify::add_watch(&fd, place.path(root), flags) {
                Ok(wd) => watches.push((wd, place)),
                Err(Errno::NOENT) if place != Place::Root => {}
                Err(e) => return Err(errno(e)),
            }
        }
        Ok(Self { fd, watches })
    }

    /// Moves every event the kernel queued since the last drain into `out`.
    pub(super) fn drain(&mut self, out: &mut Reported) {
        let mut buf = [MaybeUninit::<u8>::uninit(); BUF];
        let mut reader = inotify::Reader::new(&self.fd, &mut buf);
        loop {
            let event = match reader.next() {
                Ok(event) => event,
                Err(Errno::WOULDBLOCK) => return,
                Err(_) => return out.gap(Gap::Error),
            };
            let flags = event.events();
            if flags.contains(ReadFlags::QUEUE_OVERFLOW) {
                out.gap(Gap::Overflow);
            } else if flags.intersects(
                ReadFlags::IGNORED
                    | ReadFlags::DELETE_SELF
                    | ReadFlags::MOVE_SELF
                    | ReadFlags::UNMOUNT,
            ) {
                out.gap(Gap::Error);
            } else if let Some((_, place)) = self.watches.iter().find(|(wd, _)| *wd == event.wd())
                && let Some(name) = event.file_name().and_then(|n| n.to_str().ok())
            {
                out.entry(*place, name, flags.contains(ReadFlags::ISDIR));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The inotify instances this process holds.
    fn instances() -> usize {
        std::fs::read_dir("/proc/self/fd")
            .unwrap()
            .filter_map(|e| std::fs::read_link(e.ok()?.path()).ok())
            .filter(|target| target.to_str() == Some("anon_inode:inotify"))
            .count()
    }

    /// Dropping the backend closes its instance, which removes every watch of it. Seen red with the
    /// backend leaked.
    #[test]
    fn a_dropped_backend_closes_its_instance() {
        let _turn = crate::watch::SERIAL
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let dir = tempfile::tempdir().unwrap();
        let before = instances();
        let backend = Backend::open(dir.path()).unwrap();
        assert_eq!(instances(), before + 1);
        drop(backend);
        assert_eq!(instances(), before, "the instance outlived its backend");
    }
}
