//! The site registry: which call site owns which slot, for the life of the process.
//!
//! Each `block!` expansion owns a `static` [`Site`]. The first time it opens, the site takes the next
//! free slot from a global counter, and the slot is recorded here. Nothing ever clears this: `take()`
//! and `reset()` zero the accumulators only, so a site first seen later can never get a slot that a
//! live site still writes to (R01 bug (e)). The hot path reads one atomic and never hashes, locks
//! or allocates.

use std::sync::atomic::{AtomicU16, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

use crate::{BLOCKS, TRACKS};

/// How many slots a thread's accumulator has: one per site, then one overflow slot per track, so the
/// sites past [`BLOCKS`] stay on their own track and the track totals still add up.
pub(crate) const SLOTS: usize = BLOCKS + TRACKS;

/// The name the results give to an overflow slot.
pub(crate) const OVERFLOW_NAME: &str = "<overflow>";

/// A site that has not registered yet.
const UNSET: u16 = u16::MAX;
/// A site that one thread is registering right now.
const CLAIMING: u16 = u16::MAX - 1;

// CAST: u16 -> usize, widening in a const context where `From` is not available.
const _: () = assert!(SLOTS < CLAIMING as usize);
// CAST: usize -> u16, `BLOCKS` is below `SLOTS`, which the assert above proves is below `u16::MAX`.
const BLOCKS_U16: u16 = BLOCKS as u16;

/// The slots handed out so far. Only a thread that won the claim on a site advances it.
static NEXT: AtomicUsize = AtomicUsize::new(0);

/// What the results need to know about each registered site, by slot.
static REGISTRY: Mutex<[Option<Entry>; BLOCKS]> = Mutex::new([None; BLOCKS]);

/// One registered site, as the results describe it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Entry {
    /// The track the site opens its block on.
    pub(crate) track: u8,
    /// The site's block name.
    pub(crate) name: &'static str,
    /// The site's `file!()`.
    pub(crate) file: &'static str,
    /// The site's `line!()`.
    pub(crate) line: u32,
}

/// The static a `block!` or `function!` expansion owns: what the site is, and the slot it was given.
#[doc(hidden)]
#[derive(Debug)]
pub struct Site {
    track: u8,
    name: fn() -> &'static str,
    file: &'static str,
    line: u32,
    /// `UNSET`, then `CLAIMING`, then the slot, which never changes again.
    index: AtomicU16,
}

impl Site {
    /// A site on `track`. `name` is called once, at registration. The macros call this in a `static`,
    /// so a `track` of [`TRACKS`] or more fails to compile.
    #[doc(hidden)]
    #[must_use]
    pub const fn new(track: u8, name: fn() -> &'static str, file: &'static str, line: u32) -> Self {
        // CAST: u8 -> usize, widening in a const context where `From` is not available.
        assert!(
            (track as usize) < TRACKS,
            "a track index must be below TRACKS"
        );
        Self {
            track,
            name,
            file,
            line,
            index: AtomicU16::new(UNSET),
        }
    }

    /// The track the site opens its block on.
    #[inline]
    pub(crate) const fn track(&self) -> u8 {
        self.track
    }

    /// The site's slot, registering the site on its first call. The `Acquire` load pairs with the
    /// `Release` store in [`register`], so a thread that sees the slot also sees its entry.
    #[inline]
    pub(crate) fn slot(&'static self) -> u16 {
        let index = self.index.load(Ordering::Acquire);
        if usize::from(index) < SLOTS {
            index
        } else {
            register(self)
        }
    }
}

/// Give `site` its slot. Exactly one thread wins the compare-exchange from `UNSET` to `CLAIMING` and
/// registers; every other thread waits for the slot it publishes and uses it.
#[cold]
#[inline(never)]
fn register(site: &'static Site) -> u16 {
    // The wall clock of `take()` starts at the first use of the profiler, whichever call that is.
    let _ = crate::epoch();
    // The one call that runs code the macro's user wrote (a `block!` name is any constant expression, and
    // `function!` computes its name), so it runs before the claim: if it panics, the site is still
    // `UNSET` and the next use tries again, instead of waiting for ever on a claim nobody publishes.
    let name = (site.name)();
    let won = site
        .index
        .compare_exchange(UNSET, CLAIMING, Ordering::AcqRel, Ordering::Acquire)
        .is_ok();
    if won {
        // Nothing from here to the `store` can panic or block for long: an atomic add, one lock of
        // a mutex that no code path holds across anything but a copy, and a bounds-checked write.
        // A poisoned mutex is taken over, never unwrapped. So the losers' wait below ends.
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let own = u16::try_from(n).ok().filter(|_| n < BLOCKS);
        let slot = match own {
            Some(slot) => {
                let entry = Entry {
                    track: site.track,
                    name,
                    file: site.file,
                    line: site.line,
                };
                let mut registry = REGISTRY.lock().unwrap_or_else(PoisonError::into_inner);
                if let Some(cell) = registry.get_mut(n) {
                    *cell = Some(entry);
                }
                slot
            }
            None => BLOCKS_U16 + u16::from(site.track),
        };
        site.index.store(slot, Ordering::Release);
        return slot;
    }
    loop {
        let index = site.index.load(Ordering::Acquire);
        if usize::from(index) < SLOTS {
            return index;
        }
        std::thread::yield_now();
    }
}

/// A copy of the registry, so `take()` reads it once and holds no lock while it builds the results.
pub(crate) fn snapshot() -> Vec<Option<Entry>> {
    REGISTRY
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .to_vec()
}

/// What the results call the block in `slot`: its site, or the overflow slot of its track.
pub(crate) fn describe(snapshot: &[Option<Entry>], slot: usize) -> Option<Entry> {
    if slot < BLOCKS {
        return snapshot.get(slot).copied().flatten();
    }
    Some(Entry {
        track: u8::try_from(slot - BLOCKS).ok()?,
        name: OVERFLOW_NAME,
        file: "",
        line: 0,
    })
}
