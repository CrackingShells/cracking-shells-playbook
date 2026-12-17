//! The controls (R01, Protocol and cohort): cells that tie the instruments to the truth.
//!
//! Both are the warm read of [`read`] under another name, so a control is one row of the
//! table and shares the warm read's `read`, not a copy of it:
//!
//! - `control_closure`: the profile-on warm read whose exclusive stage times must sum to the wall
//!   time within 5%.
//! - `control_overhead`: the warm read looped [`READS`] times inside one iteration and reported per
//!   read, run on both builds: the profiler off against on must differ by 3% or less (the negative
//!   control). One warm read is about 41 ns, one tick of a Mac timer (about 41.7 ns), so a sample
//!   of one read quantises to 0 or to a tick and its ratio is noise; a sample of [`READS`] spans
//!   thousands of ticks, and [`refuse_short`] refuses one that does not.

use std::hint::black_box;
use std::io;
use std::time::{Duration, Instant};

use super::{
    Action, Calls, PathDef, Reported, Shape, State, no_step, read, store_error, wrong_state,
};

/// Warm reads in one sample of `control_overhead`: about 0.4 ms on the slowest timer, so over
/// [`MIN_TICKS`] ticks of it.
const READS: u64 = 10_000;

/// Fewest timer ticks a sample must span for its per-read time to be a measurement.
const MIN_TICKS: u32 = 1_000;

/// The warm read, [`READS`] times per iteration, reported per read.
pub(super) const OVERHEAD: Action = Action {
    prepare: read::prepare_warm,
    arm: no_step,
    probe: read::warm_read,
    iterate: overhead,
};

fn overhead(_: &PathDef, state: &mut State) -> io::Result<()> {
    let State::Warm(warm) = state else {
        return Err(wrong_state("control overhead"));
    };
    let started = Instant::now();
    for _ in 0..READS {
        black_box(warm.handle.read().map_err(store_error)?);
    }
    let batch = started.elapsed();
    refuse_short(batch, clock_tick())?;
    // CAST: u128 -> f64 and u64 -> f64; the loop is under 104 days and READS is far below 2^53.
    let ns = batch.as_nanos() as f64 / READS as f64;
    warm.reported = Some(Reported { ns, lookups: READS });
    Ok(())
}

/// The smallest step the timer makes: the least non-zero gap between two readings, over a few tries.
fn clock_tick() -> Duration {
    (0..64)
        .map(|_| {
            let first = Instant::now();
            loop {
                let gap = first.elapsed();
                if !gap.is_zero() {
                    break gap;
                }
            }
        })
        .min()
        .unwrap_or(Duration::ZERO)
}

/// A sample shorter than [`MIN_TICKS`] ticks has no resolution to divide by: an error, not a number.
fn refuse_short(batch: Duration, tick: Duration) -> io::Result<()> {
    if batch >= tick * MIN_TICKS {
        return Ok(());
    }
    Err(io::Error::other(format!(
        "control_overhead: a sample of {batch:?} spans fewer than {MIN_TICKS} ticks of the {tick:?} timer"
    )))
}

/// A control makes the calls of a warm read.
pub(super) fn calls(shape: &Shape) -> Calls {
    read::warm_calls(shape)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sample_under_the_resolution_floor_is_refused() {
        // One warm read of 41 ns on a 41.7 ns timer: the sample that used to quantise to 0.
        let tick = Duration::from_nanos(42);
        assert!(refuse_short(Duration::from_nanos(41), tick).is_err());
        assert!(refuse_short(tick * (MIN_TICKS - 1), tick).is_err());
        assert!(refuse_short(tick * MIN_TICKS, tick).is_ok());
    }

    #[test]
    fn a_batch_of_warm_reads_clears_the_floor() {
        // The warm read of the 1.6k master is about 41 ns; READS of them must span the floor.
        let tick = Duration::from_nanos(42);
        assert!(
            refuse_short(
                Duration::from_nanos(41) * u32::try_from(READS).unwrap_or(u32::MAX),
                tick
            )
            .is_ok()
        );
    }
}
