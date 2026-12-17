//! The keystone guard of the write path (R01 8.1, invariant I6): an op's work does not depend on
//! the size of the campaign it is done in.
//!
//! Two campaigns have the same neighbourhood around the nodes the ops act on and differ in size,
//! 160 and 16 000 nodes, the difference being a separate subtree the ops never touch. Each op is
//! done in both, after a warm-up, and three counts are taken over it: the calls to the file
//! system by kind, the elements the campaign's iteration accessors and the engine's loops over
//! its tables walked (`rdm_schema::visits`), and the allocations of the thread. File system
//! calls and visits must be equal; allocations may differ by at most [`ALLOCATION_SLACK`], the
//! room for the splits of a B-tree node.
//!
//! [`EXPECTED_OPS`] says what each op does today. `Red` is an op that still costs the campaign:
//! it must grow, and a `Red` op that does not is as much a failure as a `Green` one that does, so
//! the leaf that makes an op incremental flips its row and no row is flipped by accident.
//!
//! What it cannot see is a scan that allocates nothing, walks no counted loop and touches no
//! file: `review_a` and `review_b` read every loop of the write path for that.

mod common;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::after_delivery;
use common::campaign::*;
use common::ops::{create_op, start};
use rdm_engine::cache::CachedCampaign;
use rdm_engine::codec::encode;
use rdm_engine::fs::{Durability, FileStat, Fs, RealFs};
use rdm_schema::campaign::{Campaign, node_file};
use rdm_schema::error::Rule;
use rdm_schema::ops::{BatchOp, CommentOp, DeleteOp, Op, RelocateOp, Request};
use rdm_schema::stored::*;
use rdm_schema::visits::{Visits, take};

/// What the allocations of two sizes of campaign may differ by.
const ALLOCATION_SLACK: u64 = 64;

/// The sizes the ops are measured at.
const SMALL: u32 = 160;
const LARGE: u32 = 16_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Row {
    /// The op's cost still grows with the campaign.
    Red,
    /// The op's cost does not.
    Green,
}
use Row::{Green, Red};

/// What each op does today, in the order they are done: every op still scans, clones or derives
/// the whole campaign. A leaf that makes one incremental changes its row to `Green`.
const EXPECTED_OPS: [(&str, Row); 10] = [
    ("replace", Red),
    ("create", Red),
    ("rename", Red),
    ("move", Red),
    ("comment", Red),
    ("delete a leaf", Red),
    ("batch of 10", Red),
    ("refused create", Red),
    ("dry run", Red),
    ("read after an outside change", Red),
];

// ---------------------------------------------------------------------------------------------
// The counts

thread_local! {
    static ALLOCATIONS: Cell<u64> = const { Cell::new(0) };
}

/// The system allocator, counting the allocations of each thread (a reallocation is one).
struct CountingAlloc;

fn allocated() -> u64 {
    ALLOCATIONS.with(Cell::get)
}

fn count_one() {
    // `try_with`: a thread that is being torn down has no counter, and is not counted.
    let _ = ALLOCATIONS.try_with(|c| c.set(c.get() + 1));
}

// SAFETY: every call is the system allocator's, with the caller's arguments; the counter is a
// thread-local cell that needs no allocation to be touched.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count_one();
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count_one();
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        count_one();
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: CountingAlloc = CountingAlloc;

/// The real file system, counting its calls by method. (`rdm-bench`'s `CountingFs` does the same
/// and more, but the engine's tests cannot depend on the bench crate.)
#[derive(Default)]
struct Tally {
    calls: Mutex<BTreeMap<&'static str, u64>>,
}

impl Tally {
    fn count<T>(&self, method: &'static str, result: T) -> T {
        *self.calls.lock().unwrap().entry(method).or_insert(0) += 1;
        result
    }

    /// The calls since the last take, by method.
    fn take(&self) -> BTreeMap<&'static str, u64> {
        std::mem::take(&mut *self.calls.lock().unwrap())
    }
}

impl Fs for Tally {
    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        self.count("create_dir_all", RealFs.create_dir_all(path))
    }
    fn write_new(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        self.count("write_new", RealFs.write_new(path, bytes))
    }
    fn sync_file(&self, path: &Path, tier: Durability) -> io::Result<()> {
        self.count("sync_file", RealFs.sync_file(path, tier))
    }
    fn sync_dir(&self, path: &Path, tier: Durability) -> io::Result<()> {
        self.count("sync_dir", RealFs.sync_dir(path, tier))
    }
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.count("rename", RealFs.rename(from, to))
    }
    fn hard_link(&self, original: &Path, link: &Path) -> io::Result<()> {
        self.count("hard_link", RealFs.hard_link(original, link))
    }
    fn remove_file(&self, path: &Path) -> io::Result<()> {
        self.count("remove_file", RealFs.remove_file(path))
    }
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.count("read", RealFs.read(path))
    }
    fn list_dir(&self, path: &Path) -> io::Result<Vec<String>> {
        self.count("list_dir", RealFs.list_dir(path))
    }
    fn stat(&self, path: &Path) -> io::Result<FileStat> {
        self.count("stat", RealFs.stat(path))
    }
}

/// What one op cost.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Cost {
    fs: BTreeMap<&'static str, u64>,
    visits: Visits,
    allocations: u64,
}

impl Cost {
    /// How `self` (the small campaign) and `large` differ, as the words of the table; empty when
    /// the op's cost did not grow.
    fn growth(&self, large: &Cost) -> Vec<&'static str> {
        let mut grew = Vec::new();
        if self.fs != large.fs {
            grew.push("fs calls");
        }
        if self.visits != large.visits {
            grew.push("visits");
        }
        if self.allocations.abs_diff(large.allocations) > ALLOCATION_SLACK {
            grew.push("allocations");
        }
        grew
    }
}

// ---------------------------------------------------------------------------------------------
// The campaigns

/// `n` nodes: the neighbourhood the ops act on (`start()`, ids 1 to 10), a directory `pad`, and
/// as many leaves in it as make `n`. The ops never name the padding.
fn sized(n: u32) -> Vec<Node> {
    let mut nodes = start();
    nodes.push(dir_n(20, "pad", Some(1), "z"));
    let padding = n - u32::try_from(nodes.len()).unwrap();
    nodes.extend((0..padding).map(|i| leaf_n(1_000 + i, &format!("p{i}"), 20, "V")));
    nodes
}

struct Bench {
    _disk: Disk,
    root: std::path::PathBuf,
    store: CachedCampaign,
    tally: Arc<Tally>,
}

fn bench(n: u32) -> Bench {
    let disk = Disk::with(&sized(n));
    let tally = Arc::new(Tally::default());
    let fs: Arc<dyn Fs + Send + Sync> = Arc::clone(&tally) as Arc<dyn Fs + Send + Sync>;
    let store =
        CachedCampaign::open(&disk.root, &name("demo"), seeded_options(7, Some(fs))).unwrap();
    Bench {
        root: disk.root.clone(),
        _disk: disk,
        store,
        tally,
    }
}

impl Bench {
    /// Does `op`, and counts what it cost. What the watcher still has to deliver of the ops
    /// before it is delivered first, outside the count.
    fn measure(&mut self, op: impl FnOnce(&mut CachedCampaign)) -> Cost {
        after_delivery(&mut self.store);
        let _ = self.tally.take();
        let _ = take();
        let before = allocated();
        op(&mut self.store);
        Cost {
            allocations: allocated() - before,
            visits: take(),
            fs: self.tally.take(),
        }
    }
}

type OpFn = Box<dyn Fn(&mut Bench) -> Cost>;

fn note<T>(op: T) -> Request<T> {
    req(Some("n"), None, op)
}

fn comment_on(n: u32) -> CommentOp {
    CommentOp {
        node_id: nid(n),
        text: vec!["c".into()],
    }
}

fn relocate(
    store: &mut CachedCampaign,
    n: u32,
    parent: Option<u32>,
    to: Option<&str>,
) -> RelocateOp {
    RelocateOp {
        id: nid(n),
        expected_rev: Some(rev_of(store, n)),
        parent_id: parent.map(nid),
        name: to.map(name),
        position: None,
    }
}

/// The ops, in the order [`EXPECTED_OPS`] names them. Each acts on the neighbourhood only: the
/// leaves 3 and 30 and the directories 2 and 10.
fn ops() -> Vec<OpFn> {
    vec![
        Box::new(|b| {
            b.measure(|s| {
                let op = edit_goal(s.read().unwrap(), 3, "a new goal");
                s.replace(note(op)).unwrap();
            })
        }),
        Box::new(|b| {
            b.measure(|s| {
                s.create(note(create_op(leaf_n(30, "made", 2, "W"), None)))
                    .unwrap();
            })
        }),
        Box::new(|b| {
            b.measure(|s| {
                let op = relocate(s, 30, None, Some("renamed"));
                s.move_node(note(op)).unwrap();
            })
        }),
        Box::new(|b| {
            b.measure(|s| {
                let op = relocate(s, 30, Some(10), None);
                s.move_node(note(op)).unwrap();
            })
        }),
        Box::new(|b| {
            b.measure(|s| {
                s.comment(req(None, None, comment_on(3))).unwrap();
            })
        }),
        Box::new(|b| {
            b.measure(|s| {
                let op = DeleteOp {
                    id: nid(30),
                    expected_subtree_rev: s.read().unwrap().subtree_rev(&nid(30)),
                };
                s.delete_subtree(note(op)).unwrap();
            })
        }),
        Box::new(|b| {
            b.measure(|s| {
                let mut ops: Vec<Op> = (40..45)
                    .map(|n| Op::Create(create_op(leaf_n(n, &format!("b{n}"), 2, "W"), None)))
                    .collect();
                ops.extend((0..5).map(|_| Op::Comment(comment_on(3))));
                s.batch(note(BatchOp {
                    expected_tree_rev: None,
                    ops,
                    dry_run: false,
                }))
                .unwrap();
            })
        }),
        Box::new(|b| {
            b.measure(|s| {
                // No directory 77: the create is refused after the request is worked out.
                s.create(note(create_op(leaf_n(31, "lost", 77, "W"), None)))
                    .unwrap_err();
            })
        }),
        Box::new(|b| {
            b.measure(|s| {
                s.batch(note(BatchOp {
                    expected_tree_rev: None,
                    ops: vec![Op::Create(create_op(leaf_n(32, "dry", 2, "W"), None))],
                    dry_run: true,
                }))
                .unwrap();
            })
        }),
        Box::new(|b| {
            // Another hand rewrites a node file; the cost is the read that sees it.
            let mut edited = leaf_of(&mut b.store, 4);
            edited.goal = "edited outside".into();
            let file = b.root.join(node_file(&nid(4)));
            std::fs::write(file, encode(&Node::Leaf(edited))).unwrap();
            b.measure(|s| {
                s.read().unwrap();
            })
        }),
    ]
}

/// A file written less than two seconds before a validation is read again by it, until a read
/// finds it older (`cache.rs`, `RACY_WINDOW`). The small campaign is validated within
/// milliseconds of the write and the large one seconds after, so the reads of the two would
/// differ by the clock and not by the size: each op is followed by a wait that outlasts the
/// window and a read that settles the entries.
const RACY_WAIT: Duration = Duration::from_millis(2_100);

impl Bench {
    fn settle(&mut self) {
        self.store.read().unwrap();
        after_delivery(&mut self.store);
    }
}

/// Every op in both campaigns: its cost at the two sizes.
fn costs() -> Vec<(Cost, Cost)> {
    let (mut small, mut large) = (bench(SMALL), bench(LARGE));
    // The first write of a campaign creates its scratch files and its snapshot: one write and a
    // second, so that neither is in a measured op.
    for b in [&mut small, &mut large] {
        b.store.comment(req(None, None, comment_on(3))).unwrap();
        b.store.comment(req(None, None, comment_on(3))).unwrap();
    }
    let mut all = Vec::new();
    for op in ops() {
        std::thread::sleep(RACY_WAIT);
        small.settle();
        large.settle();
        all.push((op(&mut small), op(&mut large)));
    }
    all
}

/// What is wrong with an op's row, if anything: the table is strict, so an op that is `Red` and
/// does not grow is as wrong as one that is `Green` and does.
fn verdict(label: &str, expected: Row, grew: &[&str]) -> Option<String> {
    match (expected, grew.is_empty()) {
        (Green, false) => Some(format!("{label}: expected Green, grows in {grew:?}")),
        (Red, true) => Some(format!(
            "{label}: expected Red, does not grow: flip its row to Green"
        )),
        _ => None,
    }
}

#[test]
fn op_cost_does_not_grow_with_the_campaign() {
    let measured = costs();
    let mut report = String::from("op | small | large | grows in\n");
    let mut wrong = Vec::new();
    for ((label, expected), (small, large)) in EXPECTED_OPS.iter().zip(&measured) {
        let grew = small.growth(large);
        report += &format!(
            "{label} | fs {:?} visits {:?} allocs {} | fs {:?} visits {:?} allocs {} | {}\n",
            small.fs,
            small.visits,
            small.allocations,
            large.fs,
            large.visits,
            large.allocations,
            if grew.is_empty() {
                "-".to_owned()
            } else {
                grew.join(", ")
            }
        );
        wrong.extend(verdict(label, *expected, &grew));
    }
    eprintln!("{report}");
    assert!(wrong.is_empty(), "{}\n{report}", wrong.join("\n"));
}

// ---------------------------------------------------------------------------------------------
// The guard's own guards: what the comparison and the counters must do for the table to mean
// anything. They run in no time.

#[test]
fn the_table_is_strict_in_both_directions() {
    assert!(verdict("op", Red, &["visits"]).is_none());
    assert!(verdict("op", Green, &[]).is_none());
    assert!(
        verdict("op", Red, &[]).is_some(),
        "a Red op that does not grow must fail"
    );
    assert!(
        verdict("op", Green, &["fs calls"]).is_some(),
        "a Green op that grows must fail"
    );
}

#[test]
fn growth_is_judged_on_each_count_and_the_allocation_slack_is_exact() {
    let base = Cost {
        fs: BTreeMap::from([("read", 3)]),
        visits: Visits::default(),
        allocations: 1_000,
    };
    assert!(base.growth(&base.clone()).is_empty());
    let more = |f: &dyn Fn(&mut Cost)| {
        let mut c = base.clone();
        f(&mut c);
        base.growth(&c)
    };
    assert_eq!(
        more(&|c| c.fs = BTreeMap::from([("read", 4)])),
        ["fs calls"]
    );
    assert_eq!(
        more(&|c| c.fs = BTreeMap::from([("stat", 3)])),
        ["fs calls"]
    );
    assert_eq!(more(&|c| c.visits.state = 1), ["visits"]);
    assert_eq!(more(&|c| c.visits.campaign = 1), ["visits"]);
    assert!(more(&|c| c.allocations += ALLOCATION_SLACK).is_empty());
    assert_eq!(
        more(&|c| c.allocations += ALLOCATION_SLACK + 1),
        ["allocations"]
    );
    assert_eq!(
        more(&|c| c.allocations -= ALLOCATION_SLACK + 1),
        ["allocations"],
        "a campaign that allocates less is a different cost too"
    );
}

#[test]
fn the_counters_see_what_the_accessors_and_loops_walk() {
    // `Campaign`'s accessors count what they yield, one each.
    let mut records = start();
    records.push(leaf_n(99, "orphan", 77, "V"));
    let campaign = Campaign::open(records, &name("demo")).unwrap().campaign;
    let _ = take();
    let nodes = campaign.nodes().count() as u64;
    assert_eq!(take().campaign, nodes, "nodes() counts what it yields");
    let diagnostics = campaign.diagnostics().count() as u64;
    assert!(diagnostics > 0, "the orphan is a diagnostic");
    assert_eq!(take().campaign, diagnostics);
    let subtree = campaign.subtree(&nid(2)).count() as u64;
    assert!(subtree > 1);
    assert_eq!(take().campaign, subtree, "subtree() counts its nodes");

    // The engine's loops over its tables: the node check walks the listing, a build walks the
    // entries, and the diagnostics walk the files' warnings and the amendments.
    let mut with_unknown_key = leaf_n(98, "odd", 2, "V");
    if let Node::Leaf(l) = &mut with_unknown_key {
        l.extra.insert("zzz".into(), 1.into());
    }
    let mut stored = start();
    stored.push(with_unknown_key);
    let held = stored.len() as u64;
    let disk = Disk::with(&stored);
    let _ = take();
    let mut store =
        CachedCampaign::open(&disk.root, &name("demo"), seeded_options(7, None)).unwrap();
    let opened = take();
    assert!(
        opened.state >= 2 * held,
        "opening lists every file and builds from every entry: {opened:?}"
    );
    let _ = take();
    store.read_verified().unwrap();
    assert!(
        take().state >= held,
        "a verification walks the listing of every file"
    );
    store
        .create(req(
            Some("n"),
            None,
            create_op(leaf_n(97, "fresh", 2, "V"), None),
        ))
        .unwrap();
    let _ = take();
    let diagnostics = store.read().unwrap().diagnostics();
    let unknown = diagnostics
        .iter()
        .filter(|d| d.rule == Rule::UnknownKey)
        .count() as u64;
    assert!(unknown > 0);
    let amendments = store.read().unwrap().amendments().len() as u64;
    assert!(amendments > 0);
    let _ = take();
    drop(store.read().unwrap().diagnostics());
    assert_eq!(
        take().state,
        unknown + amendments,
        "diagnostics() walks the warnings of the files and the amendments"
    );
}

#[test]
fn the_allocator_counts_the_allocations_of_this_thread_only() {
    let before = allocated();
    let kept: Vec<Box<u64>> = (0..100).map(Box::new).collect();
    assert!(allocated() - before >= 100);
    let marker = allocated();
    std::thread::spawn(|| (0..1_000).map(Box::new).collect::<Vec<_>>())
        .join()
        .unwrap();
    assert!(
        allocated() - marker < 100,
        "another thread's are not counted"
    );
    drop(kept);
}
