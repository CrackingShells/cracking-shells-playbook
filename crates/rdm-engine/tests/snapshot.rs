//! Guards of the shared snapshot that the oracle of `cache.rs` cannot hold. That oracle runs the
//! snapshot's reader by parameter against a cold open after each change; these two rows hold what
//! it does not see: a page torn by a writer that died, and an edit the OS did not report.

mod common;

use common::campaign::*;
use rdm_engine::cache::CachedCampaign;
use rdm_engine::snapshot::{SnapshotReader, plant_torn_page};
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
