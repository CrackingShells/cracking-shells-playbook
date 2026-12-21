//! The visit counter: how many elements one operation walked, so a test can tell an operation that
//! costs what it touches from one that scans the campaign.
//!
//! With the `test-support` feature on, [`visit`] adds one to a thread-local count of its
//! [`VisitKind`] and [`take`] hands the counts over and clears them. With it off, [`visit`] is an
//! empty inline function, so a call site costs nothing in the product build and `take` does not
//! exist (G1 checks that the product `rdm-engine` links `rdm-schema` without the feature).
//!
//! This file holds no call site. A loop that cannot visit element by element (a memmove, a clone) counts
//! its length with [`visit_n`]. A site belongs to the code that owns the loop: the accessors of
//! [`Campaign`](crate::campaign::Campaign) that yield elements, and the loops of the engine over
//! the maps of its state.

/// What was walked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum VisitKind {
    /// An element yielded by an iteration accessor of a `Campaign`.
    Campaign,
    /// An element of an engine loop over a map of its `State`.
    State,
    /// An element moved by an insert into or a remove from a sorted `Vec` (a memmove): the cost
    /// of the tables, apart from the walks, which are what an operation reads.
    Shift,
}

/// The elements walked since the last [`take`], by kind.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Visits {
    pub campaign: u64,
    pub state: u64,
    pub shift: u64,
}

impl Visits {
    /// Every kind added together.
    #[must_use]
    pub fn total(&self) -> u64 {
        self.campaign + self.state + self.shift
    }
}

#[cfg(feature = "test-support")]
thread_local! {
    static COUNTS: std::cell::Cell<Visits> = const { std::cell::Cell::new(Visits { campaign: 0, state: 0, shift: 0 }) };
}

/// Counts one element walked, on this thread.
#[inline]
pub fn visit(kind: VisitKind) {
    visit_n(kind, 1);
}

/// Counts `n` elements walked or shifted at once, on this thread: the memmove of a sorted `Vec`
/// insert, a clone of a whole map, a scan that is one call and many elements.
#[cfg(feature = "test-support")]
pub fn visit_n(kind: VisitKind, n: usize) {
    let n = u64::try_from(n).unwrap_or(u64::MAX);
    COUNTS.with(|counts| {
        let mut now = counts.get();
        match kind {
            VisitKind::Campaign => now.campaign += n,
            VisitKind::State => now.state += n,
            VisitKind::Shift => now.shift += n,
        }
        counts.set(now);
    });
}

/// Counts nothing: the product build has no counter.
#[cfg(not(feature = "test-support"))]
#[inline(always)]
pub fn visit_n(kind: VisitKind, n: usize) {
    let _ = (kind, n);
}

/// The counts of this thread since the last call, which clear them.
#[cfg(feature = "test-support")]
#[must_use]
pub fn take() -> Visits {
    COUNTS.with(std::cell::Cell::take)
}

#[cfg(all(test, feature = "test-support"))]
mod tests {
    use super::{VisitKind, Visits, take, visit, visit_n};

    #[test]
    fn a_visit_is_counted_by_kind_and_take_clears_it() {
        let _ = take();
        visit(VisitKind::Campaign);
        visit(VisitKind::Campaign);
        visit(VisitKind::State);
        assert_eq!(
            take(),
            Visits {
                campaign: 2,
                state: 1,
                shift: 0
            }
        );
        assert_eq!(take(), Visits::default(), "take clears the counts");
    }

    #[test]
    fn visit_n_counts_n_at_once() {
        let _ = take();
        visit_n(VisitKind::State, 40);
        visit_n(VisitKind::Campaign, 0);
        visit(VisitKind::State);
        assert_eq!(
            take(),
            Visits {
                campaign: 0,
                state: 41,
                shift: 0
            }
        );
    }

    #[test]
    fn the_counts_are_per_thread() {
        let _ = take();
        std::thread::spawn(|| visit(VisitKind::State))
            .join()
            .unwrap();
        assert_eq!(
            take().total(),
            0,
            "another thread's visit is not this thread's"
        );
    }
}
