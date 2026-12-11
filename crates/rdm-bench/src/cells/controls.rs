//! The controls (R01, Protocol and cohort): cells that tie the instruments to the truth.
//!
//! Both are the warm read of [`read`] under another name, so a control is one row of the
//! table and shares the warm read's `Action`, not a copy of it:
//!
//! - `control_closure`: the profile-on warm read whose exclusive stage times must sum to the wall
//!   time within 5%.
//! - `control_overhead`: the same cell as a warm read, run on both builds: the profiler off against
//!   on must differ by 3% or less in wall time (the negative control).

use super::{Calls, Shape, read};

/// A control makes the calls of a warm read.
pub(super) fn calls(shape: &Shape) -> Calls {
    read::warm_calls(shape)
}
