//! G4: exclusive closure. Under nesting, recursion, children on other tracks and early returns, the
//! exclusive times of a root's tree sum to the root's inclusive time, and a guard held across a
//! sleep records at least the sleep.

mod common;

use std::thread::sleep;
use std::time::Duration;

use common::{block as find, fresh};
use stichotrope::{ProfileBlock, block};

const MS: u64 = 1_000_000;

fn pause(ms: u64) {
    sleep(Duration::from_millis(ms));
}

fn exclusive_sum(blocks: &[ProfileBlock]) -> u64 {
    blocks.iter().map(|b| b.exclusive_ns).sum()
}

#[test]
fn exclusive_closure_nested() {
    let _turn = fresh();
    {
        block!(0, "root");
        pause(2);
        {
            block!(0, "child_a");
            pause(3);
            {
                block!(0, "grandchild");
                pause(1);
            }
        }
        {
            block!(0, "child_b");
            pause(1);
        }
    }
    let r = stichotrope::take();
    let (root, a, g, b) = (
        find(&r, "root"),
        find(&r, "child_a"),
        find(&r, "grandchild"),
        find(&r, "child_b"),
    );
    assert_eq!(
        exclusive_sum(&r.blocks),
        root.inclusive_ns,
        "the exclusive times of the tree must sum to the root's inclusive time"
    );
    assert_eq!(a.exclusive_ns, a.inclusive_ns - g.inclusive_ns);
    assert_eq!(
        root.exclusive_ns,
        root.inclusive_ns - a.inclusive_ns - b.inclusive_ns
    );
    assert_eq!(
        g.exclusive_ns, g.inclusive_ns,
        "a leaf has no children to subtract"
    );
    assert!(
        root.exclusive_ns >= 2 * MS,
        "the root's own sleep is its exclusive time"
    );
    assert_eq!(r.tracks.len(), 1);
    assert_eq!(
        r.tracks[0].exclusive_ns, root.inclusive_ns,
        "a track's time is the sum of exclusive times"
    );
}

fn recurse(depth: u32) {
    block!(0, "rec");
    if depth == 0 {
        pause(2);
    } else {
        recurse(depth - 1);
    }
}

#[test]
fn exclusive_closure_recursion() {
    let _turn = fresh();
    {
        block!(0, "outer");
        recurse(3);
    }
    let r = stichotrope::take();
    let (outer, rec) = (find(&r, "outer"), find(&r, "rec"));
    assert_eq!(rec.hits, 4, "one close per level of recursion");
    assert_eq!(
        exclusive_sum(&r.blocks),
        outer.inclusive_ns,
        "a recursive site must not be counted again in its parents"
    );
    assert_eq!(outer.exclusive_ns + rec.exclusive_ns, outer.inclusive_ns);
    assert!(rec.exclusive_ns >= 2 * MS);
    assert!(
        rec.inclusive_ns > rec.exclusive_ns,
        "inclusive time counts re-entered levels, exclusive time does not"
    );
}

#[test]
fn exclusive_closure_other_track_child() {
    let _turn = fresh();
    {
        block!(0, "parent");
        pause(1);
        {
            block!(1, "io_child");
            pause(3);
            {
                block!(2, "compute_grandchild");
                pause(1);
            }
        }
    }
    let r = stichotrope::take();
    let (parent, child, grand) = (
        find(&r, "parent"),
        find(&r, "io_child"),
        find(&r, "compute_grandchild"),
    );
    assert_eq!(
        parent.exclusive_ns,
        parent.inclusive_ns - child.inclusive_ns
    );
    assert_eq!(child.exclusive_ns, child.inclusive_ns - grand.inclusive_ns);
    let by_track: Vec<u64> = r.tracks.iter().map(|t| t.exclusive_ns).collect();
    assert_eq!(by_track.len(), 3);
    assert_eq!(
        by_track.iter().sum::<u64>(),
        parent.inclusive_ns,
        "the tracks must add up to the root's time, not count a child twice"
    );
}

fn early(leave: bool) -> u32 {
    block!(0, "early");
    if leave {
        return 1;
    }
    pause(1);
    2
}

fn early_question(fail: bool) -> Option<u32> {
    block!(0, "early_question");
    let n = if fail { None } else { Some(1) }?;
    pause(1);
    Some(n)
}

#[test]
fn exclusive_closure_early_return() {
    let _turn = fresh();
    assert_eq!((early(true), early(false)), (1, 2));
    assert_eq!(
        (early_question(true), early_question(false)),
        (None, Some(1))
    );
    let r = stichotrope::take();
    assert_eq!(
        find(&r, "early").hits,
        2,
        "a `return` still closes the block"
    );
    assert_eq!(
        find(&r, "early_question").hits,
        2,
        "a `?` still closes the block"
    );
}

#[test]
fn guard_held_across_sleep_records_sleep() {
    let _turn = fresh();
    {
        block!(0, "sleeper");
        pause(30);
    }
    let r = stichotrope::take();
    let sleeper = find(&r, "sleeper");
    assert!(
        sleeper.inclusive_ns >= 30 * MS,
        "wall time must include the sleep: {sleeper:?}"
    );
    assert!(sleeper.exclusive_ns >= 30 * MS);
    assert!(sleeper.min_ns >= 30 * MS && sleeper.max_ns >= sleeper.min_ns);
}

#[test]
fn bytes_come_from_the_open_and_from_add_bytes() {
    let _turn = fresh();
    {
        block!(0, "sized", bytes = 100);
    }
    {
        block!(let mut named = 0, "named");
        named.add_bytes(40);
        named.add_bytes(2);
    }
    let r = stichotrope::take();
    assert_eq!(find(&r, "sized").bytes, 100);
    assert_eq!(find(&r, "named").bytes, 42);
}

#[test]
fn mb_per_s_uses_inclusive_seconds() {
    let hand_built = ProfileBlock {
        bytes: 2_000_000,
        inclusive_ns: 1_000_000_000,
        exclusive_ns: 400_000_000,
        ..ProfileBlock::default()
    };
    let rate = hand_built.mb_per_s().expect("bytes and time");
    assert!(
        (rate - 2.0).abs() < 1e-9,
        "2 MB over 1 s inclusive is 2 MB/s, got {rate}"
    );

    let _turn = fresh();
    {
        block!(let mut parent = 0, "reader");
        parent.add_bytes(5_000_000);
        {
            block!(1, "inner");
            pause(20);
        }
    }
    let r = stichotrope::take();
    let reader = find(&r, "reader");
    assert!(
        reader.exclusive_ns < reader.inclusive_ns,
        "the child's time is not the parent's own"
    );
    // CAST: u64 -> f64, nanosecond and byte counts of a test are far below 2^53.
    let want = 5_000_000_f64 / 1e6 / (reader.inclusive_ns as f64 / 1e9);
    let got = reader.mb_per_s().expect("bytes and time");
    assert!(
        (got - want).abs() <= want * 1e-9,
        "MB/s must be bytes over inclusive seconds: {got} vs {want}"
    );
}

#[test]
fn non_lifo_drop_never_panics_and_never_goes_negative() {
    let _turn = fresh();
    {
        block!(let mut outer = 0, "outer_first");
        pause(5);
        block!(let mut inner = 0, "inner_second");
        pause(1);
        // The outer guard closes first and leaves a child total (about 6 ms) larger than the inner
        // guard's whole life (about 1 ms): a plain subtraction at the inner close would underflow.
        drop(outer);
        drop(inner);
    }
    let r = stichotrope::take();
    for name in ["outer_first", "inner_second"] {
        let b = find(&r, name);
        assert!(b.exclusive_ns <= b.inclusive_ns, "{name}: {b:?}");
    }
}

#[test]
fn disabled_track_child_stays_in_parent_exclusive() {
    let _turn = fresh();
    stichotrope::set_track_enabled(1, false);
    {
        block!(0, "enabled_parent");
        pause(1);
        {
            block!(1, "disabled_child");
            pause(3);
        }
    }
    let r = stichotrope::take();
    assert!(
        r.blocks.iter().all(|b| b.name != "disabled_child"),
        "a disabled track records nothing"
    );
    let parent = find(&r, "enabled_parent");
    assert_eq!(
        parent.exclusive_ns, parent.inclusive_ns,
        "the child's time is the parent's own"
    );
    assert!(parent.exclusive_ns >= 4 * MS);
    assert_eq!(r.tracks.len(), 1);
}

#[test]
fn track_toggled_after_open_still_records() {
    let _turn = fresh();
    {
        block!(0, "decided_at_open");
        stichotrope::set_track_enabled(0, false);
        pause(1);
    }
    stichotrope::set_track_enabled(0, true);
    let r = stichotrope::take();
    assert_eq!(
        find(&r, "decided_at_open").hits,
        1,
        "the switch is read at open only"
    );
}

#[test]
fn disabled_child_after_an_enabled_child_leaves_the_parents_total() {
    let _turn = fresh();
    stichotrope::set_track_enabled(1, false);
    {
        block!(0, "mixed_parent");
        pause(1);
        {
            block!(0, "enabled_child");
            pause(2);
        }
        {
            block!(1, "disabled_child_after");
            pause(1);
        }
    }
    let r = stichotrope::take();
    let (parent, child) = (find(&r, "mixed_parent"), find(&r, "enabled_child"));
    assert!(r.blocks.iter().all(|b| b.name != "disabled_child_after"));
    assert_eq!(
        parent.exclusive_ns,
        parent.inclusive_ns - child.inclusive_ns,
        "a disabled guard must not reset the child total the enabled child just added"
    );
}

#[test]
fn mb_per_s_is_none_without_bytes_or_without_time() {
    let no_bytes = ProfileBlock {
        inclusive_ns: 1_000_000_000,
        ..ProfileBlock::default()
    };
    let no_time = ProfileBlock {
        bytes: 5,
        ..ProfileBlock::default()
    };
    assert_eq!(no_bytes.mb_per_s(), None, "no bytes, no rate");
    assert_eq!(no_time.mb_per_s(), None, "no time, no rate (not infinity)");
}

fn outer_with_child(child_ms: u64) {
    block!(0, "outer_mm");
    {
        block!(0, "inner_mm");
        pause(child_ms);
    }
}

#[test]
fn min_and_max_are_inclusive_times() {
    let _turn = fresh();
    outer_with_child(1);
    outer_with_child(10);
    let r = stichotrope::take();
    let outer = find(&r, "outer_mm");
    assert_eq!(outer.hits, 2);
    assert!(
        outer.exclusive_ns < outer.inclusive_ns,
        "a non-leaf block, so the two differ"
    );
    assert!(
        outer.min_ns >= MS && outer.max_ns >= 10 * MS,
        "min and max are inclusive: {outer:?}"
    );
    assert_eq!(
        outer.min_ns + outer.max_ns,
        outer.inclusive_ns,
        "with two hits, the total is the minimum plus the maximum"
    );
}
