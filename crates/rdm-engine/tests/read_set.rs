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
use rdm_engine::cache::CachedCampaign;
use rdm_engine::codec::encode;
use rdm_engine::fs::{Durability, FileStat, Fs, RealFs};
use rdm_engine::journal::Journal;
use rdm_schema::campaign::node_file;
use rdm_schema::error::{Rule, StoreError};

/// A file whose stat changed less than two seconds ago is read again by every validation
/// (`cache.rs`, `RACY_WINDOW`): after this wait only the forced reread of the read set can see an
/// edit that moved no directory stat.
const SETTLED: std::time::Duration = std::time::Duration::from_millis(2_100);

fn handle(root: &Path, seed: u64) -> CachedCampaign {
    let mut h = CachedCampaign::open(root, &name("demo"), seeded_options(seed, None)).unwrap();
    h.read().unwrap();
    h
}

/// Two handles on a campaign, the first with a watcher that is armed and hears nothing.
fn pair(disk: &Disk) -> (CachedCampaign, CachedCampaign) {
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
        std::thread::sleep(SETTLED);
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
    let made = a.create(req(Some("n"), None, create_op(leaf_n(71, "twin", 2, "X"), None)));
    assert!(
        matches!(&made, Err(StoreError::Invalid { rule: Rule::NameCollision, .. })),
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

#[test]
fn a_write_rereads_the_siblings_of_what_it_places_not_only_what_it_touches() {
    // Bug caught: a read set of the touched files only. Another hand renames a sibling in place
    // (the same size, so no directory stat moves and no journal record is made) into the name
    // the create takes: the sibling is in the read set of the create, not among its files.
    let disk = Disk::with(&base());
    let (mut a, _b) = pair(&disk);
    rewrite_in_place(&disk.path(&file(4)), "beta", "gamma");
    std::thread::sleep(SETTLED);
    let made = a.create(req(Some("n"), None, create_op(leaf_n(71, "gamma", 2, "X"), None)));
    assert!(
        matches!(&made, Err(StoreError::Invalid { rule: Rule::NameCollision, .. })),
        "the name is taken: {made:?}"
    );
}

/// The real file system, telling `seen` about each stat before it is made.
struct Spy {
    seen: Box<dyn Fn(&Path) + Send + Sync>,
}

impl Fs for Spy {
    fn create_dir_all(&self, p: &Path) -> std::io::Result<()> {
        RealFs.create_dir_all(p)
    }
    fn write_new(&self, p: &Path, b: &[u8]) -> std::io::Result<()> {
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

/// The counters are the process's: the tests that read them take turns.
#[cfg(feature = "lock-trace")]
static COUNTED: Mutex<()> = Mutex::new(());

#[cfg(feature = "lock-trace")]
#[test]
fn a_recovery_appends_what_it_redid_so_that_others_take_no_fallback() {
    // Bug caught: a recovery that redoes the effects of an interrupted write and does not record
    // them. The directories' stats then differ from the header's, and every other handle takes a
    // catch-up (counted in `journal_fallbacks`) for a change the journal could have named.
    use rdm_engine::intent::{self, Intent, IntentEffect};
    let _turn = COUNTED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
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
    rdm_engine::lock::observe::reset();
    a.comment(req(None, None, comment(3))).unwrap();
    let t = rdm_engine::lock::observe::stats();
    assert_eq!((t.journal_fallbacks, t.journal_retries), (0, 0), "{t:?}");
}
