//! Guards of the shared snapshot that the oracle of `cache.rs` cannot hold. That oracle runs the
//! snapshot's reader, one kept open and one opened after each change, against a cold open; these
//! rows hold what it does not see: a page torn by a writer that died, changes the OS did not report,
//! a lock the reader could not get, and one process building the snapshot for all.

mod common;

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};
use std::time::{Duration, Instant};

use common::campaign::*;
use common::hooked::{At, observing, options_with};
use common::ops::create_op;
use common::reader_after_delivery;
use rdm_engine::cache::CachedCampaign;
use rdm_engine::lock::Lock;
use rdm_engine::snapshot::{
    Answer, SnapshotReader, plant_foreign_hash, plant_old_layout, plant_torn_page,
};
use rdm_engine::store::Options;
use rdm_schema::ops::{CommentOp, CreateOp};

/// Bug caught: a reader that trusts the bytes of a page without the stamp the table promised. A
/// writer that died after it stamped a page and before it finished its bytes leaves a page whose
/// stamp is new and whose first half is garbage; no root names that stamp. The reader must see the
/// stamp disagree, start again, and then give the snapshot up for a store of its own, with the right
/// answer. The bundle checksum would also reject the bytes, so the guard reads the counters: it is
/// the stamp that stopped the read, and no garbled bundle reached its checksum.
#[test]
fn a_torn_page_is_stopped_by_its_stamp() {
    let disk = Disk::with(&base());
    let mut writer = CachedCampaign::open(&disk.root, &name("demo"), Options::default()).unwrap();
    writer.publish_snapshot().unwrap();
    let mut reader = SnapshotReader::open(&disk.root, &name("demo"), Options::default()).unwrap();
    assert!(!reader.is_fallback(), "the reader found the snapshot");
    let want = reader.node(&nid(3)).unwrap().value;

    plant_torn_page(&disk.root, &nid(3)).unwrap();
    let got = reader.node(&nid(3)).unwrap();

    assert_eq!(got.value, want, "the answer is the node as it is on disk");
    let stats = reader.stats();
    assert!(
        stats.stamp_retries > 0,
        "the stamp check saw the torn page: {stats:?}"
    );
    assert_eq!(
        stats.checksum_failures, 0,
        "no torn bytes reached a checksum: {stats:?}"
    );
    assert!(reader.is_fallback(), "the reader gave the torn snapshot up");
}

/// Bug caught: a stream of writes closer together than the grace never has a quiet gap, so no page
/// that a newer generation replaced is ever written again and the snapshot grows by every page a
/// write replaced, for as long as the stream lasts (a create replaces a dozen at 16 000 nodes).
/// Pages this process replaced more than the grace ago are written again: once the grace has
/// passed, the file stops growing, though no write is ever 40 ms apart from the last.
#[test]
fn a_steady_stream_of_writes_does_not_grow_the_snapshot_without_bound() {
    let disk = Disk::with(&base());
    let options = Options {
        snapshot_grace: Duration::from_millis(40),
        ..Options::default()
    };
    let mut writer = CachedCampaign::open(&disk.root, &name("demo"), options).unwrap();
    writer.publish_snapshot().unwrap();
    let length = || std::fs::metadata(disk.path(".rdm/snapshot")).unwrap().len();
    let mut create = |n: u32| {
        let node = leaf_n(100 + n, &format!("steady-{n}"), 2, "x");
        let op = CreateOp {
            node,
            position: None,
        };
        writer.create(req(Some("steady"), None, op)).unwrap();
        std::thread::sleep(Duration::from_millis(3));
    };
    // The first write has no page to reuse, so what it adds is what one write replaces. Once the
    // stream has settled the file holds the pages of the writes still inside the grace, and how
    // many those are depends on the host's pace: a Windows write takes 25 ms against 8 ms elsewhere,
    // and one write more or fewer inside a window moves the file by that many pages (one run in
    // twenty grew five pages on windows-latest). The bound is two writes' worth of that; without
    // reuse 15 more writes would add fifteen.
    let before = length();
    create(0);
    let per_write = length() - before;
    (1..15).for_each(&mut create);
    let settled = length();
    (15..30).for_each(&mut create);
    assert!(
        length() <= settled + 2 * per_write,
        "the snapshot grew from {settled} to {} bytes over 15 more writes, one write replaces {per_write}",
        length()
    );
}

/// Bug caught: a read that relies on the watcher, or on a publish, to learn of a change. Edits the
/// OS reported to nobody (the reader's watcher is refused) and that no writer published: a hand edit
/// is seen by the first read of that node from the signature of its file (one light republish takes
/// it), and a comment another process wrote is in the first `comments_of` after it, not flagged
/// stale, because with no report to go by the reader looks at the directory.
#[test]
fn an_edit_and_a_comment_the_watcher_did_not_report_are_seen() {
    let disk = Disk::with(&base());
    age(&disk.root);
    let mut reader = SnapshotReader::open(&disk.root, &name("demo"), Options::default()).unwrap();
    reader.refuse_watch();
    let before = reader.rev(&nid(3)).unwrap().value;
    assert_eq!(reader.comments_of(&nid(3)).unwrap().value, Some(vec![]));

    rewrite_in_place(&disk.path(&file(3)), "a goal", "an edited goal");
    let node = reader.node(&nid(3)).unwrap();
    assert!(!node.stale);
    let Some(rdm_schema::stored::Node::Leaf(leaf)) = node.value else {
        panic!("node 3 is a leaf");
    };
    assert_eq!(leaf.goal, "an edited goal");
    assert_ne!(reader.rev(&nid(3)).unwrap().value, before);
    assert!(!reader.is_fallback());
    assert_eq!(
        reader.stats().republishes,
        1,
        "one light republish took the edit"
    );

    let mut other = CachedCampaign::open(&disk.root, &name("demo"), Options::default()).unwrap();
    other
        .comment(req(
            None,
            None,
            CommentOp {
                node_id: nid(3),
                text: vec!["new".into()],
            },
        ))
        .unwrap();
    let got = reader.comments_of(&nid(3)).unwrap();
    assert!(!got.stale);
    assert_eq!(got.value.map(|c| c.len()), Some(1), "the new comment file");
}

fn cold_tree_rev(disk: &Disk) -> rdm_schema::ids::TreeRev {
    let mut cold = CachedCampaign::open(&disk.root, &name("demo"), Options::default()).unwrap();
    cold.read().unwrap().tree_rev()
}

/// A snapshot published over the aged files of `disk`, by a handle that is then dropped.
fn published(disk: &Disk) {
    let mut writer = CachedCampaign::open(&disk.root, &name("demo"), Options::default()).unwrap();
    writer.publish_snapshot().unwrap();
}

/// Bug caught (fix round 1, finding 1): names the watcher reported, drained by a call whose
/// republish then ran out of lock wait, are lost, and the next call about the tree answers the old
/// snapshot without a flag. With the lock held by another process the call is stale; once it is
/// free the next tree call is exact.
#[test]
fn a_change_seen_before_a_lock_timeout_is_not_lost() {
    let disk = Disk::with(&base());
    age(&disk.root);
    let options = Options {
        lock_timeout: Duration::from_millis(50),
        ..Options::default()
    };
    let mut reader = SnapshotReader::open(&disk.root, &name("demo"), options).unwrap();
    reader.tree_rev().unwrap();

    rewrite_in_place(&disk.path(&file(3)), "a goal", "an edited goal");
    reader_after_delivery(&mut reader);
    let lock = Lock::acquire(&disk.root, Duration::ZERO, b"test").unwrap();
    assert!(reader.tree_rev().unwrap().stale, "the lock was not free");
    drop(lock);

    let got = reader.tree_rev().unwrap();
    assert!(!got.stale);
    assert_eq!(got.value, cold_tree_rev(&disk), "the edit is in the answer");
}

/// Bug caught (rerun, `conc_procs_p30_w1`): a read made while a writer holds the lock waited for
/// the lock, and thirty readers queuing for it starved the writer into `Locked`. The writer holds
/// the lock and has changed a node file it has not published yet; a reader's call about that node
/// returns at once with the snapshot as published, not waiting for the writer, and once the writer
/// is done the next call has the change.
#[test]
fn a_read_during_a_write_serves_the_published_snapshot_and_does_not_wait() {
    let disk = Disk::with(&base());
    age(&disk.root);
    let timeout = Duration::from_secs(30);
    let options = Options {
        lock_timeout: timeout,
        ..Options::default()
    };
    let mut reader = SnapshotReader::open(&disk.root, &name("demo"), options).unwrap();
    let goal = |got: Answer<Option<rdm_schema::stored::Node>>| match got.value {
        Some(rdm_schema::stored::Node::Leaf(leaf)) => leaf.goal,
        _ => panic!("node 3 is a leaf"),
    };
    assert_eq!(goal(reader.node(&nid(3)).unwrap()), "a goal");

    let writer = Lock::acquire(&disk.root, Duration::ZERO, b"writer").unwrap();
    rewrite_in_place(&disk.path(&file(3)), "a goal", "an edited goal");
    // A read that waited for the lock would wait the whole timeout, as the writer never lets go
    // inside the call: a read that returns inside it did not wait.
    let began = Instant::now();
    let got = reader.node(&nid(3)).unwrap();
    assert!(
        began.elapsed() < timeout,
        "the read waited {:?} for the writer's lock",
        began.elapsed()
    );
    assert_eq!(goal(got), "a goal", "the published snapshot");
    drop(writer);

    let got = reader.node(&nid(3)).unwrap();
    assert!(!got.stale);
    assert_eq!(goal(got), "an edited goal");
}

/// Bug caught (finding 3, and the open path): a structural change an outside process made, a
/// snapshot of another hash or of the previous layout that every reader finds as it opens, is built
/// by each reader that notices it, a store of its own each. The layout case is the v2 file a
/// release leaves on disk: it goes down the rebuild path, never to an error or a store of its own. The reads are slowed so that the readers meet at the lock;
/// exactly one builds and the others find the result, holding no store, after an answer or two
/// flagged stale.
#[test]
fn one_process_builds_after_an_outside_create_or_a_foreign_snapshot() {
    for case in ["create", "hash", "layout"] {
        let foreign = case != "create";
        let disk = Disk::with(&base());
        age(&disk.root);
        published(&disk);
        match case {
            "hash" => plant_foreign_hash(&disk.root).unwrap(),
            "layout" => plant_old_layout(&disk.root).unwrap(),
            _ => {}
        }
        let (n, builds) = (4, Arc::new(AtomicUsize::new(0)));
        let node_reads = Arc::new(AtomicUsize::new(0));
        let (opened, changed) = (Arc::new(Barrier::new(n + 1)), Arc::new(Barrier::new(n + 1)));
        std::thread::scope(|scope| {
            let handles: Vec<_> = (0..n)
                .map(|_| {
                    let (root, builds) = (disk.root.clone(), Arc::clone(&builds));
                    let (opened, changed) = (Arc::clone(&opened), Arc::clone(&changed));
                    let reads = Arc::clone(&node_reads);
                    scope.spawn(move || {
                        let slow = observing(move |at, p| {
                            if at == At::Read {
                                std::thread::sleep(Duration::from_millis(40));
                                if p.ends_with(file(3)) {
                                    reads.fetch_add(1, Ordering::SeqCst);
                                }
                            }
                        });
                        let mut reader =
                            SnapshotReader::open(&root, &name("demo"), options_with(slow)).unwrap();
                        opened.wait();
                        changed.wait();
                        reader_after_delivery(&mut reader);
                        // A reader that does not win the lock answers stale from the snapshot as
                        // published and finds the winner's build on a later call: it never waits.
                        let mut got = reader.tree_rev().unwrap();
                        for _ in 0..1000 {
                            if !got.stale {
                                break;
                            }
                            std::thread::sleep(Duration::from_millis(20));
                            got = reader.tree_rev().unwrap();
                        }
                        builds.fetch_add(
                            usize::try_from(reader.stats().full_publishes).unwrap(),
                            Ordering::SeqCst,
                        );
                        assert!(!reader.is_fallback());
                        got
                    })
                })
                .collect();
            opened.wait();
            if !foreign {
                disk.write(&leaf_n(9, "gamma", 2, "x"));
            }
            changed.wait();
            let want = cold_tree_rev(&disk);
            for h in handles {
                let got = h.join().unwrap();
                assert!(!got.stale);
                assert_eq!(got.value, want);
            }
        });
        assert_eq!(
            builds.load(Ordering::SeqCst),
            1,
            "one build, not one each ({case})"
        );
        if foreign {
            assert_eq!(
                node_reads.load(Ordering::SeqCst),
                1,
                "one store read the files, the others held none"
            );
        }
    }
}

/// Bug caught (rerun, `conc_procs_p*_w1` after another cell): a reader that rebuilt the snapshot
/// after a change of shape held the writer lock for the whole rebuild, and the writer failed with
/// `Locked`. A node created outside makes the reader rebuild, slowed so that it lasts over half a
/// second; once it holds a lock, a writer with a 200 ms lock wait writes a comment. It must get the
/// lock: the timeout bounds the wait, so the write's own duration (slow on a CI runner) is not timed.
#[test]
fn a_writer_does_not_wait_while_a_reader_rebuilds_after_a_change_of_shape() {
    let disk = Disk::with(&base());
    age(&disk.root);
    published(&disk);
    let slow = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&slow);
    let hook = observing(move |at, _| {
        if at == At::Read && flag.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(100));
        }
    });
    let mut reader = SnapshotReader::open(&disk.root, &name("demo"), options_with(hook)).unwrap();
    let options = Options {
        lock_timeout: Duration::from_millis(200),
        ..Options::default()
    };
    let mut writer = CachedCampaign::open(&disk.root, &name("demo"), options).unwrap();
    disk.write(&leaf_n(9, "gamma", 2, "x"));
    reader_after_delivery(&mut reader);
    slow.store(true, Ordering::SeqCst);
    std::thread::scope(|scope| {
        let rebuilding = scope.spawn(|| reader.tree_rev().unwrap());
        let held = |name: &str| disk.path(".rdm").join(name).exists();
        let until = Instant::now() + Duration::from_secs(5);
        while !(held("holder.json") || held("builder.json")) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(2));
        }
        let op = CommentOp {
            node_id: nid(3),
            text: vec!["during".into()],
        };
        writer
            .comment(req(None, None, op))
            .expect("the writer got the lock within 200 ms while a reader rebuilt");
        rebuilding.join().unwrap();
    });
}

/// Bug caught (the bench's restore): a reader keeps the descriptor of the snapshot it opened, so
/// when `.rdm` is deleted and a new snapshot is published it goes on with an image the files no
/// longer match, and a comment file that is gone makes it rebuild under the lock. A reader that
/// held the snapshot from before serves the new one: right answer, no patch and no rebuild.
#[test]
fn a_reader_that_held_the_snapshot_from_before_rdm_was_deleted_serves_the_new_one() {
    let disk = Disk::with(&base());
    age(&disk.root);
    published(&disk);
    let mut other = CachedCampaign::open(&disk.root, &name("demo"), Options::default()).unwrap();
    let op = CommentOp {
        node_id: nid(3),
        text: vec!["first".into()],
    };
    other.comment(req(None, None, op)).unwrap();
    drop(other);
    let mut reader = SnapshotReader::open(&disk.root, &name("demo"), Options::default()).unwrap();
    // The events of the comment written just before are delivered to it now, not at the next call.
    reader_after_delivery(&mut reader);
    assert_eq!(
        reader.comments_of(&nid(3)).unwrap().value.map(|c| c.len()),
        Some(1)
    );

    std::fs::remove_dir_all(disk.path(".rdm")).unwrap();
    let comments = disk.path("_comments");
    for e in std::fs::read_dir(&comments).unwrap() {
        std::fs::remove_file(e.unwrap().path()).unwrap();
    }
    published(&disk);
    reader_after_delivery(&mut reader);

    // The first call may have patched the fresh comment file, which was still racy: what the second
    // call does is what is held.
    let before = reader.stats();
    let got = reader.comments_of(&nid(3)).unwrap();
    assert_eq!(got.value, Some(vec![]), "the comment is gone from the disk");
    let stats = reader.stats();
    assert_eq!(
        (stats.full_publishes, stats.republishes),
        (before.full_publishes, before.republishes),
        "the reader took the new file, it did not rebuild or patch: {stats:?}"
    );
    assert!(!reader.is_fallback());
}

/// Bug caught: a reader that opens the whole campaign again for every rebuild. At 16 000 x 10 the
/// reader that wins the builder role read 208 046 files for the snapshot it rebuilt (256 to 287 s
/// on Windows), though a writer had changed three. The reader keeps its store from its first
/// rebuild and brings it up through the journal: it opens the campaign once, and each later rebuild
/// reads the files the journal names, not the campaign. A journal that cannot say (a create made by
/// hand, which the journal never recorded) is a gap, counted apart, and the answer is still exact.
#[test]
fn a_reader_that_rebuilds_again_catches_up_through_the_journal_and_opens_the_campaign_once() {
    let disk = Disk::with(&base());
    for dir in ["_comments", "_amendments", ".rdm/intent"] {
        std::fs::create_dir_all(disk.root.join(dir)).unwrap();
    }
    age(&disk.root);
    published(&disk);
    let mut writer = CachedCampaign::open(&disk.root, &name("demo"), Options::default()).unwrap();
    let mut reader = SnapshotReader::open(&disk.root, &name("demo"), Options::default()).unwrap();
    assert!(!reader.is_fallback());
    let settle = |reader: &mut SnapshotReader| {
        reader_after_delivery(reader);
        let mut got = reader.tree_rev().unwrap();
        for _ in 0..1000 {
            if !got.stale {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
            got = reader.tree_rev().unwrap();
        }
        got
    };
    // The first rebuild opens the campaign: a node made by hand, which no snapshot has.
    disk.write(&leaf_n(8, "first", 2, "f"));
    assert_eq!(settle(&mut reader).value, cold_tree_rev(&disk));
    // The next two: a writer makes a node, and the snapshot is put back as it was before (a
    // writer whose publish was refused, a patch that was dropped), so the reader finds a change of
    // shape that only the journal can name.
    let (snapshot, kept) = (disk.path(".rdm/snapshot"), disk.path(".rdm/keep.test"));
    for round in 0..4 {
        std::fs::copy(&snapshot, &kept).unwrap();
        writer
            .create(req(
                Some("n"),
                None,
                create_op(leaf_n(21 + round, &format!("made{round}"), 2, "m"), None),
            ))
            .unwrap();
        std::fs::rename(&kept, &snapshot).unwrap();
        assert_eq!(
            settle(&mut reader).value,
            cold_tree_rev(&disk),
            "round {round}"
        );
    }
    let stats = reader.rebuild_stats();
    assert_eq!(stats.opens, 1, "the campaign was opened once: {stats:?}");
    // The journal that a hand-made file made over (the first create the writer found it beside)
    // cannot speak for the store opened before it: one node check, which takes the position the
    // journal is read from afterwards. Every later rebuild goes through the journal.
    assert!(
        stats.journal >= 2,
        "the later rebuilds went through the journal: {stats:?}"
    );
    assert!(stats.node_checks <= 1, "{stats:?}");
    // A create the journal never recorded: the journal cannot vouch, the node check does.
    disk.write(&leaf_n(9, "gamma", 2, "x"));
    assert_eq!(settle(&mut reader).value, cold_tree_rev(&disk));
    let after = reader.rebuild_stats();
    assert_eq!(after.opens, 1, "{after:?}");
    assert_eq!(after.node_checks, stats.node_checks + 1, "{after:?}");
}

/// A measurement, not a guard (`--ignored`): what the reader that rebuilds the snapshot pays at the
/// size of a real campaign while writers change its shape, the longest single call it makes and how
/// its rebuilds were served. `RDM_SCALE_CAMPAIGN` is a run copy of a master of the benchmark (slug
/// `camp`); four handles, each in a thread of its own, create four leaves under the root, a second
/// apart; the reader calls `node` as a reader of the concurrency cell does. One line is printed:
/// `scale longest_call_s=.. calls=.. slow_calls=.. (over half a second) slow_total_s=.. opens=.. journal=.. node_checks=.. full_publishes=..
/// locked_builds=..` (the last only under `lock-trace`, else `na`).
#[test]
#[ignore = "a measurement: RDM_SCALE_CAMPAIGN=<a run copy of a master>"]
fn the_rebuilding_readers_longest_call_at_scale() {
    let dir = std::path::PathBuf::from(
        std::env::var("RDM_SCALE_CAMPAIGN").expect("RDM_SCALE_CAMPAIGN is a run copy"),
    );
    let slug = name("camp");
    let mut reader = SnapshotReader::open(&dir, &slug, Options::default()).unwrap();
    let ids: Vec<rdm_schema::ids::NodeId> = {
        let mut probe = CachedCampaign::open(&dir, &slug, Options::default()).unwrap();
        let store = probe.read().unwrap();
        let root = store.campaign().root().cloned().unwrap();
        let some = store
            .campaign()
            .nodes()
            .map(|n| n.id().clone())
            .step_by(997);
        std::iter::once(root).chain(some).collect()
    };
    let root = ids[0].clone();
    let done = Arc::new(AtomicBool::new(false));
    let (mut longest, mut calls) = (Duration::ZERO, 0_u64);
    let (mut slow, mut slow_total) = (0_u64, Duration::ZERO);
    let locked = std::thread::scope(|scope| {
        let writers: Vec<_> = (0..4_u32)
            .map(|w| {
                let (dir, root, slug) = (dir.clone(), root.clone(), slug.clone());
                scope.spawn(move || {
                    let mut handle = CachedCampaign::open(&dir, &slug, Options::default()).unwrap();
                    std::thread::sleep(Duration::from_secs(2 * u64::from(w + 1)));
                    let node = leaf_node(nid(900_000 + w), &format!("scale{w}"), root, "zz");
                    handle
                        .create(req(Some("n"), None, create_op(node, None)))
                        .unwrap();
                    #[cfg(feature = "lock-trace")]
                    let locked = handle.read().unwrap().journal_counts().locked_builds;
                    #[cfg(not(feature = "lock-trace"))]
                    let locked = u64::MAX;
                    locked
                })
            })
            .collect();
        let flag = Arc::clone(&done);
        let watcher = scope.spawn(move || {
            let locked: Vec<u64> = writers.into_iter().map(|w| w.join().unwrap()).collect();
            flag.store(true, Ordering::SeqCst);
            locked
        });
        let mut i = 0;
        let mut settled = 0;
        let mut delivered = false;
        while settled < 3 {
            let began = Instant::now();
            let got = reader.node(&ids[i % ids.len()]).unwrap();
            let took = began.elapsed();
            longest = longest.max(took);
            if took > Duration::from_millis(500) {
                slow += 1;
                slow_total += took;
            }
            calls += 1;
            i += 1;
            if done.load(Ordering::SeqCst) {
                if !delivered {
                    // The events of the last create are delivered now, not at some later call.
                    reader_after_delivery(&mut reader);
                    delivered = true;
                    continue;
                }
                settled += u32::from(!got.stale);
                std::thread::sleep(Duration::from_millis(200));
            }
        }
        watcher.join().unwrap()
    });
    let rebuilt = reader.rebuild_stats();
    let stats = reader.stats();
    let locked: Vec<String> = locked
        .iter()
        .map(|n| {
            if *n == u64::MAX {
                "na".into()
            } else {
                n.to_string()
            }
        })
        .collect();
    println!(
        "scale longest_call_s={:.3} calls={calls} slow_calls={slow} slow_total_s={:.3} opens={} journal={} node_checks={} full_publishes={} locked_builds={}",
        longest.as_secs_f64(),
        slow_total.as_secs_f64(),
        rebuilt.opens,
        rebuilt.journal,
        rebuilt.node_checks,
        stats.full_publishes,
        locked.join("+"),
    );
}
