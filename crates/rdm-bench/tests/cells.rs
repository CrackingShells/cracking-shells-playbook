//! Guards of the bench cells leaf (`bench_cells`): what the cells and their instruments are relied
//! on to do. `rdm-bench` is a binary crate, so a test reaches a module by including its source.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use rdm_engine::cache::CachedCampaign;
use rdm_engine::codec::encode;
use rdm_engine::fs::{Durability, Fs};
use rdm_engine::store::Options;
use rdm_schema::ids::{CriterionId, Name, NodeId};
use rdm_schema::stored::{Criterion, Directory, DirectoryKind, Node};
use rdm_schema::{FORMAT_VERSION, version_string};

#[path = "../src/countingfs.rs"]
mod countingfs;

use countingfs::CountingFs;

/// A file in `dir`, written outside any counter.
fn plain_file(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, bytes).expect("a file in a temp dir");
    path
}

/// `(method, calls, bytes)` of every row of a snapshot, in the order of the `Fs` trait.
fn calls_and_bytes(fs: &CountingFs) -> Vec<(&'static str, u64, u64)> {
    fs.snapshot()
        .rows()
        .iter()
        .map(|(name, c)| (*name, c.calls, c.bytes))
        .collect()
}

/// The methods that were called, with their call counts, in the order of the `Fs` trait.
fn called(fs: &CountingFs) -> Vec<(&'static str, u64)> {
    calls_and_bytes(fs)
        .into_iter()
        .filter(|(_, calls, _)| *calls > 0)
        .map(|(name, calls, _)| (name, calls))
        .collect()
}

#[test]
fn counting_fs_counts_each_method() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let root = dir.path();
    let fs = CountingFs::new();

    fs.create_dir_all(&root.join("a/b")).expect("create dirs");
    fs.write_new(&root.join("f1"), b"hello").expect("write f1");
    fs.write_new(&root.join("f2"), b"abc").expect("write f2");
    fs.sync_file(&root.join("f1"), Durability::Fsync)
        .expect("sync f1");
    fs.sync_dir(root, Durability::Fsync).expect("sync dir");
    fs.rename(&root.join("f2"), &root.join("f3"))
        .expect("rename");
    fs.hard_link(&root.join("f1"), &root.join("f4"))
        .expect("link");
    fs.remove_file(&root.join("f4")).expect("remove");
    for _ in 0..2 {
        assert_eq!(fs.read(&root.join("f1")).expect("read f1"), b"hello");
    }
    // `a`, `f1` and `f3` are left in the directory.
    assert_eq!(fs.list_dir(root).expect("list").len(), 3);
    for _ in 0..3 {
        fs.stat(&root.join("f1")).expect("stat f1");
    }
    // A failed call is a call: a signature counts what the store asked for, not what succeeded.
    assert!(fs.stat(&root.join("missing")).is_err());

    // Written out by hand from the sequence above, in the order of the `Fs` trait.
    let expected = vec![
        ("create_dir_all", 1, 0),
        ("write_new", 2, 8),
        ("sync_file", 1, 0),
        ("sync_dir", 1, 0),
        ("rename", 1, 0),
        ("hard_link", 1, 0),
        ("remove_file", 1, 0),
        ("read", 2, 10),
        ("list_dir", 1, 0),
        ("stat", 4, 0),
    ];
    assert_eq!(calls_and_bytes(&fs), expected);
}

/// A campaign of one node, the root, written by the codec (the real producer of node files). Its
/// file is made old, so no entry is racy and a warm read reads nothing.
fn one_node_campaign(root: &Path) -> Name {
    let slug = Name::parse("cells_test").expect("a valid name");
    let criterion = |id: &str, text: &str| Criterion {
        id: CriterionId::parse(id).expect("a valid criterion id"),
        text: text.to_owned(),
        met: false,
        extra: Default::default(),
    };
    let id = NodeId::parse("n_00000001").expect("a valid node id");
    let node = Node::Directory(Directory {
        schema_version: version_string(FORMAT_VERSION),
        id: id.clone(),
        kind: DirectoryKind::Campaign,
        name: slug.clone(),
        parent_id: None,
        order: None,
        title: "The root".to_owned(),
        context: vec!["context".to_owned()],
        references: vec![],
        goal: "a goal".to_owned(),
        preconditions: vec![criterion("c_000001", "a precondition")],
        success_gates: vec![criterion("c_000002", "a gate")],
        gotchas: vec![],
        notes: vec![],
        marks: vec![],
        extra: Default::default(),
    });
    std::fs::create_dir_all(root.join("nodes")).expect("the nodes directory");
    let file = plain_file(
        &root.join("nodes"),
        &format!("{id}.json"),
        encode(&node).as_bytes(),
    );
    let old = SystemTime::now() - Duration::from_secs(3600);
    std::fs::File::options()
        .write(true)
        .open(&file)
        .and_then(|f| f.set_modified(old))
        .expect("an old mtime");
    slug
}

#[test]
fn counting_fs_counts_the_stores_calls_through_options_fs() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let slug = one_node_campaign(dir.path());
    let fs = Arc::new(CountingFs::new());
    let options = Options {
        fs: Arc::clone(&fs) as Arc<dyn Fs + Send + Sync>,
        ..Options::default()
    };

    // Cold open of a campaign of one file: the root is listed once to check it is a directory, then
    // each of the three record directories is listed, and the one file is statted and read.
    let mut campaign = CachedCampaign::open(dir.path(), &slug, options).expect("opens cold");
    assert_eq!(called(&fs), vec![("read", 1), ("list_dir", 4), ("stat", 1)]);

    // A warm read with no change: the three directories are listed and the file is statted, and
    // nothing is read. Counted from a reset, so the open does not show.
    fs.reset();
    campaign.read().expect("warm read");
    assert_eq!(called(&fs), vec![("list_dir", 3), ("stat", 1)]);
}

#[test]
fn planted_stat_delay_equals_stat_calls() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let file = plain_file(dir.path(), "f", b"x");
    let fs = CountingFs::new().with_stat_delay(Duration::from_micros(50));

    for _ in 0..20 {
        fs.stat(&file).expect("stat");
    }
    fs.read(&file).expect("read");

    let counts = fs.snapshot();
    assert_eq!(counts.stat.calls, 20, "the count equals the calls made");
    assert_eq!(counts.read.calls, 1);
    assert!(
        counts.stat.ns >= 20 * 50_000,
        "20 stats with 50 us planted took {} ns",
        counts.stat.ns
    );
}

#[test]
fn counts_are_exact_across_threads() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let file = plain_file(dir.path(), "f", b"x");
    let fs = Arc::new(CountingFs::new());

    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                for _ in 0..250 {
                    fs.stat(&file).expect("stat");
                }
            });
        }
    });

    assert_eq!(called(&fs), vec![("stat", 1000)]);
}

// ---------------------------------------------------------------------------------------------
// The cells, driven through the built binary: the path the matrix takes.

/// Run `rdm-bench` with its scratch under `home`.
fn bench(home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rdm-bench"))
        .env("RDM_BENCH_HOME", home)
        .args(args)
        .output()
        .expect("the bench binary runs")
}

/// The first value of each `key=value` line of a run's output.
fn key_values(output: &Output) -> BTreeMap<String, String> {
    let mut found = BTreeMap::new();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        if let Some((key, value)) = line.split_once('=') {
            found
                .entry(key.to_owned())
                .or_insert_with(|| value.to_owned());
        }
    }
    found
}

/// Where `generate` says the master is: the first word of its `path=` line.
fn master_path_of(generate: &Output) -> PathBuf {
    let said = key_values(generate);
    let line = said.get("path").expect("generate prints its path");
    PathBuf::from(line.split(' ').next().expect("a path"))
}

/// The distinct `path` values of `cells_expected.csv`.
fn expected_paths() -> BTreeSet<String> {
    let csv = Path::new(env!("CARGO_MANIFEST_DIR")).join("study/cells_expected.csv");
    let text = std::fs::read_to_string(csv).expect("cells_expected.csv");
    let mut lines = text.lines();
    let column = lines
        .next()
        .and_then(|header| header.split(',').position(|c| c == "path"))
        .expect("a path column");
    lines
        .filter_map(|line| line.split(',').nth(column))
        .map(str::to_owned)
        .collect()
}

#[test]
fn registry_names_equal_cells_expected() {
    let home = tempfile::tempdir().expect("a temp dir");
    let output = bench(home.path(), &["cells"]);
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8_lossy(&output.stdout);
    let names: Vec<&str> = text
        .lines()
        .filter_map(|line| line.split(' ').next())
        .collect();
    let distinct: BTreeSet<String> = names.iter().map(|n| (*n).to_owned()).collect();
    assert_eq!(
        names.len(),
        distinct.len(),
        "a name is in the registry twice"
    );
    assert_eq!(distinct, expected_paths());
    assert_eq!(distinct.len(), 45);
}

/// The two ceilings that cannot be measured with what the engine and `Cargo.toml` expose, and what
/// the reason each gives must name.
const UNSUPPORTED: [(&str, &str); 2] = [
    ("ceiling_decode_typed", "serde_json"),
    ("ceiling_digest", "digest"),
];

#[test]
fn signature_of_every_cell_holds_on_a_small_campaign() {
    let home = tempfile::tempdir().expect("a temp dir");
    let master = bench(
        home.path(),
        &["generate", "--nodes", "160", "--history", "10"],
    );
    assert!(master.status.success(), "{master:?}");
    let path = master_path_of(&master);
    // The record directories the ceilings list are spelled in the cells as literals: they must be
    // the directories a generated campaign really has.
    let mut dirs: Vec<String> = std::fs::read_dir(&path)
        .expect("the master")
        .map(|e| {
            e.expect("an entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    dirs.sort();
    assert_eq!(dirs, ["_amendments", "_comments", "nodes"]);

    let mut failures = Vec::new();
    for name in expected_paths() {
        let run = bench(
            home.path(),
            &[
                "cell",
                "--cell",
                &name,
                "--nodes",
                "160",
                "--history",
                "10",
                "--window-s",
                "2",
                "--run-id",
                "signature",
            ],
        );
        let said = key_values(&run);
        if !run.status.success() {
            failures.push(format!(
                "{name}: failed: {}",
                String::from_utf8_lossy(&run.stderr)
            ));
        } else if let Some((_, needle)) = UNSUPPORTED.iter().find(|(n, _)| *n == name) {
            let reason = said.get("unsupported").cloned().unwrap_or_default();
            if !reason.contains(needle) {
                failures.push(format!("{name}: unsupported with {reason:?}"));
            }
        } else if said.get("signature_ok").map(String::as_str) != Some("1") {
            let diff = said.get("signature_diff").cloned().unwrap_or_default();
            failures.push(format!("{name}: signature differs: {diff}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Every file under `dir`, as a path relative to it.
fn files_under(dir: &Path, base: &Path, into: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("a directory") {
        let entry = entry.expect("an entry");
        if entry.file_type().expect("a file type").is_dir() {
            files_under(&entry.path(), base, into);
        } else {
            into.push(
                entry
                    .path()
                    .strip_prefix(base)
                    .expect("under base")
                    .to_path_buf(),
            );
        }
    }
}

#[test]
fn run_copy_preserves_mtimes() {
    let home = tempfile::tempdir().expect("a temp dir");
    let master = bench(
        home.path(),
        &["generate", "--nodes", "160", "--history", "1"],
    );
    assert!(master.status.success(), "{master:?}");
    let master = master_path_of(&master);

    let run = bench(
        home.path(),
        &[
            "cell",
            "--cell",
            "ceiling_list_only",
            "--nodes",
            "160",
            "--history",
            "1",
            "--keep",
            "--run-id",
            "mtimes",
        ],
    );
    assert!(run.status.success(), "{run:?}");
    let said = key_values(&run);
    assert_eq!(
        said["copy_method"], "set_modified",
        "the copy method is recorded"
    );
    let copy = PathBuf::from(&said["run_copy"]);

    let mut files = Vec::new();
    files_under(&master, &master, &mut files);
    assert!(
        files.len() >= 320,
        "a fresh campaign of 160 nodes has 320 files"
    );
    for file in &files {
        let (from, to) = (master.join(file), copy.join(file));
        let mtime = |p: &Path| {
            std::fs::metadata(p)
                .and_then(|m| m.modified())
                .expect("an mtime")
        };
        assert_eq!(
            mtime(&from),
            mtime(&to),
            "{} lost its mtime",
            file.display()
        );
        assert!(
            !std::fs::metadata(&to)
                .expect("a copied file")
                .permissions()
                .readonly(),
            "{} is not writable",
            file.display()
        );
    }
    assert!(
        std::fs::metadata(&master)
            .expect("the master")
            .permissions()
            .readonly(),
        "the master stays read-only"
    );
    // A writer can change the copy, and it can be deleted.
    let first = copy.join(&files[0]);
    std::fs::write(&first, b"changed").expect("a writer changes the copy");
    std::fs::remove_dir_all(&copy).expect("the copy is deletable");
}
