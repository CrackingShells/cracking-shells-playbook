//! The engine's span wrapper over `stichotrope-rs`. The three tracks and [`NoSpan`] are
//! `rdm_schema::span`'s, re-exported, so the two crates cannot drift apart.
//!
//! With the `profile` feature on, [`span!`](crate::span!) expands to `stichotrope::block!`. With it
//! off it yields nothing, or a zero-sized [`NoSpan`] whose [`NoSpan::add_bytes`] is empty, so a call
//! site compiles unchanged and the optional dependency is absent from the default build.
//!
//! The macro is exported (hidden from the docs) rather than crate-private: an unused private macro
//! warns until the first span site exists, and `rdm-bench` names the same tracks.

pub use rdm_schema::span::{CALL, COMPUTE, IO, NoSpan};

/// The profiler crate under the name `span!` expands through, so a macro use needs no dependency
/// of its own on it.
#[cfg(feature = "profile")]
#[doc(hidden)]
pub use stichotrope as profiler;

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
