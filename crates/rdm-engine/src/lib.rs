//! The rdm store engine: a campaign directory read into the [`rdm_schema`] model and written
//! back through ordered, crash-safe writes (`__design__/rdm/store.md`).
//!
//! The one public handle is [`cache::CachedCampaign`]: it opens a campaign, applies the seven
//! writes under the writer lock, recovers an interrupted one, and its `read` revalidates the
//! decoded files and returns a [`store::Store`], the state a cold open would give.
//!
//! - Records: [`codec`] (the canonical text of a stored record and its read-back through the
//!   [`version`] chain), [`rev`] (revisions), [`order`] (order keys), [`ids`] (minting),
//!   [`links`] (the reverse link index).
//! - Reads and writes: [`store`] (the state and its options), [`cache`] (the entries and the
//!   handle), [`mod@write`] (the write algorithm and recovery).
//! - Primitives under the writes: [`fs`] (the `Fs` trait, `atomic_replace`), [`lock`] (the writer
//!   lock and its holder record) and [`intent`] (the redo record), with `layout`
//!   owning every path under `.rdm/`. Every effect goes through
//!   [`fs::Fs`], so a recording implementation can log them in order.

pub mod cache;
pub(crate) mod clock;
pub mod codec;
pub mod fs;
pub(crate) mod gitstamp;
pub mod ids;
pub mod intent;
pub mod journal;
pub(crate) mod layout;
pub mod lock;
pub mod order;
pub(crate) mod publish;
pub mod rev;
pub mod snapshot;
pub mod span;
#[cfg(all(test, feature = "profile"))]
mod span_sites;
pub mod store;
pub mod version;
pub(crate) mod watch;
#[cfg(feature = "test-support")]
pub use watch::Gap;
pub mod write;

/// PROBE P1 (deleted after the run): what the watcher and the catch-up decided, counted per process.
/// Slots: 0 polls, 1 unsettled, 2 unarmed, 3 overflow, 4 burst, 5 error, 6 directory, 7 names reported,
/// 8 git stamp moved, 9 node check run, 10 verify_all run, 11 rereads run.
#[cfg(feature = "lock-trace")]
pub mod probe_p1 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static C: [AtomicU64; 12] = [const { AtomicU64::new(0) }; 12];
    /// Adds `n` to slot `i`.
    pub fn add(i: usize, n: u64) {
        if let Some(c) = C.get(i) {
            c.fetch_add(n, Ordering::Relaxed);
        }
    }
    /// The slots, zeroed.
    #[must_use]
    pub fn take() -> [u64; 12] {
        let mut out = [0; 12];
        for (o, c) in out.iter_mut().zip(C.iter()) {
            *o = c.swap(0, Ordering::Relaxed);
        }
        out
    }
}
