//! The Windows backend: `ReadDirectoryChangesW`, overlapped, with a no-wait completion check at the
//! drain. No thread and no lock: one read stays outstanding on each watched directory, and the
//! drain asks whether it completed. `notify` 8.2.2 reads neither signal of a lost buffer, so this
//! backend reads both: a zero-length completion and `ERROR_NOTIFY_ENUM_DIR` raise [`Gap::Overflow`].
//!
//! Every `unsafe` block is a call of the Win32 API on a handle and an `OVERLAPPED` this module owns.
//! The kernel writes into the buffer and the `OVERLAPPED` of an outstanding read, so both live in
//! boxes whose addresses do not move, and [`Drop`] for [`Watched`] cancels the read and waits for it
//! before the boxes are freed.

use std::ffi::c_void;
use std::io;
use std::iter;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr;

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_IO_INCOMPLETE, ERROR_NOTIFY_ENUM_DIR, GetLastError, HANDLE,
    INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OVERLAPPED, FILE_LIST_DIRECTORY,
    FILE_NOTIFY_CHANGE_ATTRIBUTES, FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME,
    FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, OPEN_EXISTING, ReadDirectoryChangesW,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

use super::{Gap, Place, Reported};
use crate::layout::RecordKind;

/// The size of the buffer of each read. The maximum on a network share, and four times the buffer
/// `notify` uses.
const BUFFER_BYTES: usize = 64 * 1024;

const RECORDS: u32 = FILE_NOTIFY_CHANGE_FILE_NAME
    | FILE_NOTIFY_CHANGE_SIZE
    | FILE_NOTIFY_CHANGE_LAST_WRITE
    | FILE_NOTIFY_CHANGE_ATTRIBUTES;

/// One watched directory and its outstanding read.
struct Watched {
    place: Place,
    handle: HANDLE,
    filter: u32,
    /// Written by the kernel while a read is outstanding.
    overlapped: Box<OVERLAPPED>,
    /// Written by the kernel while a read is outstanding; `u32` words, as the API requires the
    /// buffer to be aligned to a `DWORD`.
    buffer: Box<[u32]>,
    pending: bool,
}

// SAFETY: the handle, the `OVERLAPPED` and the buffer are owned by this value alone and are only
// used through `&mut self`, so moving it to another thread cannot race with another user of them.
unsafe impl Send for Watched {}

impl Watched {
    fn open(root: &Path, place: Place, buffer_bytes: usize) -> io::Result<Self> {
        let wide: Vec<u16> = place
            .path(root)
            .as_os_str()
            .encode_wide()
            .chain(iter::once(0))
            .collect();
        // SAFETY: `wide` is NUL-terminated and outlives the call; the security attributes and the
        // template handle are null, which the call accepts.
        let handle = unsafe {
            CreateFileW(
                wide.as_ptr(),
                FILE_LIST_DIRECTORY,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
                ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let mut watched = Self {
            place,
            handle,
            filter: if place == Place::Root {
                FILE_NOTIFY_CHANGE_DIR_NAME
            } else {
                RECORDS
            },
            overlapped: Box::new(OVERLAPPED::default()),
            buffer: vec![0; buffer_bytes / 4].into_boxed_slice(),
            pending: false,
        };
        // On failure `watched` drops here and closes the handle.
        watched.issue()?;
        Ok(watched)
    }

    /// Starts a read. Events that land before the next one is started stay in the kernel's buffer
    /// for it, so none is lost between two reads.
    fn issue(&mut self) -> io::Result<()> {
        *self.overlapped = OVERLAPPED::default();
        let bytes = u32::try_from(self.buffer.len() * 4).unwrap_or(u32::MAX);
        // SAFETY: `handle` is a directory handle opened with `FILE_FLAG_OVERLAPPED`; the buffer and
        // the `OVERLAPPED` are boxed, so they stay at these addresses until `Drop` has cancelled
        // the read and waited for it; the byte count is the buffer's own length.
        let ok = unsafe {
            ReadDirectoryChangesW(
                self.handle,
                self.buffer.as_mut_ptr().cast::<c_void>(),
                bytes,
                0,
                self.filter,
                ptr::null_mut(),
                &raw mut *self.overlapped,
                None,
            )
        };
        self.pending = ok != 0;
        if self.pending {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }

    /// Harvests every completed read: a completion hands over the events that arrived while the read
    /// was outstanding, and the read started after it completes at once when more were buffered
    /// meanwhile, so the loop ends when a read is still outstanding.
    fn drain(&mut self, out: &mut Reported) {
        loop {
            let mut bytes = 0u32;
            // SAFETY: the read was started on this handle with this `OVERLAPPED`, which is still
            // alive; with `bwait` false the call returns at once.
            let done = unsafe {
                GetOverlappedResult(self.handle, &raw const *self.overlapped, &raw mut bytes, 0)
            };
            if done == 0 {
                // SAFETY: `GetLastError` reads the calling thread's last error.
                match unsafe { GetLastError() } {
                    ERROR_IO_INCOMPLETE => return,
                    ERROR_NOTIFY_ENUM_DIR => out.gap(Gap::Overflow),
                    _ => {
                        self.pending = false;
                        return out.gap(Gap::Error);
                    }
                }
            } else if bytes == 0 {
                // The buffer overflowed: its contents were discarded.
                out.gap(Gap::Overflow);
            } else {
                let words = usize::try_from(bytes.div_ceil(4)).unwrap_or(usize::MAX);
                parse(
                    self.buffer.get(..words).unwrap_or(&self.buffer),
                    self.place,
                    out,
                );
            }
            self.pending = false;
            if self.issue().is_err() {
                return out.gap(Gap::Error);
            }
        }
    }
}

impl Drop for Watched {
    fn drop(&mut self) {
        if self.pending {
            let mut bytes = 0u32;
            // SAFETY: the read was started on this handle with this `OVERLAPPED`. The wait returns
            // once the cancelled read has completed, after which the kernel no longer writes to the
            // buffer or the `OVERLAPPED`, which are freed after this.
            unsafe {
                CancelIoEx(self.handle, &raw const *self.overlapped);
                GetOverlappedResult(self.handle, &raw const *self.overlapped, &raw mut bytes, 1);
            }
        }
        // SAFETY: `handle` is open and owned by this value; it is closed once.
        unsafe { CloseHandle(self.handle) };
    }
}

/// Reads the `FILE_NOTIFY_INFORMATION` chain in `words`: per entry the offset of the next, the
/// action, the length of the name in bytes, and the UTF-16 name. Every action names a file that may
/// have changed, so the action itself is not read.
fn parse(words: &[u32], place: Place, out: &mut Reported) {
    let mut at = 0usize;
    while let (Some(&next), Some(&bytes)) = (words.get(at), words.get(at + 2)) {
        let units = usize::try_from(bytes / 2).unwrap_or(0);
        let name: Vec<u16> = (0..units)
            .filter_map(|i| {
                let word = *words.get(at + 3 + i / 2)?;
                let half = if i % 2 == 0 { word } else { word >> 16 };
                u16::try_from(half & 0xFFFF).ok()
            })
            .collect();
        let name = String::from_utf16_lossy(&name);
        // No row carries this branch: forcing it needs NTFS to generate a short name for a record file.
        // An 8.3 short name (`N_0000~1.JSO`) names a file that may be a record: its events cannot
        // be told apart by name, so it is a gap, not a drop.
        if name.contains('~') && RecordKind::id_of_file(&name).is_none() {
            out.gap(Gap::Overflow);
        } else {
            out.entry(place, &name, place == Place::Root);
        }
        if next == 0 {
            break;
        }
        at += usize::try_from(next / 4).unwrap_or(usize::MAX - at);
    }
}

pub(super) struct Backend {
    watched: Vec<Watched>,
}

impl Backend {
    pub(super) fn open(root: &Path) -> io::Result<Self> {
        Self::open_with(root, BUFFER_BYTES)
    }

    /// Arms the root and each record directory that exists, with a read buffer of `buffer_bytes`. A
    /// record directory that does not exist yet is watched when the root reports it.
    pub(super) fn open_with(root: &Path, buffer_bytes: usize) -> io::Result<Self> {
        let mut watched = Vec::with_capacity(Place::ALL.len());
        for place in Place::ALL {
            match Watched::open(root, place, buffer_bytes) {
                Ok(w) => watched.push(w),
                Err(e) if e.kind() == io::ErrorKind::NotFound && place != Place::Root => {}
                Err(e) => return Err(e),
            }
        }
        Ok(Self { watched })
    }

    /// Moves what each outstanding read has completed into `out`.
    pub(super) fn drain(&mut self, out: &mut Reported) {
        for w in &mut self.watched {
            if w.pending {
                w.drain(out);
            } else if w.issue().is_err() {
                out.gap(Gap::Error);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Opens `dir` with share mode 0: the open succeeds only when no other handle to it is open.
    fn open_exclusively(dir: &Path) -> io::Result<()> {
        let wide: Vec<u16> = dir.as_os_str().encode_wide().chain(iter::once(0)).collect();
        // SAFETY: `wide` is NUL-terminated and outlives the call; the security attributes and the
        // template handle are null, which the call accepts.
        let handle = unsafe {
            CreateFileW(
                wide.as_ptr(),
                FILE_LIST_DIRECTORY,
                0,
                ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS,
                ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `handle` was just opened here and is closed once.
        unsafe { CloseHandle(handle) };
        Ok(())
    }

    /// Dropping the backend cancels each outstanding read, waits for it and closes the handle: once
    /// it is dropped each watched directory opens with share mode 0, which a leaked handle refuses.
    /// Checks the two handles themselves, so no other test thread can move it. Seen red with the
    /// handle of `nodes/` leaked.
    #[test]
    fn a_dropped_backend_closes_its_handles() {
        let _turn = crate::watch::SERIAL
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let dir = tempfile::tempdir().unwrap();
        let nodes = dir.path().join("nodes");
        std::fs::create_dir(&nodes).unwrap();
        let backend = Backend::open(dir.path()).unwrap();
        for watched in [dir.path(), nodes.as_path()] {
            assert!(
                open_exclusively(watched).is_err(),
                "{watched:?} is not watched"
            );
        }
        drop(backend);
        for watched in [dir.path(), nodes.as_path()] {
            open_exclusively(watched)
                .unwrap_or_else(|e| panic!("a handle of {watched:?} outlived its backend: {e}"));
        }
    }

    /// A buffer too small for the events the kernel holds raises the overflow gap, by the zero-length
    /// completion or `ERROR_NOTIFY_ENUM_DIR`; the read of the setting then runs the node check.
    #[test]
    fn a_buffer_that_overflows_raises_the_overflow_gap() {
        let _turn = crate::watch::SERIAL
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let dir = tempfile::tempdir().unwrap();
        let nodes = dir.path().join("nodes");
        std::fs::create_dir(&nodes).unwrap();
        let mut backend = Backend::open_with(dir.path(), 1024).unwrap();
        for i in 0..300 {
            std::fs::write(nodes.join(format!("n_{i:024}.json")), b"{}").unwrap();
        }
        let mut out = Reported::default();
        backend.drain(&mut out);
        assert_ne!(
            out.gaps & Gap::Overflow.bit(),
            0,
            "no overflow was reported: {out:?}"
        );
    }
}
