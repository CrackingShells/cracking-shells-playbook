//! G3, unit part: capacity. Past `BLOCKS` sites, the rest share one overflow slot per track and the
//! results say so. This is its own test binary because the registry is process-wide and these
//! sites use every slot a binary has.

mod common;

use std::sync::OnceLock;

use common::{block as find, fresh};
use stichotrope::{BLOCKS, ProfilerResults, block};

/// 1 103 sites, each hit once. The first `BLOCKS` (on track 0) get a slot. The next is on track 1,
/// so the boundary site is told apart from an overflow of track 0; then two more on track 1, and 76
/// more on track 0.
fn workload() {
    repeat10! {
        repeat10! {
            repeat10! {
                {
                    block!(0, "s");
                }
            }
        }
    }
    repeat10! {
        {
            block!(0, "s");
        }
    }
    repeat10! {
        {
            block!(0, "s");
        }
    }
    {
        block!(0, "s");
    }
    {
        block!(0, "s");
    }
    {
        block!(0, "s");
    }
    {
        block!(0, "s");
    }
    {
        block!(1, "t");
    }
    {
        block!(1, "t");
    }
    {
        block!(1, "t");
    }
    repeat10! {
        {
            block!(0, "late");
        }
    }
    repeat10! {
        {
            block!(0, "late");
        }
    }
    repeat10! {
        {
            block!(0, "late");
        }
    }
    repeat10! {
        {
            block!(0, "late");
        }
    }
    repeat10! {
        {
            block!(0, "late");
        }
    }
    repeat10! {
        {
            block!(0, "late");
        }
    }
    repeat10! {
        {
            block!(0, "late");
        }
    }
    {
        block!(0, "late");
    }
    {
        block!(0, "late");
    }
    {
        block!(0, "late");
    }
    {
        block!(0, "late");
    }
    {
        block!(0, "late");
    }
    {
        block!(0, "late");
    }
}

fn results() -> &'static ProfilerResults {
    static RESULTS: OnceLock<ProfilerResults> = OnceLock::new();
    RESULTS.get_or_init(|| {
        let _turn = fresh();
        workload();
        stichotrope::take()
    })
}

#[test]
fn distinct_sites_never_share_a_slot() {
    let sites: Vec<_> = results().blocks.iter().filter(|b| b.name == "s").collect();
    assert_eq!(
        sites.len(),
        BLOCKS,
        "the first BLOCKS sites each own a slot"
    );
    assert!(
        sites.iter().all(|b| b.hits == 1),
        "a slot shared by two sites would show two hits: {:?}",
        sites.iter().filter(|b| b.hits != 1).count()
    );
}

#[test]
fn overflow_slot_is_reported() {
    let r = results();
    let overflow: Vec<_> = r.blocks.iter().filter(|b| b.name == "<overflow>").collect();
    assert_eq!(
        overflow
            .iter()
            .map(|b| (b.track, b.hits))
            .collect::<Vec<_>>(),
        [(0, 76), (1, 3)],
        "one overflow block per track, with the hits of the sites that did not fit"
    );
    assert_eq!(find(r, "<overflow>").track, 0);
    assert!(overflow.iter().all(|b| b.file.is_empty() && b.line == 0));
    for track in &r.tracks {
        let own = r.blocks.iter().filter(|b| b.track == track.track);
        assert_eq!(
            track.exclusive_ns,
            own.clone().map(|b| b.exclusive_ns).sum::<u64>(),
            "track {} must add up with its overflow block included",
            track.track
        );
        assert_eq!(track.hits, own.map(|b| b.hits).sum::<u64>());
    }
}
