//! A fresh process records on every track. Alone in its binary and without the shared fixture, which
//! switches every track on before each test and would hide a wrong default.

use stichotrope::{TRACKS, block};

#[test]
fn every_track_is_enabled_on_a_fresh_process() {
    {
        block!(0, "on_0");
    }
    {
        block!(1, "on_1");
    }
    {
        block!(2, "on_2");
    }
    {
        block!(3, "on_3");
    }
    {
        block!(4, "on_4");
    }
    {
        block!(5, "on_5");
    }
    {
        block!(6, "on_6");
    }
    {
        block!(7, "on_7");
    }
    assert_eq!(TRACKS, 8, "this test lists every track");
    let r = stichotrope::take();
    let recorded: Vec<u8> = r.tracks.iter().map(|t| t.track).collect();
    assert_eq!(
        recorded,
        [0, 1, 2, 3, 4, 5, 6, 7],
        "a track left off by default records nothing"
    );
}
