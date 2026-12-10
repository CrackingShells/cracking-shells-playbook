//! Guards of the shared snapshot that the oracle of `cache.rs` cannot hold. That oracle runs the
//! snapshot's reader by parameter against a cold open after each change; these two rows hold what
//! it does not see: a page torn by a writer that died, and an edit the OS did not report.

mod common;

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};
use std::time::Duration;

use common::campaign::*;
use common::hooked::{At, observing, options_with};
use rdm_engine::cache::CachedCampaign;
use rdm_engine::lock::WriterLock;
use rdm_engine::snapshot::{
    SnapshotReader, plant_foreign_hash, plant_torn_page, preads_on_this_thread, swept_ms_of,
};
use rdm_engine::store::{Options, ReadPath};
use rdm_schema::ops::CommentOp;

fn writer_options() -> Options {
    Options {
        read_path: ReadPath::Snapshot,
        ..Options::default()
    }
}

/// Bug caught: a reader that trusts the bytes of a page without the stamp the table promised. A
/// writer that died after it stamped a page and before it finished its bytes leaves a page whose
/// stamp is new and whose first half is garbage; no root names that stamp. The reader must see the
/// stamp disagree, start again, and then give the snapshot up for a store of its own, with the right
/// answer. The bundle checksum would also reject the bytes, so the guard reads the counters: it is
/// the stamp that stopped the read, and no garbled bundle reached its checksum.
#[test]
fn a_torn_page_is_stopped_by_its_stamp() {
    let disk = Disk::with(&base());
    let mut writer = CachedCampaign::open(&disk.root, &name("demo"), writer_options()).unwrap();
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

/// Bug caught: a single-node read that relies on the watcher, or on a publish, to learn of an edit.
/// A hand edit that the OS reported to nobody (the reader's watcher is refused) and that no writer
/// published is still seen by the first read of that node, from the signature of its file.
#[test]
fn an_edit_the_watcher_did_not_report_is_seen_by_a_single_node_read() {
    let disk = Disk::with(&base());
    age(&disk.root);
    let mut reader = SnapshotReader::open(&disk.root, &name("demo"), Options::default()).unwrap();
    reader.refuse_watch();
    let before = reader.rev(&nid(3)).unwrap().value;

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
}

/// Bug caught: a history call that checks the signatures of the files it knows and so cannot see a
/// file it does not know. A comment another process wrote, which the OS reported to nobody (the
/// reader's watcher is refused), is in the first `comments_of` after it, and the call is not
/// flagged stale: with no report to go by, the reader looks at the directory.
#[test]
fn a_comment_the_watcher_did_not_report_is_seen_by_a_history_call() {
    let disk = Disk::with(&base());
    age(&disk.root);
    let mut reader = SnapshotReader::open(&disk.root, &name("demo"), Options::default()).unwrap();
    reader.refuse_watch();
    assert_eq!(reader.comments_of(&nid(3)).unwrap().value, Some(vec![]));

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
    assert_eq!(reader.amendments_of(&nid(3)).unwrap().value, Some(vec![]));
}

fn cold_tree_rev(disk: &Disk) -> rdm_schema::ids::TreeRev {
    let mut cold = CachedCampaign::open(&disk.root, &name("demo"), Options::default()).unwrap();
    cold.read().unwrap().tree_rev()
}

/// A snapshot published over the aged files of `disk`, by a handle that is then dropped.
fn published(disk: &Disk) {
    let mut writer = CachedCampaign::open(&disk.root, &name("demo"), writer_options()).unwrap();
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
    std::thread::sleep(Duration::from_millis(300));
    let lock = WriterLock::acquire(&disk.root, Duration::ZERO, b"test").unwrap();
    assert!(reader.tree_rev().unwrap().stale, "the lock was not free");
    drop(lock);

    let got = reader.tree_rev().unwrap();
    assert!(!got.stale);
    assert_eq!(got.value, cold_tree_rev(&disk), "the edit is in the answer");
}

/// Bug caught (finding 2): a reader opened after changes nobody watched trusts a snapshot that
/// predates it.
#[test]
fn a_reader_opened_after_an_unwatched_change_does_not_trust_an_older_snapshot() {
    let disk = Disk::with(&base());
    age(&disk.root);
    published(&disk);
    std::thread::sleep(Duration::from_millis(20));
    rewrite_in_place(&disk.path(&file(3)), "a goal", "an edited goal");
    std::thread::sleep(Duration::from_millis(20));

    let mut reader = SnapshotReader::open(&disk.root, &name("demo"), Options::default()).unwrap();
    let got = reader.tree_rev().unwrap();
    assert!(!got.stale);
    assert_eq!(got.value, cold_tree_rev(&disk));
}

/// Bug caught (finding 3, and the open path): a structural change an outside process made, or a
/// snapshot of another hash that every reader finds as it opens, is built by each reader that
/// notices it, a store of its own each. The reads are slowed so that the readers meet at the lock;
/// exactly one builds and the others find the result, holding no store while they wait.
#[test]
fn one_process_builds_after_an_outside_create_or_a_foreign_snapshot() {
    for foreign in [false, true] {
        let disk = Disk::with(&base());
        age(&disk.root);
        published(&disk);
        if foreign {
            plant_foreign_hash(&disk.root).unwrap();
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
                        let got = reader.tree_rev().unwrap();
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
                std::thread::sleep(Duration::from_millis(300));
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
            "one build, not one each (foreign: {foreign})"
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

/// Bug caught (finding 4): a record whose signature moved with the bytes unchanged (files that
/// were racy when published, then aged) is never refreshed, so every later call reads the file
/// again. The first call may read it; the next ones must not.
#[test]
fn a_signature_that_moved_with_the_same_bytes_is_healed() {
    let disk = Disk::with(&base());
    published(&disk);
    let reads = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&reads);
    let counting = observing(move |at, p| {
        if at == At::Read && p.ends_with(file(3)) {
            seen.fetch_add(1, Ordering::SeqCst);
        }
    });
    let mut reader =
        SnapshotReader::open(&disk.root, &name("demo"), options_with(counting)).unwrap();
    reader.refuse_watch();
    age(&disk.root);

    reader.rev(&nid(3)).unwrap();
    let after_first = reads.load(Ordering::SeqCst);
    reader.rev(&nid(3)).unwrap();
    reader.rev(&nid(3)).unwrap();
    assert_eq!(
        reads.load(Ordering::SeqCst),
        after_first,
        "the later calls trust the healed record"
    );
}

/// Bug caught (finding 11): a node that is in neither the snapshot nor the files is no change, so
/// asking for it twice takes no lock and publishes nothing.
#[test]
fn a_node_that_does_not_exist_is_no_change() {
    let disk = Disk::with(&base());
    age(&disk.root);
    let mut reader = SnapshotReader::open(&disk.root, &name("demo"), Options::default()).unwrap();
    assert_eq!(reader.node(&nid(99)).unwrap().value, None);
    assert_eq!(reader.node(&nid(99)).unwrap().value, None);
    assert_eq!(reader.stats().republishes, 0);
}

/// Bug caught (finding 5): the snapshot records a sweep as made when it ended, so a change made
/// while it ran, after its listing, is taken for one it saw. The listing is slowed; the time the
/// snapshot records must not be later than the time the listing began.
#[test]
fn a_sweep_is_recorded_as_of_its_beginning() {
    let disk = Disk::with(&base());
    age(&disk.root);
    published(&disk);
    let listed = Arc::new(AtomicU64::new(0));
    let seen = Arc::clone(&listed);
    let slow = observing(move |at, _| {
        if at == At::List {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_millis();
            let _ = seen.compare_exchange(
                0,
                u64::try_from(now).unwrap(),
                Ordering::SeqCst,
                Ordering::SeqCst,
            );
            std::thread::sleep(Duration::from_millis(40));
        }
    });
    let mut reader = SnapshotReader::open(&disk.root, &name("demo"), options_with(slow)).unwrap();
    std::thread::sleep(Duration::from_millis(20));
    rewrite_in_place(&disk.path(&file(3)), "a goal", "an edited goal");
    reader.refuse_watch();
    // Anything the sweep took was published: a change is there to take.
    let first_listing = listed.load(Ordering::SeqCst);
    assert_eq!(
        first_listing, 0,
        "the reader has not listed since it opened"
    );
    reader.tree_rev().unwrap();
    let swept = swept_ms_of(&disk.root).unwrap();
    assert!(
        swept <= listed.load(Ordering::SeqCst),
        "the sweep is recorded at {swept}, its listing began at {}",
        listed.load(Ordering::SeqCst)
    );
}

/// Bug caught (finding 8): a call that costs a positional read per probe for the stamp and another
/// for the bytes, and the whole root every time. A warm `rev` over 2 000 nodes finds its record
/// and the record of its file by two binary searches; it may read each page it touches once more
/// to check its stamp, not each probe.
#[test]
fn a_warm_call_makes_few_positional_reads() {
    let mut nodes = vec![dir_n(1, "demo", None, "")];
    for (i, key) in rdm_engine::order::spread(2000).iter().enumerate() {
        let n = u32::try_from(i).unwrap();
        nodes.push(leaf_n(2 + n, &format!("leaf{n}"), 1, key));
    }
    let disk = Disk::with(&nodes);
    age(&disk.root);
    let mut reader = SnapshotReader::open(&disk.root, &name("demo"), Options::default()).unwrap();
    reader.rev(&nid(1000)).unwrap();

    let before = preads_on_this_thread();
    reader.rev(&nid(1000)).unwrap();
    let made = preads_on_this_thread() - before;
    assert!(made <= 32, "a warm rev made {made} positional reads");
}

/// Bug caught (finding 6, ruled): the digests in the snapshot come from a hash Rust does not keep
/// stable between releases, so a snapshot built by another toolchain holds digests this one never
/// produces. It carries a fingerprint of its hash; a reader whose own differs rebuilds it, once, and
/// answers correctly; the next reader finds a snapshot it can use.
#[test]
fn a_snapshot_built_with_another_hash_is_rebuilt_once() {
    let disk = Disk::with(&base());
    age(&disk.root);
    published(&disk);
    let built = swept_ms_of(&disk.root).unwrap();
    std::thread::sleep(Duration::from_millis(20));
    plant_foreign_hash(&disk.root).unwrap();

    let mut first = SnapshotReader::open(&disk.root, &name("demo"), Options::default()).unwrap();
    assert!(!first.is_fallback(), "the rebuilt snapshot is read");
    let got = first.tree_rev().unwrap();
    assert!(!got.stale);
    assert_eq!(got.value, cold_tree_rev(&disk));
    let rebuilt = swept_ms_of(&disk.root).unwrap();
    assert!(rebuilt > built, "the foreign snapshot was rebuilt");

    let second = SnapshotReader::open(&disk.root, &name("demo"), Options::default()).unwrap();
    assert!(!second.is_fallback());
    assert_eq!(swept_ms_of(&disk.root).unwrap(), rebuilt, "rebuilt once");
}
