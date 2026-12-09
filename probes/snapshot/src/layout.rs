//! The snapshot file: pages, the header with two root slots, the static index, the page table.
//!
//! Page 0 is the header. Pages `1..=index_pages` hold the sorted index (static: a node joining or
//! leaving is not built). Then one page table (logical page -> physical page and stamp) and the
//! heap pages that hold the node bundles. A heap or table page is never overwritten while a reader
//! may hold it: the writer copies it to a free page with a new stamp and publishes a new root.

use std::fs::File;
use std::sync::atomic::{AtomicU64, Ordering};

use memmap2::{MmapOptions, MmapRaw};

/// Page unit on every OS: a multiple of 4 KiB, 16 KiB and the 64 KiB Windows allocation granularity.
pub const PAGE: usize = 1 << 16;
/// Bytes at the start of a heap or table page: the stamp, then reserved.
pub const PAGE_HDR: usize = 16;
pub const KEY_LEN: usize = 32;
/// An index entry: key, logical page, offset in the page, bundle length, padding.
pub const ENTRY: usize = 48;
/// A bundle header: key, then four u32 lengths (node, rev, extra, total).
pub const BUNDLE_HDR: usize = 48;
pub const MAGIC: u64 = 0x31_50_41_4e_53_4d_44_52; // "RDMSNAP1"

pub const H_MAGIC: usize = 0;
pub const H_FILE_PAGES: usize = 16;
pub const H_INDEX_N: usize = 24;
pub const H_LOGICAL_N: usize = 32;
/// Two root slots, each `{generation, table page, table stamp}`.
pub const H_ROOT: [usize; 2] = [64, 128];
/// A table entry is `{physical page, stamp}`.
pub const TABLE_ENTRY: usize = 16;
pub const MAX_LOGICAL: usize = (PAGE - PAGE_HDR) / TABLE_ENTRY;

/// A mapped snapshot file. Loads and stores of the shared words go through [`Snap::word`].
pub struct Snap {
    map: MmapRaw,
}

impl Snap {
    /// Maps the whole file read-write (the writer).
    ///
    /// # Errors
    /// The file cannot be mapped.
    pub fn rw(file: &File) -> std::io::Result<Self> {
        Ok(Self {
            map: MmapOptions::new().map_raw(file)?,
        })
    }

    /// Maps the whole file read-only (a reader).
    ///
    /// # Errors
    /// The file cannot be mapped.
    pub fn ro(file: &File) -> std::io::Result<Self> {
        Ok(Self {
            map: MmapOptions::new().map_raw_read_only(file)?,
        })
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.map.len()
    }

    #[must_use]
    pub fn base(&self) -> *mut u8 {
        self.map.as_mut_ptr()
    }

    /// The 8-byte shared word at byte offset `off`.
    #[must_use]
    pub fn word(&self, off: usize) -> &AtomicU64 {
        assert!(off % 8 == 0 && off + 8 <= self.map.len(), "word out of the map");
        // SAFETY: `off` is 8-aligned and inside the mapping (asserted), the mapping is page
        // aligned so the address is aligned for `AtomicU64`, and every access to a shared word in
        // this file is atomic, so a concurrent writer is not a data race on it.
        unsafe { &*self.map.as_mut_ptr().add(off).cast::<AtomicU64>() }
    }

    /// Pointer to byte `off` of the mapping.
    #[must_use]
    pub fn at(&self, off: usize) -> *mut u8 {
        assert!(off <= self.map.len(), "pointer out of the map");
        // SAFETY: `off` is within the mapping (asserted).
        unsafe { self.map.as_mut_ptr().add(off) }
    }

    pub fn pages(&self) -> usize {
        self.map.len() / PAGE
    }

    /// The stamp of physical page `phys`.
    #[must_use]
    pub fn stamp(&self, phys: usize) -> u64 {
        self.word(phys * PAGE).load(Ordering::Acquire)
    }

    /// The immutable index entry `i`: `(key bytes, logical, offset, len)`.
    #[must_use]
    pub fn entry(&self, i: usize) -> ([u8; KEY_LEN], usize, usize, usize) {
        let p = self.at(PAGE + i * ENTRY);
        let mut key = [0_u8; KEY_LEN];
        // SAFETY: the index is static and inside the mapping for `i < index_n`, which the callers
        // keep; 48 bytes are read from it.
        unsafe {
            std::ptr::copy_nonoverlapping(p, key.as_mut_ptr(), KEY_LEN);
            let n = |o: usize| usize::try_from(p.add(KEY_LEN + o).cast::<u32>().read_unaligned()).unwrap_or(0);
            (key, n(0), n(4), n(8))
        }
    }

    /// Index position of `key` by binary search over the static index.
    #[must_use]
    pub fn find(&self, key: &[u8; KEY_LEN]) -> Option<usize> {
        let n = usize::try_from(self.word(H_INDEX_N).load(Ordering::Relaxed)).ok()?;
        let (mut lo, mut hi) = (0_usize, n);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let p = self.at(PAGE + mid * ENTRY);
            // SAFETY: `mid < n`, so the 32 key bytes are in the static index.
            let k = unsafe { std::slice::from_raw_parts(p, KEY_LEN) };
            match k.cmp(key.as_slice()) {
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
                std::cmp::Ordering::Equal => return Some(mid),
            }
        }
        None
    }
}

/// A fast word-wise checksum of a bundle: the torn-read oracle, independent of the stamps.
#[must_use]
pub fn checksum(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut chunks = bytes.chunks_exact(8);
    for c in &mut chunks {
        let mut w = [0_u8; 8];
        w.copy_from_slice(c);
        h = (h ^ u64::from_le_bytes(w)).wrapping_mul(0x0000_0100_0000_01b3);
        h ^= h >> 29;
    }
    for b in chunks.remainder() {
        h = (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Whether `bundle` is whole: its key is `key` and its trailer is the checksum of the rest.
#[must_use]
pub fn bundle_ok(bundle: &[u8], key: &[u8; KEY_LEN]) -> bool {
    let Some(split) = bundle.len().checked_sub(8) else {
        return false;
    };
    let (body, tail) = bundle.split_at(split);
    let mut t = [0_u8; 8];
    t.copy_from_slice(tail);
    body.get(..KEY_LEN) == Some(key.as_slice()) && checksum(body) == u64::from_le_bytes(t)
}

/// The three parts of a verified bundle: `(node json, rev, extra)`.
#[must_use]
pub fn parts(bundle: &[u8]) -> Option<(&[u8], &[u8], &[u8])> {
    let n = |o: usize| -> Option<usize> {
        let b: [u8; 4] = bundle.get(KEY_LEN + o..KEY_LEN + o + 4)?.try_into().ok()?;
        usize::try_from(u32::from_le_bytes(b)).ok()
    };
    let (nl, rl, el) = (n(0)?, n(4)?, n(8)?);
    let node = bundle.get(BUNDLE_HDR..BUNDLE_HDR + nl)?;
    let rev = bundle.get(BUNDLE_HDR + nl..BUNDLE_HDR + nl + rl)?;
    let extra = bundle.get(BUNDLE_HDR + nl + rl..BUNDLE_HDR + nl + rl + el)?;
    Some((node, rev, extra))
}
