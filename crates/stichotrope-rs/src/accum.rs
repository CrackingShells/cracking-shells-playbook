//! The per-thread accumulators: where a closing guard adds its time, and how `take()` collects it.
//!
//! Each thread owns one [`Accum`], an array of [`SLOTS`] slots of atomic counters, allocated on its
//! first open and shared once with the global list so `take()` can reach it without `unsafe`. The
//! owning thread is the only writer on the hot path, so it adds with a relaxed load and a relaxed
//! store, never a read-modify-write, and no cache line is shared between threads.

use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, PoisonError};

use crate::registry::SLOTS;

/// The counters of one site. Aligned to 64 bytes: 48 bytes of counters would straddle a cache line
/// in half of the slots on 64-byte hardware and a quarter of them on 128-byte hardware, and 64
/// divides both. The 16 spare bytes are the price.
#[repr(align(64))]
#[derive(Debug)]
pub(crate) struct Slot {
    hits: AtomicU64,
    inclusive_ns: AtomicU64,
    exclusive_ns: AtomicU64,
    min_ns: AtomicU64,
    max_ns: AtomicU64,
    bytes: AtomicU64,
}

impl Slot {
    const fn new() -> Self {
        Self {
            hits: AtomicU64::new(0),
            inclusive_ns: AtomicU64::new(0),
            exclusive_ns: AtomicU64::new(0),
            min_ns: AtomicU64::new(u64::MAX),
            max_ns: AtomicU64::new(0),
            bytes: AtomicU64::new(0),
        }
    }

    /// Add one close. Only the owning thread calls this, so a load and a store do not race.
    #[inline]
    fn add(&self, inclusive_ns: u64, exclusive_ns: u64, bytes: u64) {
        bump(&self.hits, 1);
        bump(&self.inclusive_ns, inclusive_ns);
        bump(&self.exclusive_ns, exclusive_ns);
        if inclusive_ns < self.min_ns.load(Relaxed) {
            self.min_ns.store(inclusive_ns, Relaxed);
        }
        if inclusive_ns > self.max_ns.load(Relaxed) {
            self.max_ns.store(inclusive_ns, Relaxed);
        }
        if bytes != 0 {
            bump(&self.bytes, bytes);
        }
    }

    /// Move this slot's counters into `into` and zero them. Nothing to move if it has no hits.
    fn drain_into(&self, into: &mut Totals) {
        let hits = self.hits.swap(0, Relaxed);
        if hits == 0 {
            return;
        }
        into.hits = into.hits.saturating_add(hits);
        into.inclusive_ns = into
            .inclusive_ns
            .saturating_add(self.inclusive_ns.swap(0, Relaxed));
        into.exclusive_ns = into
            .exclusive_ns
            .saturating_add(self.exclusive_ns.swap(0, Relaxed));
        into.min_ns = into.min_ns.min(self.min_ns.swap(u64::MAX, Relaxed));
        into.max_ns = into.max_ns.max(self.max_ns.swap(0, Relaxed));
        into.bytes = into.bytes.saturating_add(self.bytes.swap(0, Relaxed));
    }
}

/// `counter += n`, saturating, for a counter that one thread writes.
#[inline(always)]
fn bump(counter: &AtomicU64, n: u64) {
    counter.store(counter.load(Relaxed).saturating_add(n), Relaxed);
}

/// A slot's counters, merged over threads.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Totals {
    pub(crate) hits: u64,
    pub(crate) inclusive_ns: u64,
    pub(crate) exclusive_ns: u64,
    pub(crate) min_ns: u64,
    pub(crate) max_ns: u64,
    pub(crate) bytes: u64,
}

impl Totals {
    const EMPTY: Self = Self {
        hits: 0,
        inclusive_ns: 0,
        exclusive_ns: 0,
        min_ns: u64::MAX,
        max_ns: 0,
        bytes: 0,
    };
}

/// One thread's slots.
#[derive(Debug)]
pub(crate) struct Accum {
    slots: Box<[Slot]>,
}

impl Accum {
    fn new() -> Self {
        Self {
            slots: (0..SLOTS).map(|_| Slot::new()).collect(),
        }
    }
}

/// Every thread's accumulator that `take()` has not yet seen end. The mutex is taken once per thread,
/// at its first open, and by `take()` and `reset()`; never on the hot path.
static ACCUMS: Mutex<Vec<Arc<Accum>>> = Mutex::new(Vec::new());

/// What a thread keeps: its accumulator, and the child total of the guard open now.
struct Local {
    accum: Arc<Accum>,
    /// Inclusive time of the blocks closed directly inside the guard open now, in ns.
    child_ns: Cell<u64>,
}

thread_local! {
    static LOCAL: Local = {
        let accum = Arc::new(Accum::new());
        ACCUMS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(Arc::clone(&accum));
        Local { accum, child_ns: Cell::new(0) }
    };
}

/// Open a guard on this thread: start counting its children from zero and return what the parent had
/// counted, for the guard to hand back at its close. `None` once the thread's locals are destroyed.
#[inline]
pub(crate) fn open_child() -> Option<u64> {
    LOCAL.try_with(|local| local.child_ns.replace(0)).ok()
}

/// Close a guard on this thread. Its exclusive time is its inclusive time less its children's, and
/// the parent's child total becomes what it had counted before this guard opened plus this guard's
/// inclusive time. Both saturate, so a guard dropped out of order never panics. A no-op once the
/// thread's locals are destroyed.
#[inline]
pub(crate) fn close(slot: u16, inclusive_ns: u64, saved_child_ns: u64, bytes: u64) {
    let _ = LOCAL.try_with(|local| {
        let exclusive_ns = inclusive_ns.saturating_sub(local.child_ns.get());
        local
            .child_ns
            .set(saved_child_ns.saturating_add(inclusive_ns));
        if let Some(slot) = local.accum.slots.get(usize::from(slot)) {
            slot.add(inclusive_ns, exclusive_ns, bytes);
        }
    });
}

/// Merge every thread's slots into one array, by slot, and zero them. An accumulator whose thread has
/// ended (only the list still holds it) is merged one last time and dropped, so nothing is lost. Until
/// that `take()` the ended thread's accumulator (about 66 KB) stays in the list, so a program that
/// starts many threads should call `take()` between waves of them. The contract is that writers
/// have stopped: a thread still closing guards can lose or double a count at the boundary, and
/// nothing worse.
pub(crate) fn drain() -> Vec<Totals> {
    let mut merged = vec![Totals::EMPTY; SLOTS];
    let mut accums = ACCUMS.lock().unwrap_or_else(PoisonError::into_inner);
    accums.retain(|accum| {
        // Read before merging: a thread that has dropped its `Arc` cannot write after this.
        let ended = Arc::strong_count(accum) == 1;
        for (slot, totals) in accum.slots.iter().zip(merged.iter_mut()) {
            slot.drain_into(totals);
        }
        !ended
    });
    merged
}
