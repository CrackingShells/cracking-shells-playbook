//! Guards of the bench cells leaf (`bench_cells`): what the cells and their instruments are relied
//! on to do. `rdm-bench` is a binary crate, so a test reaches a module by including its source.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use rdm_engine::cache::CachedCampaign;
use rdm_engine::codec::encode;
use rdm_engine::fs::{Durability, Fs};
use rdm_engine::store::{Options, RECORD_DIRS};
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

    // On NTFS the open pauses and stats the record directories again when one was modified less than
    // 2 ms ago (`settled_dir_stats`): the campaign was made a moment ago, so the count below holds
    // once the directories are older than that, as a campaign someone left is.
    if cfg!(windows) {
        std::thread::sleep(Duration::from_millis(5));
    }
    // Cold open of a campaign of one file: the root is listed once to check it is a directory, then
    // each of the three record directories is listed, and the one file is statted and read. Each
    // record directory is statted too, once, for the journal position the first write starts from.
    let mut campaign = CachedCampaign::open(dir.path(), &slug, options).expect("opens cold");
    assert_eq!(
        called(&fs),
        vec![
            ("read", 1),
            ("list_dir", 4),
            (
                "stat",
                1 + u64::try_from(RECORD_DIRS).expect("a small count")
            )
        ]
    );

    // A warm read with no change makes no call: the OS has reported nothing. The events of the
    // campaign's own creation are delivered first, and a read takes them.
    campaign.await_delivery().expect("the events are delivered");
    campaign.read().expect("settling read");
    fs.reset();
    campaign.read().expect("warm read");
    assert!(called(&fs).is_empty());
}

#[test]
fn the_journal_holds_every_mutating_call_and_the_harness_s_own_writes() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let root = dir.path();
    let file = tempfile::tempfile().expect("a temp file");
    let fs = CountingFs::new();
    fs.journal_to(file);
    fs.create_dir_all(&root.join("a")).expect("dirs");
    fs.write_new(&root.join("a/f1"), b"x").expect("write");
    fs.hard_link(&root.join("a/f1"), &root.join("a/f2"))
        .expect("link");
    fs.rename(&root.join("a/f2"), &root.join("a/f3"))
        .expect("rename");
    fs.remove_file(&root.join("a/f3")).expect("remove");
    // Calls that change nothing are not journaled, and a failed mutating call is: it may have
    // created what the restore must remove.
    fs.sync_file(&root.join("a/f1"), Durability::Fsync)
        .expect("sync");
    fs.sync_dir(&root.join("a"), Durability::Fsync)
        .expect("sync");
    fs.read(&root.join("a/f1")).expect("read");
    fs.list_dir(&root.join("a")).expect("list");
    fs.stat(&root.join("a/f1")).expect("stat");
    assert!(fs.write_new(&root.join("a/f1"), b"y").is_err(), "exists");
    // The harness's own `std::fs` write registers itself.
    fs.touch(&root.join("a/own"));
    // Resetting the counters does not forget what was changed.
    fs.reset();
    // In the order of the calls: `hard_link` records its link, `rename` both paths, `remove_file` its
    // path, the failed `write_new` its path, and the harness's own write what it registered.
    let want: Vec<PathBuf> = ["a", "a/f1", "a/f2", "a/f2", "a/f3", "a/f3", "a/f1", "a/own"]
        .iter()
        .map(|p| root.join(p))
        .collect();
    assert_eq!(fs.journal_paths(), want, "a look does not clear it");
    assert_eq!(fs.take_journal(), want);
    assert!(fs.take_journal().is_empty(), "taking clears it");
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

/// The scratch home of one test. Masters are read-only, which `TempDir` cannot remove, so the guard
/// gives write permission back to the tree before it deletes it.
struct Home(PathBuf);

impl Home {
    fn new() -> Self {
        Self(
            tempfile::Builder::new()
                .prefix("rdm-bench-test-")
                .tempdir()
                .expect("a temp dir")
                .keep(),
        )
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

/// Give the owner write permission on `path`, which a read-only master took away.
///
/// The generator's `make_writable` does this for a whole tree, and the product code uses it. This test
/// crate cannot include `generator.rs` for it: five of its items would be dead code here, and
/// `allow(dead_code)` is barred by the hygiene gate. So this stays, as the one copy in the tests.
#[cfg(unix)]
fn make_writable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    if let Ok(meta) = std::fs::metadata(path) {
        let mut permissions = meta.permissions();
        permissions.set_mode(permissions.mode() | 0o200);
        let _ = std::fs::set_permissions(path, permissions);
    }
}

/// Windows has the read-only attribute and nothing else: a master is made read-only with it, and a
/// file that has it cannot be opened for writing, which stamping a time needs.
#[cfg(windows)]
fn make_writable(path: &Path) {
    if let Ok(meta) = std::fs::metadata(path) {
        let mut permissions = meta.permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        let _ = std::fs::set_permissions(path, permissions);
    }
}

fn make_tree_writable(dir: &Path) {
    make_writable(dir);
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            make_tree_writable(&entry.path());
        } else {
            make_writable(&entry.path());
        }
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        make_tree_writable(&self.0);
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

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
    let home = Home::new();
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
    assert_eq!(distinct.len(), 64);
}

/// The cells that cannot be measured in this build, and what the reason each gives must name: the
/// digest ceiling needs the engine's profile feature; each wide ceiling exists on one OS (or needs a
/// feature: `uring`, `mimalloc`), and answers `Unsupported` elsewhere with the reason it names.
fn unsupported_here() -> Vec<(&'static str, &'static str)> {
    [
        ("ceiling_digest", "profile", !cfg!(feature = "profile")),
        (
            "ceiling_read_unchecked",
            "profile",
            !cfg!(feature = "profile"),
        ),
        // Registered, and excluded by the matrix until `graph_view` makes it measurable.
        ("project_outline", "needs GraphView", true),
        ("ceiling_stat_by_name", "Windows only", !cfg!(windows)),
        (
            "ceiling_list_bulk_attr",
            "macOS only",
            !cfg!(target_os = "macos"),
        ),
        (
            "ceiling_list_statx_loop",
            "Linux only",
            !cfg!(target_os = "linux"),
        ),
        (
            "ceiling_list_statx_uring",
            "io_uring",
            !cfg!(all(target_os = "linux", feature = "uring")),
        ),
        (
            "ceiling_decode_value_mimalloc",
            "mimalloc",
            !cfg!(feature = "mimalloc"),
        ),
    ]
    .into_iter()
    .filter_map(|(cell, needle, absent)| absent.then_some((cell, needle)))
    .collect()
}

/// The dictionary names every path of the grid and every ceiling's mode: a row of a new cell must
/// not be refused for want of a value.
#[test]
fn the_dictionary_enumerates_every_path_and_ceiling_mode() {
    let text =
        std::fs::read_to_string(study_dir().join("dictionary.json")).expect("the dictionary");
    let dictionary: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    let allowed = |name: &str| -> BTreeSet<String> {
        dictionary["variables"]
            .as_array()
            .expect("variables")
            .iter()
            .find(|v| v["name"] == name)
            .unwrap_or_else(|| panic!("no variable {name}"))["allowed_values"]
            .as_array()
            .expect("allowed values")
            .iter()
            .map(|v| v.as_str().expect("a string").to_owned())
            .collect()
    };
    let paths = expected_paths();
    // The baseline's rows of the deleted `ceiling_read_no_revalidate` stay valid: the dictionary
    // keeps its path and mode, marked superseded by `read_unchecked`.
    let mut named = paths.clone();
    named.insert("ceiling_read_no_revalidate".to_owned());
    // The rows of the deleted `control_planted_stat` of the baseline stay valid likewise.
    named.insert("control_planted_stat".to_owned());
    assert_eq!(allowed("path"), named);
    let mut modes: BTreeSet<String> = named
        .iter()
        .filter_map(|p| p.strip_prefix("ceiling_").map(str::to_owned))
        .collect();
    modes.insert("none".to_owned());
    assert_eq!(allowed("ceiling_mode"), modes);
}

#[test]
fn signature_of_every_cell_holds_on_a_small_campaign() {
    let home = Home::new();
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

    let unsupported = unsupported_here();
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
        } else if let Some((_, needle)) = unsupported.iter().find(|(n, _)| *n == name) {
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
    let home = Home::new();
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
    assert!(
        said["copy_ns"].parse::<u64>().is_ok_and(|ns| ns > 0),
        "the time of the copy is reported"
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

#[test]
fn generate_dest_writes_a_plain_campaign_and_never_inside_masters() {
    let home = Home::new();
    let dest = home.path().join("mine");
    let made = bench(
        home.path(),
        &[
            "generate",
            "--nodes",
            "160",
            "--history",
            "1",
            "--dest",
            dest.to_str().expect("UTF-8 path"),
        ],
    );
    assert!(made.status.success(), "{made:?}");
    assert!(
        dest.join("nodes").is_dir(),
        "the campaign is written at --dest"
    );
    assert!(
        !home.path().join("masters").exists(),
        "a campaign of one's own makes no master"
    );

    let inside = home.path().join("masters").join("anything");
    let refused = bench(
        home.path(),
        &[
            "generate",
            "--nodes",
            "160",
            "--history",
            "1",
            "--dest",
            inside.to_str().expect("UTF-8 path"),
        ],
    );
    assert!(!refused.status.success(), "{refused:?}");
    assert!(
        String::from_utf8_lossy(&refused.stderr).contains("masters"),
        "{refused:?}"
    );
    assert!(!inside.exists(), "nothing was written inside masters/");
}

#[test]
fn a_thread_cell_with_a_writer_reports_what_the_writer_waited() {
    let home = Home::new();
    let with_writer = bench(
        home.path(),
        &[
            "cell",
            "--cell",
            "conc_threads_t4_w1",
            "--nodes",
            "160",
            "--history",
            "1",
            "--window-s",
            "3",
        ],
    );
    assert!(with_writer.status.success(), "{with_writer:?}");
    let said = key_values(&with_writer);
    assert!(
        said.contains_key("writer_wait_ns"),
        "a writer sharing the lock reports its wait: {said:?}"
    );
    let without = bench(
        home.path(),
        &[
            "cell",
            "--cell",
            "conc_threads_t4_w0",
            "--nodes",
            "160",
            "--history",
            "1",
            "--window-s",
            "3",
        ],
    );
    assert!(without.status.success(), "{without:?}");
    assert!(
        !key_values(&without).contains_key("writer_wait_ns"),
        "no writer, no wait"
    );
}

// ---------------------------------------------------------------------------------------------
// The matrix: rows of the three datasets from a small grid of one's own.

/// One CSV line as cells, with quotes honoured.
fn csv_cells(line: &str) -> Vec<String> {
    let (mut cells, mut cell, mut quoted) = (Vec::new(), String::new(), false);
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, quoted) {
            ('"', true) if chars.peek() == Some(&'"') => {
                cell.push('"');
                chars.next();
            }
            ('"', _) => quoted = !quoted,
            (',', false) => cells.push(std::mem::take(&mut cell)),
            (c, _) => cell.push(c),
        }
    }
    cells.push(cell);
    cells
}

/// The rows of a CSV file, each a map from column to value.
fn read_csv(path: &Path) -> Vec<BTreeMap<String, String>> {
    let text = std::fs::read_to_string(path).expect("the file was written");
    let mut lines = text.lines();
    let header = csv_cells(lines.next().expect("a header"));
    lines
        .map(|line| {
            let cells = csv_cells(line);
            assert_eq!(cells.len(), header.len(), "{line}");
            header.iter().cloned().zip(cells).collect()
        })
        .collect()
}

/// A grid of one's own in the form of `cells_expected.csv`: `(path, nodes, history)` of one host.
fn write_grid(dir: &Path, host: &str, cells: &[(&str, u32, u32)]) -> PathBuf {
    let build = if cfg!(feature = "profile") {
        "on"
    } else {
        "off"
    };
    let mut text = String::from("host,nodes,history,path,build_profile\n");
    for (path, nodes, history) in cells {
        text.push_str(&format!("{host},{nodes},{history},{path},{build}\n"));
    }
    let file = dir.join("grid.csv");
    std::fs::write(&file, text).expect("a grid is written");
    file
}

/// Run a matrix of the grid at `grid` with the small settings the tests use.
fn matrix(home: &Path, host: &str, grid: &Path, out: &Path, extra: &[&str]) -> Output {
    matrix_with(home, host, grid, out, extra, &[])
}

/// [`matrix`] with `env` set for the matrix and the children it starts.
fn matrix_with(
    home: &Path,
    host: &str,
    grid: &Path,
    out: &Path,
    extra: &[&str],
    env: &[(&str, &str)],
) -> Output {
    let mut args = vec![
        "matrix",
        "--host",
        host,
        "--cells",
        grid.to_str().expect("UTF-8 path"),
        "--out",
        out.to_str().expect("UTF-8 path"),
        "--k",
        "5",
        "--warmup",
        "1",
        "--window-s",
        "3",
        "--run-id",
        "m",
        // Other agents build on this machine; the refusal has its own test.
        "--ignore-builders",
    ];
    args.extend_from_slice(extra);
    Command::new(env!("CARGO_BIN_EXE_rdm-bench"))
        .env("RDM_BENCH_HOME", home)
        .envs(env.iter().copied())
        .args(&args)
        .output()
        .expect("the bench binary runs")
}

/// The grid of `small_matrix`: one path of each kind that a row can be.
const SMALL: [(&str, u32, u32); 5] = [
    ("warm_read_nochange", 160, 1),
    ("write_comment_process", 160, 1),
    ("conc_threads_t4_w1", 160, 1),
    ("ceiling_digest", 160, 1),
    ("ceiling_list_only", 160, 1),
];

#[test]
fn every_run_is_a_row_and_every_kept_row_held_its_signature() {
    let home = Home::new();
    let out = home.path().join("out");
    let grid = write_grid(home.path(), "macos", &SMALL);
    let ran = matrix(
        home.path(),
        "macos",
        &grid,
        &out,
        &[
            "--runs",
            "2",
            "--skip",
            "ceiling_list_only",
            "--reason",
            "ci_budget",
        ],
    );
    assert!(ran.status.success(), "{ran:?}");

    let runs = read_csv(&out.join("runs.csv"));
    assert_eq!(runs.len(), SMALL.len() * 2, "one row per run of each cell");
    let mut orders: Vec<u32> = runs
        .iter()
        .map(|r| r["order_index"].parse().expect("an order"))
        .collect();
    orders.sort_unstable();
    assert_eq!(orders, (0..10).collect::<Vec<u32>>(), "a position each");
    let ids: BTreeSet<&str> = runs.iter().map(|r| r["run_id"].as_str()).collect();
    assert_eq!(ids.len(), runs.len(), "run_id is unique");
    // Rows are written in the order the runs were made, which is order_index, and it is the seeded
    // shuffle's, not the grid's (each cell twice in a row).
    let written: Vec<u32> = runs
        .iter()
        .map(|r| r["order_index"].parse().expect("an order"))
        .collect();
    assert_eq!(written, (0..10).collect::<Vec<u32>>(), "written as run");
    let in_grid_order: Vec<&str> = SMALL
        .iter()
        .flat_map(|(path, _, _)| [*path, *path])
        .collect();
    let as_run: Vec<&str> = runs.iter().map(|r| r["path"].as_str()).collect();
    assert_ne!(
        as_run, in_grid_order,
        "the order is shuffled, not the grid's"
    );

    for row in &runs {
        let cell = &row["path"];
        if row["excluded"] == "0" {
            assert_eq!(
                row["signature_ok"], "1",
                "{cell}: a kept row held its signature"
            );
            assert_ne!(row["master_hash"], "NA", "{cell}");
            let method = if cfg!(target_os = "macos") {
                "clonefile"
            } else {
                "copy_set_modified"
            };
            assert_eq!(row["copy_method"], method, "{cell}");
            assert_ne!(row["wall_ns"], "NA", "{cell}");
        } else {
            let reason = &row["exclusion_reason"];
            assert!(
                !reason.is_empty() && reason != "NA",
                "{cell}: an exclusion says why"
            );
        }
    }
    let reasons = |path: &str| -> BTreeSet<String> {
        runs.iter()
            .filter(|r| r["path"] == path && r["excluded"] == "1")
            .map(|r| r["exclusion_reason"].clone())
            .collect()
    };
    assert_eq!(
        reasons("ceiling_list_only"),
        BTreeSet::from(["ci_budget".to_owned()])
    );
    let unsupported = reasons("ceiling_digest");
    assert!(
        unsupported
            .iter()
            .all(|r| r.starts_with("unsupported: ") && r.contains("profile")),
        "{unsupported:?}"
    );
    // A profile build measures it: the unsupported reason is the profile-off build's alone.
    assert_eq!(
        unsupported.is_empty(),
        cfg!(feature = "profile"),
        "{unsupported:?}"
    );
    for kept in [
        "warm_read_nochange",
        "write_comment_process",
        "conc_threads_t4_w1",
    ] {
        let rows: Vec<_> = runs.iter().filter(|r| r["path"] == kept).collect();
        assert!(
            rows.iter().all(|r| r["excluded"] == "0"),
            "{kept} ran on both repeats"
        );
    }
    let window = runs
        .iter()
        .find(|r| r["path"] == "conc_threads_t4_w1")
        .expect("a window row");
    assert_eq!(window["threads"], "4");
    assert_eq!(window["concurrent_writer"], "1");
    assert_eq!(
        window["median_ns"], "NA",
        "a throughput cell has no latency"
    );
    assert_ne!(window["reads_per_s"], "NA");
    let window_ns: f64 = window["window_ns"].parse().expect("a window");
    assert!(
        window_ns > 3e9 && window_ns < 3.5e9,
        "the window is the measured one, a little over the 3 s asked: {window_ns}"
    );
    assert_eq!(window["wall_ns"], window["window_ns"]);
    // The rate is the reads completed by the deadline over the nominal 3 s, not over the window
    // as it ran (which a read past the deadline stretches).
    let reads: f64 = window["reads_completed"].parse().expect("reads");
    let rate: f64 = window["reads_per_s"].parse().expect("a rate");
    assert!(
        (reads / rate - 3.0).abs() < 1e-6,
        "{reads} reads at {rate} a second is a window of {}",
        reads / rate
    );

    // The other two datasets belong to kept runs only, and the writer's wait is in the stages.
    let kept: BTreeSet<&str> = runs
        .iter()
        .filter(|r| r["excluded"] == "0")
        .map(|r| r["run_id"].as_str())
        .collect();
    let stages = read_csv(&out.join("stages.csv"));
    assert!(stages.iter().all(|r| kept.contains(r["run_id"].as_str())));
    let waits: Vec<_> = stages
        .iter()
        .filter(|r| r["stage"] == "harness.writer_lock_wait")
        .collect();
    assert_eq!(
        waits.len(),
        2,
        "each repeat of the cell with a writer says what it waited"
    );
    let throughput = read_csv(&out.join("throughput.csv"));
    assert_eq!(
        throughput.len(),
        6,
        "3 seconds of each of the 2 window runs"
    );
    assert!(
        throughput
            .iter()
            .all(|r| kept.contains(r["run_id"].as_str()))
    );
    for run in &runs {
        let has =
            |rows: &[BTreeMap<String, String>]| rows.iter().any(|r| r["run_id"] == run["run_id"]);
        assert_eq!(
            has(&stages),
            run["excluded"] == "0",
            "{}: stages",
            run["path"]
        );
    }

    // No run copy is left behind.
    let leftovers = std::fs::read_dir(home.path().join("runs"))
        .map(|d| d.count())
        .unwrap_or(0);
    assert_eq!(leftovers, 0, "every run copy was removed");
}

#[cfg(unix)]
#[test]
fn load_is_recorded_on_every_kept_run() {
    let home = Home::new();
    let out = home.path().join("out");
    let grid = write_grid(
        home.path(),
        "mac",
        &[("warm_read_nochange", 160, 1), ("tree_rev", 160, 1)],
    );
    let ran = matrix(home.path(), "mac", &grid, &out, &["--runs", "2"]);
    assert!(ran.status.success(), "{ran:?}");
    let runs = read_csv(&out.join("runs.csv"));
    assert_eq!(runs.len(), 4, "every run is a row");
    for row in &runs {
        assert_eq!(
            row["excluded"], "0",
            "no run is excluded for the load, whatever it is: {row:?}"
        );
        assert_ne!(row["load_avg_1m"], "NA", "the load is recorded: {row:?}");
        let load: f64 = row["load_avg_1m"].parse().expect("a load");
        assert!(load >= 0.0);
    }
}

#[test]
fn session_pos_is_written() {
    let home = Home::new();
    let out = home.path().join("out");
    let cells = [
        ("warm_read_nochange", 160, 1),
        ("tree_rev", 160, 1),
        ("single_node_read", 160, 1),
    ];
    let grid = write_grid(home.path(), "macos", &cells);
    let ran = matrix(home.path(), "macos", &grid, &out, &["--runs", "2"]);
    assert!(ran.status.success(), "{ran:?}");
    let runs = read_csv(&out.join("runs.csv"));
    assert_eq!(runs.len(), 6, "three cells, two run indexes");
    // Two sessions of three cells each: a position is inside its session, not the row's index.
    for (index, row) in runs.iter().enumerate() {
        let pos: usize = row["session_pos"].parse().expect("a position");
        assert_eq!(pos, index % 3, "row {index}: {row:?}");
        let session = index / 3;
        assert_eq!(
            row["run_id"],
            format!("m-{session:05}-{pos:02}"),
            "the session is the prefix of the run_id, the position its end"
        );
        assert_eq!(row["order_index"], index.to_string());
    }
    let names: BTreeSet<&str> = runs[..3].iter().map(|r| r["path"].as_str()).collect();
    assert_eq!(names.len(), 3, "each cell once in a session");
}

#[test]
fn the_cold_open_runs_in_a_session_of_its_own() {
    let home = Home::new();
    let out = home.path().join("out");
    let cells = [("cold_open", 160, 1), ("warm_read_nochange", 160, 1)];
    let grid = write_grid(home.path(), "macos", &cells);
    let ran = matrix(home.path(), "macos", &grid, &out, &["--runs", "1"]);
    assert!(ran.status.success(), "{ran:?}");
    let runs = read_csv(&out.join("runs.csv"));
    assert_eq!(runs.len(), 2, "{runs:?}");
    let run_of = |path: &str| {
        runs.iter()
            .find(|r| r["path"] == path)
            .unwrap_or_else(|| panic!("no run of {path}: {runs:?}"))
    };
    let row = run_of("cold_open");
    assert_eq!(row["excluded"], "0", "a solo cell is measured: {row:?}");
    assert_eq!(row["session_pos"], "0", "alone in its session: {row:?}");
}

#[test]
fn lab_host_cluster_id_equals_run_id() {
    let cells = [("warm_read_nochange", 160, 1), ("tree_rev", 160, 1)];
    let rows_of = |host: &str| {
        let home = Home::new();
        let out = home.path().join("out");
        let grid = write_grid(home.path(), host, &cells);
        let ran = matrix(home.path(), host, &grid, &out, &["--runs", "2"]);
        assert!(ran.status.success(), "{ran:?}");
        read_csv(&out.join("runs.csv"))
    };
    for row in rows_of("mac") {
        assert_eq!(
            row["cluster_id"], row["run_id"],
            "a run is a lab host's unit"
        );
    }
    let ci = rows_of("macos");
    for row in &ci {
        assert_eq!(row["cluster_id"], "m", "the dispatch is CI's unit");
        assert!(row["run_id"].starts_with("m-"), "{row:?}");
    }
    let ids: BTreeSet<&str> = ci.iter().map(|r| r["run_id"].as_str()).collect();
    assert_eq!(ids.len(), ci.len(), "run ids stay unique");
}

/// A process planted under the name `rustc`, started by a shell that exits at once so that it is
/// nobody's descendant: the pid of the plant.
///
/// On Linux the plant is a copy of bash, not of sleep: Ubuntu 26.04's sleep is the uutils multicall
/// binary, which exits at once under any name but its own (CI showed it under `exec -a` too), and
/// bash is no multicall binary. Its command is a loop, which bash cannot replace by `exec`.
#[cfg(unix)]
fn plant_builder(dir: &Path) -> u32 {
    let planted = dir.join("rustc");
    let source = if cfg!(target_os = "linux") {
        "/bin/bash"
    } else {
        "/bin/sleep"
    };
    std::fs::copy(source, &planted).expect("copies the plant's binary");
    // macOS kills a copied system binary whose signature no longer fits its path.
    #[cfg(target_os = "macos")]
    assert!(
        Command::new("codesign")
            .args(["-s", "-", "-f"])
            .arg(&planted)
            .output()
            .expect("codesign runs")
            .status
            .success()
    );
    let run = if cfg!(target_os = "linux") {
        format!("'{}' -c 'while :; do sleep 1; done'", planted.display())
    } else {
        format!("'{}' 30", planted.display())
    };
    let started = Command::new("sh")
        .arg("-c")
        .arg(format!("{run} >/dev/null 2>&1 & echo $!"))
        .output()
        .expect("runs");
    let pid: u32 = String::from_utf8_lossy(&started.stdout)
        .trim()
        .parse()
        .expect("a pid");
    common::wait_until_running_as(pid, "rustc");
    assert!(
        Command::new("kill")
            .args(["-0", &pid.to_string()])
            .status()
            .expect("kill runs")
            .success(),
        "the planted builder {pid} is not running: the test has nothing for the scan to see"
    );
    pid
}

#[cfg(unix)]
#[test]
fn matrix_refuses_while_our_builders_run() {
    let home = Home::new();
    let out = home.path().join("out");
    let grid = write_grid(home.path(), "macos", &[("warm_read_nochange", 160, 1)]);
    let plant = tempfile::tempdir().expect("a temp dir");
    let pid = plant_builder(plant.path());
    // Without the flag the matrix looks at the machine, as a real run does.
    let args = [
        "matrix",
        "--host",
        "macos",
        "--cells",
        grid.to_str().expect("UTF-8 path"),
        "--out",
        out.to_str().expect("UTF-8 path"),
        "--runs",
        "1",
    ];
    let refused = bench(home.path(), &args);
    let _ = Command::new("kill").arg(pid.to_string()).status();
    assert!(!refused.status.success(), "{refused:?}");
    let said = String::from_utf8_lossy(&refused.stderr);
    assert!(
        said.contains("our own builders run") && said.contains(&pid.to_string()),
        "the refusal names the plant {pid}: {said}"
    );
    assert!(!out.join("runs.csv").exists(), "nothing ran");
}

// ---------------------------------------------------------------------------------------------
// Sessions: the working copy, the journal, the restore, the order

/// A plain campaign of 160 nodes written at `dir` by `generate --dest`, aged by the generator.
fn plain_campaign(home: &Path, dir: &Path) {
    let made = bench(
        home,
        &[
            "generate",
            "--nodes",
            "160",
            "--history",
            "1",
            "--dest",
            dir.to_str().expect("UTF-8 path"),
        ],
    );
    assert!(made.status.success(), "{made:?}");
}

/// The `session` child on `copy`, restoring from `master`, over `cells`.
fn session(home: &Path, copy: &Path, master: &Path, cells: &str, extra: &[&str]) -> Output {
    let mut args = vec![
        "session",
        "--campaign",
        copy.to_str().expect("UTF-8 path"),
        "--master",
        master.to_str().expect("UTF-8 path"),
        "--cells",
        cells,
        "--k",
        "3",
        "--warmup",
        "1",
    ];
    args.extend_from_slice(extra);
    bench(home, &args)
}

/// The blocks a session printed, one map of `key=value` for each cell.
fn blocks(output: &Output) -> Vec<BTreeMap<String, String>> {
    String::from_utf8_lossy(&output.stdout)
        .split("\n---\n")
        .filter(|b| !b.trim().is_empty())
        .map(|block| {
            block
                .lines()
                .filter_map(|l| l.split_once('='))
                .map(|(k, v)| (k.to_owned(), v.to_owned()))
                .collect()
        })
        .collect()
}

/// The smallest change of a modification time the platform can store: NTFS keeps 100 ns ticks, so a
/// change of 1 ns on Windows is no change at all; the other file systems of the study keep the
/// nanosecond.
const SMALLEST_MTIME_STEP: Duration = Duration::from_nanos(if cfg!(windows) { 100 } else { 1 });

/// Guard: two write cells of one session share the handle the first gives back. After a cell that
/// made a subtree and was restored, the handle must not list the subtree's removed leaves, or the
/// next cell fails on a node that is gone. The order in a session is random, and the stale listing
/// appears about one run in two, so the runs make a session in which the pair is met in both orders.
#[test]
fn a_handle_kept_across_write_cells_does_not_list_what_a_restore_removed() {
    let home = Home::new();
    let out = home.path().join("out");
    let cells = [
        ("write_move_dir_process", 160, 1),
        ("write_refused_batch_10_process", 160, 1),
    ];
    let grid = write_grid(home.path(), "macos", &cells);
    let ran = matrix(home.path(), "macos", &grid, &out, &["--runs", "12"]);
    let rows = read_csv(&out.join("runs.csv"));
    let failed: Vec<_> = rows
        .iter()
        .filter(|r| r["excluded"] != "0")
        .map(|r| (r["path"].clone(), r["exclusion_reason"].clone()))
        .collect();
    assert!(
        ran.status.success() && failed.is_empty(),
        "{failed:?}\n{ran:?}"
    );
}

#[test]
fn restore_returns_the_master() {
    let home = Home::new();
    let out = home.path().join("out");
    // Every way a cell changes the copy: the harness's own rewrite of a node (after_change), a
    // created node and a renamed-over one (create, replace, move), a comment, and a window with a
    // writer. The matrix ends with a checkpoint of the working copy against the master's manifest,
    // so a restore that leaves anything behind ends it.
    let cells = [
        ("warm_read_after_change", 160, 1),
        ("write_create_process", 160, 1),
        ("write_replace_process", 160, 1),
        ("write_move_process", 160, 1),
        ("write_comment_fsync", 160, 1),
        ("write_delete_subtree_10_process", 160, 1),
        ("conc_threads_t4_w1", 160, 1),
        ("conc_procs_p1_w1", 160, 1),
    ];
    let grid = write_grid(home.path(), "macos", &cells);
    let ran = matrix(
        home.path(),
        "macos",
        &grid,
        &out,
        &["--runs", "2", "--window-s", "2"],
    );
    assert!(ran.status.success(), "{ran:?}");
    for row in read_csv(&out.join("runs.csv")) {
        assert_eq!(row["excluded"], "0", "{row:?}");
        assert_ne!(row["copy_method"], "NA", "{row:?}");
    }
    // A session that ended cleanly leaves no journal behind.
    let journals: Vec<_> = std::fs::read_dir(home.path().join("scratch"))
        .map(|d| d.filter_map(Result::ok).collect())
        .unwrap_or_default();
    assert!(journals.is_empty(), "journals are deleted: {journals:?}");
    let masters = home.path().join("masters");
    let master = std::fs::read_dir(&masters)
        .expect("a masters directory")
        .map(|e| e.expect("an entry").path())
        .find(|p| p.is_dir())
        .expect("a master");
    let work = std::fs::read_dir(home.path().join("work"))
        .expect("a work directory")
        .map(|e| e.expect("an entry").path())
        .find(|p| p.is_dir())
        .expect("a working copy");
    let same = bench(
        home.path(),
        &[
            "verify-copy",
            "--master",
            master.to_str().expect("UTF-8"),
            "--campaign",
            work.to_str().expect("UTF-8"),
        ],
    );
    assert!(same.status.success(), "the copy is the master: {same:?}");

    // The check sees what it is for: one byte of one node, then a stray file.
    let node = std::fs::read_dir(work.join("nodes"))
        .expect("nodes")
        .next()
        .expect("a node")
        .expect("an entry")
        .path();
    let kept = std::fs::read(&node).expect("a node file");
    let mtime = std::fs::metadata(&node)
        .and_then(|m| m.modified())
        .expect("a mtime");
    let touch = |bytes: &[u8], at: SystemTime| {
        std::fs::write(&node, bytes).expect("writes");
        std::fs::File::options()
            .write(true)
            .open(&node)
            .and_then(|f| f.set_modified(at))
            .expect("stamps");
    };
    let verify = || {
        bench(
            home.path(),
            &[
                "verify-copy",
                "--master",
                master.to_str().expect("UTF-8"),
                "--campaign",
                work.to_str().expect("UTF-8"),
            ],
        )
    };
    let mut bigger = kept.clone();
    bigger.push(b' ');
    touch(&bigger, mtime);
    assert!(!verify().status.success(), "a changed size is seen");
    touch(&kept, mtime + SMALLEST_MTIME_STEP);
    assert!(
        !verify().status.success(),
        "the smallest mtime step the file system stores ({SMALLEST_MTIME_STEP:?}) is seen"
    );
    touch(&kept, mtime);
    assert!(
        verify().status.success(),
        "put back, the copy is the master"
    );
    std::fs::write(work.join("nodes").join("stray.json"), b"{}").expect("a stray");
    assert!(
        !verify().status.success(),
        "a path the master lacks is seen"
    );
}

#[test]
fn pure_cells_leave_the_copy_alone() {
    let home = Home::new();
    let master = home.path().join("master");
    let copy = home.path().join("copy");
    plain_campaign(home.path(), &master);
    plain_campaign(home.path(), &copy);
    // A fresh campaign is racy for the cache's 2 s window, and a copy that is racy fails the cells.
    std::thread::sleep(Duration::from_secs(3));

    // The registry's own word about each cell, and the journal's: a cell is registered pure exactly
    // when its run touched nothing, so no writing cell can pass for a pure one.
    let listing = bench(home.path(), &["cells"]);
    let text = String::from_utf8_lossy(&listing.stdout).into_owned();
    let class: BTreeMap<&str, bool> = text
        .lines()
        .filter_map(|l| {
            let mut w = l.split(' ');
            Some((w.next()?, w.nth(1)? == "pure"))
        })
        .collect();
    assert_eq!(class.len(), 64);
    let audited: Vec<&str> = class
        .keys()
        .copied()
        .filter(|n| {
            // The latency cells, and the four windows that are one of each kind.
            !n.starts_with("conc_")
                || [
                    "conc_threads_t1_w0",
                    "conc_threads_t1_w1",
                    "conc_procs_p1_w0",
                    "conc_procs_p1_w1",
                ]
                .contains(n)
        })
        .collect();
    let ran = session(
        home.path(),
        &copy,
        &master,
        &audited.join(","),
        &["--window-s", "2"],
    );
    assert!(ran.status.success(), "{ran:?}");
    let got = blocks(&ran);
    assert_eq!(got.len(), audited.len(), "a block for every cell");
    for (name, block) in audited.iter().zip(&got) {
        if block.contains_key("unsupported") {
            continue;
        }
        let touched: usize = block["journal"].parse().expect("a count");
        // A registered pure cell touched nothing. A registered writing cell touched something,
        // except a window whose writer starved, which is data and not a registration defect.
        if class[name] {
            assert_eq!(
                touched, 0,
                "{name}: registered pure, but its journal held {touched}"
            );
        } else if !name.starts_with("conc_") {
            assert!(
                touched > 0,
                "{name}: registered as writing, its journal is empty"
            );
        }
        assert_eq!(
            block.contains_key("restored"),
            !class[name],
            "{name}: only a writing cell is restored"
        );
    }
    // After all of them, restored, the copy is the master's files again (the mtimes of two
    // separately generated plain campaigns differ, so compare the name and the bytes of every
    // record file).
    for dir in ["nodes", "_comments", "_amendments"] {
        let files = |root: &Path| -> BTreeMap<String, Vec<u8>> {
            std::fs::read_dir(root.join(dir))
                .map(|d| {
                    d.map(|e| {
                        let e = e.expect("an entry");
                        (
                            e.file_name().to_string_lossy().into_owned(),
                            std::fs::read(e.path()).expect("a record"),
                        )
                    })
                    .collect()
                })
                .unwrap_or_default()
        };
        assert!(
            files(&copy) == files(&master),
            "{dir}: a record's name or bytes differ from the master's"
        );
    }
    assert!(!copy.join(".rdm").exists(), "the writer's scratch is gone");
}

#[test]
fn a_shared_handle_reads_the_master_after_a_restore() {
    let home = Home::new();
    let master = home.path().join("master");
    let copy = home.path().join("copy");
    plain_campaign(home.path(), &master);
    plain_campaign(home.path(), &copy);
    std::thread::sleep(Duration::from_secs(3));
    // The handle the read cells share is opened before the writers and read again after their
    // restore: its `tree_rev` and its single-node read make the calls of the first, and of a fresh
    // open of the master in a process of its own.
    let ran = session(
        home.path(),
        &copy,
        &master,
        "tree_rev,single_node_read,write_create_process,write_replace_process,write_move_process,warm_read_after_change,tree_rev,single_node_read",
        &[],
    );
    assert!(ran.status.success(), "{ran:?}");
    let got = blocks(&ran);
    assert_eq!(got.len(), 8, "a block for every cell");
    let calls = |block: &BTreeMap<String, String>| -> BTreeMap<String, String> {
        block
            .iter()
            .filter(|(k, _)| k.as_str() == "signature_ok" || k.starts_with("syscall="))
            .map(|(k, v)| {
                let first = v.split(' ').next().unwrap_or_default().to_owned();
                (k.clone(), first)
            })
            .collect()
    };
    let fresh = |cell: &str| {
        let out = bench(
            home.path(),
            &[
                "cell",
                "--cell",
                cell,
                "--campaign",
                master.to_str().expect("UTF-8 path"),
                "--k",
                "3",
                "--warmup",
                "1",
            ],
        );
        assert!(out.status.success(), "{out:?}");
        blocks(&out).remove(0)
    };
    for (before, after, cell) in [(0, 6, "tree_rev"), (1, 7, "single_node_read")] {
        assert_eq!(got[after]["signature_ok"], "1", "{cell}: {:?}", got[after]);
        assert_eq!(
            calls(&got[before]),
            calls(&got[after]),
            "{cell}: after a restore the shared handle makes the calls it made before"
        );
        assert_eq!(
            calls(&got[after]),
            calls(&fresh(cell)),
            "{cell}: and those of a fresh open of the master"
        );
    }
}

#[test]
fn a_write_cell_does_not_wait_out_the_racy_window() {
    let home = Home::new();
    let master = home.path().join("master");
    let copy = home.path().join("copy");
    plain_campaign(home.path(), &master);
    plain_campaign(home.path(), &copy);
    std::thread::sleep(Duration::from_secs(3));
    // The first cell opens the handle the writes share; the write after it prepares on that handle.
    // Waiting the cache's 2 s window out for the files `prepare` wrote took 2.3 s of a run of about
    // 0.3 s on this campaign: the prepared files are stamped into the past instead.
    let ran = session(
        home.path(),
        &copy,
        &master,
        "tree_rev,write_replace_process",
        &[],
    );
    assert!(ran.status.success(), "{ran:?}");
    let got = blocks(&ran);
    assert_eq!(got[1]["signature_ok"], "1", "{:?}", got[1]);
    let wall_s = got[1]["cell_wall_ns"].parse::<f64>().expect("a time") / 1e9;
    assert!(wall_s < 1.8, "the write cell took {wall_s:.2} s");
}

#[test]
fn preflight_refuses_a_young_mtime() {
    let home = Home::new();
    let dir = home.path().join("master");
    std::fs::create_dir_all(dir.join("nodes")).expect("a directory");
    let stamp = |name: &str, age: u64| {
        let file = dir.join("nodes").join(name);
        std::fs::write(&file, b"{}").expect("a file");
        std::fs::File::options()
            .write(true)
            .open(&file)
            .and_then(|f| f.set_modified(SystemTime::now() - Duration::from_secs(age)))
            .expect("stamps");
    };
    stamp("old.json", 3600);
    let preflight = || {
        bench(
            home.path(),
            &["preflight", "--master", dir.to_str().expect("UTF-8 path")],
        )
    };
    assert!(preflight().status.success(), "an hour old is fine");
    stamp("young.json", 10);
    let refused = preflight();
    assert!(!refused.status.success(), "{refused:?}");
    let said = String::from_utf8_lossy(&refused.stderr);
    assert!(said.contains("young.json"), "it names the file: {said}");
    assert!(!said.contains("old.json"), "and only that one: {said}");
    stamp("young.json", 61);
    assert!(
        preflight().status.success(),
        "a minute and a second is old enough"
    );
}

#[test]
fn session_order_is_randomized() {
    // Five ceilings, four run indexes: four sessions of five cells, none of which needs the
    // profile or a window.
    let cells = [
        ("ceiling_list_only", 160, 1),
        ("ceiling_list_stat_nodes", 160, 1),
        ("ceiling_rev_one_encode", 160, 1),
        ("ceiling_decode_typed", 160, 1),
        ("ceiling_decode_value", 160, 1),
    ];
    let table: Vec<&str> = cells.iter().map(|c| c.0).collect();
    let order = |host: &str| -> Vec<Vec<String>> {
        let home = Home::new();
        let out = home.path().join("out");
        let grid = write_grid(home.path(), host, &cells);
        let ran = matrix(home.path(), host, &grid, &out, &["--runs", "4"]);
        assert!(ran.status.success(), "{ran:?}");
        let rows = read_csv(&out.join("runs.csv"));
        let mut sessions: BTreeMap<String, Vec<(usize, String)>> = BTreeMap::new();
        for row in &rows {
            let session = row["run_id"]
                .rsplit_once('-')
                .expect("a position")
                .0
                .to_owned();
            let pos = row["session_pos"].parse().expect("a position");
            sessions
                .entry(session)
                .or_default()
                .push((pos, row["path"].clone()));
        }
        // The sessions in the host's order (their number is in the run_id), each by position.
        sessions
            .into_values()
            .map(|mut s| {
                s.sort();
                s.into_iter().map(|(_, p)| p).collect()
            })
            .collect()
    };
    let mac = order("macos");
    assert_eq!(mac.len(), 4);
    for session in &mac {
        let mut sorted = session.clone();
        sorted.sort();
        let mut want: Vec<String> = table.iter().map(|s| (*s).to_owned()).collect();
        want.sort();
        assert_eq!(sorted, want, "each session has each cell once");
    }
    let in_table_order = |s: &Vec<String>| s.iter().map(String::as_str).eq(table.iter().copied());
    assert!(
        !mac.iter().all(in_table_order),
        "the cells do not keep the order of the table in every session"
    );
    assert!(
        mac.windows(2).any(|w| w[0] != w[1]),
        "a session of its own: the inner order is drawn for each"
    );
    assert_eq!(order("macos"), mac, "the same seed draws the same order");
    assert_ne!(order("ubuntu"), mac, "another host has an order of its own");
}

/// Every file under `dir`, recursively.
fn all_files(dir: &Path, into: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("a directory") {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            all_files(&path, into);
        } else {
            into.push(path);
        }
    }
}

/// Make a master as a shipped one is: old, and each file with a nanosecond of its own to lose.
/// The master comes back writable (the callers change it); `make_tree_read_only` gives it back.
fn age_master(master: &Path) {
    make_tree_writable(master);
    let mut files = Vec::new();
    all_files(master, &mut files);
    files.sort();
    let base = SystemTime::now() - Duration::from_secs(3600);
    for (i, file) in files.iter().enumerate() {
        let at = base + Duration::from_nanos(1 + (i as u64 * 7919) % 999_999_937);
        std::fs::File::options()
            .write(true)
            .open(file)
            .and_then(|f| f.set_modified(at))
            .expect("stamps a file");
    }
}

/// Read-only as `generate` leaves a master: every file and directory, the directories after their
/// contents.
fn make_tree_read_only(path: &Path) {
    if path.is_dir() {
        for entry in std::fs::read_dir(path).expect("a directory") {
            make_tree_read_only(&entry.expect("an entry").path());
        }
    }
    let mut permissions = std::fs::metadata(path).expect("metadata").permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(path, permissions).expect("makes it read-only");
}

#[test]
fn pack_unpack_keeps_nanosecond_mtimes() {
    let a = Home::new();
    let b = Home::new();
    let made = bench(a.path(), &["generate", "--nodes", "160", "--history", "10"]);
    assert!(made.status.success(), "{made:?}");
    let master = master_path_of(&made);
    age_master(&master);
    // A shipped master is read-only, directories included: that is what is packed and unpacked.
    make_tree_read_only(&master);
    let archive = a.path().join("master.tar.gz");
    let packed = bench(
        a.path(),
        &[
            "pack",
            "--master",
            master.to_str().expect("UTF-8"),
            "--out",
            archive.to_str().expect("UTF-8"),
        ],
    );
    assert!(packed.status.success(), "{packed:?}");
    let unpack = |archive: &Path| {
        bench(
            b.path(),
            &[
                "unpack",
                "--archive",
                archive.to_str().expect("UTF-8"),
                "--into",
                b.path().to_str().expect("UTF-8"),
            ],
        )
    };
    let unpacked = unpack(&archive);
    assert!(unpacked.status.success(), "{unpacked:?}");
    let said = String::from_utf8_lossy(&unpacked.stdout).into_owned();
    assert!(said.contains("hash_tree_us_per_file="), "{said}");

    let name = master.file_name().expect("a name");
    let there = b.path().join("masters").join(name);
    let work = b.path().join("work").join(name);
    // The unpacked master is read-only as `generate` leaves it, its root and a file in it.
    let readonly = |path: &Path| {
        std::fs::metadata(path)
            .expect("metadata")
            .permissions()
            .readonly()
    };
    let mut inside = Vec::new();
    all_files(&there, &mut inside);
    assert!(
        readonly(&there) && readonly(&inside[0]),
        "the master is read-only"
    );
    // Path, size and mtime to the nanosecond, in the master, the unpacked master and its working copy.
    for copy in [&there, &work] {
        let same = bench(
            a.path(),
            &[
                "verify-copy",
                "--master",
                master.to_str().expect("UTF-8"),
                "--campaign",
                copy.to_str().expect("UTF-8"),
            ],
        );
        assert!(same.status.success(), "{}: {same:?}", copy.display());
    }

    // The archive is held to its SHA-256, and the extraction to the file count of its manifest.
    let c = Home::new();
    let torn = c.path().join("torn.tar.gz");
    let mut bytes = std::fs::read(&archive).expect("the archive");
    let middle = bytes.len() / 2;
    bytes[middle] ^= 1;
    std::fs::write(&torn, bytes).expect("a torn archive");
    std::fs::copy(
        format!("{}.manifest", archive.display()),
        format!("{}.manifest", torn.display()),
    )
    .expect("its manifest");
    let refused = bench(
        c.path(),
        &[
            "unpack",
            "--archive",
            torn.to_str().expect("UTF-8"),
            "--into",
            c.path().to_str().expect("UTF-8"),
        ],
    );
    assert!(!refused.status.success(), "{refused:?}");
    assert!(
        String::from_utf8_lossy(&refused.stderr).contains("SHA-256"),
        "{refused:?}"
    );
    assert!(!c.path().join("masters").exists(), "nothing was extracted");
}

/// The SHA-256 of a file in hex, by the tool the platform has: `shasum`, `sha256sum` or, on Windows,
/// `certutil`.
fn sha256_of(file: &Path) -> String {
    let path = file.to_str().expect("UTF-8");
    for tool in ["shasum", "sha256sum", "certutil"] {
        let mut command = Command::new(tool);
        match tool {
            "shasum" => command.args(["-a", "256", path]),
            "certutil" => command.args(["-hashfile", path, "SHA256"]),
            _ => command.arg(path),
        };
        let Ok(out) = command.output() else {
            continue;
        };
        if !out.status.success() {
            continue;
        }
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        // `certutil` prints the digest alone on its second line, in groups of two digits on some systems.
        let digest = if tool == "certutil" {
            text.lines().nth(1).unwrap_or_default().replace(' ', "")
        } else {
            text.split_whitespace()
                .next()
                .unwrap_or_default()
                .to_owned()
        };
        if digest.len() == 64 {
            return digest.to_lowercase();
        }
    }
    panic!("no tool for a SHA-256 (shasum, sha256sum, certutil)");
}

#[test]
fn a_master_of_another_generator_is_checked_from_its_own_bytes() {
    let a = Home::new();
    let made = bench(a.path(), &["generate", "--nodes", "160", "--history", "10"]);
    assert!(made.status.success(), "{made:?}");
    let local = master_path_of(&made);
    age_master(&local);
    // Another host's generator: the name ends in a SHA this binary never makes.
    let name = local
        .file_name()
        .expect("a name")
        .to_string_lossy()
        .into_owned();
    let foreign = name.rsplit_once("-g").expect("a SHA").0.to_owned() + "-gdeadbeefdeadbeef";
    let masters = local.parent().expect("masters").to_path_buf();
    std::fs::rename(&local, masters.join(&foreign)).expect("renames the master");
    std::fs::rename(
        masters.join(format!("{name}.hash")),
        masters.join(format!("{foreign}.hash")),
    )
    .expect("renames the sidecar");
    let archive = a.path().join("foreign.tar.gz");
    let packed = bench(
        a.path(),
        &[
            "pack",
            "--master",
            masters.join(&foreign).to_str().expect("UTF-8"),
            "--out",
            archive.to_str().expect("UTF-8"),
        ],
    );
    assert!(packed.status.success(), "{packed:?}");
    assert!(
        std::fs::read_dir(&masters).expect("masters").all(|e| e
            .expect("entry")
            .file_name()
            .to_string_lossy()
            .contains("deadbeef")),
        "pack made no master of its own beside the foreign one"
    );
    let unpack = |home: &Path, archive: &Path| {
        bench(
            home,
            &[
                "unpack",
                "--archive",
                archive.to_str().expect("UTF-8"),
                "--into",
                home.to_str().expect("UTF-8"),
            ],
        )
    };

    // A file of the archive changed, its SHA-256 and file count made to agree: the extraction is
    // held to the manifest's master_hash from its own bytes, and a failed unpack leaves nothing.
    let b = Home::new();
    let scratch = b.path().join("tamper");
    std::fs::create_dir_all(&scratch).expect("a scratch directory");
    let status = Command::new("tar")
        .args(["-xzf", archive.to_str().expect("UTF-8"), "-C"])
        .arg(&scratch)
        .status()
        .expect("tar runs");
    assert!(status.success());
    let mut files = Vec::new();
    all_files(&scratch.join(&foreign), &mut files);
    files.sort();
    let victim = files.first().expect("a file");
    let mut bytes = std::fs::read(victim).expect("a record");
    let last = bytes.len() - 1;
    bytes[last] ^= 1;
    std::fs::write(victim, bytes).expect("a corrupted record");
    let corrupt = b.path().join("corrupt.tar.gz");
    let status = Command::new("tar")
        .args([
            "--format=pax",
            "-czf",
            corrupt.to_str().expect("UTF-8"),
            "-C",
        ])
        .arg(&scratch)
        .args([foreign.as_str(), &format!("{foreign}.hash")])
        .status()
        .expect("tar runs");
    assert!(status.success());
    let sum = sha256_of(&corrupt);
    let manifest =
        std::fs::read_to_string(format!("{}.manifest", archive.display())).expect("the manifest");
    let manifest: String = manifest
        .lines()
        .map(|l| {
            if l.starts_with("archive_sha256=") {
                format!("archive_sha256={sum}\n")
            } else {
                format!("{l}\n")
            }
        })
        .collect();
    std::fs::write(format!("{}.manifest", corrupt.display()), manifest).expect("a manifest");
    let refused = unpack(b.path(), &corrupt);
    assert!(!refused.status.success(), "{refused:?}");
    assert!(
        String::from_utf8_lossy(&refused.stderr).contains("hashes to"),
        "{refused:?}"
    );
    let left: Vec<String> = std::fs::read_dir(b.path().join("masters"))
        .map(|d| {
            d.map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    assert!(left.is_empty(), "a failed unpack leaves nothing: {left:?}");

    // The good archive then unpacks in the same home, under its own name, and is read-only.
    let unpacked = unpack(b.path(), &archive);
    assert!(unpacked.status.success(), "{unpacked:?}");
    let mut names: Vec<String> = std::fs::read_dir(b.path().join("masters"))
        .expect("masters")
        .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(
        names,
        vec![
            foreign.clone(),
            format!("{foreign}.hash"),
            format!("{foreign}.shipped")
        ],
        "the master keeps the foreign name and none was generated"
    );
    let record = b.path().join("masters").join(&foreign).join("nodes");
    let first = std::fs::read_dir(&record)
        .expect("nodes")
        .next()
        .expect("a node")
        .expect("entry");
    assert!(
        std::fs::metadata(first.path())
            .expect("meta")
            .permissions()
            .readonly(),
        "an unpacked master is read-only"
    );
    // The matrix then uses that master, and does not generate one of its own.
    let out = b.path().join("out");
    let grid = write_grid(b.path(), "macos", &[("warm_read_nochange", 160, 10)]);
    let ran = matrix(b.path(), "macos", &grid, &out, &["--runs", "1"]);
    assert!(ran.status.success(), "{ran:?}");
    let runs = read_csv(&out.join("runs.csv"));
    assert_eq!(runs.len(), 1, "{runs:?}");
    let made_here = std::fs::read_dir(b.path().join("masters"))
        .expect("masters")
        .any(|e| {
            let n = e.expect("entry").file_name().to_string_lossy().into_owned();
            n.starts_with("n160-") && !n.contains("deadbeef")
        });
    assert!(!made_here, "the matrix generated no master of its own");
}

#[test]
fn a_young_shipped_master_is_refused_and_leaves_nothing() {
    let a = Home::new();
    let b = Home::new();
    let made = bench(a.path(), &["generate", "--nodes", "3", "--history", "1"]);
    assert!(made.status.success(), "{made:?}");
    let master = master_path_of(&made);
    let archive = a.path().join("young.tar.gz");
    let packed = bench(
        a.path(),
        &[
            "pack",
            "--master",
            master.to_str().expect("UTF-8"),
            "--out",
            archive.to_str().expect("UTF-8"),
        ],
    );
    assert!(packed.status.success(), "{packed:?}");
    let args = [
        "unpack",
        "--archive",
        archive.to_str().expect("UTF-8"),
        "--into",
        b.path().to_str().expect("UTF-8"),
    ];
    for _ in 0..2 {
        // Twice: the second is not "already there", for the first left nothing behind.
        let refused = bench(b.path(), &args);
        assert!(!refused.status.success(), "{refused:?}");
        let said = String::from_utf8_lossy(&refused.stderr).into_owned();
        assert!(said.contains("younger") || said.contains("clock"), "{said}");
        let left: Vec<_> = std::fs::read_dir(b.path().join("masters"))
            .expect("masters")
            .collect();
        assert!(left.is_empty(), "nothing is left: {left:?}");
    }
}

#[test]
fn a_real_run_cannot_ignore_the_builders() {
    let home = Home::new();
    let grid = write_grid(home.path(), "macos", &[("warm_read_nochange", 160, 1)]);
    let out = home.path().join("out");
    // `matrix()` passes --ignore-builders itself: a real origin beside it is refused at the start.
    let ran = matrix(home.path(), "macos", &grid, &out, &["--origin", "real"]);
    assert!(!ran.status.success(), "{ran:?}");
    let said = String::from_utf8_lossy(&ran.stderr).into_owned();
    assert!(said.contains("--ignore-builders is for tests"), "{said}");
    assert!(!out.join("runs.csv").exists(), "nothing ran");
}

#[test]
fn projection_above_budget_is_refused() {
    let home = Home::new();
    let build = if cfg!(feature = "profile") {
        "on"
    } else {
        "off"
    };
    // One cell the table prices at an hour a run, asked for twice: two hours against a budget of one.
    let table = home.path().join("cost_table.csv");
    std::fs::write(
        &table,
        format!(
            "host,build_profile,path,nodes,history,iter_s,warmup,k,setup_s,per_run_s,label\n\
             mac,{build},warm_read_nochange,160,1,0.001,2,10,0.1,3600,M\n"
        ),
    )
    .expect("a table");
    let grid = write_grid(home.path(), "mac", &[("warm_read_nochange", 160, 1)]);
    let out = home.path().join("out");
    let run = |extra: &[&str]| {
        let mut args = vec![
            "--runs",
            "2",
            "--cost-table",
            table.to_str().expect("UTF-8"),
        ];
        args.extend_from_slice(extra);
        matrix(home.path(), "mac", &grid, &out, &args)
    };
    let refused = run(&["--max-hours", "1"]);
    assert!(!refused.status.success(), "{refused:?}");
    let said = String::from_utf8_lossy(&refused.stderr).into_owned();
    assert!(
        said.contains("2h00") && said.contains("--accept-projection"),
        "it names what it projects and the flag: {said}"
    );
    assert!(!out.join("runs.csv").exists(), "nothing ran");
    let printed = String::from_utf8_lossy(&refused.stdout).into_owned();
    assert!(
        printed.starts_with("projected 2h00 (1 cells, 2 runs;"),
        "{printed}"
    );

    let accepted = run(&["--max-hours", "1", "--accept-projection"]);
    assert!(accepted.status.success(), "{accepted:?}");
    assert_eq!(read_csv(&out.join("runs.csv")).len(), 2);
    let done = String::from_utf8_lossy(&accepted.stdout).into_owned();
    assert!(
        done.contains("against actual"),
        "projected against actual at the end: {done}"
    );

    // A host the table has no rows for is not guessed at, and is never refused.
    let ci_out = home.path().join("ci");
    let ci_grid = write_grid(home.path(), "macos", &[("warm_read_nochange", 160, 1)]);
    let ci = matrix(
        home.path(),
        "macos",
        &ci_grid,
        &ci_out,
        &[
            "--runs",
            "1",
            "--cost-table",
            table.to_str().expect("UTF-8"),
            "--max-hours",
            "0",
        ],
    );
    assert!(ci.status.success(), "{ci:?}");
    assert!(
        String::from_utf8_lossy(&ci.stdout).contains("no model"),
        "{ci:?}"
    );
}

#[test]
fn the_k_rule_decides_after_the_first_iteration() {
    let home = Home::new();
    // 160 nodes: an iteration is far under 0.1 s, so two warm-up iterations and the cap of ten.
    let warm = small_cell(home.path(), "warm_read_nochange", "160", "1", &[]);
    assert!(warm.status.success(), "{warm:?}");
    let said = key_values(&warm);
    assert_eq!(
        (said["warmup"].as_str(), said["k"].as_str()),
        ("2", "10"),
        "{said:?}"
    );
    // `cold_open` keeps its definition, and a tuned count keeps what it was given.
    let cold = key_values(&small_cell(home.path(), "cold_open", "160", "1", &[]));
    assert_eq!((cold["warmup"].as_str(), cold["k"].as_str()), ("0", "1"));
    let tuned = key_values(&small_cell(
        home.path(),
        "warm_read_nochange",
        "160",
        "1",
        &["--warmup", "1", "--k", "4"],
    ));
    assert_eq!((tuned["warmup"].as_str(), tuned["k"].as_str()), ("1", "4"));
}

#[test]
fn bin_mimalloc_routes_the_allocator_cell_to_its_binary() {
    let home = Home::new();
    let grid = write_grid(
        home.path(),
        "macos",
        &[("ceiling_decode_value_mimalloc", 160, 10)],
    );
    let out = home.path().join("plain");
    let plain = matrix(home.path(), "macos", &grid, &out, &["--runs", "2"]);
    assert!(plain.status.success(), "{plain:?}");
    for row in read_csv(&out.join("runs.csv")) {
        assert_eq!(row["excluded"], "1");
        assert_eq!(
            row["exclusion_reason"], "allocator",
            "no binary, no cell: {row:?}"
        );
    }
    // Given a binary, the cell runs there: this very binary has no mimalloc, so it answers for
    // itself (`Unsupported`), which is not the matrix's `allocator`.
    let out = home.path().join("routed");
    let exe = env!("CARGO_BIN_EXE_rdm-bench");
    let routed = matrix(
        home.path(),
        "macos",
        &grid,
        &out,
        &["--runs", "2", "--bin-mimalloc", exe],
    );
    assert!(routed.status.success(), "{routed:?}");
    for row in read_csv(&out.join("runs.csv")) {
        if cfg!(feature = "mimalloc") {
            assert_eq!(row["excluded"], "0", "{row:?}");
        } else {
            assert!(
                row["exclusion_reason"].starts_with("unsupported: "),
                "the binary itself said so: {row:?}"
            );
        }
    }
}

// ---------------------------------------------------------------------------------------------
// G6: the datasets conform to the contract, every expected cell is there, and the checks are shown
// to see what they are for.

fn study_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("study")
}

/// Run a Python script with `uv`, or with the interpreter when there is no `uv`.
fn run_script(script: &Path, args: &[&str]) -> Output {
    let launchers: [(&str, &[&str]); 3] = [("uv", &["run"]), ("python3", &[]), ("python", &[])];
    for (program, prefix) in launchers {
        match Command::new(program)
            .args(prefix)
            .arg(script)
            .args(args)
            .output()
        {
            Ok(output) => return output,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => panic!("{program} could not run: {e}"),
        }
    }
    panic!("neither uv nor python is installed");
}

/// The contract checker of the `designing-tests` skill: `STUDY_CONTRACT_PY`, else the plugin cache.
fn study_contract() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("STUDY_CONTRACT_PY") {
        return Some(PathBuf::from(path));
    }
    let cache = PathBuf::from(std::env::var_os("HOME")?).join(".claude/plugins/cache");
    let dirs = |dir: &Path| -> Vec<PathBuf> {
        std::fs::read_dir(dir)
            .map(|d| d.flatten().map(|e| e.path()).collect())
            .unwrap_or_default()
    };
    for vendor in dirs(&cache) {
        for version in dirs(&vendor.join("designing-tests")) {
            let script = version.join("skills/designing-tests/scripts/study_contract.py");
            if script.is_file() {
                return Some(script);
            }
        }
    }
    None
}

/// A manifest in `out` that points at the three datasets written there, with the study's own
/// dictionaries and the origin the rows really have.
fn write_manifest(out: &Path) -> PathBuf {
    let text = std::fs::read_to_string(study_dir().join("manifest.json")).expect("the manifest");
    let mut manifest: serde_json::Value =
        serde_json::from_str(&text).expect("the manifest is JSON");
    for dataset in manifest["datasets"].as_array_mut().expect("datasets") {
        let id = dataset["id"].as_str().expect("an id").to_owned();
        let (file, dictionary) = match id.as_str() {
            "runs" => ("runs.csv", "dictionary.json"),
            "stages" => ("stages.csv", "dictionary.stages.json"),
            _ => ("throughput.csv", "dictionary.throughput.json"),
        };
        dataset["path"] = file.into();
        dataset["dictionary"] = study_dir().join(dictionary).to_str().expect("UTF-8").into();
        dataset["origin"] = "pilot".into();
    }
    let file = out.join("manifest.json");
    std::fs::write(
        &file,
        serde_json::to_string_pretty(&manifest).expect("JSON"),
    )
    .expect("written");
    file
}

/// `check_coverage.py` on the data in `data` against the grid at `cells`.
fn coverage(host: &str, data: &Path, cells: &Path, extra: &[&str]) -> Output {
    let mut args = vec![
        "--host",
        host,
        "--data",
        data.to_str().expect("UTF-8 path"),
        "--cells",
        cells.to_str().expect("UTF-8 path"),
    ];
    args.extend_from_slice(extra);
    run_script(&study_dir().join("check_coverage.py"), &args)
}

/// The one cell of the small grids that a profile-off build never measures, and the flag that
/// accepts it. A profile build measures it, and the flag then accepts nothing.
const UNSUPPORTED_OK: [&str; 2] = ["--allow-unsupported", "ceiling_digest"];

#[test]
fn small_matrix_is_complete_and_conforms() {
    let home = Home::new();
    let out = home.path().join("out");
    let grid = write_grid(home.path(), this_host(), &SMALL);
    let ran = matrix_here(
        home.path(),
        &grid,
        &out,
        &[
            "--runs",
            "2",
            "--skip",
            "ceiling_list_only",
            "--reason",
            "ci_budget",
        ],
    );
    assert!(ran.status.success(), "{ran:?}");

    let checked = coverage(this_host(), &out, &grid, &UNSUPPORTED_OK);
    assert!(
        checked.status.success(),
        "every cell is in runs.csv, each exclusion has its reason: {checked:?}"
    );

    match study_contract() {
        Some(script) => {
            let manifest = write_manifest(&out);
            let contract = run_script(&script, &["check", manifest.to_str().expect("UTF-8 path")]);
            assert!(
                contract.status.success(),
                "the three datasets do not fit the contract: {}",
                String::from_utf8_lossy(&contract.stdout)
            );
        }
        None => assert!(
            std::env::var_os("RDM_REQUIRE_CONTRACT_CHECK").is_none(),
            "study_contract.py is not found; set STUDY_CONTRACT_PY"
        ),
    }
}

/// The cells that follow a failed one run on a copy the manifest proves is the master's. The window
/// of 4 writers and 26 readers is made to fail after its writers wrote (`RDM_BENCH_FAULT`, debug
/// builds), as it does when a reader fails: the restore must hold what the writers changed. The other
/// cells of the grid, in whichever order the session drew them, still have kept rows, and the failed
/// one says why in its own. Before the writers' files were journaled whatever failed, this ended the
/// matrix with `copy_dirty`.
#[cfg(debug_assertions)]
#[test]
fn a_child_that_fails_mid_matrix_leaves_the_following_cells_rows_present_and_valid() {
    let home = Home::new();
    let out = home.path().join("out");
    let cells = [
        ("warm_read_nochange", 160, 10),
        ("conc_procs_p30_w4", 160, 10),
        ("tree_rev", 160, 10),
        ("write_replace_process", 160, 10),
    ];
    let grid = write_grid(home.path(), this_host(), &cells);
    let ran = matrix_with(
        home.path(),
        this_host(),
        &grid,
        &out,
        &["--runs", "2"],
        &[("RDM_BENCH_FAULT", "conc_procs_p30_w4=window")],
    );
    let stderr = String::from_utf8_lossy(&ran.stderr);
    assert!(
        !stderr.contains("copy_dirty"),
        "the restore proves the copy is the master's, so nothing aborts: {stderr}"
    );
    assert!(
        !ran.status.success(),
        "a failed run still makes the matrix exit non-zero, once every row is written"
    );
    let runs = read_csv(&out.join("runs.csv"));
    assert_eq!(runs.len(), 8, "4 cells of 2 runs, none lost: {stderr}");
    for row in &runs {
        if row["path"] == "conc_procs_p30_w4" {
            assert_eq!(row["excluded"], "1");
            assert!(
                row["exclusion_reason"].starts_with("child_failed: a fault injected"),
                "{row:?}"
            );
        } else {
            assert_eq!(row["excluded"], "0", "a cell after the failure: {row:?}");
            assert_eq!(row["signature_ok"], "1", "{row:?}");
        }
    }
}

/// A window whose writers do not all open (one fails, `RDM_BENCH_FAULT_WRITER`, debug builds) leaves
/// the directories the others made in the copy. They are given back too: before the writers said what
/// they changed in opening, this was `copy_dirty` and the end of the matrix (bic-msi, 16k x 10).
#[cfg(debug_assertions)]
#[test]
fn a_window_whose_writers_do_not_all_open_gives_the_copy_back() {
    let home = Home::new();
    let out = home.path().join("out");
    let cells = [
        ("conc_procs_p30_w4", 160, 10),
        ("tree_rev", 160, 10),
        ("write_replace_process", 160, 10),
    ];
    let grid = write_grid(home.path(), this_host(), &cells);
    let ran = matrix_with(
        home.path(),
        this_host(),
        &grid,
        &out,
        &["--runs", "2"],
        &[("RDM_BENCH_FAULT_WRITER", "3")],
    );
    let stderr = String::from_utf8_lossy(&ran.stderr);
    assert!(!stderr.contains("copy_dirty"), "{stderr}");
    let runs = read_csv(&out.join("runs.csv"));
    assert_eq!(runs.len(), 6, "{stderr}");
    for row in &runs {
        if row["path"] == "conc_procs_p30_w4" {
            assert_eq!(row["excluded"], "1");
            assert!(
                row["exclusion_reason"].contains("a fault injected by RDM_BENCH_FAULT_WRITER"),
                "the writer says why it failed to open: {row:?}"
            );
        } else {
            assert_eq!(row["excluded"], "0", "{row:?}");
        }
    }
}

/// A writer that fails in the middle of its window (`RDM_BENCH_FAULT_WRITER=<index>:window`, debug
/// builds) has changed the copy: it says what it changed before it says it failed, the parent reads
/// every writer, and the copy is given back, so the cells after it run. Before, `touched=` was
/// printed only after a clean window and the matrix ended in `copy_dirty` (second verifier, round 3).
/// The fault is keyed on the writer's first write, not on a slot of the clock, and the window is one
/// second, so the first write is also the only slot: a fault keyed on the second slot never fires
/// here, as it never fired on a loaded Windows runner whose first write ran through the window.
#[cfg(debug_assertions)]
#[test]
fn a_writer_that_fails_mid_window_gives_the_copy_back_and_the_matrix_goes_on() {
    let home = Home::new();
    let out = home.path().join("out");
    let cells = [
        ("conc_procs_p30_w4", 160, 10),
        ("tree_rev", 160, 10),
        ("write_replace_process", 160, 10),
    ];
    let grid = write_grid(home.path(), this_host(), &cells);
    let ran = matrix_with(
        home.path(),
        this_host(),
        &grid,
        &out,
        &["--runs", "2", "--window-s", "1"],
        &[("RDM_BENCH_FAULT_WRITER", "1:window")],
    );
    let stderr = String::from_utf8_lossy(&ran.stderr);
    assert!(!stderr.contains("copy_dirty"), "{stderr}");
    let runs = read_csv(&out.join("runs.csv"));
    assert_eq!(runs.len(), 6, "{stderr}");
    for row in &runs {
        if row["path"] == "conc_procs_p30_w4" {
            assert_eq!(row["excluded"], "1", "{row:?}");
            assert!(
                row["exclusion_reason"].contains("a fault injected into a write"),
                "the writer says why it failed: {row:?}"
            );
        } else {
            assert_eq!(row["excluded"], "0", "a cell after the failure: {row:?}");
            assert_eq!(row["signature_ok"], "1", "{row:?}");
        }
    }
}

/// A writer that ends without a word (killed, its pipe broken, or gone while it opened) cannot say
/// what it changed: the copy is brought back from the master itself, said in the failed run's
/// reason (with how many paths, which may be none: the writer ends after its first write, accepted
/// or refused, so that the test does not depend on winning a write on a loaded host), and the cells
/// after it run on a copy that is the master's. A writer that panics says so
/// itself, and what it changed, and needs no resync. One run of the same matrix for each way a
/// writer can end (`RDM_BENCH_FAULT_WRITER=1:die`, `1:panic`, `1:eof`, debug builds).
#[cfg(debug_assertions)]
#[test]
fn a_writer_that_ends_mid_window_or_in_opening_gives_the_copy_back_and_the_matrix_goes_on() {
    // (the fault, what the failed run's reason must say, and whether it says the copy was resynced)
    let ways = [
        ("1:die", "harness.copy_resynced=", true),
        ("1:eof", "harness.copy_resynced=", true),
        ("1:panic", "the writer panicked", false),
    ];
    for (fault, says, resynced) in ways {
        let home = Home::new();
        let out = home.path().join("out");
        let cells = [
            ("conc_procs_p30_w4", 160, 10),
            ("tree_rev", 160, 10),
            ("write_replace_process", 160, 10),
        ];
        let grid = write_grid(home.path(), this_host(), &cells);
        let ran = matrix_with(
            home.path(),
            this_host(),
            &grid,
            &out,
            &["--runs", "1", "--window-s", "8"],
            &[("RDM_BENCH_FAULT_WRITER", fault)],
        );
        let stderr = String::from_utf8_lossy(&ran.stderr);
        assert!(!stderr.contains("copy_dirty"), "{fault}: {stderr}");
        let runs = read_csv(&out.join("runs.csv"));
        assert_eq!(runs.len(), 3, "{fault}: {stderr}");
        for row in &runs {
            if row["path"] == "conc_procs_p30_w4" {
                assert_eq!(row["excluded"], "1", "{fault}: {row:?}");
                let reason = &row["exclusion_reason"];
                assert!(reason.contains(says), "{fault}: {row:?}");
                let paths = reason
                    .split("harness.copy_resynced=")
                    .nth(1)
                    .and_then(|n| n.trim().parse::<u32>().ok());
                if resynced {
                    // Zero paths is an answer: the writer ends after its first write whatever the
                    // engine said, and a loaded host may have refused it (nothing changed).
                    assert!(
                        paths.is_some(),
                        "{fault}: the copy was given back from the master, and the reason says how much: {row:?}"
                    );
                } else {
                    assert!(
                        paths.is_none(),
                        "{fault}: the writer said what it changed: nothing needed the master: {row:?}"
                    );
                }
            } else {
                assert_eq!(
                    row["excluded"], "0",
                    "{fault}: a cell after the failure: {row:?}"
                );
                assert_eq!(row["signature_ok"], "1", "{fault}: {row:?}");
            }
        }
    }
}

/// A writer that says something that is not a retry count in its opening is an error, not a zero
/// that hides a retry: the window fails with the line in its reason, and the copy is still given
/// back (the writers said what they changed before the line). `RDM_BENCH_FAULT_WRITER=1:badretries`.
#[cfg(debug_assertions)]
#[test]
fn a_writer_whose_opening_retry_count_is_garbled_fails_its_window_and_the_matrix_goes_on() {
    let home = Home::new();
    let out = home.path().join("out");
    let cells = [("conc_procs_p30_w4", 160, 10), ("tree_rev", 160, 10)];
    let grid = write_grid(home.path(), this_host(), &cells);
    let ran = matrix_with(
        home.path(),
        this_host(),
        &grid,
        &out,
        &["--runs", "1", "--window-s", "8"],
        &[("RDM_BENCH_FAULT_WRITER", "1:badretries")],
    );
    let stderr = String::from_utf8_lossy(&ran.stderr);
    assert!(!stderr.contains("copy_dirty"), "{stderr}");
    let runs = read_csv(&out.join("runs.csv"));
    assert_eq!(runs.len(), 2, "{stderr}");
    for row in &runs {
        if row["path"] == "conc_procs_p30_w4" {
            assert_eq!(row["excluded"], "1", "{row:?}");
            assert!(
                row["exclusion_reason"].contains("open_lock_retries="),
                "the garbled line is in the reason: {row:?}"
            );
        } else {
            assert_eq!(row["excluded"], "0", "a cell after the failure: {row:?}");
        }
    }
}

/// The window's own writers (a thread of the readers' handle, the parent's handle beside process
/// readers) count a write the engine refused for the lock's timeout as a refused write and go on:
/// the row is kept, with the refusals in `harness.writes_refused_lock_timeout` and the first write
/// accepted (`RDM_BENCH_FAULT_WRITER=parent:timeout`, debug builds, refuses every write after it).
#[cfg(debug_assertions)]
#[test]
fn a_window_writer_refused_for_the_lock_counts_it_and_the_window_goes_on() {
    let home = Home::new();
    let out = home.path().join("out");
    let cells = [
        ("conc_threads_t1_w1", 160, 10),
        ("conc_procs_p1_w1", 160, 10),
    ];
    let grid = write_grid(home.path(), this_host(), &cells);
    let ran = matrix_with(
        home.path(),
        this_host(),
        &grid,
        &out,
        &["--runs", "1", "--window-s", "6"],
        &[("RDM_BENCH_FAULT_WRITER", "parent:timeout")],
    );
    let stderr = String::from_utf8_lossy(&ran.stderr);
    let runs = read_csv(&out.join("runs.csv"));
    assert_eq!(runs.len(), 2, "{stderr}");
    let stages = read_csv(&out.join("stages.csv"));
    for row in &runs {
        let cell = &row["path"];
        assert_eq!(
            row["excluded"], "0",
            "{cell}: a refusal is no failure: {row:?} {stderr}"
        );
        let hits = |stage: &str| {
            stages
                .iter()
                .find(|s| s["run_id"] == row["run_id"] && s["stage"] == stage)
                .map(|s| s["hits"].parse::<u64>().expect("a count"))
        };
        assert!(
            hits("harness.writes_refused_lock_timeout").is_some_and(|n| n >= 1),
            "{cell}: the refusals are counted: {stages:?}"
        );
        assert_eq!(
            hits("harness.writes_accepted"),
            Some(1),
            "{cell}: the first write was accepted"
        );
    }
}

/// A child that dies in a cell is not the end either: the copy is given back and held to the
/// manifest, and the cells the child did not reach run in a child of their own.
#[cfg(debug_assertions)]
#[test]
fn a_child_that_dies_in_a_cell_does_not_take_the_cells_after_it() {
    let home = Home::new();
    let out = home.path().join("out");
    let cells = [
        ("warm_read_nochange", 160, 1),
        ("write_comment_process", 160, 1),
        ("tree_rev", 160, 1),
        ("write_replace_process", 160, 1),
    ];
    let grid = write_grid(home.path(), this_host(), &cells);
    let ran = matrix_with(
        home.path(),
        this_host(),
        &grid,
        &out,
        &["--runs", "3"],
        &[("RDM_BENCH_FAULT", "write_comment_process=die")],
    );
    let stderr = String::from_utf8_lossy(&ran.stderr);
    assert!(!stderr.contains("copy_dirty"), "{stderr}");
    assert!(!ran.status.success());
    let runs = read_csv(&out.join("runs.csv"));
    assert_eq!(runs.len(), 12, "{stderr}");
    for row in &runs {
        if row["path"] == "write_comment_process" {
            assert!(
                row["exclusion_reason"].starts_with("child_failed: the session ended"),
                "{row:?}"
            );
        } else {
            assert_eq!(row["excluded"], "0", "{row:?}");
        }
    }
}

/// A failed cell that left a file nobody journaled cannot be given back: the manifest says so and the
/// matrix ends, as it always did, with the runs since the last good checkpoint marked `copy_dirty`.
#[cfg(debug_assertions)]
#[test]
fn a_copy_the_restore_cannot_prove_is_the_master_ends_the_matrix() {
    let home = Home::new();
    let out = home.path().join("out");
    let cells = [
        ("warm_read_nochange", 160, 1),
        ("write_comment_process", 160, 1),
        ("write_replace_process", 160, 1),
        ("tree_rev", 160, 1),
    ];
    let grid = write_grid(home.path(), this_host(), &cells);
    let ran = matrix_with(
        home.path(),
        this_host(),
        &grid,
        &out,
        &["--runs", "2"],
        &[("RDM_BENCH_FAULT", "write_comment_process=unjournaled")],
    );
    assert!(!ran.status.success());
    let stderr = String::from_utf8_lossy(&ran.stderr);
    assert!(stderr.contains("copy_dirty"), "{stderr}");
    // The cells after the one the child failed in never ran, and get no row that says they did: no
    // row of the matrix is later in the session's order than the first one of the faulty cell.
    let (header, rows) = read_table(&out.join("runs.csv"));
    let at = |name: &str| header.iter().position(|h| h == name).expect(name);
    let order = |r: &Vec<String>| r[at("order_index")].parse::<u32>().expect("an order");
    let first_faulty = rows
        .iter()
        .filter(|r| r[at("path")] == "write_comment_process")
        .map(order)
        .min()
        .expect("a row of the faulty cell");
    let last = rows.iter().map(order).max().expect("rows");
    assert_eq!(
        last, first_faulty,
        "a row of a cell that never ran: orders up to {last}"
    );
}

/// The cells of a CSV file, header first, in file order.
fn read_table(path: &Path) -> (Vec<String>, Vec<Vec<String>>) {
    let text = std::fs::read_to_string(path).expect("the file was written");
    let mut lines = text.lines().map(csv_cells);
    let header = lines.next().expect("a header");
    (header, lines.collect())
}

fn write_table(path: &Path, header: &[String], rows: &[Vec<String>]) {
    let line = |cells: &[String]| {
        cells
            .iter()
            .map(|c| {
                if c.contains([',', '"']) {
                    format!("\"{}\"", c.replace('"', "\"\""))
                } else {
                    c.clone()
                }
            })
            .collect::<Vec<_>>()
            .join(",")
    };
    let mut text = line(header);
    for row in rows {
        text.push('\n');
        text.push_str(&line(row));
    }
    text.push('\n');
    std::fs::write(path, text).expect("written");
}

/// The host name, in the words of `cells_expected.csv`, of the machine the tests run on. A test that
/// holds a matrix to the study's rules names the host it ran on, because the rules differ by host:
/// the load column (the load average on a Unix host, the CPU share on Windows) and the two passes of
/// a Windows host. It does not run as a host it is not.
fn this_host() -> &'static str {
    if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "ubuntu"
    }
}

/// Run a matrix of `grid` on this host as the study asks of it: once, or on Windows in its two
/// passes (`runner_temp` and `workspace`, each a matrix of its own with a `run_id` of its own),
/// merged into `out`.
fn matrix_here(home: &Path, grid: &Path, out: &Path, extra: &[&str]) -> Output {
    if !cfg!(windows) {
        return matrix(home, this_host(), grid, out, extra);
    }
    let mut merged: BTreeMap<&str, (Vec<String>, Vec<Vec<String>>)> = BTreeMap::new();
    let mut last = None;
    for (place, id) in [("runner_temp", "w1"), ("workspace", "w2")] {
        let pass = home.join(format!("pass-{place}"));
        let mut args = extra.to_vec();
        args.extend(["--run-location", place, "--run-id", id]);
        let ran = matrix(home, this_host(), grid, &pass, &args);
        if !ran.status.success() {
            return ran;
        }
        for name in ["runs", "stages", "throughput", "writes"] {
            let (header, rows) = read_table(&pass.join(format!("{name}.csv")));
            let entry = merged.entry(name).or_insert((header, Vec::new()));
            entry.1.extend(rows);
        }
        last = Some(ran);
    }
    std::fs::create_dir_all(out).expect("an output directory");
    for (name, (header, rows)) in &merged {
        write_table(&out.join(format!("{name}.csv")), header, rows);
    }
    last.expect("two passes")
}

/// The data of a run, editable: `runs.csv` as a table, in a directory of its own.
struct Data {
    dir: PathBuf,
    header: Vec<String>,
    rows: Vec<Vec<String>>,
}

impl Data {
    fn column(&self, name: &str) -> usize {
        self.header
            .iter()
            .position(|c| c == name)
            .expect("a column")
    }

    /// Write the table to its directory and run the coverage check against `grid`.
    fn check(&self, host: &str, grid: &Path) -> Output {
        write_table(&self.dir.join("runs.csv"), &self.header, &self.rows);
        coverage(host, &self.dir, grid, &UNSUPPORTED_OK)
    }

    /// Set a column on every row for which `which` holds.
    fn set(&mut self, name: &str, value: &str, which: impl Fn(&[String]) -> bool) {
        let at = self.column(name);
        for row in self.rows.iter_mut().filter(|r| which(r)) {
            row[at] = value.to_owned();
        }
    }
}

fn problems(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn check_coverage_fails_on_each_thing_it_is_for() {
    let home = Home::new();
    let out = home.path().join("out");
    let cells = [
        ("warm_read_nochange", 160, 1),
        ("tree_rev", 160, 1),
        ("ceiling_digest", 160, 1),
        ("ceiling_list_only", 160, 1),
    ];
    // The rows are fixtures of the check, made by a host that runs anywhere (`macos`), then given to
    // `mac` below with a load set by the test, as they are given to `bicmsi` at the end.
    let grid = write_grid(home.path(), "macos", &cells);
    let ran = matrix(
        home.path(),
        "macos",
        &grid,
        &out,
        &[
            "--runs",
            "1",
            "--skip",
            "ceiling_list_only",
            "--reason",
            "ci_budget",
        ],
    );
    assert!(ran.status.success(), "{ran:?}");
    let (header, rows) = read_table(&out.join("runs.csv"));
    let mut data = Data {
        dir: out.clone(),
        header,
        rows,
    };
    let path_is = |name: &'static str| move |r: &[String]| r.get(11).is_some_and(|p| p == name);
    let kept = |r: &[String]| r.get(28).is_some_and(|e| e == "0");
    // The columns the closures above read are the contract's: `path` and `excluded`.
    assert_eq!(data.column("path"), 11);
    assert_eq!(data.column("excluded"), 28);
    // The rows are the Mac's, with a load on every kept row.
    data.set("host", "mac", |_| true);
    let grid = write_grid(home.path(), "mac", &cells);
    data.set("load_avg_1m", "0.5", kept);
    let baseline = data.check("mac", &grid);
    assert!(
        baseline.status.success(),
        "the baseline holds: {baseline:?}"
    );

    // A cell that was never run is absent.
    let all = data.rows.clone();
    data.rows.retain(|r| !path_is("tree_rev")(r));
    let absent = data.check("mac", &grid);
    assert!(!absent.status.success());
    assert!(
        problems(&absent).contains("absent: tree_rev"),
        "{}",
        problems(&absent)
    );
    data.rows = all.clone();

    // An exclusion with no reason.
    data.set("exclusion_reason", "NA", path_is("ceiling_list_only"));
    let blank = data.check("mac", &grid);
    assert!(!blank.status.success());
    assert!(
        problems(&blank).contains("without a reason"),
        "{}",
        problems(&blank)
    );
    data.rows = all.clone();

    // A load is a covariate: a high one is no fault, a missing one on a host that reads it is.
    data.set("load_avg_1m", "10.0", path_is("tree_rev"));
    assert!(
        data.check("mac", &grid).status.success(),
        "a load of 10 is not a fault: {}",
        problems(&data.check("mac", &grid))
    );
    data.set("load_avg_1m", "NA", path_is("tree_rev"));
    let unread = data.check("mac", &grid);
    assert!(!unread.status.success());
    assert!(
        problems(&unread).contains("no load_avg_1m"),
        "{}",
        problems(&unread)
    );
    data.rows = all.clone();

    // A kept row that did not hold its signature.
    data.set("signature_ok", "0", |r| path_is("tree_rev")(r) && kept(r));
    let sig = data.check("mac", &grid);
    assert!(!sig.status.success());
    assert!(
        problems(&sig).contains("signature_ok"),
        "{}",
        problems(&sig)
    );
    data.rows = all;

    // bic-msi records the CPU share, not the load average.
    data.set("host", "bicmsi", |_| true);
    let bic_grid = write_grid(home.path(), "bicmsi", &cells);
    data.set("cpu_busy_pct", "99.0", kept);
    data.set("load_avg_1m", "NA", |_| true);
    assert!(
        data.check("bicmsi", &bic_grid).status.success(),
        "{}",
        problems(&data.check("bicmsi", &bic_grid))
    );
    data.set("cpu_busy_pct", "NA", path_is("tree_rev"));
    assert!(!data.check("bicmsi", &bic_grid).status.success());
}

#[test]
fn a_windows_host_needs_both_of_its_passes() {
    let home = Home::new();
    let cells = [("warm_read_nochange", 160, 1), ("tree_rev", 160, 1)];
    let grid = write_grid(home.path(), "windows", &cells);
    let pass = |location: &str| {
        let out = home.path().join(location);
        let ran = matrix(
            home.path(),
            "windows",
            &grid,
            &out,
            &["--runs", "1", "--run-location", location],
        );
        assert!(ran.status.success(), "{ran:?}");
        out
    };
    let (temp, workspace) = (pass("runner_temp"), pass("workspace"));
    let (header, mut rows) = read_table(&temp.join("runs.csv"));
    let (_, workspace_rows) = read_table(&workspace.join("runs.csv"));
    let both = home.path().join("both");
    std::fs::create_dir_all(&both).expect("a directory");
    let mut data = Data {
        dir: both,
        header,
        rows: Vec::new(),
    };
    rows.extend(workspace_rows);
    data.rows = rows;
    // Windows records the CPU share, which this Unix machine cannot read: a fixture value.
    data.set("cpu_busy_pct", "5.0", |_| true);
    let ok = data.check("windows", &grid);
    assert!(ok.status.success(), "two passes hold: {ok:?}");

    let at = data.column("run_location");
    let both_rows = data.rows.clone();
    data.rows.retain(|r| r[at] != "workspace");
    let missing = data.check("windows", &grid);
    assert!(
        !missing.status.success(),
        "a Windows matrix without its workspace pass is incomplete"
    );
    assert!(
        problems(&missing).contains("no workspace pass"),
        "{}",
        problems(&missing)
    );

    data.rows = both_rows;
    data.set("run_location", "default", |r| r[at] == "workspace");
    let wrong = data.check("windows", &grid);
    assert!(
        !wrong.status.success(),
        "a pass in the default place is not the workspace pass"
    );
}

// ---------------------------------------------------------------------------------------------
// Review round: what the tuning flags and the iterations after the first must not break.

/// Run one cell on a small campaign of its own with the flags `extra`.
fn small_cell(home: &Path, cell: &str, nodes: &str, history: &str, extra: &[&str]) -> Output {
    let mut args = vec![
        "cell",
        "--cell",
        cell,
        "--nodes",
        nodes,
        "--history",
        history,
        "--run-id",
        "small",
    ];
    args.extend_from_slice(extra);
    bench(home, &args)
}

#[test]
fn a_tuned_k_or_warmup_above_the_rows_still_runs_the_delete_cells() {
    let home = Home::new();
    for (warmup, k) in [("2", "20"), ("5", "10")] {
        let ran = small_cell(
            home.path(),
            "write_delete_subtree_10_process",
            "160",
            "1",
            &["--warmup", warmup, "--k", k],
        );
        assert!(ran.status.success(), "--warmup {warmup} --k {k}: {ran:?}");
        let said = key_values(&ran);
        assert_eq!(said["signature_ok"], "1");
        assert_eq!(said["k"], k, "every timed iteration deleted a subtree");
    }
}

#[test]
fn a_looped_ceiling_makes_no_call_and_stays_in_the_dictionarys_k() {
    let home = Home::new();
    let text = std::fs::read_to_string(study_dir().join("dictionary.json")).expect("dictionary");
    let dictionary: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    let bound = dictionary["variables"]
        .as_array()
        .expect("variables")
        .iter()
        .find(|v| v["name"] == "k")
        .and_then(|v| v["range"][1].as_f64())
        .expect("k has a range");

    let ran = small_cell(
        home.path(),
        "ceiling_reverse_index_incremental",
        "160",
        "1",
        &["--warmup", "1", "--k", "30"],
    );
    assert!(ran.status.success(), "{ran:?}");
    let said = key_values(&ran);
    assert_eq!(said["signature_ok"], "1");
    let k: f64 = said["k"].parse().expect("a k");
    assert!(
        k > 0.0 && k <= bound,
        "k {k} is past the dictionary's {bound}"
    );
    let stdout = String::from_utf8_lossy(&ran.stdout);
    let calls: Vec<&str> = stdout
        .lines()
        .filter(|l| l.starts_with("syscall=") && !l.contains(" calls=0 "))
        .collect();
    assert!(
        calls.is_empty(),
        "the loop reads nothing, so it shows no call: {calls:?}"
    );
}

/// Every `syscall=` line of a cell's output that made a call.
fn calls_made(output: &Output) -> Vec<String> {
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|l| l.starts_with("syscall=") && !l.contains(" calls=0 "))
        .map(str::to_owned)
        .collect()
}

/// The rows of `runs.csv` of a one-cell matrix on a small aged campaign.
fn one_cell_runs(home: &Path, cell: &str) -> Vec<BTreeMap<String, String>> {
    let out = home.join("out");
    let grid = write_grid(home, "macos", &[(cell, 160, 10)]);
    let ran = matrix(home, "macos", &grid, &out, &["--runs", "2"]);
    assert!(ran.status.success(), "{ran:?}");
    read_csv(&out.join("runs.csv"))
}

/// `prepare` of the typed ceiling decodes the sample once and holds the records to the engine's
/// decode of the same bytes, so a run that reports means the two ceilings of option D compared
/// equal records; a cell that stopped making them (decoding into `Value` and dropping it) fails
/// the run instead of reporting a faster time.
#[test]
fn ceiling_decode_typed_matches_value_decode() {
    let home = Home::new();
    for cell in ["ceiling_decode_typed", "ceiling_decode_value"] {
        let ran = small_cell(
            home.path(),
            cell,
            "160",
            "10",
            &["--warmup", "1", "--k", "5"],
        );
        assert!(ran.status.success(), "{cell}: {ran:?}");
        let said = key_values(&ran);
        assert!(!said.contains_key("unsupported"), "{cell}: {said:?}");
        assert_eq!(said["signature_ok"], "1", "{cell}");
        assert_eq!(said["k"], "5", "{cell}");
        assert!(
            calls_made(&ran).is_empty(),
            "{cell}: no store call in the timed region: {:?}",
            calls_made(&ran)
        );
    }
    let runs = one_cell_runs(home.path(), "ceiling_decode_typed");
    assert_eq!(runs.len(), 2);
    for row in &runs {
        assert_eq!(row["excluded"], "0", "a kept row: {row:?}");
        assert_eq!(row["signature_ok"], "1");
        assert_eq!(row["ceiling_mode"], "decode_typed");
        assert_ne!(row["median_ns"], "NA");
    }
}

/// The digest ceiling reports the bytes it hashed, on the span the profile turns into MB/s.
#[cfg(feature = "profile")]
#[test]
fn ceiling_digest_reports_bytes() {
    let home = Home::new();
    let master = bench(
        home.path(),
        &["generate", "--nodes", "160", "--history", "10"],
    );
    assert!(master.status.success(), "{master:?}");
    let nodes_dir = master_path_of(&master).join("nodes");
    let sample: u64 = std::fs::read_dir(nodes_dir)
        .expect("the nodes")
        .map(|e| e.expect("an entry").metadata().expect("metadata").len())
        .sum();

    let ran = small_cell(
        home.path(),
        "ceiling_digest",
        "160",
        "10",
        &["--warmup", "1", "--k", "5"],
    );
    assert!(ran.status.success(), "{ran:?}");
    let said = key_values(&ran);
    assert!(!said.contains_key("unsupported"), "{said:?}");
    assert_eq!(said["signature_ok"], "1");
    assert!(
        calls_made(&ran).is_empty(),
        "no store call in the timed region: {:?}",
        calls_made(&ran)
    );
    let stdout = String::from_utf8_lossy(&ran.stdout);
    let span: Vec<&str> = stdout
        .lines()
        .filter_map(|l| l.strip_prefix("span="))
        .find(|l| l.split('|').nth(1) == Some("ceiling.digest"))
        .expect("the digest span")
        .split('|')
        .collect();
    let hits: u64 = span[4].parse().expect("hits");
    assert_eq!(hits, 5, "one span per timed iteration");
    let bytes: u64 = span[9].parse().expect("the digest row has bytes, not NA");
    assert_eq!(bytes, hits * sample, "every byte of the sample, each time");
    let mb_per_s: f64 = span[10].parse().expect("MB/s, not NA");
    assert!(mb_per_s > 0.0, "{mb_per_s}");

    for row in one_cell_runs(home.path(), "ceiling_digest") {
        assert_eq!(row["excluded"], "0", "a kept row, not unsupported: {row:?}");
        assert_eq!(row["ceiling_mode"], "digest");
    }
}

/// Without the profile feature the digest ceiling still says why it cannot be measured.
#[cfg(not(feature = "profile"))]
#[test]
fn ceiling_digest_is_unsupported_without_the_profile_feature() {
    let home = Home::new();
    let ran = small_cell(home.path(), "ceiling_digest", "160", "10", &[]);
    assert!(ran.status.success(), "{ran:?}");
    assert!(key_values(&ran)["unsupported"].contains("profile"));
}

/// A copy of the baseline data of a small matrix, to edit.
fn baseline(home: &Path, grid_cells: &[(&str, u32, u32)], extra: &[&str]) -> (PathBuf, Data) {
    let out = home.join("out");
    let grid = write_grid(home, this_host(), grid_cells);
    let ran = matrix_here(home, &grid, &out, extra);
    assert!(ran.status.success(), "{ran:?}");
    let (header, rows) = read_table(&out.join("runs.csv"));
    (
        grid,
        Data {
            dir: out,
            header,
            rows,
        },
    )
}

#[test]
fn check_coverage_fails_on_a_cell_that_was_never_measured() {
    let home = Home::new();
    let cells = [
        ("warm_read_nochange", 160, 1),
        ("tree_rev", 160, 1),
        ("ceiling_digest", 160, 1),
        ("ceiling_list_only", 160, 1),
    ];
    let (grid, mut data) = baseline(
        home.path(),
        &cells,
        &[
            "--runs",
            "2",
            "--skip",
            "ceiling_list_only",
            "--reason",
            "a budget",
        ],
    );
    let path = data.column("path");
    let excluded = data.column("excluded");
    let check = |data: &Data, extra: &[&str]| {
        write_table(&data.dir.join("runs.csv"), &data.header, &data.rows);
        coverage(this_host(), &data.dir, &grid, extra)
    };
    let original = data.rows.clone();

    // Without the profile feature the digest ceiling is never measured: a failure naming it, until
    // it is accepted by name. With it every cell of the grid is measured, and nothing is refused.
    let refused = check(&data, &[]);
    if cfg!(feature = "profile") {
        assert!(refused.status.success(), "{refused:?}");
    } else {
        assert!(!refused.status.success());
        assert!(
            problems(&refused).contains("never measured: ceiling_digest"),
            "{}",
            problems(&refused)
        );
    }
    let accepted = check(&data, &UNSUPPORTED_OK);
    assert!(
        accepted.status.success(),
        "a skip that says why and a named unsupported cell hold: {accepted:?}"
    );

    // `--runs`: every measured cell has 2 kept rows, not 3; the skipped cells are exempt.
    assert!(
        check(
            &data,
            &["--runs", "2", "--allow-unsupported", "ceiling_digest"]
        )
        .status
        .success()
    );
    let few = check(
        &data,
        &["--runs", "3", "--allow-unsupported", "ceiling_digest"],
    );
    assert!(!few.status.success());
    // A Windows host counts the runs of each of its two passes, and names the pass.
    let pass = if cfg!(windows) { " at runner_temp" } else { "" };
    let short = format!("2 kept rows of 3{pass}: warm_read_nochange");
    assert!(problems(&few).contains(&short), "{}", problems(&few));

    // One kept row of two: a cell that lost a run.
    let first = data
        .rows
        .iter()
        .position(|r| r[path] == "tree_rev")
        .expect("a row");
    data.rows[first][excluded] = "1".to_owned();
    data.set("exclusion_reason", "copy_dirty", |r| {
        r[excluded] == "1" && r[path] == "tree_rev"
    });
    let lost = check(
        &data,
        &["--runs", "2", "--allow-unsupported", "ceiling_digest"],
    );
    assert!(!lost.status.success());
    assert!(
        problems(&lost).contains(&format!("1 kept rows of 2{pass}: tree_rev")),
        "{}",
        problems(&lost)
    );
    data.rows = original.clone();

    // Every run of a cell excluded as a fault: never measured, whatever the reason said.
    data.set("excluded", "1", |r| r[path] == "tree_rev");
    data.set("exclusion_reason", "copy_dirty", |r| r[path] == "tree_rev");
    data.set("signature_ok", "NA", |r| r[path] == "tree_rev");
    let gated = check(&data, &UNSUPPORTED_OK);
    assert!(!gated.status.success());
    assert!(
        problems(&gated).contains("never measured: tree_rev"),
        "{}",
        problems(&gated)
    );
    for fault in ["signature_mismatch", "copy_dirty", "child_failed: it broke"] {
        data.set("exclusion_reason", fault, |r| r[path] == "tree_rev");
        assert!(!check(&data, &UNSUPPORTED_OK).status.success(), "{fault}");
    }
    data.set("exclusion_reason", "memory: the handles do not fit", |r| {
        r[path] == "tree_rev"
    });
    assert!(
        check(&data, &UNSUPPORTED_OK).status.success(),
        "a memory refusal is declared"
    );
    data.rows = original.clone();

    // `excluded` is 0 or 1, and a blank reason is no reason.
    data.set("excluded", "2", |r| r[path] == "warm_read_nochange");
    let two = check(&data, &UNSUPPORTED_OK);
    assert!(!two.status.success());
    assert!(problems(&two).contains("not 0 or 1"), "{}", problems(&two));
    data.rows = original;
    data.set("exclusion_reason", "   ", |r| {
        r[path] == "ceiling_list_only"
    });
    let blank = check(&data, &UNSUPPORTED_OK);
    assert!(!blank.status.success());
    assert!(
        problems(&blank).contains("without a reason"),
        "{}",
        problems(&blank)
    );
}

#[test]
fn check_coverage_warns_about_a_writer_that_wrote_nothing_and_does_not_fail() {
    let home = Home::new();
    let (grid, data) = baseline(
        home.path(),
        &[("conc_threads_t4_w1", 160, 1)],
        &["--runs", "1"],
    );
    let throughput = data.dir.join("throughput.csv");
    let (header, mut rows) = read_table(&throughput);
    let writes = header
        .iter()
        .position(|c| c == "writes")
        .expect("a writes column");
    let run = |dir: &Path| coverage(this_host(), dir, &grid, &[]);

    for row in &mut rows {
        row[writes] = "0".to_owned();
    }
    write_table(&throughput, &header, &rows);
    let starved = run(&data.dir);
    assert!(
        starved.status.success(),
        "a starved writer is data, not a failure: {starved:?}"
    );
    assert!(
        problems(&starved).contains("the writer wrote nothing in conc_threads_t4_w1"),
        "{}",
        problems(&starved)
    );

    // One write in each run: a Windows host has a run per pass, and each is judged on its own.
    let run_id = header
        .iter()
        .position(|c| c == "run_id")
        .expect("a run_id column");
    let mut seen = BTreeSet::new();
    for row in &mut rows {
        if seen.insert(row[run_id].clone()) {
            row[writes] = "1".to_owned();
        }
    }
    write_table(&throughput, &header, &rows);
    assert!(
        !problems(&run(&data.dir)).contains("wrote nothing"),
        "a writer that wrote once is not starved"
    );
}

/// `writes.csv` beside runs.csv is held to what a window of writer processes says: rows for every kept
/// run of such a cell, an outcome of the four, and no lock taken by a refused write.
#[test]
fn check_coverage_holds_writes_csv_to_the_window_of_writers_that_made_it() {
    let home = Home::new();
    let (grid, data) = baseline(
        home.path(),
        &[("conc_procs_p27_wp1", 160, 10)],
        &["--runs", "1", "--window-s", "6"],
    );
    let writes = data.dir.join("writes.csv");
    let (header, rows) = read_table(&writes);
    let col = |name: &str| header.iter().position(|c| c == name).expect(name);
    let run = || coverage(this_host(), &data.dir, &grid, &[]);
    assert!(run().status.success(), "{:?}", problems(&run()));
    assert!(!rows.is_empty());

    write_table(&writes, &header, &[]);
    assert!(
        problems(&run())
            .contains("no row of writes.csv for the writer processes of conc_procs_p27_wp1"),
        "{}",
        problems(&run())
    );

    let mut odd = rows.clone();
    odd[0][col("outcome")] = "lost".to_owned();
    write_table(&writes, &header, &odd);
    assert!(
        problems(&run()).contains("has the outcome 'lost'"),
        "{}",
        problems(&run())
    );

    let mut refused = rows;
    refused[0][col("outcome")] = "refused".to_owned();
    refused[0][col("takes")] = "1".to_owned();
    write_table(&writes, &header, &refused);
    assert!(
        problems(&run()).contains("a refused write of"),
        "{}",
        problems(&run())
    );
}

#[test]
fn help_names_the_environment_the_bench_reads() {
    let home = Home::new();
    let help = bench(home.path(), &["--help"]);
    assert!(help.status.success(), "{help:?}");
    let text = String::from_utf8_lossy(&help.stdout);
    for name in [
        "RDM_BENCH_HOME",
        "RDM_BENCH_SHA",
        "RDM_BENCH_RUSTC",
        "--filesystem",
        "--av-state",
    ] {
        assert!(text.contains(name), "--help does not say {name}: {text}");
    }
    let matrix_line = text
        .lines()
        .find(|l| l.trim_start().starts_with("matrix "))
        .expect("a matrix line");
    assert!(
        !matrix_line.contains("--seed"),
        "matrix has no --seed: {matrix_line}"
    );
}

#[test]
fn a_real_matrix_refuses_a_harness_that_cannot_say_what_it_is_and_a_seed_it_ignores() {
    let home = Home::new();
    let scratch = Home::new();
    let out = home.path().join("out");
    let grid = write_grid(home.path(), "macos", &[("warm_read_nochange", 160, 1)]);
    let run = |sha: Option<&str>, origin: &str, extra: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_rdm-bench"));
        command
            .current_dir(scratch.path())
            .env("RDM_BENCH_HOME", home.path())
            .env_remove("RDM_BENCH_SHA")
            .args([
                "matrix", "--host", "macos", "--runs", "1", "--origin", origin,
            ])
            .args(["--k", "5", "--warmup", "1", "--ignore-builders", "--out"])
            .arg(&out)
            .arg("--cells")
            .arg(&grid)
            .args(extra);
        if let Some(sha) = sha {
            command.env("RDM_BENCH_SHA", sha);
        }
        command.output().expect("the bench runs")
    };

    // From a directory that is no repository: the sha is unknown, and a real run says so at once.
    let refused = run(None, "real", &[]);
    assert!(!refused.status.success(), "{refused:?}");
    assert!(
        String::from_utf8_lossy(&refused.stderr).contains("harness_sha"),
        "{refused:?}"
    );
    assert!(!out.exists(), "nothing was written before the refusal");
    // The sha given does not make a real run of one that ignores the builders; as a pilot it runs.
    let ignoring = run(Some("abc123"), "real", &[]);
    assert!(!ignoring.status.success(), "{ignoring:?}");
    assert!(!out.exists(), "nothing was written");
    assert!(run(Some("abc123"), "pilot", &[]).status.success());
    let runs = read_csv(&out.join("runs.csv"));
    assert_eq!(runs[0]["harness_sha"], "abc123");
    let pilot = run(None, "pilot", &[]);
    assert!(pilot.status.success(), "{pilot:?}");
    assert_eq!(read_csv(&out.join("runs.csv"))[0]["harness_sha"], "unknown");

    let seeded = run(Some("abc123"), "pilot", &["--seed", "5"]);
    assert!(
        !seeded.status.success(),
        "a flag that is ignored is refused"
    );
    assert!(
        String::from_utf8_lossy(&seeded.stderr).contains("--seed"),
        "{seeded:?}"
    );
}

#[test]
fn a_working_copy_that_is_not_the_master_is_made_again() {
    let home = Home::new();
    let out = home.path().join("out");
    let grid = write_grid(
        home.path(),
        "macos",
        &[("warm_read_nochange", 160, 1), ("tree_rev", 160, 1)],
    );
    let first = matrix(home.path(), "macos", &grid, &out, &["--runs", "1"]);
    assert!(first.status.success(), "{first:?}");
    let work = std::fs::read_dir(home.path().join("work"))
        .expect("a work directory")
        .map(|e| e.expect("an entry").path())
        .find(|p| p.is_dir())
        .expect("a working copy");
    // A killed matrix left the copy dirty: a node is gone and a stray file is there.
    let node = std::fs::read_dir(work.join("nodes"))
        .expect("nodes")
        .next()
        .expect("a node")
        .expect("an entry")
        .path();
    std::fs::remove_file(&node).expect("removes a node");
    std::fs::write(work.join("stray"), b"x").expect("a stray");
    let again = matrix(home.path(), "macos", &grid, &out, &["--runs", "1"]);
    assert!(
        again.status.success(),
        "it is made again, not run on: {again:?}"
    );
    assert!(node.is_file(), "the node is back");
    assert!(!work.join("stray").exists(), "the stray is gone");
    for row in read_csv(&out.join("runs.csv")) {
        assert_eq!(row["excluded"], "0", "{row:?}");
    }
}

/// What a window of writer processes says of each write: its wait and hold for the lock, and how it
/// ended. The 4-writer cell and the 1-writer-process cell leave one row each in `writes.csv`; an accepted
/// write took the lock (a hold, and a wait and hold within the time of the call), none of them presents
/// `expected_tree_rev`, and every writer of the window is there. A refused write is a `Locked`, which has
/// two sources. Either the wait for the lock ran out (no take, no hold). Or the write took the lock, found
/// the journal unable to say what the other writers changed, caught up with the lock released and found it
/// unable twice (`Store::catch_up`): it took the lock once and again after each catch-up, held it for its
/// validations, and was refused with it held. That one is decided on the campaign's state, which is read
/// under the lock, so it cannot be refused before it. A refusal that depends on no state would be refused
/// before the lock, and the mix has none: every refusal of the window is a `Locked`.
#[test]
fn every_write_of_a_window_of_writers_leaves_a_row_with_its_wait_hold_and_outcome() {
    let home = Home::new();
    let out = home.path().join("out");
    let cells = [
        ("conc_procs_p30_w4", 160, 10),
        ("conc_procs_p27_wp1", 160, 10),
    ];
    let grid = write_grid(home.path(), this_host(), &cells);
    let ran = matrix(
        home.path(),
        this_host(),
        &grid,
        &out,
        &["--runs", "1", "--window-s", "8"],
    );
    let stderr = String::from_utf8_lossy(&ran.stderr);
    let runs = read_csv(&out.join("runs.csv"));
    assert_eq!(runs.len(), 2, "{stderr}");
    let rows = read_csv(&out.join("writes.csv"));
    for run in &runs {
        assert_eq!(run["excluded"], "0", "{run:?} {stderr}");
        let mine: Vec<_> = rows
            .iter()
            .filter(|r| r["run_id"] == run["run_id"])
            .collect();
        let want = if run["path"] == "conc_procs_p30_w4" {
            4
        } else {
            1
        };
        let writers: BTreeSet<&str> = mine.iter().map(|r| r["writer"].as_str()).collect();
        assert_eq!(
            writers.len(),
            want,
            "{}: every writer has rows",
            run["path"]
        );
        assert!(mine.len() >= want, "{}: rows {}", run["path"], mine.len());
        for r in &mine {
            let n = |c: &str| r[c].parse::<u64>().expect("a number");
            assert_eq!(r["writer_procs"], want.to_string());
            assert_eq!(r["exact"], "0", "the six-kind mix presents no tree rev");
            match r["outcome"].as_str() {
                "accepted" => {
                    assert!(n("takes") >= 1 && n("hold_ns") > 0, "{r:?}");
                    assert!(n("hold_ns") + n("wait_ns") <= n("ask_ns"), "{r:?}");
                }
                "refused" => {
                    // Took the lock (a hold), or never did (no hold): never one without the other.
                    assert_eq!(n("takes") == 0, n("hold_ns") == 0, "{r:?}");
                    // The first take and the retake after each catch-up, and no more.
                    assert!(
                        n("takes") <= u64::from(rdm_engine::write::MAX_CATCH_UPS) + 1,
                        "{r:?}"
                    );
                }
                other => panic!("an unexpected outcome {other}: {r:?}"),
            }
        }
        assert!(
            mine.iter().any(|r| r["outcome"] == "accepted"),
            "{}: a window with no accepted write says nothing of the hold",
            run["path"]
        );
    }
}

/// The capacity cell offers 30 writes a second from as many writer processes as the memory allows
/// (30 here: a 500-node campaign has the 300 leaves they edit), no readers, and every 10th write of a process presents
/// `expected_tree_rev`: one in ten, as a single replace in a batch, whose conflicts with the other
/// writers are `stale`, not a lock refusal. The processes and the rate each are in the stages.
#[test]
fn the_capacity_cell_offers_30_writes_a_second_and_one_in_ten_presents_a_tree_rev() {
    let home = Home::new();
    let out = home.path().join("out");
    let grid = write_grid(home.path(), this_host(), &[("conc_procs_c11_r30", 500, 10)]);
    let ran = matrix(
        home.path(),
        this_host(),
        &grid,
        &out,
        &["--runs", "1", "--window-s", "14"],
    );
    let stderr = String::from_utf8_lossy(&ran.stderr);
    let runs = read_csv(&out.join("runs.csv"));
    assert_eq!(runs.len(), 1, "{stderr}");
    assert_eq!(runs[0]["excluded"], "0", "{:?} {stderr}", runs[0]);
    let stages = read_csv(&out.join("stages.csv"));
    let hits = |stage: &str| {
        stages
            .iter()
            .find(|s| s["stage"] == stage)
            .map(|s| s["hits"].parse::<u64>().expect("a count"))
    };
    let procs = hits("harness.writer_procs").expect("the processes the window ran");
    let each = hits("harness.writes_per_s_each").expect("the rate each offered");
    assert_eq!(procs * each, 30, "{procs} processes at {each} a second");
    let rows = read_csv(&out.join("writes.csv"));
    assert!(
        rows.len() >= 60,
        "30 a second for a few seconds: {}",
        rows.len()
    );
    let exact: Vec<_> = rows.iter().filter(|r| r["exact"] == "1").collect();
    assert!(exact.iter().all(|r| r["kind"] == "exact"));
    // A writer's 10th write asked of the engine is exact. How many a writer asks in the window is the
    // host's to say (30 writers saturate the lock, and a loaded host asks fewer than the 10 the offered
    // rate would): the warm-up holds at most a few of a writer's asks, so a writer with 10 rows in the
    // window asked its 10th, and one without it has nothing to show of this.
    let mut per_writer: BTreeMap<&str, Vec<&BTreeMap<String, String>>> = BTreeMap::new();
    for r in &rows {
        per_writer.entry(r["writer"].as_str()).or_default().push(r);
    }
    let reached = per_writer.values().filter(|w| w.len() >= 10);
    for writer in reached.clone() {
        assert!(
            writer.iter().any(|r| r["exact"] == "1"),
            "a writer that asked 10 writes made none exact: {writer:?}"
        );
    }
    assert!(
        rows.iter()
            .filter(|r| r["exact"] == "0")
            .all(|r| r["kind"] != "exact")
    );
    // Each process makes every 10th write exact: 1 in 10, to within the writes cut off by the window.
    if per_writer.len() as u64 == procs && reached.count() as u64 == procs {
        let share = exact.len() as f64 / rows.len() as f64;
        assert!((0.05..=0.15).contains(&share), "the exact share is {share}");
    }
    // A stale tree rev is a conflict of the class that presents one, never of the others.
    assert!(
        rows.iter()
            .filter(|r| r["outcome"] == "stale")
            .all(|r| r["exact"] == "1")
    );
}
