//! G3, unit part: attribution. A site keeps one slot for the life of the process, no two sites share
//! one, `take()` never gives a slot back, and what the results say about a site is what the site wrote.

mod common;

use std::panic::catch_unwind;
use std::sync::{Barrier, mpsc};
use std::thread;
use std::time::Duration;

use common::{block as find, fresh};
use stichotrope::block;

const THREADS: usize = 8;

fn race_over_fresh_sites(gate: &Barrier) {
    // 100 distinct sites; the barrier before each one releases every thread onto it at once.
    repeat10! {
        repeat10! {
            {
                gate.wait();
                block!(0, "race");
            }
        }
    }
}

#[test]
fn same_site_race_registers_once() {
    let _turn = fresh();
    let gate = Barrier::new(THREADS);
    thread::scope(|scope| {
        for _ in 0..THREADS {
            scope.spawn(|| race_over_fresh_sites(&gate));
        }
    });
    let r = stichotrope::take();
    let raced: Vec<_> = r.blocks.iter().filter(|b| b.name == "race").collect();
    assert_eq!(
        raced.len(),
        100,
        "each of the 100 sites must own exactly one slot, however many threads raced to register it"
    );
    assert!(
        raced.iter().all(|b| b.hits == THREADS as u64),
        "every thread's close must land in the site's one slot: {:?}",
        raced.iter().map(|b| b.hits).collect::<Vec<_>>()
    );
}

fn touch_a() {
    block!(0, "survive_a");
}

fn touch_b() {
    block!(0, "survive_b");
}

#[test]
fn registry_survives_take() {
    let _turn = fresh();
    touch_a();
    let first = stichotrope::take();
    assert_eq!(find(&first, "survive_a").hits, 1);
    assert!(first.blocks.iter().all(|b| b.name != "survive_b"));

    // A site first seen after a `take()` must get a slot of its own, not a live one.
    touch_b();
    let second = stichotrope::take();
    assert_eq!(find(&second, "survive_b").hits, 1);

    touch_a();
    touch_b();
    let third = stichotrope::take();
    assert_eq!(
        find(&third, "survive_a").hits,
        1,
        "site a keeps its own slot after b registered"
    );
    assert_eq!(
        find(&third, "survive_b").hits,
        1,
        "site b keeps its own slot"
    );
}

fn x_site() -> u32 {
    let line = line!() + 1;
    block!(1, "wrote_x");
    line
}

fn y_site() -> u32 {
    let line = line!() + 1;
    block!(2, "wrote_y");
    line
}

fn z_site() -> u32 {
    let line = line!() + 1;
    block!(0, "wrote_z");
    line
}

#[test]
fn results_carry_what_the_site_wrote() {
    let _turn = fresh();
    let (lx, ly, lz) = (x_site(), y_site(), z_site());
    let r = stichotrope::take();
    for (name, track, line) in [("wrote_x", 1, lx), ("wrote_y", 2, ly), ("wrote_z", 0, lz)] {
        let b = find(&r, name);
        assert_eq!(
            (b.track, b.line, b.file),
            (track, line, file!()),
            "{name}: {b:?}"
        );
    }
}

#[test]
fn names_are_carried_and_track_names_are_cut_to_32_bytes() {
    let _turn = fresh();
    stichotrope::set_name("run-a");
    stichotrope::set_track_name(1, "io");
    stichotrope::set_track_name(2, &"c".repeat(40));
    x_site();
    y_site();
    let r = stichotrope::take();
    assert_eq!(r.name, "run-a");
    let names: Vec<(u8, &str)> = r
        .tracks
        .iter()
        .map(|t| (t.track, t.name.as_str()))
        .collect();
    assert_eq!(names, [(1, "io"), (2, "c".repeat(32).as_str())]);
}

fn exits() {
    block!(0, "ended_thread");
    thread::sleep(Duration::from_millis(1));
}

#[test]
fn thread_exit_before_take_keeps_data() {
    let _turn = fresh();
    thread::spawn(exits)
        .join()
        .expect("the thread must not panic");
    let r = stichotrope::take();
    assert_eq!(
        find(&r, "ended_thread").hits,
        1,
        "a thread that ended before `take()` must not lose its data"
    );
    assert!(
        stichotrope::take()
            .blocks
            .iter()
            .all(|b| b.name != "ended_thread"),
        "and it is returned once"
    );
}

fn reset_site() {
    block!(0, "reset_site");
}

#[test]
fn reset_discards_data_and_keeps_the_registry() {
    let _turn = fresh();
    reset_site();
    stichotrope::reset();
    assert!(
        stichotrope::take()
            .blocks
            .iter()
            .all(|b| b.name != "reset_site")
    );
    reset_site();
    touch_b();
    let r = stichotrope::take();
    assert_eq!(find(&r, "reset_site").hits, 1);
    assert_eq!(
        find(&r, "survive_b").hits,
        1,
        "a reset never hands a live slot to another site"
    );
}

#[test]
fn wall_ns_restarts_at_take() {
    let _turn = fresh();
    thread::sleep(Duration::from_millis(100));
    let first = stichotrope::take();
    let second = stichotrope::take();
    assert!(
        first.wall_ns >= 100_000_000,
        "the window runs from the last take: {}",
        first.wall_ns
    );
    assert!(
        second.wall_ns < first.wall_ns,
        "the next window starts at the take: {}",
        second.wall_ns
    );
}

fn windowed(bytes: usize, ms: u64) {
    block!(0, "windowed", bytes = bytes);
    thread::sleep(Duration::from_millis(ms));
}

#[test]
fn take_zeroes_every_counter_of_the_window() {
    let _turn = fresh();
    // The same site, three windows of one hit each: long, short, long. A counter that `take()` left
    // behind shows in a later window: the total, the exclusive time and the bytes grow, a stale maximum
    // outlives the short window, and a stale minimum outlives the last long one.
    for (bytes, ms) in [(100_usize, 20_u64), (1, 1), (7, 20)] {
        windowed(bytes, ms);
        let r = stichotrope::take();
        let b = find(&r, "windowed");
        assert_eq!(b.hits, 1);
        assert_eq!(
            b.bytes,
            u64::try_from(bytes).expect("small"),
            "bytes are exactly this window's"
        );
        assert!(b.inclusive_ns >= ms * 1_000_000);
        assert_eq!(
            b.exclusive_ns, b.inclusive_ns,
            "a leaf: exclusive is this window's inclusive"
        );
        assert_eq!(
            (b.min_ns, b.max_ns),
            (b.inclusive_ns, b.inclusive_ns),
            "one hit: the total, the minimum and the maximum are all that hit's time"
        );
    }
}

fn name_that_panics() -> &'static str {
    panic!("a name expression that panics")
}

fn open_site_with_a_panicking_name() {
    block!(0, name_that_panics());
}

#[test]
fn a_site_whose_name_panics_does_not_hang_its_next_use() {
    let _turn = fresh();
    let (done, finished) = mpsc::channel();
    thread::spawn(move || {
        // Both uses panic, on the name. The second must get as far as panicking again: a first use
        // that left the site claimed would make it wait for ever for a slot nobody publishes.
        let first = catch_unwind(open_site_with_a_panicking_name).is_err();
        let second = catch_unwind(open_site_with_a_panicking_name).is_err();
        let _ = done.send((first, second));
    });
    let outcome = finished.recv_timeout(Duration::from_secs(10));
    assert_eq!(
        outcome,
        Ok((true, true)),
        "the second use of the site must return, not hang"
    );
}
