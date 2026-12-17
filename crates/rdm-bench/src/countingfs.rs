//! `CountingFs` lives in `rdm_engine::fs::counting` (behind `delivery`, which this crate enables), so
//! that the engine's tests and the bench count with one type. Re-exported here so no path changes.

pub use rdm_engine::fs::counting::*;
