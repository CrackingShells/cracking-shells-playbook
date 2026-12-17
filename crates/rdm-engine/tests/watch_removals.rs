//! Guard of the watcher's removals: a handle opened before a node file is removed stops listing
//! the node, whoever removed it and however the file was published. FSEvents reports no `Remove`
//! for the unlink of a name made by `write tmp; hard_link(tmp, final); remove_file(tmp)`, so this
//! holds the whole path through the public handle API on a real filesystem, with no mock.

mod common;

use std::path::Path;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use common::after_delivery;
use common::campaign::*;
use common::hooked::{At, observing};
use rdm_engine::cache::CachedCampaign;
use rdm_engine::codec::encode;
use rdm_engine::store::Options;
use rdm_schema::campaign::node_file;
use rdm_schema::ops::CreateOp;
use rdm_schema::stored::Node;

/// The directory node 30 and its two leaves, which every row publishes and then removes.
fn family() -> Vec<Node> {
    vec![
        dir_n(30, "added", Some(1), "p"),
        leaf_n(31, "first", 30, "q"),
        leaf_n(32, "second", 30, "r"),
    ]
}

fn handle(root: &Path) -> CachedCampaign {
    CachedCampaign::open(root, &name("demo"), Options::default()).expect("a cold open")
}

fn listed(cache: &mut CachedCampaign, n: u32) -> bool {
    cache.read().unwrap().campaign().get(&nid(n)).is_some()
}

/// Publishes `nodes` as the engine did before the fix: a staged file, a hard link, the staged
/// name unlinked.
fn publish_by_link(disk: &Disk, nodes: &[Node]) {
    let stage = disk._tmp.path().join("stage");
    std::fs::create_dir_all(&stage).unwrap();
    for node in nodes {
        let tmp = stage.join(format!("{}.tmp", node.id()));
        std::fs::write(&tmp, encode(node)).unwrap();
        std::fs::hard_link(&tmp, disk.root.join(node_file(node.id()))).unwrap();
        std::fs::remove_file(&tmp).unwrap();
    }
}

/// Publishes `nodes` through a second handle's `create`, the engine's own path.
fn publish_by_engine(root: &Path, nodes: &[Node]) {
    let mut writer = handle(root);
    for node in nodes {
        writer
            .create(req(
                Some("add"),
                None,
                CreateOp {
                    node: node.clone(),
                    position: None,
                },
            ))
            .unwrap();
    }
}

#[derive(Clone, Copy, Debug)]
enum Published {
    /// By hard link, before the handle opened: files that are already on disk.
    LinkedBeforeOpen,
    LinkedAfterOpen,
    ByEngine,
}

#[derive(Clone, Copy, Debug)]
enum Removed {
    /// Another handle's `delete_subtree` of the directory.
    BySubtreeDelete,
    StdRemoveFile,
    /// What a restore does: the extra files are unlinked, the ones the master has are rewritten.
    ByRestore,
}

/// A handle opened before the removal stops listing the nodes removed by another handle's
/// `delete_subtree`, by `std::fs::remove_file` and by a restore, for nodes published by the
/// hard-link path and by the engine's `create`.
#[test]
fn a_removed_node_leaves_every_handle() {
    let mut failures = Vec::new();
    for published in [
        Published::LinkedBeforeOpen,
        Published::LinkedAfterOpen,
        Published::ByEngine,
    ] {
        for removed in [
            Removed::BySubtreeDelete,
            Removed::StdRemoveFile,
            Removed::ByRestore,
        ] {
            let row = format!("published {published:?}, removed {removed:?}");
            let disk = Disk::with(&base());
            // The record directories exist before the handle opens, so that a directory
            // appearing (a gap of its own) cannot make the handle look again by itself.
            for dir in ["_comments", "_amendments"] {
                std::fs::create_dir_all(disk.root.join(dir)).unwrap();
            }
            let nodes = family();
            if matches!(published, Published::LinkedBeforeOpen) {
                publish_by_link(&disk, &nodes);
            }
            let mut cache = handle(&disk.root);
            after_delivery(&mut cache);
            match published {
                Published::LinkedBeforeOpen => {}
                Published::LinkedAfterOpen => publish_by_link(&disk, &nodes),
                Published::ByEngine => publish_by_engine(&disk.root, &nodes),
            }
            after_delivery(&mut cache);
            for n in [30, 31, 32] {
                assert!(
                    listed(&mut cache, n),
                    "{row}: node {n} listed once published"
                );
            }

            match removed {
                Removed::BySubtreeDelete => {
                    let mut other = handle(&disk.root);
                    let op = delete_op(&mut other, 30);
                    other.delete_subtree(req(Some("drop"), None, op)).unwrap();
                }
                Removed::StdRemoveFile => {
                    for node in &nodes {
                        std::fs::remove_file(disk.root.join(node_file(node.id()))).unwrap();
                    }
                }
                Removed::ByRestore => {
                    for node in &nodes {
                        std::fs::remove_file(disk.root.join(node_file(node.id()))).unwrap();
                    }
                    disk.write_all(&base());
                }
            }
            after_delivery(&mut cache);
            let stale: Vec<u32> = [30, 31, 32]
                .into_iter()
                .filter(|&n| listed(&mut cache, n))
                .collect();
            if !stale.is_empty() {
                failures.push(format!("{row}: still lists nodes {stale:?}"));
                continue;
            }
            let mut cold = handle(&disk.root);
            assert_eq!(
                cache.read().unwrap().campaign(),
                cold.read().unwrap().campaign(),
                "{row}: the handle holds what a cold open holds"
            );
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// What the fix must not cost: beside nodes published by hard link, a read after a change the OS
/// reported (an edit, a node another handle created, the removal of a node written in place, this
/// handle's own create) rereads the files it was told of and makes no node check, which would list
/// the directories.
#[test]
fn a_notified_refresh_makes_no_node_check_beside_hard_linked_nodes() {
    let disk = Disk::with(&base());
    for dir in ["_comments", "_amendments"] {
        std::fs::create_dir_all(disk.root.join(dir)).unwrap();
    }
    publish_by_link(&disk, &family());
    let lists = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&lists);
    let fs = observing(move |at, _| {
        if at == At::List {
            counter.fetch_add(1, Ordering::SeqCst);
        }
    });
    let mut cache = CachedCampaign::open(
        &disk.root,
        &name("demo"),
        Options {
            fs,
            ..Options::default()
        },
    )
    .unwrap();
    after_delivery(&mut cache);
    cache.read().unwrap();

    let own = |n| CreateOp {
        node: leaf_n(n, "mine", 2, "u"),
        position: None,
    };
    let step = |row: &str, cache: &mut CachedCampaign, act: &dyn Fn(&mut CachedCampaign)| {
        act(cache);
        after_delivery(cache);
        lists.store(0, Ordering::SeqCst);
        cache.read().unwrap();
        assert_eq!(lists.load(Ordering::SeqCst), 0, "{row}: a node check ran");
    };
    step("an edit in place", &mut cache, &|_| {
        rewrite_in_place(&disk.path(&file(4)), "a goal", "b goal");
    });
    step("a node another handle created", &mut cache, &|_| {
        publish_by_engine(&disk.root, &[leaf_n(40, "ext", 2, "s")]);
    });
    step("a removal the OS reports", &mut cache, &|_| {
        std::fs::remove_file(disk.root.join(node_file(&nid(40)))).unwrap();
    });
    step("its own create", &mut cache, &|c| {
        c.create(req(Some("own"), None, own(41))).unwrap();
    });
    assert!(listed(&mut cache, 41) && !listed(&mut cache, 40));
}
