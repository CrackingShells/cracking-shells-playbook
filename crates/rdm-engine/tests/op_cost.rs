//! The keystone guard of the write path (R01 8.1, invariant I6): an op's work does not depend on
//! the size of the campaign it is done in.
//!
//! Two campaigns have the same neighbourhoods around the nodes the ops act on and differ in size,
//! 160 and 16 000 nodes, the difference being padding the ops never touch. There are two
//! neighbourhoods, one whose ids sort before all the padding and one whose ids sort after it, and
//! every op is done in both: a scan that stops at the first hit stops early in one of them and
//! pays half the campaign in the other. The padding is a wide directory (every pad leaf is a
//! child of one directory) whose leaves link to one another and, one in eight, carry an unknown
//! key (a warning of the file); a chain of directories of the same depth in both sizes carries the
//! ops that walk ancestors. Each op is done in both campaigns, after a warm-up, and these counts
//! are taken over it: the file system's calls, bytes and listed entries by method, the elements
//! the campaign's accessors and the engine's loops walked (`rdm_schema::visits`), and the
//! allocations, the bytes allocated and the peak bytes live of the thread. File system counts and
//! visits must be equal; allocations may differ by at most [`ALLOCATION_SLACK`], the room for the
//! splits of a B-tree node, and the bytes by at most [`BYTES_SLACK`].
//!
//! [`EXPECTED_OPS`] says what each op does today. `Red` is an op that still costs the campaign:
//! it must grow, and a `Red` op that does not is as much a failure as a `Green` one that does, so
//! the leaf that makes an op incremental flips its row and no row is flipped by accident.
//!
//! What it cannot see is a scan that allocates nothing, walks no counted loop and touches no
//! file; each leaf places a site (`visit` or `visit_n`) on every loop over the containers it owns,
//! and `review_a` and `review_b` read for the ones missed. The counters are per thread, so
//! [`no_product_code_spawns_a_thread_outside_the_watcher`] fails when a leaf starts one.

mod common;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use common::after_delivery;
use common::campaign::*;
use common::ops::{create_op, start, step_reference};
use rdm_engine::cache::CachedCampaign;
use rdm_engine::codec::encode;
use rdm_engine::fs::{CountingFs, FileStat, Fs};
use rdm_engine::lock::{self, HoldEdge};
use rdm_schema::campaign::{Campaign, node_file};
use rdm_schema::error::{Rule, StoreError};
use rdm_schema::ops::{BatchOp, CommentOp, DeleteOp, Op, RelocateOp, Request};
use rdm_schema::stored::*;
use rdm_schema::visits::{Visits, take};

/// What the allocation counts of two sizes of campaign may differ by.
const ALLOCATION_SLACK: u64 = 64;

/// What the bytes allocated, and the peak bytes live, of two sizes may differ by: a B-tree node
/// split is a few hundred bytes, and one byte more per extra node (15 840 of them) is over it.
const BYTES_SLACK: u64 = 16 * 1024;

/// The sizes the ops are measured at.
const SMALL: u32 = 160;
const LARGE: u32 = 16_000;

/// The directory of the padding, and the first id of its leaves.
const PAD: u32 = 20;
const PAD_FIRST: u32 = 1_000;
/// The top of the chain of directories, how deep it is (the same at both sizes: a walk up it is
/// the cost of the depth, not of the campaign), and the id of its bottom.
const CHAIN: u32 = 50_000;
const DEPTH: u32 = 40;
const CHAIN_BOTTOM: u32 = CHAIN + DEPTH;

/// The ids an op acts on, in one of the two neighbourhoods.
#[derive(Clone, Copy, Debug)]
struct Site {
    /// The directory the first leaves are in.
    dir: u32,
    /// A leaf to replace, comment on, move.
    leaf: u32,
    /// A leaf the outside hand edits.
    other: u32,
    /// A directory inside `dir` that a leaf is moved to.
    inner: u32,
    /// A directory to move under the chain's bottom.
    spare: u32,
    /// The first id of the nodes the ops create.
    fresh: u32,
}

/// Ids below every padding id (`start()` and the ops' own are 1 to 45).
const FRONT: Site = Site {
    dir: 2,
    leaf: 3,
    other: 4,
    inner: 10,
    spare: 5,
    fresh: 30,
};

/// Ids above every padding id and the chain.
const BACK: Site = Site {
    dir: 90_002,
    leaf: 90_003,
    other: 90_004,
    inner: 90_010,
    spare: 90_005,
    fresh: 90_030,
};

const SITES: [(&str, Site); 2] = [("front", FRONT), ("back", BACK)];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Row {
    /// The op's cost still grows with the campaign.
    Red,
    /// The op's cost does not.
    Green,
}
use Row::{Green, Red};

/// What each op does today, in the order they are done: every op still scans, clones or derives
/// the whole campaign. A leaf that makes one incremental changes its row to `Green`. A row is
/// `Red` when the op grows in either neighbourhood.
const EXPECTED_OPS: [(&str, Row); 20] = [
    ("replace", Green),
    ("create", Green),
    ("rename", Green),
    ("move", Green),
    ("comment", Green),
    ("delete a leaf", Green),
    ("batch of 10", Green),
    ("refused create", Green),
    ("dry run", Green),
    ("read after an outside change", Green),
    // The two wide rows stay red for a cost that is not this leaf's: the file system calls and the
    // state they visit are constant in the width (`a_placement_in_a_wide_directory_visits_no_sibling`),
    // and the campaign visits still grow by the log term of `rdm-schema`'s children index.
    ("create in a wide directory", Red),
    ("move into a wide directory", Red),
    ("create at the bottom of a deep chain", Green),
    ("move a directory to the bottom of a deep chain", Green),
    ("write after another writer's one-record write", Green),
    ("write after a journal overrun", Green),
    ("write after an outside create", Green),
    ("write after a watcher loss", Green),
    ("write after a git move", Green),
    ("write after another writer's write, counted whole", Green),
];

/// The memmoves of the sorted tables of the cache (`VisitKind::Shift`), which the sorted `Vec`s of
/// `cache.rs` pay on an insert or a remove at the front and which `derived_views` removes. Strict
/// in both directions like [`EXPECTED_OPS`]; a Table that shifts rows fails it.
const EXPECTED_SHIFT: [(&str, Row); 20] = [
    ("replace", Green),
    ("create", Green),
    ("rename", Green),
    ("move", Green),
    ("comment", Green),
    ("delete a leaf", Green),
    ("batch of 10", Green),
    ("refused create", Green),
    ("dry run", Green),
    ("read after an outside change", Green),
    ("create in a wide directory", Green),
    ("move into a wide directory", Green),
    ("create at the bottom of a deep chain", Green),
    ("move a directory to the bottom of a deep chain", Green),
    ("write after another writer's one-record write", Green),
    ("write after a journal overrun", Green),
    ("write after an outside create", Green),
    ("write after a watcher loss", Green),
    ("write after a git move", Green),
    ("write after another writer's write, counted whole", Green),
];

/// The words of growth that are allocations, which `snapshot::format::read_diagnostics` makes grow
/// on every write: the snapshot a write publishes decodes the diagnostics of the whole campaign
/// (one in eight pad leaves carries a warning, and each costs four allocations). `snapshot_layout4`
/// owns it, so these are judged apart from the visits and the file system, strict in both
/// directions like [`EXPECTED_OPS`]: an op that writes is expected-red.
const ALLOCATION_WORDS: [&str; 3] = ["allocations", "bytes allocated", "peak bytes"];

const EXPECTED_ALLOC: [(&str, Row); 20] = [
    ("replace", Red),
    ("create", Red),
    ("rename", Red),
    ("move", Red),
    ("comment", Red),
    ("delete a leaf", Red),
    ("batch of 10", Red),
    ("refused create", Green),
    ("dry run", Green),
    ("read after an outside change", Green),
    ("create in a wide directory", Red),
    ("move into a wide directory", Red),
    ("create at the bottom of a deep chain", Red),
    ("move a directory to the bottom of a deep chain", Red),
    ("write after another writer's one-record write", Red),
    ("write after a journal overrun", Red),
    ("write after an outside create", Red),
    ("write after a watcher loss", Red),
    ("write after a git move", Red),
    ("write after another writer's write, counted whole", Red),
];

// ---------------------------------------------------------------------------------------------
// The counts

thread_local! {
    static ALLOCATIONS: Cell<u64> = const { Cell::new(0) };
    static BYTES: Cell<u64> = const { Cell::new(0) };
    static LIVE: Cell<i64> = const { Cell::new(0) };
    static PEAK: Cell<i64> = const { Cell::new(0) };
}

/// The system allocator, counting for each thread the allocations (a reallocation is one), the
/// bytes asked for (a reallocation counts its growth) and the peak of the bytes live.
struct CountingAlloc;

fn grew(count: u64, bytes: u64, live: i64) {
    // `try_with`: a thread that is being torn down has no counters, and is not counted.
    let _ = ALLOCATIONS.try_with(|c| c.set(c.get() + count));
    let _ = BYTES.try_with(|c| c.set(c.get() + bytes));
    let _ = LIVE.try_with(|l| {
        l.set(l.get() + live);
        let _ = PEAK.try_with(|p| p.set(p.get().max(l.get())));
    });
}

fn signed(size: usize) -> i64 {
    i64::try_from(size).unwrap_or(i64::MAX)
}

// SAFETY: every call is the system allocator's, with the caller's arguments; the counters are
// thread-local cells that need no allocation to be touched.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        grew(1, layout.size() as u64, signed(layout.size()));
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        grew(1, layout.size() as u64, signed(layout.size()));
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        grew(0, 0, -signed(layout.size()));
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let more = new_size.saturating_sub(layout.size()) as u64;
        grew(1, more, signed(new_size) - signed(layout.size()));
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: CountingAlloc = CountingAlloc;

/// What the allocator of this thread counted since a [`mark`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Allocated {
    count: u64,
    bytes: u64,
    /// The most bytes live above what was live at the mark.
    peak: u64,
}

struct Mark {
    count: u64,
    bytes: u64,
    live: i64,
}

/// Starts a window: counts from here, and the peak from what is live now.
fn mark() -> Mark {
    let live = LIVE.with(Cell::get);
    PEAK.with(|p| p.set(live));
    Mark {
        count: ALLOCATIONS.with(Cell::get),
        bytes: BYTES.with(Cell::get),
        live,
    }
}

fn since(m: &Mark) -> Allocated {
    Allocated {
        count: ALLOCATIONS.with(Cell::get) - m.count,
        bytes: BYTES.with(Cell::get) - m.bytes,
        peak: u64::try_from(PEAK.with(Cell::get) - m.live).unwrap_or(0),
    }
}

/// What one method of the file system did: calls, bytes read or written, entries listed.
type Method = (u64, u64, u64);

fn fs_counts(fs: &CountingFs) -> BTreeMap<&'static str, Method> {
    fs.snapshot()
        .rows()
        .into_iter()
        .filter(|(_, m)| m.calls > 0)
        .map(|(name, m)| (name, (m.calls, m.bytes, m.items)))
        .collect()
}

/// What one op cost.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Cost {
    fs: BTreeMap<&'static str, Method>,
    visits: Visits,
    allocated: Allocated,
}

/// Which of the three counts of a method a column reads.
type Column = fn(&Method) -> u64;

/// One column of the file system counts, by method.
fn column(
    fs: &BTreeMap<&'static str, Method>,
    of: fn(&Method) -> u64,
) -> BTreeMap<&'static str, u64> {
    // A method that moved no byte and listed nothing is the same as one that was not called
    // for these two columns; the calls column holds the presence.
    fs.iter().map(|(k, m)| (*k, of(m))).collect()
}

impl Cost {
    /// How `self` (the small campaign) and `large` differ, as the words of the table; empty when
    /// the op's cost did not grow.
    fn growth(&self, large: &Cost) -> Vec<&'static str> {
        let mut grew = Vec::new();
        let columns: [(&str, Column); 3] = [
            ("fs calls", |m| m.0),
            ("fs bytes", |m| m.1),
            ("fs entries", |m| m.2),
        ];
        for (i, (word, of)) in columns.into_iter().enumerate() {
            let nonzero = |fs: &BTreeMap<&'static str, Method>| {
                let mut c = column(fs, of);
                if i > 0 {
                    c.retain(|_, v| *v != 0);
                }
                c
            };
            if nonzero(&self.fs) != nonzero(&large.fs) {
                grew.push(word);
            }
        }
        let (a, b) = (self.visits, large.visits);
        if (a.campaign, a.state) != (b.campaign, b.state) {
            grew.push("visits");
        }
        if a.shift != b.shift {
            grew.push("shift");
        }
        let (a, b) = (self.allocated, large.allocated);
        if a.count.abs_diff(b.count) > ALLOCATION_SLACK {
            grew.push("allocations");
        }
        if a.bytes.abs_diff(b.bytes) > BYTES_SLACK {
            grew.push("bytes allocated");
        }
        if a.peak.abs_diff(b.peak) > BYTES_SLACK {
            grew.push("peak bytes");
        }
        grew
    }
}

// ---------------------------------------------------------------------------------------------
// The campaigns

/// The neighbourhood at the back: a directory under the root with two leaves, a directory inside
/// it, and a spare directory, the shape of what `start()` has at the front.
fn far() -> Vec<Node> {
    vec![
        dir_n(BACK.dir, "far", Some(1), "zz"),
        leaf_n(BACK.leaf, "alpha", BACK.dir, "V"),
        leaf_n(BACK.other, "beta", BACK.dir, "k"),
        dir_n(BACK.inner, "inner", Some(BACK.dir), "t"),
        dir_n(BACK.spare, "spare", Some(1), "zy"),
    ]
}

/// `n` nodes: the front neighbourhood (`start()`), the back one, a chain of directories, the
/// directory `pad` and as many leaves in it as make `n`. The ops never name the padding.
fn sized(n: u32) -> Vec<Node> {
    let mut nodes = start();
    nodes.extend(far());
    nodes.push(dir_n(PAD, "pad", Some(1), "z"));
    nodes.push(dir_n(CHAIN, "chain", Some(1), "y"));
    for k in 1..=DEPTH {
        nodes.push(dir_n(CHAIN + k, &format!("c{k}"), Some(CHAIN + k - 1), "V"));
    }
    let padding = n - u32::try_from(nodes.len()).unwrap();
    nodes.extend((0..padding).map(padded));
    nodes
}

/// Pad leaf `i`: every second one links to the one before it, every eighth carries a key the
/// format does not know (a warning of its file).
fn padded(i: u32) -> Node {
    let mut leaf = leaf_n(PAD_FIRST + i, &format!("p{i}"), PAD, "V");
    if i > 0 && i & 1 == 0 {
        leaf = step_reference(leaf, PAD_FIRST + i - 1);
    }
    if let Node::Leaf(l) = &mut leaf
        && i & 7 == 3
    {
        l.extra.insert("zzz".into(), 1.into());
    }
    leaf
}

struct Bench {
    _disk: Disk,
    root: PathBuf,
    store: CachedCampaign,
    fs: Arc<CountingFs>,
}

fn bench(n: u32) -> Bench {
    let disk = Disk::with(&sized(n));
    // A repository with no file in it: the git stamp is there to move (`write after a git move`).
    git(&disk.root, &["init", "-b", "main"]);
    git(&disk.root, &["commit", "--allow-empty", "-m", "base"]);
    let counting = Arc::new(CountingFs::new());
    let fs: Arc<dyn Fs + Send + Sync> = Arc::clone(&counting) as Arc<dyn Fs + Send + Sync>;
    let store =
        CachedCampaign::open(&disk.root, &name("demo"), seeded_options(7, Some(fs))).unwrap();
    Bench {
        root: disk.root.clone(),
        _disk: disk,
        store,
        fs: counting,
    }
}

impl Bench {
    /// Does `op`, and counts what it cost. What the watcher still has to deliver of the ops
    /// before it is delivered first, outside the count.
    fn measure(&mut self, op: impl FnOnce(&mut CachedCampaign)) -> Cost {
        // What the op before this one left in the watcher is reread by a read, not by this write.
        self.settle();
        self.measure_unread(op)
    }

    /// [`Bench::measure`] without the read: what the watcher holds is the write's to reread.
    fn measure_unread(&mut self, op: impl FnOnce(&mut CachedCampaign)) -> Cost {
        after_delivery(&mut self.store);
        self.fs.reset();
        let _ = take();
        let started = mark();
        let paused = rdm_engine::store::tick_pauses();
        op(&mut self.store);
        let paused = rdm_engine::store::tick_pauses() - paused;
        let mut fs = fs_counts(&self.fs);
        without_tick_stats(&mut fs, paused);
        Cost {
            allocated: since(&started),
            visits: take(),
            fs,
        }
    }

    /// Another writer makes a one-record write to the campaign, then `op` is done here, and what is
    /// counted is only what this thread did while it held the `Writer` lock (`lock::hold_probe`): the
    /// file system's calls, the visits and the allocations between the two edges of the hold.
    fn measure_held(&mut self, op: impl FnOnce(&mut CachedCampaign)) -> Cost {
        self.another_writes();
        self.measure_lock(op)
    }

    /// [`Bench::measure_held`] with everything the op does counted: the views it brings up to the
    /// other writer's files, which `State::apply` does in O(changes), off the lock.
    fn measure_after_other(&mut self, op: impl FnOnce(&mut CachedCampaign)) -> Cost {
        self.another_writes();
        self.measure_unread(op)
    }

    fn another_writes(&self) {
        // Each handle its own seed: two with the same one would draw the same comment id.
        static OTHERS: AtomicU64 = AtomicU64::new(100);
        let seed = OTHERS.fetch_add(1, Ordering::Relaxed);
        let mut other =
            CachedCampaign::open(&self.root, &name("demo"), seeded_options(seed, None)).unwrap();
        other.comment(req(None, None, comment_on(3))).unwrap();
    }

    /// `op`, counted only while this thread holds the `Writer` lock: what a write does under the
    /// lock, which every other writer waits for. What it does before taking it and between two
    /// holds (the catch-up of R2) is not counted.
    fn measure_lock(&mut self, op: impl FnOnce(&mut CachedCampaign)) -> Cost {
        after_delivery(&mut self.store);
        let held = Rc::new(RefCell::new(Held::default()));
        let (state, fs) = (Rc::clone(&held), Arc::clone(&self.fs));
        lock::hold_probe(Some(Box::new(move |edge| {
            let mut h = state.borrow_mut();
            match edge {
                HoldEdge::Taken => {
                    let _ = take();
                    h.fs_at_take = fs_counts(&fs);
                    h.paused_at_take = rdm_engine::store::tick_pauses();
                    h.mark = Some(mark());
                }
                HoldEdge::Released => {
                    let allocated = since(h.mark.as_ref().expect("a hold begins before it ends"));
                    let visits = take();
                    let mut spent = fs_since(&fs_counts(&fs), &h.fs_at_take);
                    without_tick_stats(
                        &mut spent,
                        rdm_engine::store::tick_pauses() - h.paused_at_take,
                    );
                    h.add(spent, visits, allocated);
                }
                // Between a catch-up and its retake nothing is held: nothing to count.
                HoldEdge::Retaking | HoldEdge::CaughtUpLocked => {}
            }
        })));
        op(&mut self.store);
        lock::hold_probe(None);
        let cost = held.borrow_mut().cost.take();
        cost.expect("the op took the writer lock")
    }
}

/// What the probe of the `Writer` hold has counted so far.
#[derive(Default)]
struct Held {
    fs_at_take: BTreeMap<&'static str, Method>,
    paused_at_take: u64,
    mark: Option<Mark>,
    cost: Option<Cost>,
}

/// Takes out of the stats the ones the tick wait made after each of its `paused` pauses (NTFS
/// only): it stats the three record directories again, so their number is how soon the write got
/// there and not the size of the campaign.
fn without_tick_stats(fs: &mut BTreeMap<&'static str, Method>, paused: u64) {
    if let Some(stat) = fs.get_mut("stat") {
        stat.0 -= u64::try_from(rdm_engine::store::RECORD_DIRS).expect("three") * paused;
    }
}

/// `after` less `before`, by method, the methods that were called.
fn fs_since(
    after: &BTreeMap<&'static str, Method>,
    before: &BTreeMap<&'static str, Method>,
) -> BTreeMap<&'static str, Method> {
    after
        .iter()
        .map(|(k, a)| {
            let b = before.get(k).copied().unwrap_or_default();
            (*k, (a.0 - b.0, a.1 - b.1, a.2 - b.2))
        })
        .filter(|(_, m)| m.0 > 0)
        .collect()
}

impl Held {
    /// One more hold: its file system calls, visits and allocations added to the ones before it.
    fn add(&mut self, fs: BTreeMap<&'static str, Method>, visits: Visits, allocated: Allocated) {
        let cost = self.cost.get_or_insert_with(|| Cost {
            fs: BTreeMap::new(),
            visits: Visits::default(),
            allocated: Allocated::default(),
        });
        for (k, m) in fs {
            let e = cost.fs.entry(k).or_default();
            *e = (e.0 + m.0, e.1 + m.1, e.2 + m.2);
        }
        cost.visits.campaign += visits.campaign;
        cost.visits.state += visits.state;
        cost.allocated.count += allocated.count;
        cost.allocated.bytes += allocated.bytes;
        cost.allocated.peak = cost.allocated.peak.max(allocated.peak);
    }
}

type OpFn = fn(&mut Bench, &Site) -> Cost;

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

/// What a create under a directory that does not exist is refused with.
fn is_missing_parent(e: &StoreError) -> bool {
    matches!(
        e,
        StoreError::Invalid {
            rule: Rule::ParentMissing,
            ..
        }
    )
}

/// The ops, in the order [`EXPECTED_OPS`] names them. Each acts on the nodes of one `Site`.
fn ops() -> [OpFn; 20] {
    [
        |b, s| {
            b.measure(|st| {
                let op = edit_goal(st.read().unwrap(), s.leaf, "a new goal");
                st.replace(note(op)).unwrap();
            })
        },
        |b, s| {
            b.measure(|st| {
                st.create(note(create_op(leaf_n(s.fresh, "made", s.dir, "W"), None)))
                    .unwrap();
            })
        },
        |b, s| {
            b.measure(|st| {
                let op = relocate(st, s.fresh, None, Some("renamed"));
                st.move_node(note(op)).unwrap();
            })
        },
        |b, s| {
            b.measure(|st| {
                let op = relocate(st, s.fresh, Some(s.inner), None);
                st.move_node(note(op)).unwrap();
            })
        },
        |b, s| {
            b.measure(|st| {
                st.comment(req(None, None, comment_on(s.leaf))).unwrap();
            })
        },
        |b, s| {
            b.measure(|st| {
                let op = DeleteOp {
                    id: nid(s.fresh),
                    expected_subtree_rev: st.read().unwrap().subtree_rev(&nid(s.fresh)),
                };
                st.delete_subtree(note(op)).unwrap();
            })
        },
        |b, s| {
            b.measure(|st| {
                let mut ops: Vec<Op> = (s.fresh + 10..s.fresh + 15)
                    .map(|n| Op::Create(create_op(leaf_n(n, &format!("b{n}"), s.dir, "W"), None)))
                    .collect();
                ops.extend((0..5).map(|_| Op::Comment(comment_on(s.leaf))));
                st.batch(note(BatchOp {
                    expected_tree_rev: None,
                    ops,
                    dry_run: false,
                }))
                .unwrap();
            })
        },
        |b, s| {
            b.measure(|st| {
                // No directory 77: the create is refused after the request is worked out, and
                // for that reason (a lock or an I/O failure would be the same at both sizes).
                let e = st
                    .create(note(create_op(leaf_n(s.fresh + 1, "lost", 77, "W"), None)))
                    .unwrap_err();
                assert!(is_missing_parent(&e), "refused for another reason: {e:?}");
            })
        },
        |b, s| {
            b.measure(|st| {
                st.batch(note(BatchOp {
                    expected_tree_rev: None,
                    ops: vec![Op::Create(create_op(
                        leaf_n(s.fresh + 2, "dry", s.dir, "W"),
                        None,
                    ))],
                    dry_run: true,
                }))
                .unwrap();
            })
        },
        |b, s| {
            // Another hand rewrites a node file; the cost is the read that sees it, so the watcher
            // is settled before the edit and the measured read is the first to see it.
            b.settle();
            let mut edited = leaf_of(&mut b.store, s.other);
            edited.goal = "edited outside".into();
            let file = b.root.join(node_file(&nid(s.other)));
            std::fs::write(file, encode(&Node::Leaf(edited))).unwrap();
            b.measure_unread(|st| {
                st.read().unwrap();
            })
        },
        |b, s| {
            b.measure(|st| {
                st.create(note(create_op(
                    leaf_n(s.fresh + 20, &format!("wide{}", s.fresh), PAD, "W"),
                    None,
                )))
                .unwrap();
            })
        },
        |b, s| {
            b.measure(|st| {
                let op = relocate(st, s.leaf, Some(PAD), Some(&format!("m{}", s.leaf)));
                st.move_node(note(op)).unwrap();
            })
        },
        |b, s| {
            b.measure(|st| {
                st.create(note(create_op(
                    leaf_n(s.fresh + 21, &format!("deep{}", s.fresh), CHAIN_BOTTOM, "W"),
                    None,
                )))
                .unwrap();
            })
        },
        |b, s| {
            b.measure(|st| {
                let op = relocate(
                    st,
                    s.spare,
                    Some(CHAIN_BOTTOM),
                    Some(&format!("s{}", s.spare)),
                );
                st.move_node(note(op)).unwrap();
            })
        },
        // Counted only while the `Writer` lock is held: what the second writer does under the lock to
        // find the first one's write (`rebuild_if_stale`), which another writer waits for.
        |b, s| {
            b.measure_held(|st| {
                st.comment(req(None, None, comment_on(s.leaf))).unwrap();
            })
        },
        // The next four are a write after something its journal position cannot account for: the
        // fallback (R2) runs off the lock, and what is counted is what the write does under it.
        |b, _| {
            // Other writers' records wrap the ring: the held position is older than the oldest
            // record, a `Gap` however few files they name.
            let journal = rdm_engine::journal::Journal::open(&b.root);
            let dirs = journal
                .position()
                .map_or([None, None, None], |p| p.dir_stats);
            let names: Vec<String> = (0..1_000)
                .map(|i| format!("nodes/n_{:08}.json", i + 1))
                .collect();
            let files: Vec<(&str, Option<FileStat>)> =
                names.iter().map(|n| (n.as_str(), None)).collect();
            for _ in 0..9 {
                journal.append(&files, dirs).unwrap();
            }
            b.measure_lock(|st| {
                st.comment(req(None, None, comment_on(3))).unwrap();
            })
        },
        |b, s| {
            // A file made by hand, which no journal records.
            let file = b.root.join(node_file(&nid(s.fresh + 30)));
            std::fs::write(file, encode(&leaf_n(s.fresh + 30, "byhand", s.dir, "W"))).unwrap();
            b.measure_lock(|st| {
                st.comment(req(None, None, comment_on(s.leaf))).unwrap();
            })
        },
        |b, s| {
            b.store.inject_gap(rdm_engine::Gap::Overflow);
            b.measure_lock(|st| {
                st.comment(req(None, None, comment_on(s.leaf))).unwrap();
            })
        },
        |b, s| {
            static BRANCHES: AtomicU64 = AtomicU64::new(0);
            let branch = format!("moved{}", BRANCHES.fetch_add(1, Ordering::Relaxed));
            git(&b.root, &["switch", "-c", &branch]);
            b.measure_lock(|st| {
                st.comment(req(None, None, comment_on(s.leaf))).unwrap();
            })
        },
        // The same write, counted whole: the views follow the journaled files in O(changes)
        // (`State::apply`), so no rebuild runs, off the lock or under it.
        |b, s| {
            b.measure_after_other(|st| {
                st.comment(req(None, None, comment_on(s.leaf))).unwrap();
            })
        },
    ]
}

/// A file written less than two seconds before a validation is read again by it, until a read
/// finds it older (`cache.rs`, `RACY_WINDOW`). The small campaign is validated within
/// milliseconds of the write and the large one seconds after, so the reads of the two would
/// differ by the clock and not by the size: each op is preceded by a wait that outlasts the
/// window and a read that settles the entries.
const RACY_WAIT: Duration = Duration::from_millis(2_100);

/// How long the watcher must have reported nothing before an op is measured. Windows delivers
/// late and not in step with the marker of `await_delivery`, so the events an op leaves behind
/// reach the next write unless they are waited out; the other platforms have delivered by then.
const QUIET_FOR: Duration = Duration::from_millis(if cfg!(windows) { 500 } else { 50 });

impl Bench {
    fn settle(&mut self) {
        // Reads until the watcher has been quiet for `QUIET_FOR`: a platform that delivers late
        // (Windows) has the events of the op before in the watcher some time after its marker, and
        // each read is what rereads them. A quiet read makes no call at all.
        let (began, mut quiet_since) = (Instant::now(), Instant::now());
        while began.elapsed() < Duration::from_secs(60) {
            after_delivery(&mut self.store);
            self.fs.reset();
            self.store.read().unwrap();
            if !fs_counts(&self.fs).is_empty() {
                quiet_since = Instant::now();
            } else if quiet_since.elapsed() >= QUIET_FOR {
                return;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        panic!("the watcher never went quiet");
    }
}

/// Every op in both campaigns and both neighbourhoods: its cost at the two sizes, front first.
fn costs() -> Vec<Vec<(Cost, Cost)>> {
    let (mut small, mut large) = (bench(SMALL), bench(LARGE));
    // The first write of a campaign creates its scratch files and its snapshot: one write and a
    // second, so that neither is in a measured op.
    for b in [&mut small, &mut large] {
        b.store.comment(req(None, None, comment_on(3))).unwrap();
        b.store.comment(req(None, None, comment_on(3))).unwrap();
    }
    let mut all = Vec::new();
    for op in ops() {
        let mut both = Vec::new();
        for (_, site) in SITES {
            std::thread::sleep(RACY_WAIT);
            small.settle();
            large.settle();
            both.push((op(&mut small, &site), op(&mut large, &site)));
        }
        all.push(both);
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

/// Every word of growth of an op in either neighbourhood, once, in the order they appear.
fn grown(pairs: &[(Cost, Cost)]) -> Vec<&'static str> {
    let mut words = Vec::new();
    for (small, large) in pairs {
        for w in small.growth(large) {
            if !words.contains(&w) {
                words.push(w);
            }
        }
    }
    words
}

#[test]
fn op_cost_does_not_grow_with_the_campaign() {
    let measured = costs();
    let mut report = String::from("op | site | small | large | grows in\n");
    let mut wrong = Vec::new();
    let mut expected_red = Vec::new();
    let mut alloc_red = Vec::new();
    for ((label, expected), pairs) in EXPECTED_OPS.iter().zip(&measured) {
        for ((site, _), (small, large)) in SITES.iter().zip(pairs) {
            let (a, b) = (small.allocated, large.allocated);
            report += &format!(
                "{label} | {site} | fs {:?} visits {:?} allocs {}/{}B/peak {}B | fs {:?} visits {:?} allocs {}/{}B/peak {}B | {}\n",
                small.fs,
                small.visits,
                a.count,
                a.bytes,
                a.peak,
                large.fs,
                large.visits,
                b.count,
                b.bytes,
                b.peak,
                small.growth(large).join(", "),
            );
        }
        let words = grown(pairs);
        let main: Vec<&str> = words
            .iter()
            .copied()
            .filter(|w| *w != "shift" && !ALLOCATION_WORDS.contains(w))
            .collect();
        let allocs: Vec<&str> = words
            .iter()
            .copied()
            .filter(|w| ALLOCATION_WORDS.contains(w))
            .collect();
        let (_, expected_alloc) = EXPECTED_ALLOC
            .iter()
            .find(|(l, _)| l == label)
            .expect("every op has an allocation row");
        wrong
            .extend(verdict(label, *expected_alloc, &allocs).map(|w| format!("{w} (allocations)")));
        if *expected_alloc == Red {
            alloc_red.push(*label);
        }
        wrong.extend(verdict(label, *expected, &main));
        let shifts: &[&str] = if words.contains(&"shift") {
            &["shift"]
        } else {
            &[]
        };
        let (_, expected_shift) = EXPECTED_SHIFT
            .iter()
            .find(|(l, _)| l == label)
            .expect("every op has a shift row");
        wrong.extend(verdict(label, *expected_shift, shifts).map(|w| format!("{w} (memmoves)")));
        if *expected_shift == Red {
            expected_red.push(*label);
        }
    }
    eprintln!(
        "expected red, for snapshot_layout4 (the snapshot decodes every warning): {alloc_red:?}"
    );
    eprintln!("expected red, for derived_views (memmoves of the sorted tables): {expected_red:?}");
    eprintln!("{report}");
    assert!(wrong.is_empty(), "{}\n{report}", wrong.join("\n"));
}

// ---------------------------------------------------------------------------------------------
// The guard's own guards: what the comparison, the counters and the campaigns must do for the
// table to mean anything. They run in no time.

#[test]
fn the_table_is_strict_in_both_directions() {
    assert_eq!(EXPECTED_OPS.len(), ops().len());
    assert!(
        EXPECTED_OPS
            .iter()
            .zip(&EXPECTED_SHIFT)
            .all(|(a, b)| a.0 == b.0)
    );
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

fn base_cost() -> Cost {
    Cost {
        fs: BTreeMap::from([("read", (3, 100, 0)), ("list_dir", (1, 0, 8))]),
        visits: Visits::default(),
        allocated: Allocated {
            count: 1_000,
            bytes: 100_000,
            peak: 50_000,
        },
    }
}

#[test]
fn growth_is_judged_on_each_count_and_the_slacks_are_exact() {
    let base = base_cost();
    assert!(base.growth(&base.clone()).is_empty());
    let more = |f: &dyn Fn(&mut Cost)| {
        let mut c = base.clone();
        f(&mut c);
        base.growth(&c)
    };
    assert_eq!(
        more(&|c| {
            c.fs.insert("read", (4, 100, 0));
        }),
        ["fs calls"]
    );
    assert_eq!(
        more(&|c| {
            c.fs.insert("stat", (3, 0, 0));
        }),
        ["fs calls"]
    );
    assert_eq!(
        more(&|c| {
            c.fs.insert("read", (3, 100 + 1, 0));
        }),
        ["fs bytes"],
        "one more byte read by the same number of calls is growth"
    );
    assert_eq!(
        more(&|c| {
            c.fs.insert("list_dir", (1, 0, 9));
        }),
        ["fs entries"],
        "a listing of more names by the same number of calls is growth"
    );
    assert_eq!(more(&|c| c.visits.state = 1), ["visits"]);
    assert_eq!(more(&|c| c.visits.shift = 1), ["shift"]);
    assert_eq!(more(&|c| c.visits.campaign = 1), ["visits"]);
    assert!(more(&|c| c.allocated.count += ALLOCATION_SLACK).is_empty());
    assert_eq!(
        more(&|c| c.allocated.count += ALLOCATION_SLACK + 1),
        ["allocations"]
    );
    assert_eq!(
        more(&|c| c.allocated.count -= ALLOCATION_SLACK + 1),
        ["allocations"],
        "a campaign that allocates less is a different cost too"
    );
    assert!(more(&|c| c.allocated.bytes += BYTES_SLACK).is_empty());
    assert_eq!(
        more(&|c| c.allocated.bytes += BYTES_SLACK + 1),
        ["bytes allocated"],
        "one buffer as large as the campaign is one allocation and many bytes"
    );
    assert!(more(&|c| c.allocated.peak += BYTES_SLACK).is_empty());
    assert_eq!(
        more(&|c| c.allocated.peak += BYTES_SLACK + 1),
        ["peak bytes"]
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
    // The marks of the amendments are kept per node (`State::marks`), so the amendments are no
    // longer walked: only the warnings of the files are.
    assert!(!store.read().unwrap().amendments().is_empty());
    let _ = take();
    drop(store.read().unwrap().diagnostics());
    assert_eq!(
        take().state,
        unknown,
        "diagnostics() walks the warnings of the files and no amendment"
    );
}

#[test]
fn a_create_no_longer_clones_or_walks_the_campaign_and_the_counters_say_so() {
    // The clones and the memmoves of the sorted tables are counted by `visit_n`, by length.
    let disk = Disk::with(&sized(SMALL));
    let mut store =
        CachedCampaign::open(&disk.root, &name("demo"), seeded_options(7, None)).unwrap();
    store.comment(req(None, None, comment_on(3))).unwrap();
    // The first comment made `_comments`: its appearance is a watcher gap (a catch-up off the
    // lock, which this count would hold) once the OS has delivered it.
    after_delivery(&mut store);
    store.read().unwrap();
    let _ = take();
    store
        .create(note(create_op(leaf_n(2, "twin", 5, "W"), None)))
        .unwrap_err();
    let refused = take().state;
    let _ = take();
    store
        .create(note(create_op(leaf_n(31, "made", 2, "W"), None)))
        .unwrap();
    let created = take();
    // The batch runs in place under an undo log: the campaign is neither cloned nor walked, and no
    // node check runs under the lock (the state counter holds the few rows the write reads; the
    // cache's memmoves are counted apart, as `Shift`).
    assert!(
        created.campaign < u64::from(SMALL),
        "a create no longer walks the whole campaign: {created:?}"
    );
    assert!(
        created.state < u64::from(SMALL) && refused < u64::from(SMALL),
        "no node check under the lock: {created:?} {refused}"
    );
}

#[test]
fn the_allocator_counts_the_allocations_bytes_and_peak_of_this_thread_only() {
    let m = mark();
    let one: Vec<u8> = Vec::with_capacity(1 << 20);
    let a = since(&m);
    assert_eq!(a.count, 1, "one buffer is one allocation");
    assert!(a.bytes >= 1 << 20, "and a megabyte: {a:?}");
    assert!(a.peak >= 1 << 20);
    drop(one);
    let m = mark();
    let mut text = String::new();
    for i in 0..20_000 {
        write!(text, "{i}").unwrap();
    }
    let grown = since(&m);
    assert!(
        grown.count < 40,
        "a streamed string reallocates only a few times: {grown:?}"
    );
    assert!(
        grown.bytes >= text.len() as u64,
        "but its bytes are the campaign's: {grown:?}"
    );
    drop(text);
    let m = mark();
    let spare = vec![0u8; 4096];
    drop(spare);
    let freed = since(&m);
    assert_eq!(freed.peak, 4096, "the peak is what was live at most");
    let m = mark();
    std::thread::spawn(|| (0..1_000).map(Box::new).collect::<Vec<_>>())
        .join()
        .unwrap();
    assert!(
        since(&m).count < 100,
        "another thread's allocations are not counted"
    );
}

#[test]
fn the_counting_fs_counts_bytes_and_entries() {
    let disk = Disk::with(&start());
    let fs = CountingFs::new();
    let names = fs.list_dir(&disk.root.join("nodes")).unwrap();
    let file = disk.root.join(node_file(&nid(3)));
    let bytes = fs.read(&file).unwrap();
    let counted = fs_counts(&fs);
    assert_eq!(counted["list_dir"], (1, 0, names.len() as u64));
    assert_eq!(counted["read"], (1, bytes.len() as u64, 0));
    assert!(names.len() > 3);
}

/// The first and the last id of what a `Site` names.
fn ids(site: &Site) -> (u32, u32) {
    let all = [
        site.dir,
        site.leaf,
        site.other,
        site.inner,
        site.spare,
        site.fresh,
        site.fresh + 21,
    ];
    (*all.iter().min().unwrap(), *all.iter().max().unwrap())
}

#[test]
fn the_two_neighbourhoods_sit_on_either_side_of_the_padding_at_both_sizes() {
    let (_, front_last) = ids(&FRONT);
    let (back_first, _) = ids(&BACK);
    for n in [SMALL, LARGE] {
        let nodes = sized(n);
        assert_eq!(nodes.len(), n as usize);
        let held: BTreeSet<_> = nodes.iter().map(|x| x.id().clone()).collect();
        let pad: Vec<u32> = (0..n)
            .map(|i| PAD_FIRST + i)
            .filter(|id| held.contains(&nid(*id)))
            .collect();
        assert!(pad.len() > 100);
        assert!(
            front_last < *pad.first().unwrap(),
            "the front sites sort first"
        );
        assert!(
            back_first > *pad.last().unwrap() && back_first > CHAIN_BOTTOM,
            "the back sites sort last"
        );
    }
}

#[test]
fn a_scan_that_stops_at_its_hit_is_seen_from_the_back_and_not_from_the_front() {
    let visits_to_find = |n: u32, target: u32| {
        let campaign = Campaign::open(sized(n), &name("demo")).unwrap().campaign;
        let _ = take();
        assert!(campaign.nodes().any(|x| x.id() == &nid(target)));
        take().campaign
    };
    assert_eq!(
        visits_to_find(SMALL, FRONT.leaf),
        visits_to_find(LARGE, FRONT.leaf),
        "a search from the front looks equally cheap at both sizes"
    );
    assert!(
        visits_to_find(LARGE, BACK.leaf) > 100 * visits_to_find(SMALL, FRONT.leaf),
        "and from the back it pays the campaign"
    );
}

/// Bug caught: the name check of a create and of a move walked every sibling of the parent to
/// compare names (`write.rs`), so a refusal in a wide directory cost the directory. It asks the
/// `(parent, name)` index now, whose group is the nodes that already carry the name. The padding
/// of the large campaign is one directory of 16 000 leaves, the first of them named `p0`; a create
/// and a move take that name and are refused at the check, before anything reads the siblings, so
/// what they count is the check and not the placement or the validation.
#[test]
fn a_name_collision_in_a_wide_directory_costs_the_group_and_not_the_siblings() {
    let refused = |e: &StoreError| {
        matches!(
            e,
            StoreError::Invalid {
                rule: Rule::NameCollision,
                ..
            }
        )
    };
    let mut counts = Vec::new();
    for n in [SMALL, LARGE] {
        let mut b = bench(n);
        b.store.comment(req(None, None, comment_on(3))).unwrap();
        b.store.comment(req(None, None, comment_on(3))).unwrap();
        std::thread::sleep(RACY_WAIT);
        b.settle();
        let created = b.measure(|st| {
            let op = create_op(leaf_n(FRONT.fresh, "p0", PAD, "W"), None);
            assert!(refused(&st.create(note(op)).unwrap_err()));
        });
        let moved = b.measure(|st| {
            let op = relocate(st, FRONT.leaf, Some(PAD), Some("p0"));
            assert!(refused(&st.move_node(note(op)).unwrap_err()));
        });
        counts.push([created.visits, moved.visits]);
    }
    for (what, (small, large)) in ["create", "move"]
        .into_iter()
        .zip(counts[0].iter().zip(&counts[1]))
    {
        assert_eq!(
            (small.campaign, small.state),
            (large.campaign, large.state),
            "a refused {what} in a wide directory walks the directory"
        );
    }
}

/// Bug caught: the order key of a node placed last (the default) was worked out from a listing of
/// every sibling of the parent (`write.rs`, `siblings`), so a create or a move into a wide
/// directory cost the directory in visits and allocations. `bounds` finds the neighbour from the
/// end of the sorted children now. The two rows of the table still read red for the log of the
/// width in the index of the children (`derived_views`'), which is why this asks the State
/// visits alone, and the file system, to be equal at both sizes. Seen red with `bounds` replaced by
/// the listing.
#[test]
fn a_placement_in_a_wide_directory_visits_no_sibling() {
    let mut counts = Vec::new();
    for n in [SMALL, LARGE] {
        let mut b = bench(n);
        b.store.comment(req(None, None, comment_on(3))).unwrap();
        b.store.comment(req(None, None, comment_on(3))).unwrap();
        std::thread::sleep(RACY_WAIT);
        b.settle();
        let created = b.measure(|st| {
            let op = create_op(leaf_n(FRONT.fresh + 30, "placed", PAD, "W"), None);
            st.create(note(op)).unwrap();
        });
        std::thread::sleep(RACY_WAIT);
        b.settle();
        let moved = b.measure(|st| {
            let op = relocate(st, FRONT.leaf, Some(PAD), Some("placed-by-move"));
            st.move_node(note(op)).unwrap();
        });
        counts.push([created, moved]);
    }
    for (what, (small, large)) in ["create", "move"]
        .into_iter()
        .zip(counts[0].iter().zip(&counts[1]))
    {
        assert_eq!(
            small.visits.state, large.visits.state,
            "a {what} into a wide directory visits its siblings"
        );
        assert_eq!(
            small.fs, large.fs,
            "a {what} into a wide directory reads its siblings"
        );
    }
}

/// The sources of the crates the engine's counters live in, outside the watcher, which owns the
/// one thread the engine starts.
fn product_sources() -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }
    let engine = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let schema = engine.join("../../rdm-schema/src");
    let mut files = Vec::new();
    walk(&engine, &mut files);
    walk(&schema, &mut files);
    files.retain(|f| {
        let name = f.file_name().unwrap().to_string_lossy();
        !f.components().any(|c| c.as_os_str() == "watch") && name != "watch.rs"
    });
    files
}

/// The first of the words that starts a thread on a line of `source` that is not a comment.
fn thread_start(source: &str) -> Option<&'static str> {
    const WORDS: [&str; 4] = ["thread::spawn", "thread::scope", "thread::Builder", "rayon"];
    // The unit tests at the end of a file may start threads: they are not the product.
    let product = source
        .find("#[cfg(test)]")
        .or_else(|| source.find("#[cfg(all(test"))
        .map_or(source, |at| &source[..at]);
    product
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .find_map(|l| WORDS.into_iter().find(|w| l.contains(w)))
}

/// The counters of this guard are per thread, so work moved to another thread would not be
/// counted at all. A leaf that needs a thread must change this guard, knowingly.
#[test]
fn no_product_code_spawns_a_thread_outside_the_watcher() {
    let files = product_sources();
    assert!(files.len() > 20, "the sources were found");
    for f in files {
        let source = std::fs::read_to_string(&f).unwrap();
        assert_eq!(
            thread_start(&source),
            None,
            "{} starts a thread, and the counters would not see its work",
            f.display()
        );
    }
    assert_eq!(
        thread_start("std::thread::spawn(|| 1);"),
        Some("thread::spawn")
    );
    assert_eq!(thread_start("// thread::spawn is not used"), None);
}
