//! Guards of A's check, the fallback a read runs on a gap in the OS's report: a history file is
//! trusted by its name until a git operation is seen, and a node file's listing metadata is
//! confirmed by a stat where it may lag. The oracle of `cache.rs` holds a read equal to a cold
//! open; these tests hold what only A's check has: the history guard, with real git, and the
//! listing guard. Each read that must run A's check raises a gap on the watcher first
//! ([`checked`]), as `notify.rs` does.
//!
//! The git stamp moving is seen through the reads of history files: a read that sees a git
//! operation verifies every history file against its signature and reads the ones that changed;
//! a read that does not, reads none.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use common::campaign::*;
use common::hooked::{counting_history_reads, frozen_listing, options_with};
use rdm_engine::Gap;
use rdm_engine::cache::CachedCampaign;
use rdm_engine::store::{Options, Store};
use rdm_schema::ids::*;

fn cold(root: &Path) -> CachedCampaign {
    CachedCampaign::open(root, &name("demo"), Options::default()).expect("a cold open of the files")
}

/// A read that runs A's check: a gap is raised on the watcher first, so the files the OS reported
/// are not what the read goes by.
fn checked(cache: &mut CachedCampaign) -> &Store {
    cache.inject_gap(Gap::Overflow);
    cache.read().unwrap()
}

/// The warm store against a fresh open of the same directory, on everything a reader sees.
fn same_as_cold(row: &str, warm: &Store, root: &Path) {
    let mut cold = cold(root);
    let cold = cold.read().unwrap();
    assert_eq!(warm.campaign(), cold.campaign(), "{row}: campaign");
    assert_eq!(warm.diagnostics(), cold.diagnostics(), "{row}: diagnostics");
    assert_eq!(warm.comments(), cold.comments(), "{row}: comments");
    assert_eq!(warm.amendments(), cold.amendments(), "{row}: amendments");
    assert_eq!(warm.tree_rev(), cold.tree_rev(), "{row}: tree_rev");
}

/// Runs git in `dir` and says whether it succeeded: a merge that stops on a conflict does not.
fn git_try(dir: &Path, args: &[&str]) -> bool {
    Command::new("git")
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.com",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(dir)
        .output()
        .expect("git runs")
        .status
        .success()
}

/// The one amendment file of the campaign, and the text of its description.
fn amendment_file(root: &Path) -> PathBuf {
    let mut files: Vec<PathBuf> = std::fs::read_dir(root.join("_amendments"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| !p.file_name().is_some_and(|n| n == ".DS_Store"))
        .collect();
    files.sort();
    files.remove(0)
}

fn replace_text(file: &Path, from: &str, to: &str) {
    let text = std::fs::read_to_string(file).unwrap();
    assert!(text.contains(from), "{from:?} in {file:?}");
    std::fs::write(file, text.replace(from, to)).unwrap();
}

/// A campaign with history in a git repository on `main`: one amendment, noted `original note`,
/// and one comment, and a branch `fix` whose commit changes the amendment's note.
fn world() -> Disk {
    let disk = Disk::with(&base());
    {
        let mut store = cold(&disk.root);
        let op = edit_goal(store.read().unwrap(), 3, "a new goal");
        store.replace(req(Some("original note"), None, op)).unwrap();
        store
            .comment(req(
                None,
                None,
                rdm_schema::ops::CommentOp {
                    node_id: nid(3),
                    text: vec!["a comment".into()],
                },
            ))
            .unwrap();
    }
    let root = &disk.root;
    // A stray file beside the records, as a file manager leaves: the fast path of a name check
    // must ignore it, and still see every record that appears or goes.
    for dir in ["_comments", "_amendments"] {
        std::fs::write(root.join(dir).join(".DS_Store"), b"stray").unwrap();
    }
    git(root, &["init", "-b", "main"]);
    git(root, &["config", "core.autocrlf", "false"]);
    git(root, &["add", "-A"]);
    git(root, &["commit", "-m", "base"]);
    git(root, &["checkout", "-b", "fix"]);
    replace_text(&amendment_file(root), "original note", "fixed note");
    git(root, &["commit", "-a", "-m", "fix the note"]);
    git(root, &["checkout", "main"]);
    disk
}

/// Two branches that each add a record under one name with different notes, `ours` checked out.
fn collide(root: &Path) -> String {
    let source = amendment_file(root);
    let text = std::fs::read_to_string(&source).unwrap();
    let stem = source.file_stem().unwrap().to_str().unwrap().to_owned();
    let mut id = stem.clone();
    let last = id.pop().unwrap();
    id.push(if last == '0' { '1' } else { '0' });
    assert!(AmendmentId::is_valid(&id), "{id}");
    let rel = format!("_amendments/{id}.json");
    let sibling = |note: &str| text.replace(&stem, &id).replace("original note", note);
    git(root, &["checkout", "-b", "ours"]);
    std::fs::write(root.join(&rel), sibling("ours side")).unwrap();
    git(root, &["add", "-A"]);
    git(root, &["commit", "-m", "ours"]);
    git(root, &["checkout", "-b", "theirs", "main"]);
    std::fs::write(root.join(&rel), sibling("theirs side")).unwrap();
    git(root, &["add", "-A"]);
    git(root, &["commit", "-m", "theirs"]);
    git(root, &["checkout", "ours"]);
    rel
}

/// Where a change of a history file shows in a read that runs A's check.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Seen {
    /// At the first read after the operation: the git stamp moved.
    AtOperation,
    /// Only at `read_verified`: no git operation was made.
    AtVerified,
}

struct Row {
    name: &'static str,
    /// What happens before the handle opens, so the cache holds the value it leaves.
    before: fn(&Path),
    /// The actor.
    act: fn(&Path),
    seen: Seen,
    /// Whether the decoded value of a history file changes.
    changes_value: bool,
}

fn recipe(root: &Path) {
    git(root, &["rm", "--cached", "-r", "-q", "."]);
    git(root, &["reset", "-q", "--hard"]);
}

fn nothing(_: &Path) {}

fn hand_edit(root: &Path) {
    replace_text(&amendment_file(root), "original note", "hand note");
}

fn rows() -> Vec<Row> {
    vec![
        Row {
            name: "committed edit carried by checkout",
            before: nothing,
            act: |r| git(r, &["checkout", "fix"]),
            seen: Seen::AtOperation,
            changes_value: true,
        },
        Row {
            name: "committed edit carried by merge",
            before: nothing,
            act: |r| git(r, &["merge", "fix"]),
            seen: Seen::AtOperation,
            changes_value: true,
        },
        Row {
            name: "committed edit reverted",
            before: |r| git(r, &["checkout", "fix"]),
            act: |r| git(r, &["revert", "--no-edit", "HEAD"]),
            seen: Seen::AtOperation,
            changes_value: true,
        },
        Row {
            name: "reset --hard past a committed edit",
            before: |r| git(r, &["checkout", "fix"]),
            act: |r| git(r, &["reset", "--hard", "HEAD~1"]),
            seen: Seen::AtOperation,
            changes_value: true,
        },
        Row {
            name: "hand edit discarded by restore",
            before: hand_edit,
            act: |r| git(r, &["restore", "."]),
            seen: Seen::AtOperation,
            changes_value: true,
        },
        Row {
            name: "hand edit discarded by checkout --",
            before: hand_edit,
            act: |r| git(r, &["checkout", "--", "."]),
            seen: Seen::AtOperation,
            changes_value: true,
        },
        Row {
            name: "hand edit discarded by reset --hard",
            before: hand_edit,
            act: |r| git(r, &["reset", "--hard"]),
            seen: Seen::AtOperation,
            changes_value: true,
        },
        Row {
            name: "hand edit, no git operation",
            before: nothing,
            act: hand_edit,
            seen: Seen::AtVerified,
            changes_value: true,
        },
        Row {
            name: "same-name collision resolved by merge -X theirs",
            before: |r| {
                collide(r);
            },
            act: |r| git(r, &["merge", "-X", "theirs", "theirs"]),
            seen: Seen::AtOperation,
            changes_value: true,
        },
        Row {
            name: "same-name collision replayed by rerere",
            before: |r| {
                let rel = collide(r);
                git(r, &["config", "rerere.enabled", "true"]);
                assert!(
                    !git_try(r, &["merge", "theirs"]),
                    "the first merge conflicts"
                );
                git(r, &["checkout", "--theirs", &rel]);
                git(r, &["add", "-A"]);
                git(r, &["commit", "-m", "resolved"]);
                git(r, &["reset", "-q", "--hard", "HEAD~1"]);
            },
            act: |r| {
                assert!(
                    !git_try(r, &["merge", "theirs"]),
                    "rerere leaves the merge stopped"
                );
            },
            seen: Seen::AtOperation,
            changes_value: true,
        },
        Row {
            name: "line endings by core.autocrlf and the renormalize recipe",
            before: nothing,
            act: |r| {
                git(r, &["config", "core.autocrlf", "true"]);
                recipe(r);
            },
            seen: Seen::AtOperation,
            changes_value: false,
        },
        Row {
            name: "line endings by an eol attribute and the renormalize recipe",
            before: nothing,
            act: |r| {
                std::fs::write(r.join(".gitattributes"), "*.json eol=crlf\n").unwrap();
                recipe(r);
            },
            seen: Seen::AtOperation,
            changes_value: false,
        },
        Row {
            name: "a smudge filter that changes values, and the renormalize recipe",
            before: nothing,
            act: |r| {
                git(
                    r,
                    &[
                        "config",
                        "filter.note.smudge",
                        "sed s/original.note/smudged.note/",
                    ],
                );
                git(
                    r,
                    &[
                        "config",
                        "filter.note.clean",
                        "sed s/smudged.note/original.note/",
                    ],
                );
                std::fs::write(r.join(".gitattributes"), "_amendments/*.json filter=note\n")
                    .unwrap();
                recipe(r);
            },
            seen: Seen::AtOperation,
            changes_value: true,
        },
    ]
}

/// One row against a campaign whose root is `root`: the actor acts on a handle that is open, and
/// the handle's reads are held to the row.
fn hold(row: &Row, root: &Path) {
    let reads = Arc::new(AtomicUsize::new(0));
    let options = options_with(counting_history_reads(Arc::clone(&reads)));
    (row.before)(root);
    let mut cache = CachedCampaign::open(root, &name("demo"), options).unwrap();
    let before = cache.read().unwrap().amendments().clone();
    same_as_cold(row.name, cache.read().unwrap(), root);
    reads.store(0, Ordering::SeqCst);

    (row.act)(root);

    let mut cold_open = cold(root);
    let after = cold_open.read().unwrap().amendments().clone();
    assert_eq!(
        before != after,
        row.changes_value,
        "{}: the actor changes the value of a history file or does not, as the row says",
        row.name
    );
    let warm = checked(&mut cache);
    let verified = reads.swap(0, Ordering::SeqCst);
    match row.seen {
        Seen::AtOperation => {
            assert!(
                verified > 0,
                "{}: the git stamp moved, so the read verified the history files",
                row.name
            );
            same_as_cold(row.name, warm, root);
        }
        Seen::AtVerified => assert_eq!(
            verified, 0,
            "{}: no git operation, so the read trusted the history files by name",
            row.name
        ),
    }
    let warm = cache.read_verified().unwrap();
    same_as_cold(&format!("{}, after read_verified", row.name), warm, root);
}

/// A value-changing same-name rewrite of a history file is seen by the next git operation and, with
/// no git operation, by `read_verified`: the history guard. Every row is a change class a real
/// actor makes (probe P5), made by real git.
#[test]
fn a_history_rewrite_is_seen_by_the_next_git_operation_or_by_read_verified() {
    for row in rows() {
        let disk = world();
        hold(&row, &disk.root);
    }
    // The names are trusted, not the contents: a history file that goes or appears under a new name
    // is seen at once, a stray file beside the records or not.
    let disk = world();
    let root = &disk.root;
    let mut cache = CachedCampaign::open(root, &name("demo"), Options::default()).unwrap();
    same_as_cold("names, as opened", cache.read().unwrap(), root);
    let comments = root.join("_comments");
    // Another handle writes a comment: a new name in the directory.
    cold(root)
        .comment(req(
            None,
            None,
            rdm_schema::ops::CommentOp {
                node_id: nid(3),
                text: vec!["another comment".into()],
            },
        ))
        .unwrap();
    same_as_cold("a history file appears", checked(&mut cache), root);
    // The last name goes, so the table holds one more than the listing: the end of the listing is
    // part of the comparison.
    let mut names: Vec<_> = std::fs::read_dir(&comments)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| !p.file_name().is_some_and(|n| n == ".DS_Store"))
        .collect();
    names.sort();
    std::fs::remove_file(names.last().unwrap()).unwrap();
    same_as_cold("a history file goes", checked(&mut cache), root);
}

/// The campaign of a git worktree is found by its `.git` file, whether it holds an absolute
/// gitdir or a relative one.
#[test]
fn a_worktree_is_found_by_its_git_file_absolute_or_relative() {
    for relative in [false, true] {
        let disk = world();
        let tmp = tempfile::tempdir().unwrap();
        let wt = tmp.path().join("demo");
        git(
            &disk.root,
            &["worktree", "add", "-q", wt.to_str().unwrap(), "-b", "wt"],
        );
        if relative {
            let file = wt.join(".git");
            let text = std::fs::read_to_string(&file).unwrap();
            let target = PathBuf::from(text.trim().strip_prefix("gitdir:").unwrap().trim());
            let from = std::fs::canonicalize(&wt).unwrap();
            let target = std::fs::canonicalize(&target).unwrap();
            // The worktree is a sibling temporary directory of the repository: climb to the
            // common ancestor by hand, as a tool that writes relative paths does.
            let mut up = PathBuf::new();
            let mut base = from.as_path();
            while !target.starts_with(base) {
                up.push("..");
                base = base.parent().unwrap();
            }
            let rel = up.join(target.strip_prefix(base).unwrap());
            std::fs::write(
                &file,
                format!("gitdir: {}\n", rel.to_string_lossy().replace('\\', "/")),
            )
            .unwrap();
        }
        let row = Row {
            name: if relative {
                "a worktree with a relative gitdir"
            } else {
                "a worktree with an absolute gitdir"
            },
            before: nothing,
            act: |r| git(r, &["checkout", "fix"]),
            seen: Seen::AtOperation,
            changes_value: true,
        };
        hold(&row, &wt);
    }
}

/// A node file replaced by rename, with the listing's metadata lagging it, is caught by the stat
/// that confirms a file whose entry is racy: the entry of a file written less than the racy window
/// ago. Seen red with the confirmation removed. The lag is planted by a file system that lists
/// what it first listed; on Windows the real one is run by the second test.
#[test]
fn a_stale_listing_of_a_just_replaced_node_file_is_confirmed_by_a_stat() {
    let disk = Disk::with(&base());
    let mut cache =
        CachedCampaign::open(&disk.root, &name("demo"), options_with(frozen_listing())).unwrap();
    cache.read().unwrap(); // the first listing: what the file system will keep reporting
    let node = disk.path(&file(4));
    let staged = disk.path("staged");
    let text = std::fs::read_to_string(&node).unwrap();
    assert!(text.contains("a goal"));
    std::fs::write(&staged, text.replace("a goal", "b goal")).unwrap();
    std::fs::rename(&staged, &node).unwrap();
    assert_eq!(
        leaf_in(checked(&mut cache), 4).goal,
        "b goal",
        "the listing still reports the old file, and the read confirmed it"
    );
    same_as_cold("a stale listing", checked(&mut cache), &disk.root);
}

/// On the real file system: node files replaced by rename, each read straight after, equal a cold
/// read. On NTFS the listing's metadata is the one that can lag; elsewhere this holds trivially.
#[test]
fn node_files_replaced_by_rename_are_seen_straight_after() {
    let disk = Disk::with(&base());
    let mut cache = CachedCampaign::open(&disk.root, &name("demo"), Options::default()).unwrap();
    let node = disk.path(&file(4));
    let staged = disk.path("staged");
    for i in 0..100 {
        let (from, to) = if i % 2 == 0 {
            ("a goal", "b goal")
        } else {
            ("b goal", "a goal")
        };
        let text = std::fs::read_to_string(&node).unwrap();
        std::fs::write(&staged, text.replace(from, to)).unwrap();
        std::fs::rename(&staged, &node).unwrap();
        assert_eq!(leaf_in(checked(&mut cache), 4).goal, to, "replacement {i}");
    }
}

/// Bug caught: the merge of A's check that stops advancing over the held rows at a row that is no
/// longer listed: every name after it then looks new and its file is read again, though its
/// listing metadata vouches for it. The values come out the same, so only the reads show it. With
/// the node files `n_00000001` to `n_00000005` held and the third deleted, the check reads none of
/// the files that stay.
#[test]
fn a_node_file_gone_from_the_middle_costs_no_read_of_the_names_after_it() {
    let disk = world();
    let root = &disk.root;
    // Aged files: a file written in the last instants is read again whatever its listing says.
    age(root);
    let reads = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&reads);
    let options = options_with(common::hooked::observing(move |at, p| {
        if at == common::hooked::At::Read && p.parent().is_some_and(|d| d.ends_with("nodes")) {
            counted.fetch_add(1, Ordering::SeqCst);
        }
    }));
    let mut cache = CachedCampaign::open(root, &name("demo"), options).unwrap();
    cache.read().unwrap();
    reads.store(0, Ordering::SeqCst);
    std::fs::remove_file(root.join(format!("nodes/{}.json", nid(3)))).unwrap();
    let warm = checked(&mut cache);
    same_as_cold("a node file gone from the middle", warm, root);
    assert_eq!(
        reads.load(Ordering::SeqCst),
        0,
        "the names that stay are vouched for by their listing, not read again"
    );
}
