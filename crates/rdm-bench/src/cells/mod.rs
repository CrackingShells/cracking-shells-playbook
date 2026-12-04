//! The cells: every path of R01 Part 1 as a row of one table behind the [`Cell`] trait.
//! Owner: `bench_cells`, which adds the family modules (`read`, `write`, `concurrency`, `ceilings`,
//! `controls`) and the `PATHS` table next to this trait.

use std::io;
use std::path::Path;
use std::sync::Arc;

use crate::countingfs::{CountingFs, SyscallCounts};

/// One path of the study. A cell is named by its path, and its names are exactly the `path` values
/// of `cells_expected.csv`.
pub trait Cell {
    /// The path's name: a `path` value of `cells_expected.csv`.
    fn name(&self) -> &'static str;

    /// Open the run copy at `campaign` through `fs`, so every call it makes is counted.
    ///
    /// # Errors
    ///
    /// Returns the error of opening or warming the campaign.
    fn prepare(&mut self, campaign: &Path, fs: Arc<CountingFs>) -> io::Result<()>;

    /// Perform the path once and consume its result with `std::hint::black_box`.
    ///
    /// # Errors
    ///
    /// Returns the store's error as an I/O error.
    fn iterate(&mut self) -> io::Result<()>;

    /// The system calls one iteration of this path must make. The runner compares the first
    /// iteration's `snapshot()` with it before any timing counts.
    fn signature(&self) -> SyscallCounts;
}

/// Every cell, one per `path` of `cells_expected.csv`. Empty until `bench_cells` fills the table.
#[must_use]
pub fn registry() -> Vec<Box<dyn Cell>> {
    // TRAIT_OBJECT: the registry holds cells of different families behind one trait, chosen at run
    // time by name.
    Vec::new()
}
