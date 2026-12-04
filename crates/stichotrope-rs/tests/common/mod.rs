//! Helpers shared by the guards. The profiler is process-wide, so the tests of one binary take turns.

use std::sync::{Mutex, MutexGuard, PoisonError};

use stichotrope::{ProfileBlock, ProfilerResults, TRACKS};

static SERIAL: Mutex<()> = Mutex::new(());

/// Holds the turn of one test; on drop, switches every track back on.
pub struct Turn {
    _lock: MutexGuard<'static, ()>,
}

impl Drop for Turn {
    fn drop(&mut self) {
        enable_all();
    }
}

fn enable_all() {
    for track in 0..TRACKS {
        // CAST: usize -> u8, `TRACKS` is asserted to fit a `u8` in the crate.
        stichotrope::set_track_enabled(track as u8, true);
    }
}

/// Wait for the turn, switch every track on and zero what earlier tests left behind.
pub fn fresh() -> Turn {
    let lock = SERIAL.lock().unwrap_or_else(PoisonError::into_inner);
    enable_all();
    let _ = stichotrope::take();
    Turn { _lock: lock }
}

/// The first block called `name`, with a message that says what is missing.
pub fn block<'a>(results: &'a ProfilerResults, name: &str) -> &'a ProfileBlock {
    results
        .blocks
        .iter()
        .find(|b| b.name == name)
        .unwrap_or_else(|| panic!("no block named {name:?} in {:?}", names(results)))
}

fn names(results: &ProfilerResults) -> Vec<&'static str> {
    results.blocks.iter().map(|b| b.name).collect()
}

/// Ten copies of the tokens it is given. Every copy of a `block!` is a site of its own, so nesting
/// this makes as many distinct sites as a test needs.
#[macro_export]
macro_rules! repeat10 {
    ($($body:tt)*) => {
        $($body)* $($body)* $($body)* $($body)* $($body)*
        $($body)* $($body)* $($body)* $($body)* $($body)*
    };
}
