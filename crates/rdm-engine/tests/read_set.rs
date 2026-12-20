//! A write sees what other writers changed (design R1, R2): with the watcher silenced, so that
//! only the journal, the directories' stats and the files' own stats can tell the write, a write
//! built on what a handle read before the change is refused (`Stale`, a name collision), and what
//! the other writer changed is on the disk after it, not overwritten.

mod common;

use std::io::Write as _;
use std::path::Path;

use common::campaign::*;
use common::ops::create_op;
use rdm_engine::cache::CachedCampaign;
use rdm_engine::codec::encode;
use rdm_engine::journal::Journal;
use rdm_schema::campaign::node_file;
use rdm_schema::error::StoreError;

fn handle(root: &Path, seed: u64) -> CachedCampaign {
    let mut h = CachedCampaign::open(root, &name("demo"), seeded_options(seed, None)).unwrap();
    h.read().unwrap();
    h
}

/// Two handles on a campaign, the first with a watcher that is armed and hears nothing.
fn pair(disk: &Disk) -> (CachedCampaign, CachedCampaign) {
    age(&disk.root);
    let mut a = handle(&disk.root, 1);
    let mut b = handle(&disk.root, 2);
    // Both write once, so the journal exists and each holds a position in it.
    a.comment(req(None, None, comment(3))).unwrap();
    b.comment(req(None, None, comment(3))).unwrap();
    a.comment(req(None, None, comment(3))).unwrap();
    a.deafen_watch();
    (a, b)
}

fn comment(n: u32) -> rdm_schema::ops::CommentOp {
    rdm_schema::ops::CommentOp {
        node_id: nid(n),
        text: vec!["c".into()],
    }
}

fn goal_on_disk(root: &Path, n: u32) -> String {
    let mut cold = CachedCampaign::open(root, &name("demo"), seeded_options(9, None)).unwrap();
    leaf_of(&mut cold, n).goal
}

/// `A` replaced the goal of leaf 4 on what it read; another writer changed that leaf by `change`
/// before A's write ran. The write is refused as stale and the change stays.
fn stale_replace_is_refused(label: &str, change: impl FnOnce(&Disk, &mut CachedCampaign)) {
    let disk = Disk::with(&base());
    let (mut a, mut b) = pair(&disk);
    let op = edit_goal(a.read().unwrap(), 4, "mine");
    change(&disk, &mut b);
    match a.replace(req(Some("n"), None, op)) {
        Err(StoreError::Stale { .. }) => {}
        other => panic!("{label}: want Stale, got {other:?}"),
    }
    assert_ne!(goal_on_disk(&disk.root, 4), "mine", "{label}: nothing was written");
}

fn journal_file(root: &Path) -> std::path::PathBuf {
    root.join(".rdm").join("journal")
}

#[test]
fn a_write_sees_what_other_writers_changed() {
    // Bug caught: a write that trusts the handle's cache when no notification came. Each case
    // changes the node a write is built on, and nothing reaches the handle but the files.
    stale_replace_is_refused("a write through rdm", |_, b| {
        let op = edit_goal(b.read().unwrap(), 4, "theirs");
        b.replace(req(Some("n"), None, op)).unwrap();
    });
    stale_replace_is_refused("a same-size edit by hand, no directory stat moves", |d, _| {
        rewrite_in_place(&d.path(&file(4)), "a goal", "b goal");
    });
    stale_replace_is_refused("a torn journal", |d, b| {
        let op = edit_goal(b.read().unwrap(), 4, "theirs");
        b.replace(req(Some("n"), None, op)).unwrap();
        let journal = std::fs::OpenOptions::new()
            .write(true)
            .open(journal_file(&d.root))
            .unwrap();
        let len = journal.metadata().unwrap().len();
        journal.set_len(len / 2 + 7).unwrap();
    });
    stale_replace_is_refused("an overrun journal", |d, b| {
        let op = edit_goal(b.read().unwrap(), 4, "theirs");
        b.replace(req(Some("n"), None, op)).unwrap();
        let journal = Journal::open(&d.root);
        let dirs = journal.position().unwrap().dir_stats;
        let names: Vec<String> = (0..1_000).map(|i| format!("nodes/{}", file(100 + i))).collect();
        let files: Vec<_> = names.iter().map(|n| (n.as_str(), None)).collect();
        for _ in 0..9 {
            journal.append(&files, dirs).unwrap();
        }
    });
    stale_replace_is_refused("a journal that is not one", |d, b| {
        let op = edit_goal(b.read().unwrap(), 4, "theirs");
        b.replace(req(Some("n"), None, op)).unwrap();
        let mut f = std::fs::File::create(journal_file(&d.root)).unwrap();
        f.write_all(b"not a journal").unwrap();
    });
}

#[test]
fn a_write_sees_a_sibling_made_outside_it_as_a_name_collision() {
    // Bug caught: a create that checks the name against the cache. The sibling is a file made by
    // hand, which the handle was never told about: it is in the read set of the create (the
    // children of the parent), not among the files the create touches.
    let disk = Disk::with(&base());
    let (mut a, _b) = pair(&disk);
    let sibling = leaf_n(70, "twin", 2, "W");
    std::fs::write(disk.root.join(node_file(sibling.id())), encode(&sibling)).unwrap();
    let made = a.create(req(None, None, create_op(leaf_n(71, "twin", 2, "X"), None)));
    assert!(made.is_err(), "the name is taken: {made:?}");
    assert!(
        !disk.root.join(node_file(&nid(71))).exists(),
        "nothing was written"
    );
}

#[test]
fn a_writer_whose_journal_cannot_be_appended_still_writes_and_still_sees_others() {
    // Bug caught: a failed append taken for "nothing to record" (the journal would then say
    // "nothing changed" about a write it holds no record of), or one that locks the writer out
    // for good. The journal is a directory here: no append, no repair.
    let disk = Disk::with(&base());
    let (mut a, mut b) = pair(&disk);
    std::fs::remove_file(journal_file(&disk.root)).unwrap();
    std::fs::create_dir(journal_file(&disk.root)).unwrap();
    let op = edit_goal(a.read().unwrap(), 4, "mine");
    let theirs = edit_goal(b.read().unwrap(), 4, "theirs");
    b.replace(req(Some("n"), None, theirs)).unwrap();
    b.comment(req(None, None, comment(3))).unwrap();
    match a.replace(req(Some("n"), None, op)) {
        Err(StoreError::Stale { .. }) => {}
        other => panic!("want Stale, got {other:?}"),
    }
    a.comment(req(None, None, comment(3))).unwrap();
    assert_eq!(goal_on_disk(&disk.root, 4), "theirs");
}
