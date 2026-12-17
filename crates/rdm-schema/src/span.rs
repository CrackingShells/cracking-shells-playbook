//! The span wrapper over `stichotrope-rs`, and the three tracks the spans use. `rdm-engine` re-exports
//! the tracks and [`NoSpan`], so one definition serves both crates; each crate has its own
//! [`span!`](crate::span!), because a macro expands through its own crate's `$crate`.
//!
//! With the `profile` feature on, [`span!`](crate::span!) expands to `stichotrope::block!`. With it
//! off it yields nothing, or a zero-sized [`NoSpan`] whose [`NoSpan::add_bytes`] is empty, so a call
//! site compiles unchanged and the optional dependency is absent from the default build.
//!
//! The macro is exported (hidden from the docs) rather than crate-private: an unused private macro
//! warns until the first span site exists. Off by default: the product build of `rdm-schema` has no
//! `stichotrope-rs` (G1).

/// Track of the call surface: `CachedCampaign` entry points and `Store::run`.
pub const CALL: u8 = 0;
/// Track of the I/O stages: list, stat, read, fsync, directory sync, lock.
pub const IO: u8 = 1;
/// Track of the compute stages: digest, decode, rev, build, plan, encode, `tree_rev`.
pub const COMPUTE: u8 = 2;

/// The profiler crate under the name `span!` expands through, so a macro use needs no dependency
/// of its own on it.
#[cfg(feature = "profile")]
#[doc(hidden)]
pub use stichotrope as profiler;

/// What `span!(let mut g = ...)` binds when `profile` is off: nothing to close, nothing to count.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoSpan;

impl NoSpan {
    /// Counts nothing.
    #[inline(always)]
    pub fn add_bytes(&mut self, n: usize) {
        let _ = n;
    }
}

/// Time the rest of the enclosing scope as the block `"name"` on a track of [`span`](mod@crate::span).
///
/// Forms: `span!(IO, "name")`, `span!(IO, "name", bytes = n)` and `span!(let mut g = IO, "name")`,
/// which names the guard `g` so `g.add_bytes(n)` can run once a size is known.
#[cfg(feature = "profile")]
#[doc(hidden)]
#[macro_export]
macro_rules! span {
    ($($args:tt)*) => {
        $crate::span::profiler::block!($($args)*);
    };
}

/// See the `profile` build of this macro: here it expands to nothing, or to a [`NoSpan`].
#[cfg(not(feature = "profile"))]
#[doc(hidden)]
#[macro_export]
macro_rules! span {
    (let mut $guard:ident = $track:expr, $name:expr $(,)?) => {
        let mut $guard = $crate::span::NoSpan;
    };
    ($track:expr, $name:expr, bytes = $bytes:expr $(,)?) => {
        // The size is not evaluated when profiling is off; the closure only keeps its names used.
        let _ = || $bytes;
    };
    ($track:expr, $name:expr $(,)?) => {};
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_form_compiles_with_the_feature_on_or_off() {
        let len = 3_usize;
        crate::span!(super::CALL, "plain");
        crate::span!(super::IO, "sized", bytes = len);
        crate::span!(let mut named = super::COMPUTE, "named");
        named.add_bytes(len);
    }

    #[cfg(not(feature = "profile"))]
    #[test]
    fn no_span_is_zero_sized() {
        assert_eq!(std::mem::size_of::<super::NoSpan>(), 0);
    }
}
