//! Guards of the revisions that live outside `rev.rs`: what a snapshot left by an older build serves.

mod common;

use std::io::{Seek, SeekFrom, Write};

use common::campaign::*;
use common::reader_after_delivery;
use rdm_engine::cache::CachedCampaign;
use rdm_engine::snapshot::{SnapshotReader, plant_old_layout, publishes};
use rdm_engine::store::Options;
use rdm_schema::ops::CommentOp;

/// Bug caught (the revision form changed, the layout did not): a snapshot a build of layout 3 left
/// holds a `tree_rev` in the old form, and it was rewritten only when a node rev changed, so a
/// client that sent it back as `expected_tree_rev` got a false `Stale` until the next node write.
/// The header of a published snapshot is set to layout 3, as that build wrote it: the reader must
/// rebuild it (one full publish) and never serve it, and the value it serves is the store's
/// `tree_rev`, the accumulator's. Reverting the layout to 3 makes the planted header current, the
/// snapshot is read as it is, and no build happens.
#[test]
fn a_snapshot_of_layout_3_is_rebuilt_and_serves_the_current_tree_rev() {
    let disk = Disk::with(&base());
    age(&disk.root);
    let mut writer = CachedCampaign::open(&disk.root, &name("demo"), Options::default()).unwrap();
    writer.publish_snapshot().unwrap();
    drop(writer);
    let want = {
        let mut cold = CachedCampaign::open(&disk.root, &name("demo"), Options::default()).unwrap();
        cold.read().unwrap().tree_rev()
    };

    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .open(disk.root.join(".rdm").join("snapshot"))
        .unwrap();
    file.seek(SeekFrom::Start(8)).unwrap();
    file.write_all(&3u32.to_le_bytes()).unwrap();
    drop(file);

    let mut reader = SnapshotReader::open(&disk.root, &name("demo"), Options::default()).unwrap();
    reader_after_delivery(&mut reader);
    let got = reader.tree_rev().unwrap();
    assert!(!got.stale);
    assert_eq!(got.value, want, "the served tree_rev is the store's");
    assert_eq!(
        reader.stats().full_publishes,
        1,
        "a snapshot of layout 3 is rebuilt, not read"
    );
}

/// Bug caught (the re-verifier's fuzz): a writer that found a snapshot of layout 3 rewrote only the
/// magic, the layout and the file id of its header, so the dirty word, the fingerprint and both
/// root slots of the old file read as valid under the new header. The writer then published the
/// next write in place, and the `tree_rev` it stored (written only when a node rev changes) stayed
/// in the old form, served as current. The snapshot is of layout 3 and holds a `tree_rev` that is
/// not the tree's (a node file was changed under it); a comment is written through a writer; a
/// fresh reader must serve the tree's `tree_rev`, from one full publish and no light one.
#[test]
fn a_writer_rebuilds_a_snapshot_of_an_old_layout_instead_of_patching_it() {
    let disk = Disk::with(&base());
    age(&disk.root);
    let mut first = CachedCampaign::open(&disk.root, &name("demo"), Options::default()).unwrap();
    first.publish_snapshot().unwrap();
    drop(first);
    rewrite_in_place(&disk.path(&file(3)), "a goal", "an edited goal");
    age(&disk.root);
    let want = {
        let mut cold = CachedCampaign::open(&disk.root, &name("demo"), Options::default()).unwrap();
        cold.read().unwrap().tree_rev()
    };
    plant_old_layout(&disk.root).unwrap();

    let mut writer = CachedCampaign::open(&disk.root, &name("demo"), Options::default()).unwrap();
    writer
        .comment(req(
            None,
            None,
            CommentOp {
                node_id: nid(3),
                text: vec!["x".into()],
            },
        ))
        .unwrap();
    assert_eq!(
        publishes(writer.read().unwrap()),
        (0, 1),
        "(in place, in full) publishes of the writer"
    );
    let mut reader = SnapshotReader::open(&disk.root, &name("demo"), Options::default()).unwrap();
    reader_after_delivery(&mut reader);
    let got = reader.tree_rev().unwrap();
    assert!(!got.stale);
    assert_eq!(got.value, want, "the served tree_rev is the tree's");
}
