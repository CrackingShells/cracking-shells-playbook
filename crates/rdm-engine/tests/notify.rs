//! Guards of the `Notify` read setting (option B) that only it has. The oracle of `cache.rs` runs
//! the setting by parameter; these rows hold what it cannot see: what a read does when the OS
//! reported nothing, and each way the report may have a gap, which must run A's check.
//!
//! A read through the OS's report makes no listing; A's check lists the three directories. So the
//! listings a read made are what says which of the two ran.

mod common;

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use common::after_delivery;
use common::campaign::*;
use common::hooked::{At, observing};
use rdm_engine::Gap;
use rdm_engine::cache::CachedCampaign;
use rdm_engine::store::{Options, ReadPath};

fn cold(root: &Path) -> CachedCampaign {
    CachedCampaign::open(root, &name("demo"), Options::default()).expect("a cold open of the files")
}

/// A `Notify` handle on `root` that counts the listings and the reads of history files it makes.
fn counted(root: &Path) -> (CachedCampaign, Arc<AtomicUsize>, Arc<AtomicUsize>) {
    let (lists, history) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let (l, h) = (Arc::clone(&lists), Arc::clone(&history));
    let fs = observing(move |at, p| match at {
        At::List => {
            l.fetch_add(1, Ordering::SeqCst);
        }
        At::Read if p.components().any(|c| c.as_os_str() == "_amendments") => {
            h.fetch_add(1, Ordering::SeqCst);
        }
        _ => {}
    });
    let options = Options {
        read_path: ReadPath::Notify,
        fs,
        ..Options::default()
    };
    let cache = CachedCampaign::open(root, &name("demo"), options).unwrap();
    (cache, lists, history)
}

fn same_as_cold(row: &str, cache: &mut CachedCampaign, root: &Path) {
    let warm = cache.read().unwrap();
    let mut cold = cold(root);
    let cold = cold.read().unwrap();
    assert_eq!(warm.campaign(), cold.campaign(), "{row}: campaign");
    assert_eq!(warm.comments(), cold.comments(), "{row}: comments");
    assert_eq!(warm.amendments(), cold.amendments(), "{row}: amendments");
}

/// A campaign with a history file in a git repository on `main`.
fn world() -> Disk {
    let disk = Disk::with(&base());
    {
        let mut store = cold(&disk.root);
        let op = edit_goal(store.read().unwrap(), 3, "a new goal");
        store.replace(req(Some("original note"), None, op)).unwrap();
    }
    git(&disk.root, &["init", "-b", "main"]);
    git(&disk.root, &["add", "-A"]);
    git(&disk.root, &["commit", "-m", "base"]);
    disk
}

/// A read with nothing reported lists nothing and reads one file when one is reported; and each
/// kind of gap, raised on the watcher, makes the next read run A's check (a listing) and the read
/// after it go back to listing nothing, the watcher still armed.
#[test]
fn each_kind_of_gap_runs_a_check_once() {
    let disk = Disk::with(&base());
    let (mut cache, lists, _) = counted(&disk.root);
    // FSEvents may still deliver the campaign's own creation (a directory gap) after the open:
    // it lands here, not in the counted reads below.
    after_delivery(ReadPath::Notify);
    cache.read().unwrap();
    lists.store(0, Ordering::SeqCst);
    cache.read().unwrap();
    assert_eq!(
        lists.load(Ordering::SeqCst),
        0,
        "nothing reported, nothing listed"
    );

    rewrite_in_place(&disk.path(&file(4)), "a goal", "b goal");
    after_delivery(ReadPath::Notify);
    same_as_cold("an edit the OS reported", &mut cache, &disk.root);
    assert_eq!(
        lists.load(Ordering::SeqCst),
        0,
        "the file it named was read, no listing"
    );

    for gap in [Gap::Overflow, Gap::Burst, Gap::Error, Gap::Directory] {
        lists.store(0, Ordering::SeqCst);
        cache.inject_gap(gap);
        cache.read().unwrap();
        assert!(
            lists.load(Ordering::SeqCst) > 0,
            "{gap:?}: A's check listed the directories"
        );
        lists.store(0, Ordering::SeqCst);
        cache.read().unwrap();
        assert_eq!(
            lists.load(Ordering::SeqCst),
            0,
            "{gap:?}: the gap was cleared by its check"
        );
        assert!(cache.watching(), "{gap:?}: still armed");
    }
    // After the watches were armed again, a change is still reported.
    disk.write(&leaf_n(30, "dropped-in", 2, "t"));
    after_delivery(ReadPath::Notify);
    same_as_cold("a file added after the gaps", &mut cache, &disk.root);
    assert_eq!(lists.load(Ordering::SeqCst), 0, "reported, not listed");
}

/// A stamp move with a healthy watcher runs A's walk, which trusts the history files by name; with
/// a loss gap it verifies them in full, and sees a rewrite the report did not carry.
#[test]
fn a_git_stamp_move_walks_when_the_watcher_is_healthy_and_verifies_when_it_lost_events() {
    let disk = world();
    let root = &disk.root;
    let (mut cache, lists, history) = counted(root);
    cache.read().unwrap();

    lists.store(0, Ordering::SeqCst);
    history.store(0, Ordering::SeqCst);
    git(root, &["switch", "-c", "other"]);
    same_as_cold("a stamp move, healthy", &mut cache, root);
    assert!(
        lists.load(Ordering::SeqCst) > 0,
        "the stamp moved: A's walk listed"
    );
    assert_eq!(
        history.load(Ordering::SeqCst),
        0,
        "the history files were trusted by name"
    );

    // The rewrite is not in the report (the gap discards it), only a full verification finds it.
    let file = std::fs::read_dir(root.join("_amendments"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, text.replace("original note", "hand note")).unwrap();
    after_delivery(ReadPath::Notify);
    cache.inject_gap(Gap::Overflow);
    git(root, &["switch", "-c", "again"]);
    history.store(0, Ordering::SeqCst);
    same_as_cold("a stamp move with a gap", &mut cache, root);
    assert!(
        history.load(Ordering::SeqCst) > 0,
        "the history files were verified"
    );
}

/// A record directory that appears is not watched yet: it is listed, by `git checkout` as by a
/// plain `mkdir`.
#[test]
fn a_new_record_directory_is_listed() {
    let disk = world();
    let root = &disk.root;
    std::fs::remove_dir_all(root.join("_amendments")).unwrap();
    git(root, &["add", "-A"]);
    git(root, &["commit", "-m", "no amendments"]);
    let (mut cache, lists, _) = counted(root);
    cache.read().unwrap();
    git(root, &["checkout", "HEAD~1", "--", "_amendments"]);
    after_delivery(ReadPath::Notify);
    lists.store(0, Ordering::SeqCst);
    same_as_cold("a checkout into a new record directory", &mut cache, root);
    assert!(
        lists.load(Ordering::SeqCst) > 0,
        "the new directory was listed"
    );
    assert!(!cache.read().unwrap().amendments().is_empty());

    // Plain, with no git operation: a directory made and filled outside any repository.
    let plain = Disk::with(&base());
    let (mut cache, lists, _) = counted(&plain.root);
    cache.read().unwrap();
    let from = std::fs::read_dir(root.join("_amendments"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    std::fs::create_dir(plain.path("_amendments")).unwrap();
    std::fs::copy(
        &from,
        plain.path("_amendments").join(from.file_name().unwrap()),
    )
    .unwrap();
    after_delivery(ReadPath::Notify);
    lists.store(0, Ordering::SeqCst);
    same_as_cold(
        "a record directory made and filled",
        &mut cache,
        &plain.root,
    );
    assert!(lists.load(Ordering::SeqCst) > 0, "the directory gap listed");
    assert!(!cache.read().unwrap().amendments().is_empty());

    // Deleted and made again between two reads, the store open on it (a `git checkout` away and
    // back, or `rm -r` and a restore): the watch on the old directory is closed before the new one
    // is armed, so on Windows the name is free to be created again.
    std::fs::remove_dir_all(plain.path("_amendments")).unwrap();
    std::fs::create_dir(plain.path("_amendments")).unwrap();
    std::fs::copy(
        &from,
        plain.path("_amendments").join(from.file_name().unwrap()),
    )
    .unwrap();
    after_delivery(ReadPath::Notify);
    lists.store(0, Ordering::SeqCst);
    same_as_cold(
        "a record directory deleted and made again",
        &mut cache,
        &plain.root,
    );
    assert!(lists.load(Ordering::SeqCst) > 0, "the directory gap listed");
    assert!(cache.watching(), "armed again");
}

/// A handle whose watcher cannot be armed is as exact as A: every read runs A's check.
#[test]
fn an_open_that_cannot_arm_runs_a_check_on_every_read() {
    let disk = Disk::with(&base());
    let (mut cache, lists, _) = counted(&disk.root);
    cache.refuse_watch();
    assert!(!cache.watching());
    for i in 0..2 {
        lists.store(0, Ordering::SeqCst);
        disk.write(&leaf_n(30 + i, "dropped-in", 2, "t"));
        same_as_cold("no watcher", &mut cache, &disk.root);
        assert!(
            lists.load(Ordering::SeqCst) > 0,
            "read {i}: A's check listed"
        );
    }
}
