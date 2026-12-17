//! Guard of the watcher's removals: a handle opened before a node file is removed stops listing
//! the node, whoever removed it and however the file was published. FSEvents reports no `Remove`
//! for the unlink of a name made by `write tmp; hard_link(tmp, final); remove_file(tmp)`, so the
//! engine publishes a new node by an exclusive rename, and the first writer of a working
//! directory republishes the legacy nodes by rename (`write.rs`, `migrate_publish_form`). This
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
use rdm_engine::fs::{CountingFs, Fs};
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

/// What an old engine left in a working directory: `.rdm/` exists, without the marker the engine
/// writes when it makes `.rdm/` itself. Only such a directory is migrated.
fn an_old_engines_rdm(disk: &Disk) {
    std::fs::create_dir_all(disk.root.join(".rdm")).unwrap();
}

/// A writer's first write in the working directory, which is what migrates legacy nodes: the
/// handle creates a leaf of its own and is dropped.
fn a_writer_migrates(root: &Path) {
    publish_by_engine(root, &[leaf_n(50, "migrator", 2, "m")]);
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
/// hard-link path (legacy, once a writer has migrated the directory) and by the engine's `create`.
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
            an_old_engines_rdm(&disk);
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
            if !matches!(published, Published::ByEngine) {
                // Legacy nodes: the first writer of the directory migrates them.
                a_writer_migrates(&disk.root);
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

/// The bound of the migration: readers never write, so a handle that only reads, opened before any
/// writer migrated the directory, still misses the removal of a node published by hard link where
/// the OS does not report it (macOS), and heals where it does.
#[test]
fn a_reader_only_handle_misses_a_legacy_removal_until_a_writer_migrates() {
    let disk = Disk::with(&base());
    for dir in ["_comments", "_amendments"] {
        std::fs::create_dir_all(disk.root.join(dir)).unwrap();
    }
    let nodes = family();
    an_old_engines_rdm(&disk);
    publish_by_link(&disk, &nodes);
    let mut cache = handle(&disk.root);
    after_delivery(&mut cache);
    assert!(listed(&mut cache, 30));
    for node in &nodes {
        std::fs::remove_file(disk.root.join(node_file(node.id()))).unwrap();
    }
    after_delivery(&mut cache);
    assert_eq!(
        listed(&mut cache, 30),
        cfg!(target_os = "macos"),
        "the unlink of a legacy node is reported on every platform but macOS"
    );
    assert!(
        !disk.root.join(".rdm").join("publish-form.2").exists(),
        "a reader wrote the marker"
    );
}

/// A working directory without the marker is migrated by its first writer once: every record
/// file is republished (a new inode on macOS), the marker is written last, a second writer does
/// nothing, and a crash before the marker (the marker missing again) is redone.
#[cfg(target_os = "macos")]
#[test]
fn the_first_writer_migrates_once_and_a_missing_marker_is_redone() {
    use std::os::unix::fs::MetadataExt;
    let disk = Disk::with(&base());
    an_old_engines_rdm(&disk);
    publish_by_link(&disk, &family());
    let inode = |n: u32| {
        std::fs::metadata(disk.root.join(node_file(&nid(n))))
            .unwrap()
            .ino()
    };
    let marker = disk.root.join(".rdm").join("publish-form.2");
    let (legacy, bytes) = (
        inode(31),
        std::fs::read(disk.root.join(node_file(&nid(31)))).unwrap(),
    );
    a_writer_migrates(&disk.root);
    let migrated = inode(31);
    assert!(marker.exists(), "the marker is written");
    assert_ne!(legacy, migrated, "the legacy node was republished");
    assert_eq!(
        bytes,
        std::fs::read(disk.root.join(node_file(&nid(31)))).unwrap(),
        "with its own bytes"
    );
    publish_by_engine(&disk.root, &[leaf_n(51, "again", 2, "n")]);
    assert_eq!(migrated, inode(31), "a second writer does not migrate");
    std::fs::remove_file(&marker).unwrap();
    publish_by_engine(&disk.root, &[leaf_n(52, "redo", 2, "o")]);
    assert_ne!(migrated, inode(31), "no marker, so it is redone");
    assert!(marker.exists());
}

/// A working directory without `.rdm/` is started by this engine: its first write makes `.rdm/`
/// and the marker together and republishes nothing, so it costs the renames of the write itself
/// and no more than the same write in a directory that already has the marker.
#[test]
fn a_directory_without_rdm_gets_the_marker_at_its_first_write_and_migrates_nothing() {
    let renames = |marked: bool| {
        let disk = Disk::with(&base());
        publish_by_link(&disk, &family());
        if marked {
            std::fs::create_dir_all(disk.root.join(".rdm")).unwrap();
            std::fs::write(disk.root.join(".rdm").join("publish-form.2"), b"2\n").unwrap();
        }
        let counting = Arc::new(CountingFs::new());
        let fs: Arc<dyn Fs + Send + Sync> = Arc::clone(&counting) as Arc<dyn Fs + Send + Sync>;
        let mut writer = CachedCampaign::open(
            &disk.root,
            &name("demo"),
            Options {
                fs,
                ..Options::default()
            },
        )
        .unwrap();
        writer
            .create(req(
                Some("first"),
                None,
                CreateOp {
                    node: leaf_n(60, "first", 2, "w"),
                    position: None,
                },
            ))
            .unwrap();
        let marker = disk.root.join(".rdm").join("publish-form.2");
        assert!(marker.exists(), "the marker is there after the first write");
        counting.snapshot().rename.calls
    };
    assert_eq!(
        renames(false),
        renames(true),
        "the first write of a directory without .rdm/ republished records"
    );
}

/// A read that finds nothing changed asks the file system nothing: no stat, no listing, no read.
#[test]
fn a_read_with_no_change_makes_no_file_system_call() {
    let disk = Disk::with(&base());
    publish_by_link(&disk, &family());
    let counting = Arc::new(CountingFs::new());
    let fs: Arc<dyn Fs + Send + Sync> = Arc::clone(&counting) as Arc<dyn Fs + Send + Sync>;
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
    counting.reset();
    cache.read().unwrap();
    let c = counting.snapshot();
    assert_eq!(
        (c.stat.calls, c.list_dir.calls, c.read.calls),
        (0, 0, 0),
        "a no-change read touched the file system"
    );
}

/// What the migration must not cost: beside nodes published by hard link, a read after a change the OS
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

/// The handle that migrates is the one that watches: after its own first write has republished
/// the legacy records, the removal of one behind it is seen, and a read with nothing to do after
/// that is right. (Guards `changed_unreported` in `lock_migrated`.)
#[test]
fn the_handle_that_migrates_stops_listing_a_legacy_removal() {
    let disk = Disk::with(&base());
    for dir in ["_comments", "_amendments"] {
        std::fs::create_dir_all(disk.root.join(dir)).unwrap();
    }
    an_old_engines_rdm(&disk);
    let nodes = family();
    publish_by_link(&disk, &nodes);
    let mut cache = handle(&disk.root);
    after_delivery(&mut cache);
    assert!(listed(&mut cache, 31));
    cache
        .create(req(
            Some("migrate"),
            None,
            CreateOp {
                node: leaf_n(50, "migrator", 2, "m"),
                position: None,
            },
        ))
        .unwrap();
    after_delivery(&mut cache);
    for node in &nodes {
        std::fs::remove_file(disk.root.join(node_file(node.id()))).unwrap();
    }
    after_delivery(&mut cache);
    assert!(
        [30, 31, 32].iter().all(|&n| !listed(&mut cache, n)),
        "the migrating handle still lists a removed legacy node"
    );
    let mut cold = handle(&disk.root);
    assert_eq!(
        cache.read().unwrap().campaign(),
        cold.read().unwrap().campaign()
    );
    assert_eq!(
        cache.read().unwrap().campaign(),
        cold.read().unwrap().campaign()
    );
}

/// A dry run writes nothing: in a legacy directory it leaves every record's inode and the marker
/// absent.
#[cfg(target_os = "macos")]
#[test]
fn a_dry_run_migrates_nothing() {
    use rdm_schema::ops::{BatchOp, Op};
    use std::os::unix::fs::MetadataExt;
    let disk = Disk::with(&base());
    an_old_engines_rdm(&disk);
    publish_by_link(&disk, &family());
    let inodes = || -> Vec<u64> {
        [1, 2, 30, 31, 32]
            .iter()
            .map(|&n| {
                std::fs::metadata(disk.root.join(node_file(&nid(n))))
                    .unwrap()
                    .ino()
            })
            .collect()
    };
    let before = inodes();
    let mut writer = handle(&disk.root);
    writer
        .batch(req(
            Some("dry"),
            None,
            BatchOp {
                expected_tree_rev: None,
                ops: vec![Op::Create(CreateOp {
                    node: leaf_n(61, "dry", 2, "d"),
                    position: None,
                })],
                dry_run: true,
            },
        ))
        .unwrap();
    assert_eq!(before, inodes(), "a dry run republished a record");
    assert!(!disk.root.join(".rdm").join("publish-form.2").exists());
}

/// Crash safety of the migration, through the recording file system: every prefix of its effects
/// leaves every record with its original bytes, and the marker only once the last was republished.
#[cfg(target_os = "macos")]
#[test]
fn every_prefix_of_a_migration_keeps_every_record_and_marks_only_when_whole() {
    use rdm_engine::fs::{Effect, RecordingFs, replay_prefix};
    let disk = Disk::with(&base());
    for dir in ["_comments", "_amendments"] {
        std::fs::create_dir_all(disk.root.join(dir)).unwrap();
    }
    an_old_engines_rdm(&disk);
    publish_by_link(&disk, &family());
    let records = |root: &Path| -> Files {
        files_of(root)
            .into_iter()
            .filter(|(k, _)| !k.starts_with(".rdm"))
            .collect()
    };
    let original = records(&disk.root);
    let start = tempfile::tempdir().unwrap();
    copy_tree(&disk.root, &start.path().join("demo"));
    let rec = Arc::new(RecordingFs::new(&disk.root));
    let mut writer = CachedCampaign::open(
        &disk.root,
        &name("demo"),
        Options {
            fs: rec.clone(),
            ..Options::default()
        },
    )
    .unwrap();
    let skip = rec.effects().len();
    writer
        .create(req(
            Some("w"),
            None,
            CreateOp {
                node: leaf_n(70, "w", 2, "w"),
                position: None,
            },
        ))
        .unwrap();
    let log = rec.effects()[skip..].to_vec();
    let marker_at = log
        .iter()
        .position(|e| matches!(e, Effect::Rename { to, .. } if to.ends_with("publish-form.2")))
        .expect("the migration publishes the marker");
    assert!(
        marker_at > original.len(),
        "every record is republished before the marker"
    );
    for k in 0..=marker_at + 1 {
        let work = tempfile::tempdir().unwrap();
        let root = work.path().join("demo");
        copy_tree(&start.path().join("demo"), &root);
        replay_prefix(&log, k, &root).unwrap();
        assert_eq!(records(&root), original, "prefix {k}: a record changed");
        assert_eq!(
            root.join(".rdm").join("publish-form.2").exists(),
            k > marker_at,
            "prefix {k}: the marker is there only once the migration is whole"
        );
    }
}
