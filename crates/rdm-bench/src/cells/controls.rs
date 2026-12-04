//! The controls (R01, Protocol and cohort): cells that tie the instruments to the truth.
//!
//! All three are the warm read of [`read`] under another name, so a control is one row of the
//! table and shares the warm read's `Action`, not a copy of it:
//!
//! - `control_planted_stat`: a delay of [`PLANTED_STAT_US`] planted on every `stat` through
//!   `CountingFs::with_stat_delay`. It must appear as +50 µs times the files in the stat stage,
//!   within 5% (the positive control).
//! - `control_closure`: the profile-on warm read whose exclusive stage times must sum to the wall
//!   time within 5%.
//! - `control_overhead`: the same cell as a warm read, run on both builds: the profiler off against
//!   on must differ by 3% or less in wall time (the negative control).

use super::{Calls, Shape, read};

/// The delay planted on every `stat` of `control_planted_stat`, in µs.
pub(super) const PLANTED_STAT_US: u32 = 50;

/// A control makes the calls of a warm read: the planted delay changes how long they take, not
/// how many there are.
pub(super) fn calls(shape: &Shape) -> Calls {
    read::warm_calls(shape)
}
