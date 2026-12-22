//! What the locks and the rebuild did, for a run to report: how often each role took a lock or was
//! refused, its longest wait and hold, and the rebuild path's events. Built only with the
//! `lock-trace` feature, the way `span.rs` is built with `profile`: without it every call here is
//! an empty inline function and [`Waited`] and [`Held`] are zero-sized, so the product build holds
//! no counter. The product calls it at the acquire and release points of `lock.rs` and in the
//! rebuild path, never inside logic, and never on a read that finds nothing changed.

/// What the rebuild path did, counted per process.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Event {
    /// A reader opened `.rdm/snapshot` again because another file was at the path.
    Reopen,
    /// A rebuild was installed.
    BuildSwapped,
    /// A rebuild was dropped at the swap.
    BuildDropped,
    /// A reader found another process rebuilding.
    BuildBusy,
    /// A write found the change journal unable to say what changed and caught up with the lock
    /// released (R2).
    JournalFallback,
    /// A write used up its catch-ups off the lock and made the next under it.
    JournalRetry,
    /// A write finished under the writer lock with `Entries::build`, for a change nothing named
    /// (the only build left under the lock).
    LockedBuild,
}

#[cfg(not(feature = "lock-trace"))]
pub(crate) use off::{Counts, drained, event};
#[cfg(not(feature = "lock-trace"))]
pub(super) use off::{Held, Waited};
#[cfg(feature = "lock-trace")]
pub(crate) use on::{Counts, drained, event};
#[cfg(feature = "lock-trace")]
pub use on::{Drains, RoleStats, Trace, drains, reset, stats};
#[cfg(feature = "lock-trace")]
pub(super) use on::{Held, Waited};

#[cfg(feature = "lock-trace")]
mod on {
    use super::Event;
    use crate::lock::Role;
    use std::cell::Cell;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, Instant};

    const ROLES: [Role; 4] = [Role::Writer, Role::Patch, Role::Swap, Role::Builder];

    fn index(role: Role) -> usize {
        ROLES.iter().position(|r| *r == role).unwrap_or(0)
    }

    #[derive(Default)]
    struct Counters {
        taken: AtomicU64,
        refused: AtomicU64,
        wait_max_ns: AtomicU64,
        hold_max_ns: AtomicU64,
    }

    static ROLE_COUNTERS: [Counters; 4] = [const {
        Counters {
            taken: AtomicU64::new(0),
            refused: AtomicU64::new(0),
            wait_max_ns: AtomicU64::new(0),
            hold_max_ns: AtomicU64::new(0),
        }
    }; 4];
    static EVENTS: [AtomicU64; 7] = [const { AtomicU64::new(0) }; 7];

    fn ns(d: Duration) -> u64 {
        u64::try_from(d.as_nanos()).unwrap_or(u64::MAX)
    }

    /// The time since an acquisition began.
    pub struct Waited(Instant);

    impl Waited {
        pub fn start() -> Self {
            Self(Instant::now())
        }

        pub fn taken(&self, role: Role) {
            let c = &ROLE_COUNTERS[index(role)];
            c.taken.fetch_add(1, Ordering::Relaxed);
            c.wait_max_ns
                .fetch_max(ns(self.0.elapsed()), Ordering::Relaxed);
        }

        pub fn refused(&self, role: Role) {
            let c = &ROLE_COUNTERS[index(role)];
            c.refused.fetch_add(1, Ordering::Relaxed);
            c.wait_max_ns
                .fetch_max(ns(self.0.elapsed()), Ordering::Relaxed);
        }
    }

    thread_local! {
        /// The writer locks this thread holds, and the drains of a write it made under one and
        /// outside one: per thread, so a guard hears no other test.
        static WRITER_LOCKS: Cell<u32> = const { Cell::new(0) };
        static DRAINS: Cell<Drains> = const { Cell::new(Drains { under_lock: 0, outside_lock: 0 }) };
    }

    /// A lock held, since when and in which role.
    #[derive(Debug)]
    pub struct Held(Role, Instant);

    impl Held {
        pub fn begin(role: Role) -> Self {
            if role == Role::Writer {
                WRITER_LOCKS.set(WRITER_LOCKS.get() + 1);
            }
            Self(role, Instant::now())
        }

        pub fn end(&self) {
            if self.0 == Role::Writer {
                WRITER_LOCKS.set(WRITER_LOCKS.get().saturating_sub(1));
            }
            ROLE_COUNTERS[index(self.0)]
                .hold_max_ns
                .fetch_max(ns(self.1.elapsed()), Ordering::Relaxed);
        }
    }

    /// How many drains of a write this thread made, by whether it held a writer lock at the time.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Drains {
        pub under_lock: u64,
        pub outside_lock: u64,
    }

    /// A write drained its watcher (`Entries::settle_for_write`).
    pub(crate) fn drained() {
        let mut d = DRAINS.get();
        if WRITER_LOCKS.get() > 0 {
            d.under_lock += 1;
        } else {
            d.outside_lock += 1;
        }
        DRAINS.set(d);
    }

    /// The drains of a write this thread has made.
    #[must_use]
    pub fn drains() -> Drains {
        DRAINS.get()
    }

    pub(crate) fn event(e: Event) {
        EVENTS[e as usize].fetch_add(1, Ordering::Relaxed);
    }

    /// What one handle's writes did on the journal path: the process-wide counters above are shared
    /// by every handle and thread of the process, so a guard that reads them is at the mercy of
    /// every other test. Each event is counted here and in the process's total.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Counts {
        pub journal_fallbacks: u64,
        pub journal_retries: u64,
        pub locked_builds: u64,
    }

    impl Counts {
        pub(crate) fn event(&mut self, e: Event) {
            match e {
                Event::JournalFallback => self.journal_fallbacks += 1,
                Event::JournalRetry => self.journal_retries += 1,
                Event::LockedBuild => self.locked_builds += 1,
                _ => {}
            }
            event(e);
        }
    }

    /// What this process did with the locks of one role: how often it took one, how often it was
    /// refused, and its longest wait and hold in ns.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct RoleStats {
        pub role: Role,
        pub taken: u64,
        pub refused: u64,
        pub wait_max_ns: u64,
        pub hold_max_ns: u64,
    }

    /// Everything counted by this process.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Trace {
        pub roles: Vec<RoleStats>,
        pub reopens: u64,
        pub builds_swapped: u64,
        pub builds_dropped: u64,
        pub builds_busy: u64,
        pub journal_fallbacks: u64,
        pub journal_retries: u64,
        pub locked_builds: u64,
    }

    /// Starts the counts again from zero: a run reports its own window, not the process's life.
    pub fn reset() {
        for c in &ROLE_COUNTERS {
            for a in [&c.taken, &c.refused, &c.wait_max_ns, &c.hold_max_ns] {
                a.store(0, Ordering::Relaxed);
            }
        }
        EVENTS.iter().for_each(|a| a.store(0, Ordering::Relaxed));
    }

    #[must_use]
    pub fn stats() -> Trace {
        let get = |e: Event| EVENTS[e as usize].load(Ordering::Relaxed);
        Trace {
            roles: ROLES
                .iter()
                .map(|&role| {
                    let c = &ROLE_COUNTERS[index(role)];
                    RoleStats {
                        role,
                        taken: c.taken.load(Ordering::Relaxed),
                        refused: c.refused.load(Ordering::Relaxed),
                        wait_max_ns: c.wait_max_ns.load(Ordering::Relaxed),
                        hold_max_ns: c.hold_max_ns.load(Ordering::Relaxed),
                    }
                })
                .collect(),
            reopens: get(Event::Reopen),
            builds_swapped: get(Event::BuildSwapped),
            builds_dropped: get(Event::BuildDropped),
            builds_busy: get(Event::BuildBusy),
            journal_fallbacks: get(Event::JournalFallback),
            journal_retries: get(Event::JournalRetry),
            locked_builds: get(Event::LockedBuild),
        }
    }
}

#[cfg(not(feature = "lock-trace"))]
mod off {
    use crate::lock::Role;

    /// Nothing: the build counts no events.
    #[inline(always)]
    pub(crate) fn event(_: super::Event) {}

    /// Nothing: the build counts no drains.
    #[inline(always)]
    pub(crate) fn drained() {}

    /// Nothing: the build counts no events.
    #[derive(Clone, Copy, Debug, Default)]
    pub(crate) struct Counts {}

    impl Counts {
        #[inline(always)]
        pub(crate) fn event(&mut self, _: super::Event) {}
    }

    /// Nothing: the build counts no waits.
    pub struct Waited;

    impl Waited {
        #[inline(always)]
        pub fn start() -> Self {
            Self
        }
        #[inline(always)]
        pub fn taken(&self, _: Role) {}
        #[inline(always)]
        pub fn refused(&self, _: Role) {}
    }

    /// Nothing: the build counts no holds.
    #[derive(Debug)]
    pub struct Held;

    impl Held {
        #[inline(always)]
        pub fn begin(_: Role) -> Self {
            Self
        }
        #[inline(always)]
        pub fn end(&self) {}
    }
}
