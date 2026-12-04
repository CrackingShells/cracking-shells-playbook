//! G5, the fidelity of generated campaigns (R01, Part 2, Guards).
//!
//! The generator is driven through the built binary (`rdm-bench generate`), the way the pilot and
//! every run drive it, and judged by two sides it does not share code with: `rdm-engine` (a cold
//! open) and `std::fs` (a recount of the files by their names and directories). The expected counts
//! come from the definition of a cell in R01, never from what the generator reports.
//!
//! A cell is `(nodes, history)`: fresh (`history` 1) is one amendment per node and no comments,
//! aged (`history` 10) is ten amendments and two comments per node.
//!
//! `rdm-bench` is a binary crate with no library target, so the tests that need the generator's
//! internals (the mirrored file system against the plain one, the master's keying) include its
//! source file; it has no `crate::` dependency, by design.

#[path = "../src/generator.rs"]
mod generator;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

use rdm_engine::cache::CachedCampaign;
use rdm_engine::store::Options;
use rdm_schema::ids::Name;
use serde_json::Value;

const SEED: u64 = 7;
const RECORD_DIRS: [&str; 3] = ["_amendments", "_comments", "nodes"];
const NODE_ALPHABET: &str = "0123456789abcdefghjkmnpqrstvwxyz";
const ULID_ALPHABET: &str = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// A scratch directory that removes itself even when it holds a read-only master.
struct Scratch(tempfile::TempDir);

impl Scratch {
    fn new() -> Self {
        Self(tempfile::tempdir().expect("a scratch directory"))
    }

    fn path(&self) -> &Path {
        self.0.path()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        make_writable(self.0.path());
    }
}

/// Undoes `make_read_only` on a whole tree so that it can be deleted.
fn make_writable(path: &Path) {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return;
    };
    let mut permissions = meta.permissions();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        permissions.set_mode(permissions.mode() | 0o700);
    }
    #[cfg(not(unix))]
    {
        // Windows has the read-only attribute and nothing else; clearing it is the point.
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
    }
    let _ = fs::set_permissions(path, permissions);
    if meta.is_dir()
        && let Ok(entries) = fs::read_dir(path)
    {
        for entry in entries.flatten() {
            make_writable(&entry.path());
        }
    }
}

/// What the `generate` subcommand printed, and where the master is.
struct Generated {
    summary: BTreeMap<String, String>,
    master: PathBuf,
}

/// Runs `rdm-bench generate` with `home` as `RDM_BENCH_HOME` and finds the one master it wrote.
fn generate(home: &Path, nodes: u32, history: u32) -> Generated {
    let output = Command::new(env!("CARGO_BIN_EXE_rdm-bench"))
        .args(["generate", "--nodes", &nodes.to_string()])
        .args([
            "--history",
            &history.to_string(),
            "--seed",
            &SEED.to_string(),
        ])
        .env("RDM_BENCH_HOME", home)
        .output()
        .expect("the rdm-bench binary runs");
    assert!(
        output.status.success(),
        "generate --nodes {nodes} --history {history} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let summary = stdout
        .split_whitespace()
        .filter_map(|token| token.split_once('='))
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect();
    let masters: Vec<PathBuf> = fs::read_dir(home.join("masters"))
        .expect("generate made the masters directory")
        .map(|entry| entry.expect("a masters entry").path())
        .collect();
    assert_eq!(masters.len(), 1, "exactly one master, found {masters:?}");
    let master = masters.into_iter().next().expect("one master");
    Generated { summary, master }
}

/// The counts of a cell by R01's definition: nodes, amendments, comments.
fn expected(nodes: u32, history: u32) -> (u64, u64, u64) {
    let n = u64::from(nodes);
    let comments = if history == 10 { 2 * n } else { 0 };
    (n, u64::from(history) * n, comments)
}

/// A length as the `u64` the counts are in.
fn count(len: usize) -> u64 {
    u64::try_from(len).expect("a count fits in u64")
}

fn is_id(name: &str, prefix: &str, alphabet: &str, body: usize) -> bool {
    name.strip_suffix(".json")
        .and_then(|stem| stem.strip_prefix(prefix))
        .is_some_and(|b| b.len() == body && b.chars().all(|c| alphabet.contains(c)))
}

/// The record files of one directory, sorted, by a walk with `std::fs`. A name the store would
/// not read, or a directory, is a failure: a master holds records and nothing else.
fn record_files(master: &Path, dir: &str) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(master.join(dir)) else {
        return Vec::new();
    };
    let mut files = Vec::new();
    for entry in entries {
        let entry = entry.expect("a directory entry");
        let name = entry.file_name().into_string().expect("a UTF-8 name");
        assert!(
            entry.file_type().expect("a file type").is_file(),
            "{dir}/{name} is not a file"
        );
        let named_like_a_record = if dir == "nodes" {
            is_id(&name, "n_", NODE_ALPHABET, 8)
        } else {
            is_id(&name, "", ULID_ALPHABET, 26)
        };
        assert!(named_like_a_record, "{dir}/{name} is not a record name");
        files.push(entry.path());
    }
    files.sort();
    files
}

fn json(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).expect("a record file")).expect("a JSON record")
}

/// The slug of the campaign: the name of the node that has no parent.
fn slug_of(master: &Path) -> String {
    record_files(master, "nodes")
        .iter()
        .map(|path| json(path))
        .find(|node| node.get("parent_id").is_none_or(Value::is_null))
        .and_then(|root| root["name"].as_str().map(String::from))
        .expect("a root node")
}

/// FNV-1a 64 over the sorted relative paths and bytes: the algorithm of record of `master_hash`,
/// written out again here so that the generator's hash is checked against its definition.
fn recomputed_hash(master: &Path) -> (String, u64) {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut feed = |bytes: &[u8]| {
        for byte in bytes {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    };
    let mut files = 0;
    for dir in RECORD_DIRS {
        for path in record_files(master, dir) {
            let name = path.file_name().and_then(|n| n.to_str()).expect("a name");
            let bytes = fs::read(&path).expect("a record file");
            // BORROW: explicit .as_bytes() to hash the relative path
            feed(format!("{dir}/{name}").as_bytes());
            feed(&[0]);
            feed(&u64::try_from(bytes.len()).expect("a length").to_le_bytes());
            feed(&bytes);
            files += 1;
        }
    }
    (format!("{hash:016x}"), files)
}

/// Runs `check` on each cell at once: a generation is seconds of one core, and the cells share nothing.
fn on_each_cell(cells: &[(u32, u32)], check: fn(u32, u32)) {
    std::thread::scope(|scope| {
        for &(nodes, history) in cells {
            scope.spawn(move || check(nodes, history));
        }
    });
}

fn opens_cold_with_no_diagnostics(nodes: u32, history: u32) {
    let home = Scratch::new();
    let generated = generate(home.path(), nodes, history);
    let slug = Name::parse(&slug_of(&generated.master)).expect("the root's name is a slug");
    let mut campaign = CachedCampaign::open(&generated.master, &slug, Options::default())
        .expect("a master opens cold");
    let store = campaign.read().expect("a master reads");
    assert!(
        store.diagnostics().is_empty(),
        "{nodes} x {history}: {:?}",
        store.diagnostics()
    );
    assert_eq!(count(store.campaign().nodes().count()), u64::from(nodes));
    let (_, amendments, comments) = expected(nodes, history);
    assert_eq!(count(store.amendments().len()), amendments);
    assert_eq!(count(store.comments().len()), comments);
}

#[test]
fn generated_campaign_opens_cold_with_no_diagnostics() {
    on_each_cell(&[(160, 1), (160, 10)], opens_cold_with_no_diagnostics);
}

fn recount_matches_the_cell(nodes: u32, history: u32) {
    {
        let home = Scratch::new();
        let generated = generate(home.path(), nodes, history);
        let master = &generated.master;
        let (want_nodes, want_amendments, want_comments) = expected(nodes, history);

        let node_files = record_files(master, "nodes");
        let amendment_files = record_files(master, "_amendments");
        let comment_files = record_files(master, "_comments");
        assert_eq!(
            count(node_files.len()),
            want_nodes,
            "{nodes} x {history}: node files"
        );
        assert_eq!(
            count(amendment_files.len()),
            want_amendments,
            "{nodes} x {history}: amendment files"
        );
        assert_eq!(
            count(comment_files.len()),
            want_comments,
            "{nodes} x {history}: comment files"
        );

        // The master holds the three record directories and nothing else: no `.rdm/tmp`, no
        // `.rdm/intent`, no lock left behind by the writer.
        let root_entries: BTreeSet<String> = fs::read_dir(master)
            .expect("the master directory")
            .map(|e| {
                e.expect("an entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert!(
            // BORROW: explicit .as_str() to compare a name with the directory names
            root_entries
                .iter()
                .all(|n| RECORD_DIRS.contains(&n.as_str())),
            "stray entries in the master: {root_entries:?}"
        );

        // The shape per node, not only the totals: every node has exactly `history` amendments
        // and the comments of its cell, and the first amendment of each node is the one that
        // added it (a history written as separate creates, or piled on a few nodes, fails here).
        let mut amended: BTreeMap<String, Vec<(String, Value)>> = BTreeMap::new();
        for path in &amendment_files {
            let amendment = json(path);
            let changes = amendment["changes"].as_array().expect("changes");
            let named: BTreeSet<&str> = changes
                .iter()
                .map(|c| c["node_id"].as_str().expect("a node_id"))
                .collect();
            assert_eq!(named.len(), 1, "{path:?} names more than one node");
            let id = String::from(*named.first().expect("one node"));
            let file = path.file_name().and_then(|n| n.to_str()).expect("a name");
            amended
                .entry(id)
                .or_default()
                .push((String::from(file), amendment));
        }
        let mut commented: BTreeMap<String, u64> = BTreeMap::new();
        for path in &comment_files {
            let node = String::from(json(path)["node_id"].as_str().expect("a node_id"));
            *commented.entry(node).or_default() += 1;
        }
        for path in &node_files {
            let id = path
                .file_stem()
                .and_then(|n| n.to_str())
                .expect("a node file name");
            let mut chain = amended.remove(id).unwrap_or_default();
            assert_eq!(count(chain.len()), u64::from(history), "{id}: amendments");
            chain.sort_by(|a, b| a.0.cmp(&b.0));
            let adds_the_node = |amendment: &Value| {
                amendment["changes"]
                    .as_array()
                    .expect("changes")
                    .iter()
                    .any(|c| c["op"] == "add" && c.get("item_id").is_none())
            };
            let (first, later) = chain.split_first().expect("a chain is not empty");
            assert!(
                adds_the_node(&first.1),
                "{id}: the first amendment adds the node"
            );
            assert!(
                later.iter().all(|(_, a)| !adds_the_node(a)),
                "{id}: a later amendment adds the node again"
            );
            let want = want_comments / want_nodes;
            assert_eq!(commented.remove(id).unwrap_or(0), want, "{id}: comments");
        }
        assert!(
            amended.is_empty(),
            "amendments of no node: {:?}",
            amended.keys()
        );
        assert!(
            commented.is_empty(),
            "comments of no node: {:?}",
            commented.keys()
        );

        assert_eq!(
            generated.summary.get("files"),
            Some(&(want_nodes + want_amendments + want_comments).to_string()),
            "the files the generator reports"
        );
    }
}

#[test]
fn brute_force_recount_matches_the_cell() {
    on_each_cell(&[(160, 1), (160, 10), (1600, 1)], recount_matches_the_cell);
}

#[test]
fn master_hash_is_recomputed_from_the_files() {
    let home = Scratch::new();
    let generated = generate(home.path(), 160, 10);
    let (hash, files) = recomputed_hash(&generated.master);
    assert_eq!(files, 13 * 160);
    assert_eq!(
        generated.summary.get("master_hash"),
        Some(&hash),
        "the generator's master_hash against the one recomputed from the files"
    );
    assert_eq!(generated.summary.get("files"), Some(&files.to_string()));
}

/// The files of a campaign, as `(relative path, bytes)`, by a walk with `std::fs`.
fn files_of(root: &Path) -> Vec<(String, Vec<u8>)> {
    RECORD_DIRS
        .iter()
        .flat_map(|dir| {
            record_files(root, dir).into_iter().map(move |path| {
                let name = path.file_name().and_then(|n| n.to_str()).expect("a name");
                (
                    format!("{dir}/{name}"),
                    fs::read(&path).expect("a record file"),
                )
            })
        })
        .collect()
}

/// `GenFs` only changes what the store is told about the record directories; what the store
/// writes is the same. A campaign built through the mirror and one built on the plain file system
/// (same spec, so same seed) must be the same files with the same bytes and so the same hash.
#[test]
fn a_mirrored_and_a_plain_campaign_are_the_same_bytes() {
    let spec = generator::Spec {
        nodes: 160,
        history: 10,
        seed: SEED,
    };
    let (home, other) = (Scratch::new(), Scratch::new());
    let (mirrored, plain) = (home.path().join("mirrored"), other.path().join("plain"));
    let (mirrored_meta, _) = generator::generate_with(&spec, &mirrored, true).expect("mirrored");
    let (plain_meta, _) = generator::generate_with(&spec, &plain, false).expect("plain");
    assert_eq!(mirrored_meta.master_hash, plain_meta.master_hash);
    assert_eq!(
        files_of(&mirrored),
        files_of(&plain),
        "the files of the two builds"
    );
    let direct = generator::generate(&spec, &home.path().join("direct")).expect("generate");
    assert_eq!(
        direct.master_hash, mirrored_meta.master_hash,
        "generate is the mirrored build"
    );
    assert!(
        direct
            .summary()
            .contains(&format!("master_hash={}", direct.master_hash))
    );
    assert_eq!(direct.slug, generator::SLUG);
}

/// A fresh campaign of 160 nodes: a master that takes a second or two to write.
const fn small(seed: u64) -> generator::Spec {
    generator::Spec {
        nodes: 160,
        history: 1,
        seed,
    }
}

/// Every file and directory under `path`, itself included, with its metadata.
fn walk(path: &Path, out: &mut Vec<(PathBuf, fs::Metadata)>) {
    out.push((path.to_path_buf(), fs::metadata(path).expect("metadata")));
    if path.is_dir() {
        for entry in fs::read_dir(path).expect("a directory").flatten() {
            walk(&entry.path(), out);
        }
    }
}

/// The key of a master is `(nodes, history, seed, generator SHA)`, the master is written in a
/// temporary sibling and appears under its name only whole, it is read-only and old enough for the
/// store's cache, and a second request with the same key writes nothing.
#[test]
fn master_is_keyed_renamed_and_read_only() {
    use generator::{Spec, generator_sha, master_name, master_path};

    // The key: each of its four parts changes the name, and the name is the path of the master.
    let base = small(SEED);
    let sha = generator_sha();
    let others = [
        Spec { nodes: 161, ..base },
        Spec {
            history: 10,
            ..base
        },
        Spec {
            seed: SEED + 1,
            ..base
        },
    ];
    let names: BTreeSet<String> = others
        .iter()
        .map(|spec| master_name(spec, &sha))
        .chain([
            master_name(&base, &sha),
            master_name(&base, "another-generator"),
        ])
        .collect();
    assert_eq!(
        names.len(),
        5,
        "nodes, history, seed and generator SHA each key the master"
    );
    assert!(master_name(&base, &sha).ends_with(&format!("-g{sha}")));
    assert!(master_path(&base).ends_with(master_name(&base, &sha)));
    assert!(master_path(&base).starts_with(generator::bench_home()));
    let refused = generator::generate_master(&Spec { nodes: 0, ..base }).expect_err("no nodes");
    assert_eq!(refused.kind(), std::io::ErrorKind::InvalidInput);

    let home = Scratch::new();
    let masters = home.path().join("masters");
    let name = master_name(&base, &sha);

    // Written in a temporary sibling, renamed whole: watch the masters directory while the
    // generator works. The temporary directory is seen, and the master, the moment it is seen, is
    // already complete and read-only.
    let done = AtomicBool::new(false);
    let (seen_temp, at_first_sight) = std::thread::scope(|scope| {
        let watcher = scope.spawn(|| {
            let (mut temp, mut master) = (false, None);
            loop {
                // `finished` is read before the pass, so a pass that starts after the generator
                // returned still runs: the rename and the return are microseconds apart.
                let finished = done.load(Ordering::SeqCst);
                for entry in fs::read_dir(&masters).into_iter().flatten().flatten() {
                    let seen = entry.file_name().to_string_lossy().into_owned();
                    temp |= seen.starts_with(&format!(".tmp-{name}-"));
                    if seen == name {
                        let files = record_files(&entry.path(), "nodes").len()
                            + record_files(&entry.path(), "_amendments").len();
                        let readonly = entry.metadata().expect("metadata").permissions().readonly();
                        master = Some((files, readonly));
                    }
                }
                if master.is_some() || finished {
                    break;
                }
            }
            (temp, master)
        });
        let generated = generator::generate_master_in(home.path(), &base);
        done.store(true, Ordering::SeqCst);
        let seen = watcher.join().expect("the watcher");
        generated.expect("a master");
        seen
    });
    assert!(seen_temp, "the master was written in a temporary sibling");
    assert_eq!(
        at_first_sight,
        Some((2 * 160, true)),
        "the master appeared whole and read-only"
    );

    let (path, meta) = generator::generate_master_in(home.path(), &base).expect("a master");
    assert_eq!(path, masters.join(&name));

    // Read-only, all of it; no scratch of the writer; no file young enough to be racy.
    let mut all = Vec::new();
    walk(&path, &mut all);
    let writable: Vec<&PathBuf> = all
        .iter()
        .filter(|(_, m)| !m.permissions().readonly())
        .map(|(p, _)| p)
        .collect();
    assert!(writable.is_empty(), "writable: {writable:?}");
    let entries: BTreeSet<String> = fs::read_dir(&path)
        .expect("the master")
        .map(|e| {
            e.expect("an entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    assert!(
        entries.iter().all(|n| RECORD_DIRS.contains(&n.as_str())),
        "{entries:?}"
    );
    let youngest = all
        .iter()
        .filter(|(_, m)| m.is_file())
        .map(|(_, m)| {
            m.modified()
                .expect("an mtime")
                .elapsed()
                .unwrap_or_default()
        })
        .min()
        .expect("files");
    assert!(
        youngest >= std::time::Duration::from_secs(2),
        "a file is only {youngest:?} old"
    );

    // The second request, and the one that follows with the same key, wrote nothing: every size
    // and mtime is the one before, there is no leftover, and the Meta is the one recounted.
    let before = |tree: &Path| {
        let mut all = Vec::new();
        walk(tree, &mut all);
        all.iter()
            .map(|(p, m)| (p.clone(), m.len(), m.modified().expect("an mtime")))
            .collect::<Vec<_>>()
    };
    let (tree, root) = (before(&path), before(&masters));
    let (again, meta_again) = generator::generate_master_in(home.path(), &base).expect("a master");
    assert_eq!(again, path);
    assert_eq!(before(&path), tree, "the master was written to");
    assert_eq!(
        before(&masters),
        root,
        "the masters directory was written to"
    );
    assert_eq!(meta_again.master_hash, meta.master_hash);
    assert_eq!(
        (
            meta_again.nodes,
            meta_again.amendments,
            meta_again.files,
            &meta_again.slug
        ),
        (160, 160, 320, &String::from(generator::SLUG))
    );

    // Another seed is another master, next to the first.
    let (other, _) =
        generator::generate_master_in(home.path(), &small(SEED + 1)).expect("a master");
    assert_ne!(other, path);
    assert!(other.is_dir() && path.is_dir());
}
