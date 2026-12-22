//! A write sees what other writers changed (design R1, R2): with the watcher silenced, so that
//! only the journal, the directories' stats and the files' own stats can tell the write, a write
//! built on what a handle read before the change is refused (`Stale`, a name collision), and what
//! the other writer changed is on the disk after it, not overwritten.

mod common;

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use common::campaign::*;
use common::ops::create_op;
use common::{child_role, spawn_child};
use rdm_engine::cache::CachedCampaign;
use rdm_engine::codec::encode;
use rdm_engine::fs::{Durability, FileStat, Fs, RealFs};
use rdm_engine::journal::Journal;
use rdm_schema::campaign::node_file;
use rdm_schema::error::{Rule, StoreError};

/// A file whose stat changed less than two seconds ago is read again by every validation
/// (`cache.rs`, `RACY_WINDOW`): after this wait only the signature or the watcher can see an edit
/// that moved no directory stat.
const SETTLED: std::time::Duration = std::time::Duration::from_millis(2_100);

fn handle(root: &Path, seed: u64) -> CachedCampaign {
    let mut h = CachedCampaign::open(root, &name("demo"), seeded_options(seed, None)).unwrap();
    h.read().unwrap();
    h
}

/// Two handles on a campaign, the first with a watcher that is armed and hears nothing.
fn pair(disk: &Disk) -> (CachedCampaign, CachedCampaign) {
    pair_with(disk, true)
}

/// Two handles on a campaign, the first with a watcher that is armed and, when `deaf`, hears
/// nothing.
fn pair_with(disk: &Disk, deaf: bool) -> (CachedCampaign, CachedCampaign) {
    // The record directories exist, so that no handle's watcher raises a gap for one appearing.
    for dir in ["_comments", "_amendments", ".rdm/intent"] {
        std::fs::create_dir_all(disk.root.join(dir)).unwrap();
    }
    age(&disk.root);
    let mut a = handle(&disk.root, 1);
    let mut b = handle(&disk.root, 2);
    // Both write once, so the journal exists and each holds a position in it.
    a.comment(req(None, None, comment(3))).unwrap();
    b.comment(req(None, None, comment(3))).unwrap();
    a.comment(req(None, None, comment(3))).unwrap();
    if deaf {
        a.deafen_watch();
    }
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
    assert_ne!(
        goal_on_disk(&disk.root, 4),
        "mine",
        "{label}: nothing was written"
    );
}

/// How many times this handle's writes finished under the writer lock with `Entries::build`
/// (`Event::LockedBuild`): the one build left under it, for a change nobody named. Every engine-only
/// path of this file names its changes (the watcher, the journal or the node check), so it is 0.
#[cfg(feature = "lock-trace")]
fn locked_builds(c: &mut CachedCampaign) -> u64 {
    c.read().unwrap().journal_counts().locked_builds
}

/// Without the trace there is nothing to read: the guard is the lock-trace run's.
#[cfg(not(feature = "lock-trace"))]
fn locked_builds(_: &mut CachedCampaign) -> u64 {
    0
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
        let names: Vec<String> = (0..1_000)
            .map(|i| format!("nodes/{}", file(100 + i)))
            .collect();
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
    let made = a.create(req(
        Some("n"),
        None,
        create_op(leaf_n(71, "twin", 2, "X"), None),
    ));
    assert!(
        matches!(
            &made,
            Err(StoreError::Invalid {
                rule: Rule::NameCollision,
                ..
            })
        ),
        "the name is taken: {made:?}"
    );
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

/// The child of the in-place guards: rewrites a file of the campaign in place, same size, mtime
/// kept, and exits.
fn child_rewrites(root: &Path) {
    rewrite_in_place(&root.join(file(4)), "beta", "gamma");
}

#[test]
fn a_write_sees_an_edit_in_place_made_just_before_the_call() {
    // Bug caught: a write that drains its watcher before the barrier (macOS delivers an outside
    // edit ten milliseconds late), or that never drains it: A built its edit on what it read, and
    // another hand rewrote the same node in place, the same size, so no directory stat and no
    // journal record says so. Nothing sleeps between the edit and the call. Seen red with the
    // barrier removed from `Store::run` (macOS) and with the drain removed from `validate_reads`.
    let disk = Disk::with(&base());
    let (mut a, _b) = pair_with(&disk, false);
    let op = edit_goal(a.read().unwrap(), 4, "mine");
    rewrite_in_place(&disk.path(&file(4)), "a goal", "b goal");
    match a.replace(req(Some("n"), None, op)) {
        Err(StoreError::Stale { .. }) => {}
        other => panic!("want Stale, got {other:?}"),
    }
}

#[test]
fn a_write_presenting_the_tree_revision_is_refused_after_an_outside_edit_just_before_the_call() {
    // Bug caught (E5): a write that presents `expected_tree_rev` and takes its drain without the
    // barrier. The node check under the lock is gone, so the drain is all that tells the write the
    // campaign moved: another hand rewrote a node the write does not read, in place, the same size,
    // right before the call, and the write must still be refused as stale. Seen red with the barrier
    // removed from `Watch::poll_delivered` (macOS).
    let disk = Disk::with(&base());
    let (mut a, _b) = pair_with(&disk, false);
    let expected = a.read().unwrap().tree_rev();
    rewrite_in_place(&disk.path(&file(4)), "a goal", "b goal");
    let batch = rdm_schema::ops::BatchOp {
        expected_tree_rev: Some(expected),
        ops: vec![rdm_schema::ops::Op::Comment(comment(3))],
        dry_run: false,
    };
    match a.batch(req(None, None, batch)) {
        Err(StoreError::Stale { .. }) => {}
        other => panic!("want Stale, got {other:?}"),
    }
}

#[test]
fn a_write_sees_a_sibling_another_process_renamed_in_place_as_a_name_collision() {
    // Bug caught: a create that places a node among siblings it never drains the watcher for. A
    // separate process renames a sibling in place (the same size: no directory stat moves, no
    // journal record is made) into the name the create takes, right before the call. The sibling
    // is in the read set of the create, not among its files. The in-process probe of report 05
    // wrote through the same kernel path; this is the writer it did not try.
    if let Some((role, root)) = child_role() {
        assert_eq!(role, "rewrite");
        return child_rewrites(&root);
    }
    let disk = Disk::with(&base());
    let (mut a, _b) = pair_with(&disk, false);
    let mut child = spawn_child(
        "a_write_sees_a_sibling_another_process_renamed_in_place_as_a_name_collision",
        "rewrite",
        &disk.root,
        &[],
    );
    child.wait_ok();
    let made = a.create(req(
        Some("n"),
        None,
        create_op(leaf_n(71, "gamma", 2, "X"), None),
    ));
    assert!(
        matches!(
            &made,
            Err(StoreError::Invalid {
                rule: Rule::NameCollision,
                ..
            })
        ),
        "the name is taken: {made:?}"
    );
    assert!(
        !disk.root.join(node_file(&nid(71))).exists(),
        "nothing was written"
    );
}

#[cfg(all(target_os = "macos", feature = "lock-trace"))]
#[test]
fn a_barrier_that_times_out_sends_the_write_through_the_catch_up_and_it_still_sees_the_edit() {
    // Bug caught: a barrier that gives up and lets the write go on with a drain that is not
    // complete (macOS only: elsewhere the kernel queues the event with the operation). The
    // timeout is a gap, not an error to the caller: the write takes the catch-up off the lock,
    // which counts as a fallback, and the node check finds the edit. Seen red with the gap
    // dropped from `Watch::barrier`: no fallback, and the write goes through on stale state.
    let disk = Disk::with(&base());
    let (mut a, _b) = pair_with(&disk, false);
    let op = edit_goal(a.read().unwrap(), 4, "mine");
    let before = a.read().unwrap().journal_counts().journal_fallbacks;
    rewrite_in_place(&disk.path(&file(4)), "a goal", "b goal");
    a.stall_delivery();
    match a.replace(req(Some("n"), None, op)) {
        Err(StoreError::Stale { .. }) => {}
        other => panic!("want Stale, got {other:?}"),
    }
    let after = a.read().unwrap().journal_counts().journal_fallbacks;
    assert_eq!(after, before + 1, "the write did not take the catch-up");
}

#[cfg(target_os = "macos")]
#[test]
fn a_reader_catch_up_whose_barrier_times_out_is_refused_so_the_node_check_finds_the_edit() {
    // Bug caught: the reader that holds its store across snapshot rebuilds catches up by the
    // journal and the watcher, and skips the node check. On macOS the stream delivers late, so an
    // in-place edit by another process that it has not reported is in neither: without the
    // barrier the catch-up vouches for a store that is stale. The barrier that gives up is a gap,
    // and the catch-up refuses (the caller runs the node check). Seen red with the catch-up's
    // drain taken without the barrier (a bare `poll_gap`): it answers true.
    let disk = Disk::with(&base());
    let (mut a, _b) = pair_with(&disk, false);
    // Nothing has changed yet: the first catch-up vouches, and sets the position the second one
    // starts from.
    assert!(a.catch_up_for_test().unwrap(), "the first catch-up vouches");
    rewrite_in_place(&disk.path(&file(4)), "a goal", "b goal");
    a.stall_delivery();
    assert!(
        !a.catch_up_for_test().unwrap(),
        "a catch-up that could not wait for the stream must not vouch"
    );
    // What follows a refusal is a read of the files themselves, not of the stream: it sees the
    // edit the stream has not delivered.
    assert_eq!(
        leaf_in(a.read_verified().unwrap(), 4).goal,
        "b goal",
        "the read of the files after the refusal finds the edit"
    );
}

/// The real file system, telling `seen` about each stat before it is made.
struct Spy {
    seen: Box<dyn Fn(&Path) + Send + Sync>,
    /// Whether the next file write fails.
    refuse: Box<dyn Fn() -> bool + Send + Sync>,
}

impl Fs for Spy {
    fn create_dir_all(&self, p: &Path) -> std::io::Result<()> {
        RealFs.create_dir_all(p)
    }
    fn write_new(&self, p: &Path, b: &[u8]) -> std::io::Result<()> {
        if (self.refuse)() {
            return Err(std::io::Error::other("refused"));
        }
        RealFs.write_new(p, b)
    }
    fn sync_file(&self, p: &Path, t: Durability) -> std::io::Result<()> {
        RealFs.sync_file(p, t)
    }
    fn sync_dir(&self, p: &Path, t: Durability) -> std::io::Result<()> {
        RealFs.sync_dir(p, t)
    }
    fn rename(&self, a: &Path, b: &Path) -> std::io::Result<()> {
        RealFs.rename(a, b)
    }
    fn hard_link(&self, a: &Path, b: &Path) -> std::io::Result<()> {
        RealFs.hard_link(a, b)
    }
    fn rename_new(&self, a: &Path, b: &Path) -> std::io::Result<()> {
        RealFs.rename_new(a, b)
    }
    fn remove_file(&self, p: &Path) -> std::io::Result<()> {
        RealFs.remove_file(p)
    }
    fn read(&self, p: &Path) -> std::io::Result<Vec<u8>> {
        RealFs.read(p)
    }
    fn list_dir(&self, p: &Path) -> std::io::Result<Vec<String>> {
        (self.seen)(p);
        RealFs.list_dir(p)
    }
    fn stat(&self, p: &Path) -> std::io::Result<FileStat> {
        (self.seen)(p);
        RealFs.stat(p)
    }
}

#[test]
fn the_journal_is_appended_before_the_intent_record_goes() {
    // Bug caught: the intent record removed first. A crash between the two leaves effects with
    // neither a record to redo them from nor a journal record to tell the others: the journal
    // is appended by the recovery only when the intent survives. The append is seen by the
    // directory stats it takes just before (`_comments`): the intent record is still there.
    let disk = Disk::with(&base());
    age(&disk.root);
    let intents = disk.root.join(".rdm").join("intent");
    let at_stat: Arc<Mutex<Vec<bool>>> = Arc::default();
    let (log, dir) = (Arc::clone(&at_stat), intents.clone());
    let comments: PathBuf = disk.root.join("_comments");
    let fs = Arc::new(Spy {
        refuse: Box::new(|| false),
        seen: Box::new(move |p| {
            if p == comments {
                let held = std::fs::read_dir(&dir)
                    .map(|d| d.flatten().any(|e| e.file_name() != "tmp"))
                    .unwrap_or(false);
                log.lock().unwrap().push(held);
            }
        }),
    });
    let mut options = seeded_options(1, None);
    options.fs = fs;
    let mut h = CachedCampaign::open(&disk.root, &name("demo"), options).unwrap();
    h.read().unwrap();
    h.comment(req(None, None, comment(3))).unwrap();
    at_stat.lock().unwrap().clear();
    // Two comments in one batch: two effects, so an intent record.
    h.batch(req(
        None,
        None,
        rdm_schema::ops::BatchOp {
            expected_tree_rev: None,
            ops: vec![
                rdm_schema::ops::Op::Comment(comment(3)),
                rdm_schema::ops::Op::Comment(comment(4)),
            ],
            dry_run: false,
        },
    ))
    .unwrap();
    let seen = at_stat.lock().unwrap().clone();
    assert!(
        seen.last() == Some(&true),
        "the intent record was gone at the last stat before the append: {seen:?}"
    );
}

#[cfg(feature = "lock-trace")]
#[test]
fn a_recovery_appends_what_it_redid_so_that_others_take_no_fallback() {
    // Bug caught: a recovery that redoes the effects of an interrupted write and does not record
    // them. The directories' stats then differ from the header's, and every other handle takes a
    // catch-up (counted in `journal_fallbacks`) for a change the journal could have named.
    use rdm_engine::intent::{self, Intent, IntentEffect};
    let disk = Disk::with(&base());
    let (mut a, mut b) = pair(&disk);
    let planted = leaf_n(70, "planted", 2, "W");
    let effect = IntentEffect::Create {
        path: node_file(planted.id()),
        bytes: encode(&planted),
    };
    intent::begin(
        &RealFs,
        &disk.root,
        "01M88Y1HSKTXC19PQH7AQK75A3",
        &Intent::new(vec![effect]),
        Durability::default(),
    )
    .unwrap();
    // B's next write finds the record and redoes it. Its watcher hears nothing either, or a gap
    // of its own would make it drop the journal.
    b.deafen_watch();
    b.comment(req(None, None, comment(3))).unwrap();
    assert!(disk.root.join(node_file(planted.id())).exists(), "redone");
    let before = a.read().unwrap().journal_counts();
    a.comment(req(None, None, comment(3))).unwrap();
    let t = a.read().unwrap().journal_counts();
    assert_eq!(
        t, before,
        "a catch-up was taken for a change the journal could have named"
    );
}

#[cfg(feature = "lock-trace")]
#[test]
fn a_recovery_that_redoes_a_write_applies_it_and_builds_nothing_under_the_lock() {
    // Bug caught: a recovery that builds the views (O(n)) while it holds the writer lock. It reads
    // the files it redid by the node check and applies them; the count of builds under the lock
    // is the one that every locked path goes through (`settle_views_locked`). Seen red with the
    // recovery's refresh always building: the count is 1.
    use rdm_engine::intent::{self, Intent, IntentEffect};
    let disk = Disk::with(&base());
    let (mut a, _b) = pair(&disk);
    let planted = leaf_n(71, "planted", 2, "W");
    intent::begin(
        &RealFs,
        &disk.root,
        "01M88Y1HSKTXC19PQH7AQK75A4",
        &Intent::new(vec![IntentEffect::Create {
            path: node_file(planted.id()),
            bytes: encode(&planted),
        }]),
        Durability::default(),
    )
    .unwrap();
    let before = locked_builds(&mut a);
    a.recover().unwrap();
    assert!(disk.root.join(node_file(planted.id())).exists(), "redone");
    assert_eq!(
        locked_builds(&mut a),
        before,
        "the recovery built the views under the lock"
    );
}

#[test]
fn a_refused_batch_leaves_no_file_behind() {
    // Bug caught: a batch whose second create finds a file another hand made after the lock was
    // taken (nothing a validation could have seen) and stops, leaving the first create on the
    // disk and its intent record for a recovery that can never complete it. The refusal leaves
    // the campaign as it was, no record is left, and the next write is not blocked by one.
    use common::hooked::{options_with, race_at_link};
    for (label, collides) in [("the first create", 20), ("the second create", 21)] {
        let disk = Disk::with(&base());
        let (fs, armed) = race_at_link(false, &disk.root.join(file(collides)), b"external");
        let mut h = CachedCampaign::open(&disk.root, &name("demo"), options_with(fs)).unwrap();
        armed.store(true, std::sync::atomic::Ordering::SeqCst);
        let ops = vec![
            rdm_schema::ops::Op::Create(create_op(leaf_n(20, "one", 2, "X"), None)),
            rdm_schema::ops::Op::Create(create_op(leaf_n(21, "two", 2, "Y"), None)),
        ];
        let refused = h
            .batch(req(
                Some("n"),
                None,
                rdm_schema::ops::BatchOp {
                    expected_tree_rev: None,
                    ops,
                    dry_run: false,
                },
            ))
            .unwrap_err();
        assert!(
            matches!(
                refused,
                StoreError::Invalid {
                    rule: Rule::DuplicateId,
                    ..
                } | StoreError::InBatch { .. }
            ),
            "{label}: {refused:?}"
        );
        for n in [20, 21] {
            let path = disk.root.join(file(n));
            if n == collides {
                assert_eq!(std::fs::read(&path).unwrap(), b"external", "{label}");
            } else {
                assert!(!path.exists(), "{label}: node {n} was left behind");
            }
        }
        let left: Vec<_> = std::fs::read_dir(disk.root.join(".rdm").join("intent"))
            .map(|d| d.flatten().map(|e| e.file_name()).collect())
            .unwrap_or_default();
        assert!(
            left.is_empty(),
            "{label}: an intent record is left: {left:?}"
        );
        // The external file is not a campaign node; the next write, by any handle, is not blocked.
        std::fs::remove_file(disk.root.join(file(collides))).unwrap();
        let mut next = handle(&disk.root, 5);
        next.comment(req(None, None, comment(3))).unwrap();
        assert!(
            !disk
                .root
                .join(file(if collides == 20 { 21 } else { 20 }))
                .exists(),
            "{label}: nothing resurrected"
        );
    }
}

#[test]
fn a_file_made_half_a_millisecond_after_a_write_is_not_taken_for_part_of_it() {
    // Bug caught: the stats taken for the journal's header before the directory's clock has
    // ticked. A file made outside within a tick of a write leaves the directory's mtime where the
    // header has it, and the next write takes the directory for unchanged. On Windows the tick is
    // coarse and the write waits it out (`run.tick_wait`); elsewhere the stats move at once. The
    // test runs on every OS: it must not depend on which.
    let disk = Disk::with(&base());
    let (mut a, _b) = pair(&disk);
    for round in 0..20_u32 {
        a.comment(req(None, None, comment(3))).unwrap();
        std::thread::sleep(std::time::Duration::from_micros(500));
        let outsider = leaf_n(100 + round, &format!("out{round}"), 2, "W");
        std::fs::write(disk.root.join(node_file(outsider.id())), encode(&outsider)).unwrap();
        let made = a.create(req(
            Some("n"),
            None,
            create_op(leaf_n(200 + round, &format!("out{round}"), 2, "X"), None),
        ));
        assert!(
            matches!(
                &made,
                Err(StoreError::Invalid {
                    rule: Rule::NameCollision,
                    ..
                })
            ),
            "round {round}: the outside file was not seen: {made:?}"
        );
    }
}

/// Appends enough records to the journal of `root` to wrap its ring, naming no real file.
fn wrap_ring(root: &Path) {
    let journal = Journal::open(root);
    let dirs = journal.position().unwrap().dir_stats;
    let names: Vec<String> = (0..1_000)
        .map(|i| format!("nodes/{}", file(1_000 + i)))
        .collect();
    let files: Vec<_> = names.iter().map(|n| (n.as_str(), None)).collect();
    for _ in 0..9 {
        journal.append(&files, dirs).unwrap();
    }
}

#[test]
fn a_ring_that_wraps_during_both_catch_ups_has_the_write_catch_up_under_the_lock_and_write_once() {
    // Bug caught: a retry loop with no end, one that refuses a write that only lost a race, or
    // one that applies a write twice. The journal wraps before the write (a gap), and again
    // during each of the two catch-ups the write makes off the lock (the hook runs when the node
    // check stats a node file, which only a catch-up does), so the position each pass recorded
    // is gone when the lock is retaken: the third catch-up is made under the lock (R1), the
    // write is accepted and makes one comment, and the next write, with the ring quiet, makes
    // one more and no more.
    let disk = Disk::with(&base());
    for dir in ["_comments", "_amendments", ".rdm/intent"] {
        std::fs::create_dir_all(disk.root.join(dir)).unwrap();
    }
    age(&disk.root);
    let armed = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (flag, root, watched) = (
        Arc::clone(&armed),
        disk.root.clone(),
        disk.root.join(file(4)),
    );
    let fs = Arc::new(Spy {
        refuse: Box::new(|| false),
        seen: Box::new(move |p| {
            if p == watched && flag.load(std::sync::atomic::Ordering::SeqCst) {
                wrap_ring(&root);
            }
        }),
    });
    let mut options = seeded_options(1, None);
    options.fs = fs;
    let mut a = CachedCampaign::open(&disk.root, &name("demo"), options).unwrap();
    a.read().unwrap();
    a.comment(req(None, None, comment(3))).unwrap();
    a.deafen_watch();
    let comments = || {
        std::fs::read_dir(disk.root.join("_comments"))
            .unwrap()
            .count()
    };
    let before = comments();
    wrap_ring(&disk.root);
    armed.store(true, std::sync::atomic::Ordering::SeqCst);
    #[cfg(feature = "lock-trace")]
    let counted = a.read().unwrap().journal_counts();
    a.comment(req(None, None, comment(3)))
        .expect("the third catch-up is made under the lock, not refused");
    assert_eq!(comments(), before + 1, "one comment, not two");
    #[cfg(feature = "lock-trace")]
    {
        let t = a.read().unwrap().journal_counts();
        assert_eq!(
            (
                t.journal_fallbacks - counted.journal_fallbacks,
                t.journal_retries - counted.journal_retries
            ),
            (3, 1),
            "{t:?}"
        );
    }
    armed.store(false, std::sync::atomic::Ordering::SeqCst);
    a.comment(req(None, None, comment(3))).unwrap();
    assert_eq!(comments(), before + 2, "one comment, not two");
    #[cfg(feature = "lock-trace")]
    assert_eq!(
        locked_builds(&mut a),
        0,
        "the catch-up under the lock applied what it found, and built nothing"
    );
}

#[test]
fn an_outside_edit_landing_during_the_catch_up_under_the_lock_is_not_owed_and_the_write_is_accepted()
 {
    // Bug caught: the catch-up under the lock validated again after it, found the directory
    // stats it had just recorded changed by an edit made during the hold, and went back into
    // `catch_up_locked`, which panicked (`debug_assert!(false)`) in a debug build and answered
    // `Locked` in a release one. An edit that lands during the hold is concurrent with the call:
    // the write goes on from the state the catch-up established. The ring wraps before the write
    // and during each of its two catch-ups off the lock, as in the test above, so the third is
    // made under it.
    use rdm_engine::lock::{HoldEdge, hold_probe};
    let disk = Disk::with(&base());
    for dir in ["_comments", "_amendments", ".rdm/intent"] {
        std::fs::create_dir_all(disk.root.join(dir)).unwrap();
    }
    age(&disk.root);
    let armed = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (flag, root, watched) = (
        Arc::clone(&armed),
        disk.root.clone(),
        disk.root.join(file(4)),
    );
    let mut options = seeded_options(1, None);
    options.fs = Arc::new(Spy {
        refuse: Box::new(|| false),
        seen: Box::new(move |p| {
            if p == watched && flag.load(std::sync::atomic::Ordering::SeqCst) {
                wrap_ring(&root);
            }
        }),
    });
    let mut a = CachedCampaign::open(&disk.root, &name("demo"), options).unwrap();
    a.read().unwrap();
    a.comment(req(None, None, comment(3))).unwrap();
    a.deafen_watch();
    wrap_ring(&disk.root);
    armed.store(true, std::sync::atomic::Ordering::SeqCst);
    let outside = leaf_n(70, "twin", 2, "W");
    let path = disk.root.join(node_file(outside.id()));
    let bytes = encode(&outside);
    let made = path.clone();
    hold_probe(Some(Box::new(move |edge| {
        if edge == HoldEdge::CaughtUpLocked {
            std::fs::write(&made, &bytes).unwrap();
        }
    })));
    let written = a.comment(req(None, None, comment(3)));
    hold_probe(None);
    armed.store(false, std::sync::atomic::Ordering::SeqCst);
    written.expect("an edit made during the hold is not owed, and is no reason to refuse");
    assert!(
        path.exists(),
        "the edit landed during the catch-up under the lock"
    );
}

#[test]
fn a_retry_after_another_handle_made_the_write_replays_it_from_the_journal_alone() {
    // Bug caught: the catch-up passed the journal's logical names (`_comments/<id>.json`) where
    // the reread wants bare file names, dropped them, and still moved the baseline: the comment
    // another handle wrote under this `op_id` stayed unseen and the retry wrote a second one.
    // The watcher of A is deaf and no directory stat differs: only the journal says.
    let disk = Disk::with(&base());
    let (mut a, mut b) = pair(&disk);
    let first = b.comment(req(None, Some("op-x"), comment(3))).unwrap();
    assert!(!first.replayed);
    let again = a.comment(req(None, Some("op-x"), comment(3))).unwrap();
    assert!(
        again.replayed,
        "a second comment was written for the same op_id"
    );
    let comments = std::fs::read_dir(disk.root.join("_comments"))
        .unwrap()
        .count();
    let mut cold =
        CachedCampaign::open(&disk.root, &name("demo"), seeded_options(9, None)).unwrap();
    assert_eq!(cold.read().unwrap().comments().len(), comments);
}

/// The visits `write` makes between taking the writer lock and letting it go.
fn visits_under_the_lock(write: impl FnOnce()) -> u64 {
    use rdm_engine::lock::{HoldEdge, hold_probe};
    use std::cell::Cell;
    use std::rc::Rc;
    let held = Rc::new(Cell::new(0_u64));
    let seen = Rc::clone(&held);
    hold_probe(Some(Box::new(move |edge| match edge {
        HoldEdge::Taken => drop(rdm_schema::visits::take()),
        HoldEdge::Released => {
            let v = rdm_schema::visits::take();
            seen.set(v.campaign + v.state);
        }
        HoldEdge::Retaking | HoldEdge::CaughtUpLocked => {}
    })));
    write();
    hold_probe(None);
    held.get()
}

/// A campaign of 300 leaves: a rebuild of the views walks all of them, a write that adds a comment
/// walks a few records.
fn wide_disk() -> Disk {
    let mut nodes = base();
    nodes.extend((0..300).map(|i| leaf_n(100 + i, &format!("p{i}"), 2, "V")));
    let disk = Disk::with(&nodes);
    for dir in ["_comments", "_amendments", ".rdm/intent"] {
        std::fs::create_dir_all(disk.root.join(dir)).unwrap();
    }
    age(&disk.root);
    disk
}

#[test]
fn the_views_are_not_rebuilt_under_the_writer_lock_after_another_writers_write() {
    // Bug caught: `rebuild_if_stale` run under the lock after the catch-up applied another
    // writer's change (R1, R2): every writer waits for an O(n) build.
    let disk = wide_disk();
    let mut b = handle(&disk.root, 2);
    let mut a = handle(&disk.root, 1);
    b.comment(req(None, None, comment(3))).unwrap();
    a.comment(req(None, None, comment(3))).unwrap();
    a.deafen_watch();
    b.comment(req(None, None, comment(3))).unwrap();
    let visits = visits_under_the_lock(|| {
        a.comment(req(None, None, comment(3))).unwrap();
    });
    assert!(visits < 100, "the lock was held over {visits} visits");
    assert_eq!(
        locked_builds(&mut a),
        0,
        "a write built the views under the lock"
    );
}

#[test]
fn journaled_writes_landing_between_each_catch_up_and_its_retake_never_refuse_the_write() {
    // Bug caught: a retake that takes the writes other handles journaled meanwhile for a gap. A's
    // ring has wrapped, so its first pass catches up with the lock released; another handle
    // commits a journaled write in each such window (`MAX_CATCH_UPS + 1` of them, the last one
    // after A's own commit if A needs fewer). The journal explains every one of them, so the
    // retake applies them in O(changes) under the lock: the write is accepted, and the lock is
    // held over a few visits, not over the 300 leaves a rebuild walks. A retake that rebuilds the
    // views off the lock again finds a new write each time and is refused with `Locked`.
    use rdm_engine::lock::{HoldEdge, hold_probe};
    use rdm_engine::write::MAX_CATCH_UPS;
    use std::cell::Cell;
    use std::rc::Rc;
    let disk = wide_disk();
    let mut a = handle(&disk.root, 1);
    a.comment(req(None, None, comment(3))).unwrap();
    a.deafen_watch();
    wrap_ring(&disk.root);
    let mut other = handle(&disk.root, 2);
    other.comment(req(None, None, comment(3))).unwrap();
    let (landed, held, busy) = (
        Rc::new(Cell::new(0_u32)),
        Rc::new(Cell::new(0_u64)),
        Cell::new(false),
    );
    let (landings, visits) = (Rc::clone(&landed), Rc::clone(&held));
    hold_probe(Some(Box::new(move |edge| {
        if busy.replace(true) {
            return;
        }
        match edge {
            HoldEdge::Taken => drop(rdm_schema::visits::take()),
            HoldEdge::Released => {
                let v = rdm_schema::visits::take();
                visits.set(visits.get() + v.campaign + v.state);
            }
            HoldEdge::Retaking => {
                if landings.get() <= u32::from(MAX_CATCH_UPS) {
                    landings.set(landings.get() + 1);
                    other.comment(req(None, None, comment(3))).unwrap();
                }
            }
            HoldEdge::CaughtUpLocked => {}
        }
        busy.set(false);
    })));
    let written = a.comment(req(None, None, comment(3)));
    hold_probe(None);
    written.expect("a journaled write is no reason to refuse");
    assert!(landed.get() >= 1, "no write landed in a catch-up window");
    assert!(
        held.get() < 100,
        "the lock was held over {} visits",
        held.get()
    );
    assert_eq!(
        locked_builds(&mut a),
        0,
        "a retake built the views under the lock"
    );
}

#[test]
fn the_views_are_not_rebuilt_under_the_writer_lock_after_a_write_that_failed() {
    // Bug caught: the refresh after a failed apply run before the lock goes: it revalidates and
    // rebuilds the whole campaign (O(n)) while every other writer waits.
    let disk = wide_disk();
    let armed = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let flag = Arc::clone(&armed);
    let mut options = seeded_options(1, None);
    options.fs = Arc::new(Spy {
        seen: Box::new(|_| {}),
        refuse: Box::new(move || flag.load(std::sync::atomic::Ordering::SeqCst)),
    });
    let mut a = CachedCampaign::open(&disk.root, &name("demo"), options).unwrap();
    a.read().unwrap();
    a.comment(req(None, None, comment(3))).unwrap();
    a.deafen_watch();
    // The node the write replaces has an entry, so that the failure leaves one to read again.
    let op = edit_goal(a.read().unwrap(), 4, "mine");
    armed.store(true, std::sync::atomic::Ordering::SeqCst);
    let mut failed = false;
    let visits = visits_under_the_lock(|| {
        failed = a.replace(req(Some("n"), None, op)).is_err();
    });
    assert!(failed, "the write was to fail");
    assert!(visits < 100, "the lock was held over {visits} visits");
    assert_eq!(
        locked_builds(&mut a),
        0,
        "the failure built the views under the lock"
    );
}

#[cfg(unix)]
#[test]
fn a_write_that_could_not_be_journalled_is_caught_up_by_the_others_after_the_next_append() {
    // Bug caught: a journal that was poisoned (its append failed and it could not be dropped or
    // made unreadable) and then healed by the next successful append. That append wrote a header
    // whose directory stats included the unrecorded create, and a deaf handle, which sees only
    // the journal and the stats, took the journal for complete and made a name twice.
    use std::os::unix::fs::PermissionsExt as _;
    let disk = Disk::with(&base());
    let (mut deaf, mut writer) = pair(&disk);
    let rdm = disk.root.join(".rdm");
    let set = |dir: u32, file: u32| {
        std::fs::set_permissions(&rdm, std::fs::Permissions::from_mode(dir)).unwrap();
        std::fs::set_permissions(
            journal_file(&disk.root),
            std::fs::Permissions::from_mode(file),
        )
        .unwrap();
    };
    set(0o555, 0o444);
    let made = writer.create(req(
        Some("n"),
        None,
        create_op(leaf_n(80, "twin", 2, "W"), None),
    ));
    set(0o755, 0o644);
    made.expect("a journal that cannot be appended never fails the write");
    writer.comment(req(None, None, comment(3))).unwrap();
    let twice = deaf.create(req(
        Some("n"),
        None,
        create_op(leaf_n(81, "twin", 2, "X"), None),
    ));
    assert!(
        matches!(
            &twice,
            Err(StoreError::Invalid {
                rule: Rule::NameCollision,
                ..
            })
        ),
        "the name is taken by the write the journal missed: {twice:?}"
    );
}

/// A write made on the files of another handle, in a campaign under git, whose watcher is deaf:
/// node 5 was edited in place, with the same size and mtime (a later mtime on Windows, which has no
/// change time to see the edit by), after the handle read it. A comment
/// on node 4 does not read node 5, so only a node check, which a watcher loss or a git operation
/// asks for (`Entries::poll_gap`), brings it into the revision the write returns.
fn unread_edit_is_seen_by(
    label: &str,
    expect_seen: bool,
    trigger: impl FnOnce(&Disk, &mut CachedCampaign),
) {
    let disk = Disk::with(&base());
    git(&disk.root, &["init", "-b", "main"]);
    git(&disk.root, &["commit", "--allow-empty", "-m", "base"]);
    let (mut a, _b) = pair(&disk);
    rewrite_in_place(&disk.path(&file(5)), "spare", "spore");
    // Windows gives a stat no change time (`FileStat::ctime`), so an edit that restores the size
    // and the modification time leaves nothing for a node check to see there: the edit moves the
    // modification time, the one signal that platform has.
    #[cfg(windows)]
    {
        let file = std::fs::OpenOptions::new()
            .write(true)
            .open(disk.path(&file(5)))
            .unwrap();
        let mtime = file.metadata().unwrap().modified().unwrap();
        file.set_modified(mtime + std::time::Duration::from_secs(60))
            .unwrap();
    }
    std::thread::sleep(SETTLED);
    trigger(&disk, &mut a);
    let made = a.comment(req(None, None, comment(4))).unwrap();
    let mut cold =
        CachedCampaign::open(&disk.root, &name("demo"), seeded_options(9, None)).unwrap();
    let seen = made.tree_rev == cold.read().unwrap().tree_rev();
    assert_eq!(
        seen, expect_seen,
        "{label}: the revision the write returned"
    );
}

#[test]
fn a_watcher_loss_or_a_git_move_sends_the_write_through_the_node_check() {
    // Bug caught: `Entries::poll_gap` answering "nothing" (the loss and the move dropped), so that
    // a write trusts a journal that cannot tell it about an edit in place. The control shows the
    // test can see: with neither, the write does not look at a node it does not read.
    unread_edit_is_seen_by("neither", false, |_, _| {});
    unread_edit_is_seen_by("a watcher loss", true, |_, a| a.lose_watch());
    unread_edit_is_seen_by("a git move", true, |d, _| {
        git(&d.root, &["switch", "-c", "other"])
    });
}

thread_local! {
    /// Whether this thread holds the writer lock (`lock::hold_probe`).
    static HELD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[test]
fn a_change_that_lands_between_the_catch_up_and_the_retake_is_seen_by_the_write() {
    // Bug caught: a retake that does not apply the journal since the position recorded before
    // the catch-up. Another handle makes a comment under this `op_id` while A, whose journal has
    // overrun, catches up with the lock released; the retried request must replay it.
    let disk = Disk::with(&base());
    for dir in ["_comments", "_amendments", ".rdm/intent"] {
        std::fs::create_dir_all(disk.root.join(dir)).unwrap();
    }
    age(&disk.root);
    let armed = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (flag, root, last) = (
        Arc::clone(&armed),
        disk.root.clone(),
        disk.root.join("_amendments"),
    );
    let mut options = seeded_options(1, None);
    options.fs = Arc::new(Spy {
        refuse: Box::new(|| false),
        seen: Box::new(move |p| {
            // The node check of the catch-up lists the amendments last: another handle writes now,
            // too late for the check and early for the retake.
            if p == last && !HELD.get() && flag.swap(false, std::sync::atomic::Ordering::SeqCst) {
                let mut other = handle(&root, 7);
                other.comment(req(None, Some("op-y"), comment(3))).unwrap();
            }
        }),
    });
    let mut a = CachedCampaign::open(&disk.root, &name("demo"), options).unwrap();
    a.read().unwrap();
    a.comment(req(None, None, comment(3))).unwrap();
    a.deafen_watch();
    wrap_ring(&disk.root);
    rdm_engine::lock::hold_probe(Some(Box::new(|edge| {
        HELD.set(edge == rdm_engine::lock::HoldEdge::Taken);
    })));
    armed.store(true, std::sync::atomic::Ordering::SeqCst);
    let again = a.comment(req(None, Some("op-y"), comment(3))).unwrap();
    rdm_engine::lock::hold_probe(None);
    assert!(
        again.replayed,
        "a second comment was written for the same op_id"
    );
}

#[test]
fn an_outside_create_the_journal_never_recorded_is_found_by_the_other_handles_after_the_next_write()
{
    // Bug caught: the writer that caught up with an outside create appends a header whose stats
    // include it, and keeps the old journal: a deaf handle sees stats that agree with the header
    // and no record of the file. The writer must drop the journal (`forget_journal`).
    let disk = Disk::with(&base());
    let (mut deaf, mut writer) = pair(&disk);
    writer.deafen_watch();
    let outside = leaf_n(70, "twin", 2, "W");
    std::fs::write(disk.root.join(node_file(outside.id())), encode(&outside)).unwrap();
    writer.comment(req(None, None, comment(3))).unwrap();
    let twice = deaf.create(req(
        Some("n"),
        None,
        create_op(leaf_n(71, "twin", 2, "X"), None),
    ));
    assert!(
        matches!(
            &twice,
            Err(StoreError::Invalid {
                rule: Rule::NameCollision,
                ..
            })
        ),
        "the outside file is there: {twice:?}"
    );
}

#[test]
fn a_refused_batch_leaves_the_journal_saying_what_the_directories_hold_and_the_outside_file_found()
{
    // Bug caught (1): a take-back that does not append: the journal's header then keeps the stats
    // from before the refused write, and every other handle takes a catch-up for nothing.
    // Bug caught (2): a take-back that stamps the directories as they are, with the outside file
    // that collided: a deaf handle that never saw it would take the header for complete.
    use common::hooked::{options_with, race_at_link};
    let disk = Disk::with(&base());
    for dir in ["_comments", "_amendments", ".rdm/intent"] {
        std::fs::create_dir_all(disk.root.join(dir)).unwrap();
    }
    age(&disk.root);
    let outside = leaf_n(21, "twin", 2, "W");
    let (fs, armed) = race_at_link(
        false,
        &disk.root.join(file(21)),
        encode(&outside).as_bytes(),
    );
    let mut writer = CachedCampaign::open(&disk.root, &name("demo"), options_with(fs)).unwrap();
    writer.read().unwrap();
    let mut deaf = handle(&disk.root, 2);
    writer.comment(req(None, None, comment(3))).unwrap();
    deaf.comment(req(None, None, comment(3))).unwrap();
    deaf.deafen_watch();
    armed.store(true, std::sync::atomic::Ordering::SeqCst);
    let ops = vec![
        rdm_schema::ops::Op::Create(create_op(leaf_n(20, "one", 2, "X"), None)),
        rdm_schema::ops::Op::Create(create_op(leaf_n(21, "two", 2, "Y"), None)),
    ];
    let batch = rdm_schema::ops::BatchOp {
        expected_tree_rev: None,
        ops,
        dry_run: false,
    };
    writer.batch(req(Some("n"), None, batch)).unwrap_err();
    // (1) The header holds the stats of the directories as they are.
    let header = Journal::open(&disk.root)
        .position()
        .expect("the refusal left a journal");
    let now = ["nodes", "_comments", "_amendments"].map(|d| RealFs.stat(&disk.root.join(d)).ok());
    assert_eq!(
        header.dir_stats, now,
        "the journal does not say where the directories stand"
    );
    // (2) The deaf handle finds the outside file.
    let twice = deaf.create(req(
        Some("n"),
        None,
        create_op(leaf_n(30, "twin", 2, "X"), None),
    ));
    assert!(
        matches!(
            &twice,
            Err(StoreError::Invalid {
                rule: Rule::NameCollision,
                ..
            })
        ),
        "the outside file is there: {twice:?}"
    );
}

#[test]
fn a_write_reads_the_stores_clock_as_often_with_a_catch_up_as_without_one() {
    // Bug caught: the retake of the lock after a catch-up named the holder from a second reading
    // of the store's clock. Whether a write catches up depends on what the OS reported, and the
    // bench generator's clock counts its readings, so the same shard stamped its ULIDs a second
    // apart from one run to the next ("the spine of s26 is not the spine of the first shard").
    use std::sync::atomic::{AtomicU64, Ordering};
    let disk = Disk::with(&base());
    for dir in ["_comments", "_amendments", ".rdm/intent"] {
        std::fs::create_dir_all(disk.root.join(dir)).unwrap();
    }
    age(&disk.root);
    let readings = Arc::new(AtomicU64::new(0));
    let mut options = seeded_options(1, None);
    let fixed = std::mem::replace(&mut options.clock, Box::new(|| unreachable!()));
    let counter = Arc::clone(&readings);
    options.clock = Box::new(move || {
        counter.fetch_add(1, Ordering::SeqCst);
        fixed()
    });
    let mut h = CachedCampaign::open(&disk.root, &name("demo"), options).unwrap();
    h.read().unwrap();
    h.comment(req(None, None, comment(3))).unwrap();
    h.deafen_watch();
    let count = |h: &mut CachedCampaign| {
        let before = readings.load(Ordering::SeqCst);
        h.comment(req(None, None, comment(3))).unwrap();
        readings.load(Ordering::SeqCst) - before
    };
    let plain = count(&mut h);
    #[cfg(feature = "lock-trace")]
    let fallbacks = h.read().unwrap().journal_counts().journal_fallbacks;
    h.lose_watch();
    let caught_up = count(&mut h);
    #[cfg(feature = "lock-trace")]
    assert_eq!(
        h.read().unwrap().journal_counts().journal_fallbacks,
        fallbacks + 1,
        "the loss was to send the write through the catch-up"
    );
    assert_eq!(caught_up, plain, "the catch-up read the clock again");
}

/// A handle opened before the journal existed, whose watcher hears nothing (the files of a writer
/// that released after its barrier and before its lock, which FSEvents has not delivered), and a
/// second handle whose first write makes the journal and a node.
fn a_deaf_handle_and_a_writer_that_made_the_journal(
    disk: &Disk,
) -> (CachedCampaign, CachedCampaign) {
    let mut a = handle(&disk.root, 1);
    let mut b = handle(&disk.root, 2);
    a.deafen_watch();
    assert!(
        !journal_file(&disk.root).exists(),
        "the journal predates the handles"
    );
    b.create(req(
        Some("n"),
        None,
        create_op(leaf_n(20, "one", 2, "X"), None),
    ))
    .unwrap();
    (a, b)
}

#[test]
fn a_handles_first_write_builds_on_the_write_of_a_writer_that_made_the_journal_after_its_open() {
    // Bug caught (round 9, `32e274a4`): a handle opened before `.rdm/journal` existed holds no
    // position, and its first write asked the journal nothing, trusting the watcher. B committed
    // and released between A's barrier and A's lock, FSEvents had not delivered B's files past A's
    // marker, the directories stood as the header said, and A built on views without B's write:
    // a lost update, and an `expected_tree_rev` taken before B's write was accepted. A's watcher
    // is deaf here (any OS). The result of the write is inspected, never a read of A, which
    // revalidates by itself and hides the hole. Seen red on `cb2cc11e`.
    for presenting in [true, false] {
        let disk = wide_disk();
        let before = {
            let mut cold =
                CachedCampaign::open(&disk.root, &name("demo"), seeded_options(9, None)).unwrap();
            cold.read().unwrap().tree_rev()
        };
        let (mut a, _b) = a_deaf_handle_and_a_writer_that_made_the_journal(&disk);
        if presenting {
            let batch = rdm_schema::ops::BatchOp {
                expected_tree_rev: Some(before),
                ops: vec![rdm_schema::ops::Op::Comment(comment(3))],
                dry_run: false,
            };
            match a.batch(req(None, None, batch)) {
                Err(StoreError::Stale { .. }) => {}
                other => panic!("want Stale, got {other:?}"),
            }
        } else {
            // B's node is A's to comment on only if A built on B's write.
            let made = a
                .comment(req(None, None, comment(20)))
                .expect("A's write is built on B's");
            let mut cold =
                CachedCampaign::open(&disk.root, &name("demo"), seeded_options(9, None)).unwrap();
            assert_eq!(made.tree_rev, cold.read().unwrap().tree_rev());
        }
    }
}

#[test]
fn a_handles_first_write_builds_on_a_write_only_the_journal_before_a_recreation_recorded() {
    // Bug caught (round 10, `137d6258`): a first write with no position applied the journal from
    // its first record, which holds every write only if no journal came before it. The engine
    // recreated the journal (`forget_journal`) after B's write and C wrote into the new one: B's
    // records were in no journal A could read, A's watcher had not delivered B's files (deaf here,
    // any OS), and A built on views without B's write, a lost update. The journal's generation
    // (0 for the first, one more for each recreation) makes that first pass a gap, caught up off
    // the lock. The result of the write is inspected, never a read of A. Seen red on `e35a429f`.
    for presenting in [true, false] {
        let disk = wide_disk();
        let before = {
            let mut cold =
                CachedCampaign::open(&disk.root, &name("demo"), seeded_options(9, None)).unwrap();
            cold.read().unwrap().tree_rev()
        };
        let (mut a, b) = a_deaf_handle_and_a_writer_that_made_the_journal(&disk);
        assert!(b.forget_journal(), "the journal is recreated");
        let mut c = handle(&disk.root, 3);
        if presenting {
            // A write that leaves the tree revision where B's write put it: only A's lack of B's
            // write can then make the revision A presents the current one.
            c.comment(req(None, None, comment(20))).unwrap();
        } else {
            c.create(req(
                Some("n"),
                None,
                create_op(leaf_n(21, "two", 2, "Y"), None),
            ))
            .unwrap();
        }
        if presenting {
            let batch = rdm_schema::ops::BatchOp {
                expected_tree_rev: Some(before),
                ops: vec![rdm_schema::ops::Op::Comment(comment(3))],
                dry_run: false,
            };
            match a.batch(req(None, None, batch)) {
                Err(StoreError::Stale { .. }) => {}
                other => panic!("want Stale, got {other:?}"),
            }
        } else {
            // B's node is A's to comment on only if A built on B's write, and C's on C's.
            a.comment(req(None, None, comment(20)))
                .expect("A's write is built on B's");
            let made = a
                .comment(req(None, None, comment(21)))
                .expect("A's write is built on C's");
            let mut cold =
                CachedCampaign::open(&disk.root, &name("demo"), seeded_options(9, None)).unwrap();
            assert_eq!(made.tree_rev, cold.read().unwrap().tree_rev());
        }
    }
}

#[test]
fn an_edit_in_place_completed_before_the_call_is_seen_when_every_pass_finds_a_gap() {
    // Bug caught (round 9, `cd4542be`): the write ends its validation at the catch-up under the
    // lock, and that skipped what the second validation did: the files the first drain named were
    // never read again (every pass found the ring wrapped, a gap, before `reread_reported`), and
    // a comment is checked by name only in the node checks. Another hand rewrote a comment in
    // place, before the call, so that it carries the `op_id` of the request: the write must replay
    // it from the op index, not write a second comment. Seen red on `cb2cc11e`.
    let disk = Disk::with(&base());
    for dir in ["_comments", "_amendments", ".rdm/intent"] {
        std::fs::create_dir_all(disk.root.join(dir)).unwrap();
    }
    age(&disk.root);
    let armed = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (flag, root, watched) = (
        Arc::clone(&armed),
        disk.root.clone(),
        disk.root.join(file(4)),
    );
    let mut options = seeded_options(1, None);
    options.fs = Arc::new(Spy {
        refuse: Box::new(|| false),
        seen: Box::new(move |p| {
            if p == watched && flag.load(std::sync::atomic::Ordering::SeqCst) {
                wrap_ring(&root);
            }
        }),
    });
    let mut a = CachedCampaign::open(&disk.root, &name("demo"), options).unwrap();
    a.read().unwrap();
    a.comment(req(None, Some("op-aaaa"), comment(3))).unwrap();
    age(&disk.root);
    a.read().unwrap();
    let edited = std::fs::read_dir(disk.root.join("_comments"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| std::fs::read_to_string(p).is_ok_and(|t| t.contains("op-aaaa")))
        .expect("the comment A made");
    rewrite_in_place(&edited, "op-aaaa", "op-bbbb");
    wrap_ring(&disk.root);
    armed.store(true, std::sync::atomic::Ordering::SeqCst);
    let again = a.comment(req(None, Some("op-bbbb"), comment(3)));
    armed.store(false, std::sync::atomic::Ordering::SeqCst);
    assert!(
        again.expect("the write is accepted").replayed,
        "a second comment was written for an `op_id` the file already carried"
    );
}

#[cfg(feature = "lock-trace")]
#[test]
fn a_handles_first_write_runs_no_node_check_when_another_writer_made_the_journal_after_its_open() {
    // Bug caught: a handle opened before the first write of a campaign holds no journal position
    // (`Baseline::seq` is `None`), and met the journal another writer made since as "a position the
    // journal does not know": every such handle ran the node check, O(n) stats, on its first write,
    // 3 of 4 writers in the 4-writer window, 170 to 220 ms each under load, and the window counted
    // that as hold. The watcher, armed before the first walk and drained after the barrier, names
    // what the other writer changed, so the first write needs nothing more. Counted by the node
    // checks the handle made (`journal_fallbacks`) and by the visits the lock was held over, not by
    // time, on a campaign of 300 leaves, a node check of which is 300 stats and more.
    let disk = wide_disk();
    let mut a = handle(&disk.root, 1);
    let mut b = handle(&disk.root, 2);
    assert!(
        !journal_file(&disk.root).exists(),
        "the journal predates the handles"
    );
    b.create(req(
        Some("n"),
        None,
        create_op(leaf_n(20, "one", 2, "X"), None),
    ))
    .unwrap();
    assert!(
        journal_file(&disk.root).exists(),
        "the other writer made the journal"
    );
    let before = a.read().unwrap().journal_counts();
    let mut made = None;
    let visits = visits_under_the_lock(|| {
        // A node only B's write made: the comment is refused unless A builds on that write.
        made = Some(a.comment(req(None, None, comment(20))).unwrap());
    });
    let after = a.read().unwrap().journal_counts();
    assert_eq!(
        (after.journal_fallbacks, after.journal_retries),
        (before.journal_fallbacks, before.journal_retries),
        "the first write ran a node check"
    );
    assert!(visits < 100, "the lock was held over {visits} visits");
    #[cfg(feature = "lock-trace")]
    assert_eq!(
        locked_builds(&mut a),
        0,
        "the first write built the views under the lock"
    );
    // The write's own result is the campaign as a cold reader finds it: B's node and A's comment.
    let mut cold =
        CachedCampaign::open(&disk.root, &name("demo"), seeded_options(9, None)).unwrap();
    assert_eq!(
        made.unwrap().tree_rev,
        cold.read().unwrap().tree_rev(),
        "the write was not built on the other writer's"
    );
}

#[cfg(feature = "lock-trace")]
#[test]
fn a_write_drains_its_watcher_inside_the_lock() {
    // Bug caught: the drain taken before the lock. An outside edit that lands between the drain
    // and the publish is overwritten unseen, and the window then holds the whole lock wait, which
    // with 30 writers is hundreds of ms. Only the barrier is off the lock (macOS); the drain is
    // under it, whichever OS. The counter is the thread's own (`observe::drains`), made where the
    // drain is, so moving the drain moves the count. Seen red with the drain moved before the lock.
    use rdm_engine::lock::observe::drains;
    let disk = Disk::with(&base());
    let (mut a, _b) = pair_with(&disk, false);
    let before = drains();
    a.comment(req(None, None, comment(3))).unwrap();
    let after = drains();
    assert_eq!(
        (
            after.under_lock - before.under_lock,
            after.outside_lock - before.outside_lock
        ),
        (1, 0),
        "a write drains once, under the lock"
    );
    // A write that catches up retakes the lock and does not drain again.
    a.deafen_watch();
    a.lose_watch();
    a.comment(req(None, None, comment(3))).unwrap();
    let again = drains();
    assert_eq!(
        (
            again.under_lock - after.under_lock,
            again.outside_lock - after.outside_lock
        ),
        (1, 0),
        "the catch-up drains no second time"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn the_barriers_marker_is_in_the_private_directory_and_never_in_the_campaign_root() {
    // Bug caught: a marker in the campaign root, where an editor, `ls` or a file watcher of
    // someone else's sees a `.delivery-*` directory for a dozen milliseconds in each write. A
    // thread lists the root and `.rdm/` as fast as it can while the handle writes: the marker must
    // be seen in `.rdm/` (so that the lister could have seen it), and never in the root.
    use std::sync::atomic::{AtomicBool, Ordering};
    let disk = Disk::with(&base());
    let (mut a, _b) = pair_with(&disk, false);
    let done = Arc::new(AtomicBool::new(false));
    let lister = std::thread::spawn({
        let (root, done) = (disk.root.clone(), Arc::clone(&done));
        move || {
            let names = |dir: &Path| -> Vec<String> {
                std::fs::read_dir(dir)
                    .map(|d| {
                        d.flatten()
                            .map(|e| e.file_name().to_string_lossy().into_owned())
                            .collect()
                    })
                    .unwrap_or_default()
            };
            let (mut in_root, mut in_rdm) = (false, false);
            while !done.load(Ordering::SeqCst) {
                in_root |= names(&root).iter().any(|n| n.contains("delivery"));
                in_rdm |= names(&root.join(".rdm"))
                    .iter()
                    .any(|n| n.contains("delivery"));
            }
            (in_root, in_rdm)
        }
    });
    for _ in 0..20 {
        a.comment(req(None, None, comment(3))).unwrap();
    }
    done.store(true, Ordering::SeqCst);
    let (in_root, in_rdm) = lister.join().unwrap();
    assert!(!in_root, "a marker was listed in the campaign root");
    assert!(
        in_rdm,
        "the lister never saw a marker, so it proves nothing"
    );
}
