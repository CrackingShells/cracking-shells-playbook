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
use rdm_engine::codec::{decode, encode};
use rdm_engine::store::Options;
use rdm_schema::ids::Name;
use rdm_schema::stored::{Amendment, Comment, Node};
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
        let _ = generator::make_writable(self.0.path());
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
    let summary: BTreeMap<String, String> = stdout
        .split_whitespace()
        .filter_map(|token| token.split_once('='))
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect();
    let master = find_master(home, nodes, history);
    // The shipped arm prints where the master is; it must be the one found by its name.
    if let Some(printed) = summary.get("path") {
        assert_eq!(Path::new(printed), master, "the path= the binary printed");
    }
    Generated { summary, master }
}

/// The master directory of the cell under `home`, found by the shape of its name,
/// `n{nodes}-h{history}-s{seed}-g{16 hex}`: a directory not starting with a dot. The sidecar
/// (`<name>.hash`), the lock (`.lock-*`) and the temporaries (`.tmp-*`) beside it are not masters.
fn find_master(home: &Path, nodes: u32, history: u32) -> PathBuf {
    let prefix = format!("n{nodes}-h{history}-s{SEED}-g");
    let masters: Vec<PathBuf> = fs::read_dir(home.join("masters"))
        .expect("generate made the masters directory")
        .map(|entry| entry.expect("a masters entry"))
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            !name.starts_with('.')
                && entry.file_type().is_ok_and(|kind| kind.is_dir())
                && name.strip_prefix(&prefix).is_some_and(|sha| {
                    sha.len() == 16 && sha.chars().all(|c| c.is_ascii_hexdigit())
                })
        })
        .map(|entry| entry.path())
        .collect();
    assert_eq!(masters.len(), 1, "exactly one master, found {masters:?}");
    masters.into_iter().next().expect("one master")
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
        assert_eq!(
            generated.summary.get("master_hash"),
            Some(&recomputed_hash(master).0),
            "{nodes} x {history}: the master_hash the generator reports, against the files"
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

/// What the binary's `generate` leaves in `masters/`: the master and nothing else but its sidecar.
/// The sidecar is the shipped behaviour (the arm that prints `path=` calls `generate_master`); a
/// branch whose arm still writes straight into the master's path leaves the master alone.
#[test]
fn the_binary_leaves_a_master_and_its_sidecar() {
    let home = Scratch::new();
    let generated = generate(home.path(), 160, 1);
    let entries: BTreeSet<String> = fs::read_dir(home.path().join("masters"))
        .expect("masters")
        .map(|e| {
            e.expect("an entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    let name = generated
        .master
        .file_name()
        .expect("a name")
        .to_string_lossy()
        .into_owned();
    let expected: BTreeSet<String> = if generated.summary.contains_key("path") {
        assert!(
            home.path()
                .join("masters")
                .join(format!("{name}.hash"))
                .is_file(),
            "the sidecar next to the master"
        );
        BTreeSet::from([name.clone(), format!("{name}.hash")])
    } else {
        BTreeSet::from([name])
    };
    assert_eq!(
        entries, expected,
        "masters/ holds the master and its sidecar, nothing else"
    );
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
    let mirrored_meta = generator::generate(&spec, &mirrored).expect("mirrored");
    let plain_meta = generator::generate_plain(&spec, &plain).expect("plain");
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
    // The sidecar was in place before the master was: its mtime is not after the rename, which
    // the platform records as a change of the master directory.
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let sidecar_at = fs::metadata(masters.join(format!("{name}.hash")))
            .expect("the sidecar")
            .modified()
            .expect("an mtime");
        let renamed = fs::metadata(&path).expect("the master");
        let renamed_at = std::time::UNIX_EPOCH
            + std::time::Duration::new(
                u64::try_from(renamed.ctime()).expect("a ctime"),
                u32::try_from(renamed.ctime_nsec()).expect("nanoseconds"),
            );
        assert!(
            sidecar_at <= renamed_at,
            "the sidecar was written after the master was renamed"
        );
    }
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
    // The sidecar is a sibling of the master, never inside it, and holds the hash and the counts.
    let sidecar = fs::read_to_string(masters.join(format!("{name}.hash"))).expect("the sidecar");
    assert_eq!(
        sidecar,
        format!(
            "master_hash={}\nnodes=160\namendments=160\ncomments=0\n",
            meta.master_hash
        )
    );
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

/// The path of the sidecar and of the master of `spec` under `home`.
fn master_and_sidecar(home: &Path, spec: &generator::Spec) -> (PathBuf, PathBuf) {
    let name = generator::master_name(spec, &generator::generator_sha());
    let masters = home.join("masters");
    (masters.join(&name), masters.join(format!("{name}.hash")))
}

/// A key has one generator at a time: callers that arrive together, even from one process (so
/// that the pid cannot tell them apart), generate once, all get the same path and the same `Meta`
/// but for the time, and nobody sees a master that is not whole.
#[test]
fn callers_of_one_key_generate_once() {
    use std::sync::Barrier;
    let home = Scratch::new();
    let spec = small(SEED);
    let (master, sidecar) = master_and_sidecar(home.path(), &spec);
    let callers = 4;
    let barrier = Barrier::new(callers + 1);
    let done = AtomicBool::new(false);
    let (results, sightings) = std::thread::scope(|scope| {
        let watcher = scope.spawn(|| {
            let mut sightings = Vec::new();
            loop {
                let finished = done.load(Ordering::SeqCst);
                if master.is_dir() {
                    let files = record_files(&master, "nodes").len()
                        + record_files(&master, "_amendments").len();
                    let readonly = fs::metadata(&master)
                        .expect("metadata")
                        .permissions()
                        .readonly();
                    sightings.push((files, readonly, sidecar.is_file()));
                }
                if finished {
                    break;
                }
            }
            sightings
        });
        let workers: Vec<_> = (0..callers)
            .map(|_| {
                scope.spawn(|| {
                    barrier.wait();
                    generator::generate_master_in(home.path(), &spec)
                })
            })
            .collect();
        barrier.wait();
        // The watcher is told to stop whether or not the callers succeeded.
        let joined: Vec<_> = workers.into_iter().map(|w| w.join()).collect();
        done.store(true, Ordering::SeqCst);
        let sightings = watcher.join().expect("the watcher");
        let results: Vec<_> = joined
            .into_iter()
            .map(|j| j.expect("a caller").expect("a master"))
            .collect();
        (results, sightings)
    });
    let generated = generator::GENERATED
        .lock()
        .expect("the log")
        .iter()
        .filter(|path| **path == master)
        .count();
    assert_eq!(generated, 1, "exactly one caller generates the key");
    let (first_path, first) = &results[0];
    for (path, meta) in &results {
        assert_eq!(path, first_path);
        assert_eq!(
            generator::Meta {
                elapsed_ns: 0,
                ..meta.clone()
            },
            generator::Meta {
                elapsed_ns: 0,
                ..first.clone()
            },
            "every caller gets the same Meta but for the time"
        );
    }
    assert!(
        sightings.iter().all(|s| *s == (2 * 160, true, true)),
        "a master seen before it was whole, writable or without its sidecar: {sightings:?}"
    );
    let entries: BTreeSet<String> = fs::read_dir(home.path().join("masters"))
        .expect("masters")
        .map(|e| {
            e.expect("an entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    assert_eq!(
        entries.len(),
        2,
        "only the master and its sidecar: {entries:?}"
    );
}

/// A lock that is alive is waited for, with an error that names it when the wait is over; a lock
/// that has not been renewed for a long time belongs to a dead generator and is taken over.
#[test]
fn a_live_lock_is_waited_for_and_a_dead_one_taken_over() {
    use std::time::{Duration, SystemTime};
    let home = Scratch::new();
    let spec = small(SEED);
    let (master, _) = master_and_sidecar(home.path(), &spec);
    let name = generator::master_name(&spec, &generator::generator_sha());
    let masters = home.path().join("masters");
    fs::create_dir_all(&masters).expect("masters");
    let lock = masters.join(format!(".lock-{name}"));
    fs::write(&lock, "4242").expect("a lock");

    let started = std::time::Instant::now();
    let refused = generator::generate_master_within(home.path(), &spec, Duration::from_millis(600))
        .expect_err("a live lock");
    assert_eq!(refused.kind(), std::io::ErrorKind::TimedOut);
    let said = refused.to_string();
    assert!(
        said.contains("4242") && said.contains(&*lock.to_string_lossy()),
        "{said}"
    );
    assert!(started.elapsed() >= Duration::from_millis(600));
    assert!(!master.exists(), "nothing was generated behind a live lock");
    assert!(lock.exists(), "a live lock is not the waiter's to remove");

    let hour_ago = SystemTime::now() - Duration::from_secs(3600);
    fs::File::options()
        .write(true)
        .open(&lock)
        .and_then(|f| f.set_modified(hour_ago))
        .expect("an old mtime");
    let (path, _) = generator::generate_master_within(home.path(), &spec, Duration::from_secs(30))
        .expect("the dead lock is taken over");
    assert_eq!(path, master);
    assert!(
        !lock.exists(),
        "the lock is released when the master is published"
    );
}

/// A temporary left by a generator that was killed after `make_read_only`, with the temporary of
/// its sidecar, does not stop the next caller; `make_writable` is what undoes `make_read_only`.
#[test]
fn a_read_only_leftover_is_removed_before_a_master_is_built() {
    let home = Scratch::new();
    let spec = small(SEED);
    let (master, _) = master_and_sidecar(home.path(), &spec);
    let name = generator::master_name(&spec, &generator::generator_sha());
    let masters = home.path().join("masters");
    let temp = masters.join(format!(".tmp-{name}-4242"));
    let temp_sidecar = masters.join(format!(".tmp-{name}-4242.hash"));
    generator::generate(&spec, &temp).expect("a campaign");
    generator::make_read_only(&temp).expect("read-only");
    fs::write(&temp_sidecar, "half").expect("a sidecar temporary");
    // The leftover is read-only, every file and directory of it. What read-only does to a deletion
    // depends on the system: on Unix a tree without write bits cannot be deleted, which is the
    // failure `make_writable` is for; on Windows the standard library's `remove_dir_all` clears the
    // read-only attribute by itself, so it would delete the leftover here, and the generator below
    // would have nothing to remove.
    let mut tree = Vec::new();
    walk(&temp, &mut tree);
    assert!(
        tree.len() > 1 && tree.iter().all(|(_, m)| m.permissions().readonly()),
        "the leftover is read-only throughout"
    );
    #[cfg(unix)]
    assert!(
        fs::remove_dir_all(&temp).is_err(),
        "a read-only tree cannot be deleted"
    );
    assert!(temp.is_dir(), "the leftover is still there");

    // The temporary of another key is not this key's to remove.
    let other = masters.join(format!(
        ".tmp-{}-4242",
        generator::master_name(&small(SEED + 1), "x")
    ));
    fs::create_dir_all(&other).expect("another key's temporary");

    generator::generate_master_in(home.path(), &spec).expect("the leftover does not stop it");
    assert!(other.is_dir(), "another key's temporary was removed");
    assert!(master.is_dir() && !temp.exists() && !temp_sidecar.exists());

    // make_writable on a tree that is not there is not an error, and on one that is, it frees it.
    generator::make_writable(&masters.join("absent")).expect("absent");
    generator::make_writable(&master).expect("writable");
    let mut all = Vec::new();
    walk(&master, &mut all);
    assert!(all.iter().all(|(_, m)| !m.permissions().readonly()));
}

/// A reuse trusts the files only as far as the sidecar written at publication vouches for them:
/// one changed byte, a missing sidecar, and a leftover next to a valid master are each dealt with,
/// and none of them regenerates over the master.
#[test]
fn a_master_is_checked_against_its_sidecar_on_reuse() {
    let home = Scratch::new();
    let spec = small(SEED);
    let (master, sidecar) = master_and_sidecar(home.path(), &spec);
    let (_, meta) = generator::generate_master_in(home.path(), &spec).expect("a master");

    // One byte changed in place, the counts the same: refused, naming both hashes.
    let node = record_files(&master, "nodes").remove(0);
    let original = fs::read(&node).expect("a node");
    let mut flipped = original.clone();
    let at = flipped.len() / 2;
    flipped[at] ^= 0x01;
    generator::make_writable(&master).expect("writable");
    fs::write(&node, &flipped).expect("a changed byte");
    let refused = generator::generate_master_in(home.path(), &spec).expect_err("a changed byte");
    assert_eq!(refused.kind(), std::io::ErrorKind::InvalidData);
    let said = refused.to_string();
    assert!(
        said.contains(&meta.master_hash),
        "the sidecar's hash: {said}"
    );
    assert!(said.contains("changed after it was published"), "{said}");
    assert_eq!(
        fs::read(&node).expect("a node"),
        flipped,
        "never regenerated over it"
    );
    let (found, _) = recomputed_hash(&master);
    assert_ne!(found, meta.master_hash, "the recomputation sees the byte");
    fs::write(&node, &original).expect("restored");

    // No sidecar next to a present master: an error that names the sidecar.
    let text = fs::read(&sidecar).expect("the sidecar");
    fs::remove_file(&sidecar).expect("removed");
    let refused = generator::generate_master_in(home.path(), &spec).expect_err("no sidecar");
    assert_eq!(refused.kind(), std::io::ErrorKind::InvalidData);
    let said = refused.to_string();
    assert!(
        said.contains("no readable sidecar") && said.contains(&*sidecar.to_string_lossy()),
        "{said}"
    );
    assert!(
        master.is_dir() && !sidecar.exists(),
        "nothing was regenerated"
    );
    fs::write(&sidecar, &text).expect("restored");

    // A leftover next to a valid master: removed by the reuse, which still answers.
    let name = generator::master_name(&spec, &generator::generator_sha());
    let masters = home.path().join("masters");
    let temp = masters.join(format!(".tmp-{name}-4242"));
    generator::generate(&small(SEED + 1), &temp).expect("a campaign");
    generator::make_read_only(&temp).expect("read-only");
    let (again, meta_again) = generator::generate_master_in(home.path(), &spec).expect("a reuse");
    assert_eq!((again, meta_again.master_hash), (master, meta.master_hash));
    assert!(!temp.exists(), "the leftover was removed on the reuse path");
}

// ---------------------------------------------------------------------------------------------
// Sharded generation: a master written as 40 shards and merged by rename (`bench_generator_shards`)

/// The spec the shard tests write by hand: aged, large enough for 40 shards of a few nodes.
const SHARD_SPEC: generator::Spec = generator::Spec {
    nodes: 500,
    history: 10,
    seed: SEED,
};

/// A master written as shards says so in its op ids (`gen-<kind>-s<k>-<n>`), which no single
/// campaign has: a generator that quietly writes one campaign fails this.
fn assert_written_as_shards(master: &Path) {
    let amendments = record_files(master, "_amendments");
    let sharded: BTreeSet<usize> = amendments
        .iter()
        .filter_map(|path| {
            let text = fs::read_to_string(path).expect("an amendment");
            let at = text.find("-s")?;
            text.get(at + 2..)?
                .split('-')
                .next()?
                .parse::<usize>()
                .ok()
                .filter(|_| text.contains("gen-"))
        })
        .collect();
    assert_eq!(
        sharded,
        (0..40).collect::<BTreeSet<usize>>(),
        "every one of the 40 shards left its op ids in the master"
    );
}

#[test]
fn sharded_master_opens_cold_with_no_diagnostics() {
    opens_cold_with_no_diagnostics(1600, 10);
    let home = Scratch::new();
    assert_written_as_shards(&generate(home.path(), 1600, 10).master);
}

#[test]
fn sharded_master_matches_brute_force_recount() {
    recount_matches_the_cell(1600, 10);
}

/// Writes shards `which` of `SHARD_SPEC` under `root`; returns each one's directory and spine.
fn write_shards(root: &Path, which: &[usize]) -> Vec<(PathBuf, BTreeSet<String>)> {
    std::thread::scope(|scope| {
        let handles: Vec<_> = which
            .iter()
            .map(|&shard| {
                let dir = root.join(format!("s{shard:02}"));
                scope.spawn(move || {
                    let spine = generator::write_shard(&SHARD_SPEC, shard, &dir)
                        .expect("a shard is written");
                    (dir, spine)
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().expect("a shard thread"))
            .collect()
    })
}

#[test]
fn spine_is_byte_identical_in_every_shard() {
    let root = Scratch::new();
    let shards = write_shards(root.path(), &[0, 1, 7, 39]);
    let (first_dir, first_spine) = shards.first().expect("a shard");
    // The root and its 20 children, each with 10 amendments, 2 comments and its own file.
    assert_eq!(first_spine.len(), 21 * 13, "the spine of the 500 x 10 cell");
    for (dir, spine) in &shards {
        assert_eq!(spine, first_spine, "{} has another spine", dir.display());
        for name in first_spine {
            assert_eq!(
                fs::read(dir.join(name)).expect("a spine file"),
                fs::read(first_dir.join(name)).expect("the first shard's spine file"),
                "{name} differs between {} and {}",
                dir.display(),
                first_dir.display()
            );
        }
    }
    // Beyond the spine the shards share no name: they are unions waiting to happen.
    let mut own: BTreeSet<String> = BTreeSet::new();
    for (dir, spine) in &shards {
        let mut names = BTreeSet::new();
        for record_dir in RECORD_DIRS {
            for path in record_files(dir, record_dir) {
                let name = path.file_name().and_then(|n| n.to_str()).expect("a name");
                names.insert(format!("{record_dir}/{name}"));
            }
        }
        for name in names.difference(spine) {
            assert!(own.insert(name.clone()), "{name} is in two shards");
        }
    }
    assert!(!own.is_empty(), "the shards wrote subtrees of their own");
}

#[test]
fn union_refuses_a_differing_collision() {
    let root = Scratch::new();
    let shards = write_shards(root.path(), &[0, 1]);

    // A spine file whose bytes differ between shards: refused, naming the file.
    let spine_file = shards
        .first()
        .and_then(|(_, spine)| spine.iter().find(|n| n.starts_with("_amendments/")))
        .expect("a spine amendment")
        .clone();
    let victim = shards.get(1).expect("a second shard").0.join(&spine_file);
    let mut bytes = fs::read(&victim).expect("a spine file");
    bytes.push(b' ');
    fs::write(&victim, bytes).expect("tampered");
    let dest = root.path().join("union-a");
    let err = generator::union_shards(&dest, &shards).expect_err("a differing spine file");
    assert!(
        err.to_string().contains(&spine_file) && err.to_string().contains("differs"),
        "the error names the file: {err}"
    );
}

#[test]
fn union_refuses_a_name_that_is_not_a_spine_file_twice() {
    let root = Scratch::new();
    let shards = write_shards(root.path(), &[0, 1]);
    let (first, spine) = shards.first().expect("a shard");
    let own = record_files(first, "nodes")
        .into_iter()
        .find(|p| {
            let name = p.file_name().and_then(|n| n.to_str()).expect("a name");
            !spine.contains(&format!("nodes/{name}"))
        })
        .expect("a node of the shard's own");
    let name = own.file_name().expect("a name");
    fs::copy(
        &own,
        shards
            .get(1)
            .expect("a second shard")
            .0
            .join("nodes")
            .join(name),
    )
    .expect("planted");
    let err = generator::union_shards(&root.path().join("union-b"), &shards)
        .expect_err("a name in two shards");
    assert!(
        err.to_string().contains("not a spine file"),
        "the error says why: {err}"
    );
}

#[test]
fn union_of_untouched_shards_holds_every_file_once() {
    let root = Scratch::new();
    let shards = write_shards(root.path(), &[0, 1, 2]);
    let dest = root.path().join("union-c");
    generator::union_shards(&dest, &shards).expect("the union");
    let mut total = 0;
    for dir in RECORD_DIRS {
        total += record_files(&dest, dir).len();
    }
    // One spine, and the own files of three shards: the two parts of level-1 subtree 0 and the
    // first part of subtree 1. A subtree of 24 nodes is 5 under level-2 node 1 and 19 level-2
    // nodes alone; the cut that balances is after the first 8 level-2 nodes (5 + 7 = 12 and 12).
    let own: usize = (21 * 13) + [12, 12, 12].iter().sum::<usize>() * 13;
    assert_eq!(total, own, "the union of three shards");
}

/// The shape of a campaign as a multiset of `(depth, depth-first position of the parent, number
/// of children)`, one per node: the ids, names and text do not enter, siblings are in order key
/// order. Read with `std::fs` and `serde_json` only.
fn shape(master: &Path) -> Vec<(usize, Option<usize>, usize)> {
    let mut nodes: BTreeMap<String, (Option<String>, String)> = BTreeMap::new();
    for path in record_files(master, "nodes") {
        let node = json(&path);
        nodes.insert(
            String::from(node["id"].as_str().expect("an id")),
            (
                node["parent_id"].as_str().map(String::from),
                String::from(node["order"].as_str().unwrap_or("")),
            ),
        );
    }
    let mut children: BTreeMap<Option<String>, Vec<(String, String)>> = BTreeMap::new();
    for (id, (parent, order)) in &nodes {
        children
            .entry(parent.clone())
            .or_default()
            .push((order.clone(), id.clone()));
    }
    for siblings in children.values_mut() {
        siblings.sort();
    }
    let mut shape = Vec::new();
    let mut position = 0usize;
    // (id, depth, parent position), depth-first: a stack of siblings reversed.
    let mut stack: Vec<(String, usize, Option<usize>)> = children
        .get(&None)
        .expect("a root")
        .iter()
        .rev()
        .map(|(_, id)| (id.clone(), 0, None))
        .collect();
    while let Some((id, depth, parent)) = stack.pop() {
        let kids = children.get(&Some(id.clone())).cloned().unwrap_or_default();
        shape.push((depth, parent, kids.len()));
        let mine = position;
        position += 1;
        for (_, kid) in kids.into_iter().rev() {
            stack.push((kid, depth + 1, Some(mine)));
        }
    }
    shape.sort();
    shape
}

/// The order key of every node with its depth, sorted: what a node's position among its siblings
/// is written as.
fn order_keys(master: &Path) -> Vec<(usize, String)> {
    let mut nodes: BTreeMap<String, (Option<String>, String)> = BTreeMap::new();
    for path in record_files(master, "nodes") {
        let node = json(&path);
        nodes.insert(
            String::from(node["id"].as_str().expect("an id")),
            (
                node["parent_id"].as_str().map(String::from),
                String::from(node["order"].as_str().unwrap_or("")),
            ),
        );
    }
    let mut keys: Vec<(usize, String)> = nodes
        .values()
        .map(|(parent, order)| {
            let mut depth = 0;
            let mut up = parent.clone();
            while let Some(id) = up {
                depth += 1;
                up = nodes.get(&id).and_then(|(p, _)| p.clone());
            }
            (depth, order.clone())
        })
        .collect();
    keys.sort();
    keys
}

#[test]
fn topology_is_independent_of_sharding() {
    let root = Scratch::new();
    let sharded = root.path().join("sharded");
    let whole = root.path().join("whole");
    generator::generate_with(&SHARD_SPEC, &sharded, Some(true)).expect("sharded");
    generator::generate_with(&SHARD_SPEC, &whole, Some(false)).expect("unsharded");
    let (a, b) = (shape(&sharded), shape(&whole));
    assert_eq!(
        count(a.len()),
        u64::from(SHARD_SPEC.nodes),
        "every node is in the shape"
    );
    assert_eq!(a, b, "the same shape, sharded and not");
    assert_eq!(
        order_keys(&sharded),
        order_keys(&whole),
        "the same order keys, sharded and not (the placeholders of the second parts)"
    );
    // The shape is the balanced fill, not the breadth-first one: the 20 level-1 nodes each carry
    // a subtree of 23 or 24 nodes below them, where a breadth-first fill gives one of them 80.
    let widest = a
        .iter()
        .filter(|(depth, _, _)| *depth == 1)
        .map(|(_, _, kids)| *kids)
        .max();
    assert_eq!(
        widest,
        Some(20),
        "a level-1 node has a full level of children"
    );
}

#[test]
fn a_cold_open_with_a_diagnostic_is_an_error() {
    let root = Scratch::new();
    let dest = root.path().join("c");
    let spec = generator::Spec {
        nodes: 5,
        history: 10,
        seed: SEED,
    };
    generator::generate_with(&spec, &dest, Some(false)).expect("a campaign");
    generator::open_cold(&dest).expect("a clean campaign opens clean");
    // A node whose parent the campaign does not have: the store opens it and says so.
    let leaf = record_files(&dest, "nodes")
        .into_iter()
        .find(|path| json(path).get("parent_id").is_some_and(|p| !p.is_null()))
        .expect("a node with a parent");
    let mut orphan = json(&leaf);
    orphan["parent_id"] = Value::from("n_zzzzzzzz");
    fs::write(&leaf, serde_json::to_vec(&orphan).expect("encoded")).expect("spoiled");
    let err = generator::open_cold(&dest).expect_err("a diagnostic must fail the cold open");
    assert!(
        err.to_string().contains("diagnostics"),
        "the failure is the diagnostics, not an unreadable file: {err}"
    );
}

/// Every record of a sharded master is the store's own bytes: read with the store's codec and
/// written back by it, it is the same file. A record a shard wrote by hand, in any other layout,
/// fails here.
#[test]
fn every_record_of_a_sharded_master_is_in_the_stores_own_encoding() {
    let root = Scratch::new();
    let dest = root.path().join("c");
    generator::generate_with(&SHARD_SPEC, &dest, Some(true)).expect("sharded");
    let mut checked = 0;
    for dir in RECORD_DIRS {
        for path in record_files(&dest, dir) {
            let bytes = fs::read(&path).expect("a record");
            let file = format!(
                "{dir}/{}",
                path.file_name().and_then(|n| n.to_str()).expect("a name")
            );
            let again = match dir {
                "nodes" => encode(&decode::<Node>(&file, &bytes).expect("a node").value),
                "_amendments" => encode(
                    &decode::<Amendment>(&file, &bytes)
                        .expect("an amendment")
                        .value,
                ),
                _ => encode(&decode::<Comment>(&file, &bytes).expect("a comment").value),
            };
            assert_eq!(
                again.as_bytes(),
                bytes.as_slice(),
                "{file} is not the store's encoding"
            );
            checked += 1;
        }
    }
    assert_eq!(checked, 13 * 500);
}

/// A campaign small enough to write in a moment as 40 shards, with every kind of record.
#[cfg(unix)]
const FEW: generator::Spec = generator::Spec {
    nodes: 45,
    history: 10,
    seed: SEED,
};

/// A shard that cannot be written fails the whole generation, with the shard's own error, and the
/// `<dest>.shards` sibling is gone afterwards.
#[cfg(unix)]
#[test]
fn a_failing_shard_fails_the_generation_and_removes_its_shard_directory() {
    use std::os::unix::fs::PermissionsExt;
    let root = Scratch::new();
    let dest = root.path().join("c");
    let siblings = root.path().join("c.shards");
    // An empty directory nobody may write into: the pool starts, every shard fails to be created.
    fs::create_dir(&siblings).expect("the shard directory");
    fs::set_permissions(&siblings, fs::Permissions::from_mode(0o555)).expect("read-only");
    let err = generator::generate_sharded_by(&FEW, &dest, 3).expect_err("no shard can be written");
    assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied, "{err}");
    assert!(!siblings.exists(), "the shard directories are removed");
    assert!(
        !dest.join("nodes").is_dir() || record_files(&dest, "nodes").is_empty(),
        "nothing was merged into the destination"
    );
}

/// A generator killed during a sharded build leaves `.tmp-<name>-<pid>.shards` next to its
/// temporary master; the next generation of the key removes it, read-only files included.
#[test]
fn a_killed_sharded_run_leaves_a_sibling_that_the_next_generation_removes() {
    let home = Scratch::new();
    let spec = small(SEED);
    let name = generator::master_name(&spec, &generator::generator_sha());
    let masters = home.path().join("masters");
    let killed = masters.join(format!(".tmp-{name}-4242.shards"));
    let other_key = masters.join(".tmp-n1-h1-s1-gabc-4242.shards");
    generator::generate(&small(SEED + 1), &killed).expect("a campaign");
    generator::generate(&small(SEED + 2), &other_key).expect("a campaign of another key");
    generator::make_read_only(&killed).expect("read-only");
    let (master, _) = generator::generate_master_in(home.path(), &spec).expect("a master");
    assert!(master.is_dir());
    assert!(
        !killed.exists(),
        "the killed run's shard directory is removed"
    );
    assert!(other_key.exists(), "another key's leftover is not touched");
}
