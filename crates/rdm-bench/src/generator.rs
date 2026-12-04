//! Campaign generation: a campaign written through the store's own create, replace and comment
//! calls, so that its files have the shape a real producer's have. Owner: `bench_generator`.
//!
//! One call writes one record, on one long-lived handle at `Durability::Process`, and the campaign
//! is written node by node: a `create` (which writes the node's first amendment), then, for an aged
//! campaign, nine noted `replace` calls (each one amendment, each checked against the revision the
//! previous call returned) and two `comment` calls. The names, ids and text come from a seeded
//! generator and the store's clock is a counter, so the same spec gives the same bytes on every
//! host and the master's hash can be compared across hosts.
//!
//! Every call costs a revalidation of all the files and a re-derivation of all the nodes, so the
//! whole pass is quadratic in the size of the campaign. `GenFs` answers the store's `list_dir` and
//! `stat` of the three record directories from a mirror of what the store itself wrote, and reports
//! mtimes an hour old so that no file counts as racy. It forwards every write byte for byte and
//! never writes anything itself; the test `a_mirrored_and_a_plain_campaign_are_the_same_bytes`
//! (`tests/generator.rs`) holds it to that.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rdm_engine::cache::CachedCampaign;
use rdm_engine::codec::decode;
use rdm_engine::fs::{Durability, FileStat, Fs, RealFs};
use rdm_engine::ids::{IdRng, mint_id};
use rdm_engine::store::Options;
use rdm_schema::error::StoreError;
use rdm_schema::ids::{CriterionId, Name, NodeId, OpId, OrderKey, Rev, StepId};
use rdm_schema::ops::{CommentOp, CreateOp, EditNote, Header, ReplaceOp, Request};
use rdm_schema::stored::{
    Actor, ActorKind, Check, Commit, Criterion, Directory, DirectoryKind, Expected, Extra, Leaf,
    LeafKind, Node, Progress, Reference, Status, Step,
};
use rdm_schema::{FORMAT_VERSION, version_string};

/// The name of the campaign's root node, which `CachedCampaign::open` is given as the slug.
pub(crate) const SLUG: &str = "camp";

/// Children per directory. A parent is always created before its children and no directory comes
/// near the order-key length that makes the store rebalance its siblings.
const FANOUT: usize = 20;

/// The three directories of records, in the bytewise order of their names.
const RECORD_DIRS: [&str; 3] = ["_amendments", "_comments", "nodes"];

/// The clock of the store starts here, 2026-12-04T00:00:00Z, and moves one second per reading, so
/// the records carry distinct timestamps.
const CLOCK_START_SECS: u64 = 1_796_342_400;

/// How old `GenFs` says every file is.
const MIRROR_AGE: Duration = Duration::from_secs(3600);

/// A master is published only when its newest file is this old: the store's cache reads again every
/// file younger than its racily-clean window (2 s, `RACY_WINDOW` in `rdm-engine`'s `cache.rs`), so
/// a cell that copied a younger master would measure that, not its path.
const SETTLE: Duration = Duration::from_secs(3);

/// The replace rounds after which a comment is written, in an aged campaign.
const COMMENT_ROUNDS: [u32; 2] = [3, 7];

/// What a master campaign is made of. `history` is the multiplier of the history ladder:
/// 1 is fresh (one amendment per node, no comments), 10 is aged (ten amendments and two comments
/// per node).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Spec {
    /// Number of nodes.
    pub nodes: u32,
    /// The history multiplier, 1 or 10.
    pub history: u32,
    /// Seed of the ids (node ids and the ULIDs the store mints), the node names and the text of
    /// goals, criteria and comments. Nothing else follows it: the shape is the same 20-ary tree in
    /// creation order for every seed, the order keys are assigned by the store from that order, and
    /// the clock is a counter. The same spec gives the same bytes; another seed gives other ids,
    /// names and text on the same shape.
    pub seed: u64,
}

/// What `generate` recounted of the campaign it wrote.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Meta {
    /// The spec that was generated.
    pub spec: Spec,
    /// Nodes written.
    pub nodes: u64,
    /// Amendment files written.
    pub amendments: u64,
    /// Comment files written.
    pub comments: u64,
    /// Files of the campaign in all: the x of the slope of SQ1 and SQ2.
    pub files: u64,
    /// Hex digest over the sorted relative paths and file bytes: the algorithm of record of `Fnv1a`.
    pub master_hash: String,
    /// Hex digest of the generator's own source, the last part of the master's key.
    pub generator_sha: String,
    /// The name of the campaign's root node, which a cell parses before opening the campaign.
    pub slug: String,
    /// Time `generate` took, in ns.
    pub elapsed_ns: u64,
}

impl Meta {
    /// One `key=value` line, for the `generate` subcommand.
    #[must_use]
    pub fn summary(&self) -> String {
        format!(
            "nodes={} history={} seed={} amendments={} comments={} files={} master_hash={} generator_sha={} slug={} elapsed_ns={}",
            self.nodes,
            self.spec.history,
            self.spec.seed,
            self.amendments,
            self.comments,
            self.files,
            self.master_hash,
            self.generator_sha,
            self.slug,
            self.elapsed_ns
        )
    }
}

// ---------------------------------------------------------------------------------------------
// The one hash

/// FNV-1a, 64 bits: the one hash of the generator, specified here because the standard library's
/// hasher is not specified across Rust releases and a hash recorded on three operating systems
/// must be the same for the same bytes.
///
/// The algorithm of record: start from `0xcbf29ce484222325`; for each byte, xor it into the state,
/// then multiply the state by `0x100000001b3` (wrapping). The result is 16 lowercase hexadecimal
/// digits. `master_hash` feeds, for each record file in ascending bytewise order of its relative
/// path (`/` separators, directories `_amendments`, `_comments`, `nodes`): the path, one zero byte,
/// the length of the file as 8 bytes little-endian, the bytes. `generator_sha` feeds the bytes of
/// this source file. Any other part of the study that needs to hash bytes uses this type, so that
/// there is one algorithm of record: `Fnv1a::new()`, `write` each piece, then `finish` for the
/// 64-bit value or `hex` for its 16 digits.
pub(crate) struct Fnv1a(u64);

impl Fnv1a {
    /// The state before any byte.
    pub(crate) const fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    /// Feeds `bytes`.
    pub(crate) fn write(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 ^= u64::from(*byte);
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }

    /// The 64-bit value of what was fed so far.
    pub(crate) const fn finish(&self) -> u64 {
        self.0
    }

    /// The value as 16 lowercase hexadecimal digits.
    pub(crate) fn hex(&self) -> String {
        format!("{:016x}", self.finish())
    }
}

/// Hex digest of the generator's own source, the last part of the key of a master: any edit of the
/// generator, even a comment, gives masters of their own. The carriage returns of the source are
/// left out, so that a checkout with Windows line endings gives the SHA of one with Unix ones.
#[must_use]
pub fn generator_sha() -> String {
    source_sha(include_str!("generator.rs"))
}

/// The digest of a source text without its carriage returns.
fn source_sha(source: &str) -> String {
    let mut hash = Fnv1a::new();
    // BORROW: explicit .as_bytes() to hash the text
    for line in source.as_bytes().split(|b| *b == b'\r') {
        hash.write(line);
    }
    hash.hex()
}

/// What a walk of the record directories found.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Tree {
    nodes: u64,
    amendments: u64,
    comments: u64,
    hash: String,
}

impl Tree {
    const fn files(&self) -> u64 {
        self.nodes + self.amendments + self.comments
    }
}

fn invalid_data(message: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

/// The names of the files of one record directory, sorted bytewise. A directory that does not
/// exist holds nothing (a fresh campaign has no comments); a name that is not UTF-8, or a
/// directory inside it, is an error.
fn record_names(dir: &Path) -> io::Result<Vec<String>> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            return Err(invalid_data(format!(
                "{} is not a file",
                entry.path().display()
            )));
        }
        let name = entry
            .file_name()
            .into_string()
            .map_err(|n| invalid_data(format!("{n:?} is not UTF-8")))?;
        names.push(name);
    }
    names.sort();
    Ok(names)
}

/// Counts and hashes the record files of the campaign at `root` with `std::fs`, one read of each
/// file, in the order of the algorithm of [`Fnv1a`]. It trusts nothing the generator held.
fn hash_tree(root: &Path) -> io::Result<Tree> {
    let mut hash = Fnv1a::new();
    let mut counts = [0u64; 3];
    for (dir, count) in RECORD_DIRS.iter().zip(counts.iter_mut()) {
        let names = record_names(&root.join(dir))?;
        *count = u64::try_from(names.len()).map_err(io::Error::other)?;
        for name in names {
            let bytes = std::fs::read(root.join(dir).join(&name))?;
            // BORROW: explicit .as_bytes() to hash the relative path
            hash.write(format!("{dir}/{name}").as_bytes());
            hash.write(&[0]);
            let len = u64::try_from(bytes.len()).map_err(io::Error::other)?;
            hash.write(&len.to_le_bytes());
            hash.write(&bytes);
        }
    }
    let [amendments, comments, nodes] = counts;
    Ok(Tree {
        nodes,
        amendments,
        comments,
        hash: hash.hex(),
    })
}

// ---------------------------------------------------------------------------------------------
// The file system the generator hands the store

type Mirror = BTreeMap<PathBuf, BTreeMap<String, FileStat>>;

/// An `Fs` that forwards every call to the real file system and answers `list_dir` and `stat` of
/// the three record directories of one campaign from a mirror.
///
/// The mirror is read once from the disk the first time a directory is listed, and is kept in step
/// by the wrapper's own `hard_link`, `rename` and `remove_file`: the only calls through which the
/// store changes those directories. The generator owns the directory exclusively (a temporary
/// sibling, the writer lock held), so nothing else changes it, and the store would otherwise list
/// and `stat` every file again on every call. The `mtime` it reports is an hour old, so no entry
/// is racy and none is read again.
///
/// It only changes what the store is *told*. Every write, rename and unlink reaches the disk
/// unchanged, and nothing it reports is ever written; the master's hash, the recount and a cold
/// open on the plain file system read the files, never the mirror.
struct GenFs {
    inner: RealFs,
    root: PathBuf,
    dirs: Mutex<Mirror>,
}

impl GenFs {
    fn new(root: &Path) -> Self {
        Self {
            inner: RealFs,
            root: root.to_path_buf(),
            dirs: Mutex::new(BTreeMap::new()),
        }
    }

    fn held(&self) -> MutexGuard<'_, Mirror> {
        self.dirs.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn is_record_dir(&self, path: &Path) -> bool {
        path.parent() == Some(self.root.as_path())
            && path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| RECORD_DIRS.contains(&n))
    }

    /// The record directory and the file name, when `path` is a file of a record directory.
    fn entry<'a>(&self, path: &'a Path) -> Option<(&'a Path, &'a str)> {
        let dir = path.parent().filter(|d| self.is_record_dir(d))?;
        Some((dir, path.file_name()?.to_str()?))
    }

    /// Records the file now at `path`, if its directory is mirrored.
    fn learn(&self, path: &Path) {
        let Some((dir, name)) = self.entry(path) else {
            return;
        };
        let mut dirs = self.held();
        if let Some(files) = dirs.get_mut(dir)
            && let Ok(stat) = self.inner.stat(path)
        {
            files.insert(String::from(name), stat);
        }
    }

    /// Drops the file that was at `path`, if its directory is mirrored.
    fn forget(&self, path: &Path) {
        let Some((dir, name)) = self.entry(path) else {
            return;
        };
        if let Some(files) = self.held().get_mut(dir) {
            files.remove(name);
        }
    }
}

/// A stat as the mirror tells it: the file is old.
fn aged(stat: FileStat) -> FileStat {
    FileStat {
        mtime: stat.mtime.checked_sub(MIRROR_AGE).unwrap_or(UNIX_EPOCH),
        ..stat
    }
}

impl Fs for GenFs {
    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        self.inner.create_dir_all(path)
    }

    fn write_new(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        self.inner.write_new(path, bytes)
    }

    fn sync_file(&self, path: &Path, tier: Durability) -> io::Result<()> {
        self.inner.sync_file(path, tier)
    }

    fn sync_dir(&self, path: &Path, tier: Durability) -> io::Result<()> {
        self.inner.sync_dir(path, tier)
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.inner.rename(from, to)?;
        self.learn(to);
        self.forget(from);
        Ok(())
    }

    fn hard_link(&self, original: &Path, link: &Path) -> io::Result<()> {
        self.inner.hard_link(original, link)?;
        self.learn(link);
        Ok(())
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        self.inner.remove_file(path)?;
        self.forget(path);
        Ok(())
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.inner.read(path)
    }

    fn list_dir(&self, path: &Path) -> io::Result<Vec<String>> {
        if !self.is_record_dir(path) {
            return self.inner.list_dir(path);
        }
        let mut dirs = self.held();
        if let Some(files) = dirs.get(path) {
            return Ok(files.keys().cloned().collect());
        }
        let mut files = BTreeMap::new();
        for name in self.inner.list_dir(path)? {
            match self.inner.stat(&path.join(&name)) {
                Ok(stat) => {
                    files.insert(name, stat);
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
        }
        let names = files.keys().cloned().collect();
        dirs.insert(path.to_path_buf(), files);
        Ok(names)
    }

    fn stat(&self, path: &Path) -> io::Result<FileStat> {
        let Some((dir, name)) = self.entry(path) else {
            return self.inner.stat(path);
        };
        let mirrored = self.held().get(dir).map(|files| files.get(name).copied());
        match mirrored {
            Some(Some(stat)) => Ok(aged(stat)),
            Some(None) => Err(io::ErrorKind::NotFound.into()),
            None => self.inner.stat(path).map(aged),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Seeded names, ids and the store's clock

/// SplitMix64: a seeded stream for the ids and names the generator draws and for the ULIDs the
/// store mints. `stream` keeps the two uses apart.
struct SplitMix(u64);

impl SplitMix {
    const fn new(seed: u64, stream: u64) -> Self {
        Self(seed ^ stream.wrapping_mul(0x9E37_79B9_7F4A_7C15))
    }

    fn draw(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn pick<'a>(&mut self, words: &[&'a str]) -> &'a str {
        let len = u64::try_from(words.len()).unwrap_or(1).max(1);
        let at = usize::try_from(self.draw() % len).unwrap_or(0);
        words.get(at).copied().unwrap_or("x")
    }
}

impl IdRng for SplitMix {
    fn fill(&mut self, buf: &mut [u8]) {
        for chunk in buf.chunks_mut(8) {
            let bytes = self.draw().to_le_bytes();
            for (dst, src) in chunk.iter_mut().zip(bytes) {
                *dst = src;
            }
        }
    }
}

const WORDS: [&str; 16] = [
    "alpha", "bridge", "cache", "delta", "engine", "field", "graph", "index", "ledger", "merge",
    "node", "order", "probe", "queue", "route", "stage",
];

/// The store's clock: a counter that starts at 2026-12-04 and moves one second a reading.
// TRAIT_OBJECT: Options.clock is a boxed closure, the store's seam for the wall clock
fn counter_clock() -> Box<dyn Fn() -> SystemTime + Send + Sync> {
    let ticks = AtomicU64::new(0);
    Box::new(move || {
        UNIX_EPOCH + Duration::from_secs(CLOCK_START_SECS + ticks.fetch_add(1, Ordering::Relaxed))
    })
}

// ---------------------------------------------------------------------------------------------
// Nodes and headers a real producer writes

fn tail(id: &NodeId) -> String {
    // BORROW: explicit .as_str() to read the characters of the id
    id.as_str().chars().skip(5).collect()
}

fn criterion(lead: char, id: &NodeId) -> Criterion {
    Criterion {
        id: CriterionId::parse(&format!("c_{lead}{}", tail(id))).expect("a derived criterion id"),
        text: "criterion".into(),
        met: false,
        extra: Extra::new(),
    }
}

/// A directory, or the campaign root when `parent` is `None`. The `order` is not read by the
/// store's create, which sets it from the position.
///
/// # Panics
///
/// If `name` is not a slug.
pub(crate) fn dir_node(id: NodeId, name: &str, parent: Option<&NodeId>) -> Node {
    Node::Directory(Directory {
        schema_version: version_string(FORMAT_VERSION),
        kind: if parent.is_some() {
            DirectoryKind::Directory
        } else {
            DirectoryKind::Campaign
        },
        name: Name::parse(name).expect("a slug"),
        parent_id: parent.cloned(),
        order: parent.map(|_| OrderKey::new("V")),
        title: format!("Directory {name}"),
        context: vec!["context".into()],
        references: vec![],
        goal: "a goal".into(),
        preconditions: vec![criterion('p', &id)],
        success_gates: vec![criterion('q', &id)],
        gotchas: vec![],
        notes: vec![],
        marks: vec![],
        extra: Extra::new(),
        id,
    })
}

/// A leaf under `parent`. The `order` is not read by the store's create.
///
/// # Panics
///
/// If `name` is not a slug.
pub(crate) fn leaf_node(id: NodeId, name: &str, parent: &NodeId) -> Node {
    Node::Leaf(Leaf {
        schema_version: version_string(FORMAT_VERSION),
        kind: LeafKind::Leaf,
        name: Name::parse(name).expect("a slug"),
        parent_id: parent.clone(),
        order: OrderKey::new("V"),
        title: format!("Leaf {name}"),
        status: Status::Planned,
        status_reason: None,
        goal: "a goal".into(),
        preconditions: vec![criterion('p', &id)],
        success_gates: vec![criterion('q', &id)],
        references: vec![Reference {
            label: None,
            title: "design".into(),
            target: Some("__design__/x.md".into()),
            note: None,
            node_id: None,
            extra: Extra::new(),
        }],
        steps: vec![Step {
            id: StepId::parse(&format!("s_r{}", tail(&id))).expect("a derived step id"),
            title: "step".into(),
            goal: "a goal".into(),
            implementation_logic: vec!["do it".into()],
            deliverables: vec!["a file".into()],
            references: vec![],
            checks: vec![Check {
                text: "check".into(),
                expected: Expected::Pass,
                command: None,
                extra: Extra::new(),
            }],
            commit: Commit {
                r#type: "feat".into(),
                scope: None,
                breaking: false,
                summary: "do".into(),
                extra: Extra::new(),
            },
            requires: None,
            done: false,
            commit_sha: None,
            done_at: None,
            extra: Extra::new(),
        }],
        progress: Progress {
            branch: None,
            commits: None,
            notes: vec![],
            extra: Extra::new(),
        },
        history: vec![],
        marks: vec![],
        extra: Extra::new(),
        id,
    })
}

/// The header of a write by an agent: the actor, the retry key the write carries, and the note of
/// a create or a content edit (a comment has none).
///
/// # Panics
///
/// If `op_id` is not a valid `OpId`: one line of 1 to 128 characters.
pub(crate) fn producer_header(op_id: &str, note: Option<&str>) -> Header {
    Header {
        op_id: Some(OpId::parse(op_id).expect("an op id")),
        actor: Actor {
            kind: ActorKind::Agent,
            name: Some("rdm-bench".into()),
            extra: Extra::new(),
        },
        note: note.map(|description| EditNote {
            description: description.into(),
            source: None,
            correction: false,
        }),
    }
}

// ---------------------------------------------------------------------------------------------
// The history of a node

/// A content edit of the node, the kind a producer makes: odd rounds rewrite the goal, even rounds
/// add a success gate.
fn amend(node: &mut Node, round: u32, rng: &mut SplitMix) -> io::Result<()> {
    let (goal, gates) = match node {
        Node::Directory(d) => (&mut d.goal, &mut d.success_gates),
        Node::Leaf(l) => (&mut l.goal, &mut l.success_gates),
    };
    if round % 2 == 1 {
        *goal = format!(
            "{} the {} {} (revision {round})",
            rng.pick(&WORDS),
            rng.pick(&WORDS),
            rng.pick(&WORDS)
        );
    } else {
        let id = mint_id::<CriterionId>(rng, |c| gates.iter().any(|g| g.id == *c))
            .map_err(io::Error::other)?;
        gates.push(Criterion {
            id,
            text: format!("{} is checked", rng.pick(&WORDS)),
            met: false,
            extra: Extra::new(),
        });
    }
    Ok(())
}

fn store_error(e: StoreError) -> io::Error {
    io::Error::other(e)
}

/// The node as the store wrote it, read back with the engine's own codec: the store sets the order
/// key of a created node, and a replace must present the node whole.
fn stored_node(dest: &Path, id: &NodeId) -> io::Result<Node> {
    let name = format!("{id}.json");
    let bytes = std::fs::read(dest.join("nodes").join(&name))?;
    decode::<Node>(&format!("nodes/{name}"), &bytes)
        .map(|decoded| decoded.value)
        .map_err(store_error)
}

/// What a cell of this spec holds, by R01's definition: nodes, amendments, comments.
fn expected_counts(spec: &Spec) -> (u64, u64, u64) {
    let nodes = u64::from(spec.nodes);
    let comments = if spec.history > 1 { 2 * nodes } else { 0 };
    (nodes, u64::from(spec.history) * nodes, comments)
}

fn check_spec(spec: &Spec) -> io::Result<()> {
    if spec.nodes == 0 || !matches!(spec.history, 1 | 10) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "a campaign has at least one node and a history of 1 or 10, not {} nodes and history {}",
                spec.nodes, spec.history
            ),
        ));
    }
    Ok(())
}

/// `dest` must be absent or an empty directory: a campaign is never written over another.
fn prepare(dest: &Path) -> io::Result<()> {
    match std::fs::read_dir(dest) {
        Ok(mut entries) => {
            if entries.next().is_some() {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    format!("{} is not empty", dest.display()),
                ));
            }
            Ok(())
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => std::fs::create_dir_all(dest),
        Err(e) => Err(e),
    }
}

/// Writes the records of `spec` into `dest` through the store, node by node.
fn write_campaign(spec: &Spec, dest: &Path, fs: Arc<dyn Fs + Send + Sync>) -> io::Result<()> {
    let options = Options {
        durability: Durability::Process,
        fs,
        // TRAIT_OBJECT: Options.rng is a boxed IdRng, the store's seam for the ULIDs it mints
        rng: Box::new(SplitMix::new(spec.seed, 1)),
        clock: counter_clock(),
        ..Options::default()
    };
    let slug = Name::parse(SLUG).map_err(io::Error::other)?;
    let mut store = CachedCampaign::open(dest, &slug, options).map_err(store_error)?;

    let mut rng = SplitMix::new(spec.seed, 2);
    let mut ids: Vec<NodeId> = Vec::new();
    let mut taken: BTreeSet<NodeId> = BTreeSet::new();
    let mut calls = 0u64;
    let mut op_id = |kind: &str| {
        calls += 1;
        format!("gen-{kind}-{calls}")
    };
    let nodes = usize::try_from(spec.nodes).map_err(io::Error::other)?;
    for i in 0..nodes {
        let id: NodeId =
            mint_id(&mut rng, |c: &NodeId| taken.contains(c)).map_err(io::Error::other)?;
        taken.insert(id.clone());
        let name = format!("{}-{i}", rng.pick(&WORDS));
        let node = match ids.get(i.saturating_sub(1) / FANOUT) {
            None => dir_node(id.clone(), SLUG, None),
            Some(parent) if i * FANOUT + 1 < nodes => dir_node(id.clone(), &name, Some(parent)),
            Some(parent) => leaf_node(id.clone(), &name, parent),
        };
        let created = store
            .create(Request {
                header: producer_header(&op_id("create"), Some("create")),
                op: CreateOp {
                    node,
                    position: None,
                },
            })
            .map_err(store_error)?;
        ids.push(id.clone());
        if spec.history == 1 {
            continue;
        }
        let mut node = stored_node(dest, &id)?;
        let mut rev: Rev = created.result.rev;
        for round in 1..spec.history {
            amend(&mut node, round, &mut rng)?;
            let written = store
                .replace(Request {
                    header: producer_header(&op_id("amend"), Some("amend")),
                    op: ReplaceOp {
                        expected_rev: Some(rev),
                        node: node.clone(),
                    },
                })
                .map_err(store_error)?;
            rev = written.result.rev;
            if COMMENT_ROUNDS.contains(&round) {
                store
                    .comment(Request {
                        header: producer_header(&op_id("comment"), None),
                        op: CommentOp {
                            node_id: id.clone(),
                            text: vec![format!("{} {} noted", rng.pick(&WORDS), rng.pick(&WORDS))],
                        },
                    })
                    .map_err(store_error)?;
            }
        }
    }
    Ok(())
}

/// A cold open of the campaign at `dest` on the plain file system must show no diagnostics.
fn open_cold(dest: &Path) -> io::Result<()> {
    let slug = Name::parse(SLUG).map_err(io::Error::other)?;
    let mut campaign =
        CachedCampaign::open(dest, &slug, Options::default()).map_err(store_error)?;
    let store = campaign.read().map_err(store_error)?;
    let diagnostics = store.diagnostics();
    match diagnostics.first() {
        None => Ok(()),
        Some(first) => Err(invalid_data(format!(
            "the generated campaign opens cold with {} diagnostics, the first: {first:?}",
            diagnostics.len()
        ))),
    }
}

/// `generate` on the file system `fs`; also returns the instant the last record was written.
fn generate_on(
    spec: &Spec,
    dest: &Path,
    fs: Arc<dyn Fs + Send + Sync>,
) -> io::Result<(Meta, Instant)> {
    check_spec(spec)?;
    prepare(dest)?;
    let started = Instant::now();
    write_campaign(spec, dest, fs)?;
    let written = Instant::now();
    // The writer's scratch is not part of a campaign: no lock, no holder, no tmp, no intent.
    match std::fs::remove_dir_all(dest.join(".rdm")) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let tree = hash_tree(dest)?;
    check_counts(spec, &tree)?;
    open_cold(dest)?;
    Ok((meta_of(spec, tree, started), written))
}

/// The recount of a campaign must be the cell's counts.
fn check_counts(spec: &Spec, tree: &Tree) -> io::Result<()> {
    let (nodes, amendments, comments) = expected_counts(spec);
    if (tree.nodes, tree.amendments, tree.comments) == (nodes, amendments, comments) {
        return Ok(());
    }
    Err(invalid_data(format!(
        "the campaign holds {} nodes, {} amendments and {} comments, not {nodes}, {amendments} and {comments}",
        tree.nodes, tree.amendments, tree.comments
    )))
}

fn meta_of(spec: &Spec, tree: Tree, started: Instant) -> Meta {
    Meta {
        spec: *spec,
        nodes: tree.nodes,
        amendments: tree.amendments,
        comments: tree.comments,
        files: tree.files(),
        master_hash: tree.hash,
        generator_sha: generator_sha(),
        slug: String::from(SLUG),
        elapsed_ns: u64::try_from(started.elapsed().as_nanos()).unwrap_or(u64::MAX),
    }
}

/// Write the campaign `spec` describes into `dest`, through the store only.
///
/// `dest` must be absent or an empty directory. The store is driven one call per record on one
/// handle, at `Durability::Process`; the campaign is recounted from the files, hashed, and opened
/// cold on the plain file system, and the writer's `.rdm/` scratch is removed.
///
/// # Errors
///
/// `InvalidInput` for a spec that is not a campaign of the study (no node, or a history other than
/// 1 or 10), `AlreadyExists` for a `dest` that holds anything, `InvalidData` when the recount or
/// the cold open disagrees with the spec, and the error of the first failed store call or write.
pub fn generate(spec: &Spec, dest: &Path) -> io::Result<Meta> {
    generate_through_mirror(spec, dest).map(|(meta, _)| meta)
}

/// `generate` through `GenFs`, and the instant the last record was written.
fn generate_through_mirror(spec: &Spec, dest: &Path) -> io::Result<(Meta, Instant)> {
    // TRAIT_OBJECT: Options.fs is an Arc<dyn Fs>, the store's seam for every file effect
    generate_on(spec, dest, Arc::new(GenFs::new(dest)))
}

/// `generate` on the plain file system, for the test that holds `GenFs` to the same bytes.
#[cfg(test)]
pub(crate) fn generate_plain(spec: &Spec, dest: &Path) -> io::Result<Meta> {
    generate_on(spec, dest, Arc::new(RealFs)).map(|(meta, _)| meta)
}

/// The directory holding masters, run copies and scratch: `RDM_BENCH_HOME`, else `.rdm-bench` in the
/// working directory. Ignored by git.
#[must_use]
pub fn bench_home() -> PathBuf {
    std::env::var_os("RDM_BENCH_HOME").map_or_else(|| PathBuf::from(".rdm-bench"), PathBuf::from)
}

/// The directory name of a master: the whole key, `(nodes, history, seed, generator SHA)`.
pub(crate) fn master_name(spec: &Spec, sha: &str) -> String {
    format!("n{}-h{}-s{}-g{sha}", spec.nodes, spec.history, spec.seed)
}

/// Where the master of `spec` lives under `home`.
pub(crate) fn master_path_in(home: &Path, spec: &Spec) -> PathBuf {
    home.join("masters")
        .join(master_name(spec, &generator_sha()))
}

/// Where the master of `spec` lives: one directory per key under the masters of `bench_home`. The
/// name ends with the generator SHA, so a changed generator never reuses an old master.
#[must_use]
pub fn master_path(spec: &Spec) -> PathBuf {
    master_path_in(&bench_home(), spec)
}

/// Makes every file and directory under `root`, and `root`, read-only: no write bit on Unix, the
/// read-only attribute on Windows. Children first, so that listing a directory is never denied.
///
/// # Errors
///
/// The error of the first entry that cannot be listed or changed.
pub fn make_read_only(root: &Path) -> io::Result<()> {
    for entry in std::fs::read_dir(root)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            make_read_only(&entry.path())?;
        } else {
            set_read_only(&entry.path())?;
        }
    }
    set_read_only(root)
}

fn set_read_only(path: &Path) -> io::Result<()> {
    let mut permissions = std::fs::metadata(path)?.permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(path, permissions)
}

/// Undoes [`make_read_only`]: makes every file and directory under `root`, and `root`, writable by
/// its owner (the owner's write bit on Unix, the read-only attribute cleared on Windows), so that
/// the tree can be deleted or copied and written. A tree that does not exist is left as it is.
///
/// # Errors
///
/// The error of the first entry that cannot be listed or changed.
pub fn make_writable(root: &Path) -> io::Result<()> {
    let meta = match std::fs::symlink_metadata(root) {
        Ok(meta) => meta,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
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
    std::fs::set_permissions(root, permissions)?;
    if meta.is_dir() {
        for entry in std::fs::read_dir(root)? {
            make_writable(&entry?.path())?;
        }
    }
    Ok(())
}

/// How long the lock of a key may go without a heartbeat before it counts as left by a generator
/// that was killed. The tests shorten it, and the beat with it, so that a generation outlasts it.
#[cfg(not(test))]
const LOCK_STALE: Duration = Duration::from_secs(30);
#[cfg(test)]
const LOCK_STALE: Duration = Duration::from_secs(2);

/// How often the generator that holds a lock says it is alive.
#[cfg(not(test))]
const LOCK_BEAT: Duration = Duration::from_secs(5);
#[cfg(test)]
const LOCK_BEAT: Duration = Duration::from_millis(100);

/// How often a caller that waits for a lock or for a master looks again.
const LOCK_POLL: Duration = Duration::from_millis(200);

/// How long a caller waits for another generator of its key: the 16k aged master is an affair of
/// hours, and a lock whose generator is alive is renewed every few seconds, so this only ends the
/// wait for one that is alive but stuck.
const LOCK_PATIENCE: Duration = Duration::from_secs(24 * 3600);

/// The right to generate one key: a file `masters/.lock-<name>`, created with `create_new` (atomic
/// on every platform, and no dependency), holding the pid for the human who looks, and rewritten
/// every [`LOCK_BEAT`] by a thread so that its mtime says the holder is alive. It is removed when
/// the guard is dropped. A lock whose mtime is older than [`LOCK_STALE`] belongs to a generator
/// that died, and the next caller takes it over. The pid is never used to decide: the same rule
/// holds on Windows and across hosts that share a disk.
struct KeyLock {
    path: PathBuf,
    stop: Arc<AtomicBool>,
    beat: Option<std::thread::JoinHandle<()>>,
}

impl KeyLock {
    fn start(path: PathBuf, file: &mut std::fs::File) -> io::Result<Self> {
        use std::io::Write;
        write!(file, "{}", std::process::id())?;
        let stop = Arc::new(AtomicBool::new(false));
        let beat = {
            let (stop, path) = (Arc::clone(&stop), path.clone());
            std::thread::spawn(move || {
                while !stop.load(Ordering::SeqCst) {
                    std::thread::park_timeout(LOCK_BEAT);
                    if stop.load(Ordering::SeqCst) {
                        break;
                    }
                    let renewed = std::fs::File::options()
                        .write(true)
                        .open(&path)
                        .and_then(|file| file.set_modified(SystemTime::now()));
                    if renewed.is_err() {
                        break;
                    }
                }
            })
        };
        Ok(Self {
            path,
            stop,
            beat: Some(beat),
        })
    }
}

impl Drop for KeyLock {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(beat) = self.beat.take() {
            beat.thread().unpark();
            let _ = beat.join();
        }
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Whose turn it is to deal with a key.
enum Turn {
    /// This caller holds the lock and is the only one that may generate or clean up.
    Mine(KeyLock),
    /// Another generator holds the lock and the master has appeared: only a check is left.
    Published,
}

/// Takes the lock of `name`, or waits until its master has appeared. A lock that has not been
/// renewed for [`LOCK_STALE`] is taken over; a wait longer than `patience` is an error that names
/// the lock and the pid it holds.
fn take_turn(masters: &Path, name: &str, master: &Path, patience: Duration) -> io::Result<Turn> {
    let lock = masters.join(format!(".lock-{name}"));
    let waited = Instant::now();
    loop {
        match std::fs::File::options()
            .write(true)
            .create_new(true)
            .open(&lock)
        {
            Ok(mut file) => return KeyLock::start(lock, &mut file).map(Turn::Mine),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
        if master.is_dir() {
            return Ok(Turn::Published);
        }
        let silent = std::fs::metadata(&lock)
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|modified| modified.elapsed().ok());
        if silent.is_some_and(|silent| silent > LOCK_STALE) {
            // Claim the dead lock by renaming it away: of several callers that see it, one wins.
            let claimed = masters.join(format!(".lock-{name}.stale-{}", std::process::id()));
            if std::fs::rename(&lock, &claimed).is_ok() {
                let _ = std::fs::remove_file(&claimed);
            }
            continue;
        }
        if waited.elapsed() > patience {
            let holder = std::fs::read_to_string(&lock).unwrap_or_default();
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!(
                    "another generator (pid {}) holds {} and {name} has not appeared after {:?}; if it is dead, delete the lock",
                    holder.trim(),
                    lock.display(),
                    waited.elapsed()
                ),
            ));
        }
        std::thread::sleep(LOCK_POLL);
    }
}

/// What a generator that was killed left of `name` in `masters`: its temporary directories and the
/// temporary of its sidecar, nothing of any other key.
fn leftovers(masters: &Path, name: &str) -> io::Result<Vec<std::fs::DirEntry>> {
    let prefix = format!(".tmp-{name}-");
    let mut found = Vec::new();
    for entry in std::fs::read_dir(masters)? {
        let entry = entry?;
        if entry.file_name().to_string_lossy().starts_with(&prefix) {
            found.push(entry);
        }
    }
    Ok(found)
}

/// Removes the leftovers of `name`, read-only ones included. Only called while holding the lock of
/// `name`, so a live generator's temporary is never touched.
fn remove_leftovers(masters: &Path, name: &str) -> io::Result<()> {
    for entry in leftovers(masters, name)? {
        let path = entry.path();
        let removed = if entry.file_type()?.is_dir() {
            make_writable(&path).and_then(|()| std::fs::remove_dir_all(&path))
        } else {
            std::fs::remove_file(&path)
        };
        removed.map_err(|e| {
            io::Error::new(
                e.kind(),
                format!("cannot remove the leftover {} ({e})", path.display()),
            )
        })?;
    }
    Ok(())
}

/// What the sidecar of a master says: the hash and the counts of the files at publication.
#[derive(Debug, PartialEq, Eq)]
struct Sidecar {
    hash: String,
    counts: (u64, u64, u64),
}

impl Sidecar {
    fn of(tree: &Tree) -> Self {
        Self {
            hash: tree.hash.clone(),
            counts: (tree.nodes, tree.amendments, tree.comments),
        }
    }

    fn text(&self) -> String {
        format!(
            "master_hash={}\nnodes={}\namendments={}\ncomments={}\n",
            self.hash, self.counts.0, self.counts.1, self.counts.2
        )
    }

    fn parse(text: &str) -> Option<Self> {
        let mut values = text.lines().filter_map(|line| line.split_once('='));
        let (_, hash) = values.next().filter(|(key, _)| *key == "master_hash")?;
        let mut count = |key: &str| -> Option<u64> {
            values
                .next()
                .filter(|(k, _)| *k == key)
                .and_then(|(_, v)| v.parse().ok())
        };
        let counts = (count("nodes")?, count("amendments")?, count("comments")?);
        Some(Self {
            hash: String::from(hash),
            counts,
        })
    }
}

/// The sidecar of a master is a sibling, `masters/<name>.hash`, so that the master itself stays
/// read-only and holds nothing but its records.
fn sidecar_path(masters: &Path, name: &str) -> PathBuf {
    masters.join(format!("{name}.hash"))
}

/// Checks a master that is there against its sidecar and the spec, and returns its `Meta`,
/// recomputed from the files. It never regenerates: a master that does not match is an error that
/// names what it found and what the sidecar says.
fn reuse(masters: &Path, name: &str, spec: &Spec) -> io::Result<Meta> {
    let master = masters.join(name);
    let sidecar = sidecar_path(masters, name);
    let started = Instant::now();
    let text = std::fs::read_to_string(&sidecar).map_err(|e| {
        invalid_data(format!(
            "{} has no readable sidecar {} ({e}): its publication cannot be checked; delete the master and generate again",
            master.display(),
            sidecar.display()
        ))
    })?;
    let promised = Sidecar::parse(&text).ok_or_else(|| {
        invalid_data(format!(
            "the sidecar {} is not one this generator writes",
            sidecar.display()
        ))
    })?;
    let tree = hash_tree(&master)?;
    let found = Sidecar::of(&tree);
    if found != promised {
        return Err(invalid_data(format!(
            "{} changed after it was published: its files hash to {} with counts {:?}, its sidecar {} says {} with counts {:?}; delete the master and its sidecar and generate again",
            master.display(),
            found.hash,
            found.counts,
            sidecar.display(),
            promised.hash,
            promised.counts
        )));
    }
    check_counts(spec, &tree).map_err(|e| {
        invalid_data(format!(
            "{} is not the master of its key ({e}): delete it and generate again",
            master.display()
        ))
    })?;
    Ok(meta_of(spec, tree, started))
}

/// The masters this process has generated, for the test that two callers of one key generate once.
#[cfg(test)]
pub(crate) static GENERATED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// The master of `spec` under `home`, generated once and then reused.
///
/// One generator per key at a time: the caller takes the key's lock (see `KeyLock`), and a caller
/// that finds it held waits for the master to appear and then only checks it. The holder removes
/// the leftovers of a generator that was killed (their temporaries, made writable first), builds
/// the master in a temporary sibling (`.tmp-<name>-<pid>`), makes it read-only there, writes its
/// sidecar `<name>.hash` (the hash and the counts, to a temporary renamed into place) and, once
/// the newest file is [`SETTLE`] old, renames the temporary to its final name: the master is never
/// visible half-written, never writable, and never without its sidecar. The next call with the
/// same key writes nothing (but for removing a leftover of a killed generator, if there is one): it recomputes the hash and counts of the files, compares them with the
/// sidecar, and returns a `Meta` recomputed from the files (its `elapsed_ns` is that recompute).
/// The files are not synced: a file torn by a crash fails the comparison with the sidecar.
pub(crate) fn generate_master_in(home: &Path, spec: &Spec) -> io::Result<(PathBuf, Meta)> {
    generate_master_within(home, spec, LOCK_PATIENCE)
}

/// [`generate_master_in`] with the longest wait for another generator of the key.
pub(crate) fn generate_master_within(
    home: &Path,
    spec: &Spec,
    patience: Duration,
) -> io::Result<(PathBuf, Meta)> {
    check_spec(spec)?;
    let name = master_name(spec, &generator_sha());
    let masters = home.join("masters");
    let master = masters.join(&name);
    std::fs::create_dir_all(&masters)?;
    if master.is_dir() {
        // A reuse writes nothing, unless a killed generator left something to clean up.
        if !leftovers(&masters, &name)?.is_empty()
            && let Turn::Mine(_lock) = take_turn(&masters, &name, &master, patience)?
        {
            remove_leftovers(&masters, &name)?;
        }
        return reuse(&masters, &name, spec).map(|meta| (master, meta));
    }
    let Turn::Mine(_lock) = take_turn(&masters, &name, &master, patience)? else {
        return reuse(&masters, &name, spec).map(|meta| (master, meta));
    };
    remove_leftovers(&masters, &name)?;
    if master.is_dir() {
        return reuse(&masters, &name, spec).map(|meta| (master, meta));
    }
    #[cfg(test)]
    GENERATED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(master.clone());
    let temp = masters.join(format!(".tmp-{name}-{}", std::process::id()));
    let sidecar_temp = masters.join(format!(".tmp-{name}-{}.hash", std::process::id()));
    let built = generate_through_mirror(spec, &temp).and_then(|(meta, written)| {
        make_read_only(&temp)?;
        let promised = Sidecar {
            hash: meta.master_hash.clone(),
            counts: (meta.nodes, meta.amendments, meta.comments),
        };
        std::fs::write(&sidecar_temp, promised.text())?;
        std::fs::rename(&sidecar_temp, sidecar_path(&masters, &name))?;
        std::thread::sleep(SETTLE.saturating_sub(written.elapsed()));
        std::fs::rename(&temp, &master)?;
        Ok(meta)
    });
    match built {
        Ok(meta) => Ok((master, meta)),
        Err(e) => {
            // Best effort; the next generation of this key removes what is left.
            let _ = make_writable(&temp).and_then(|()| std::fs::remove_dir_all(&temp));
            let _ = std::fs::remove_file(&sidecar_temp);
            Err(e)
        }
    }
}

/// The master of `spec` under `bench_home`: see [`generate_master_in`]. Returns where it is and
/// its `Meta`, whether it was just written or already there.
///
/// # Errors
///
/// `InvalidInput` for a spec outside the study, `InvalidData` for a directory under the master's
/// name that does not hold the cell's counts, and the errors of `generate`.
pub fn generate_master(spec: &Spec) -> io::Result<(PathBuf, Meta)> {
    generate_master_in(&bench_home(), spec)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_and_a_mirrored_campaign_agree_on_a_few_nodes() {
        let spec = Spec {
            nodes: 3,
            history: 10,
            seed: 5,
        };
        let root = tempfile::tempdir().expect("a scratch directory");
        let mirrored = generate(&spec, &root.path().join("mirrored")).expect("mirrored");
        let plain = generate_plain(&spec, &root.path().join("plain")).expect("plain");
        assert_eq!(mirrored.master_hash, plain.master_hash);
        assert_eq!(
            (mirrored.nodes, mirrored.amendments, mirrored.comments),
            (3, 30, 6)
        );
    }

    #[test]
    fn a_master_is_generated_once_and_logged() {
        let spec = Spec {
            nodes: 3,
            history: 1,
            seed: 5,
        };
        let home = tempfile::tempdir().expect("a scratch directory");
        let (path, meta) = generate_master_in(home.path(), &spec).expect("a master");
        let (again, meta_again) = generate_master_in(home.path(), &spec).expect("a reuse");
        assert_eq!(
            (again, meta_again.master_hash),
            (path.clone(), meta.master_hash)
        );
        let log = GENERATED.lock().unwrap_or_else(PoisonError::into_inner);
        assert_eq!(log.iter().filter(|logged| **logged == path).count(), 1);
        drop(log);
        make_writable(home.path()).expect("writable");
    }

    #[test]
    fn the_generator_sha_does_not_depend_on_line_endings() {
        assert_eq!(source_sha("a\r\nb\r\n"), source_sha("a\nb\n"));
        assert_ne!(source_sha("a\nb\n"), source_sha("a\nc\n"));
        assert_ne!(
            source_sha("a\nb\n"),
            source_sha("a b\n"),
            "only the carriage return is ignored"
        );
        assert_eq!(generator_sha().len(), 16);
    }

    #[test]
    fn the_sidecar_round_trips_and_refuses_other_text() {
        let sidecar = Sidecar {
            hash: String::from("00ff00ff00ff00ff"),
            counts: (160, 1600, 320),
        };
        assert_eq!(Sidecar::parse(&sidecar.text()), Some(sidecar));
        assert_eq!(Sidecar::parse(""), None);
        assert_eq!(
            Sidecar::parse("master_hash=ab\nnodes=1\ncomments=2\namendments=3\n"),
            None
        );
        assert_eq!(
            Sidecar::parse("master_hash=ab\nnodes=x\namendments=1\ncomments=2\n"),
            None
        );
    }

    #[test]
    fn fnv1a_matches_the_published_vectors() {
        let hex = |text: &str| {
            let mut hash = Fnv1a::new();
            // BORROW: explicit .as_bytes() to hash the text
            hash.write(text.as_bytes());
            hash.hex()
        };
        assert_eq!(hex(""), "cbf29ce484222325");
        assert_eq!(hex("a"), "af63dc4c8601ec8c");
        assert_eq!(hex("foobar"), "85944171f73967e8");
        let mut hash = Fnv1a::new();
        hash.write(b"foobar");
        assert_eq!(hash.finish(), 0x8594_4171_f739_67e8);
    }

    #[test]
    fn a_cell_holds_what_r01_says() {
        let spec = |nodes, history| Spec {
            nodes,
            history,
            seed: 0,
        };
        assert_eq!(expected_counts(&spec(160, 1)), (160, 160, 0));
        assert_eq!(expected_counts(&spec(160, 10)), (160, 1600, 320));
        assert_eq!(
            expected_counts(&spec(16_000, 10)),
            (16_000, 160_000, 32_000)
        );
    }

    #[test]
    fn a_spec_outside_the_study_is_refused() {
        let spec = Spec {
            nodes: 160,
            history: 5,
            seed: 0,
        };
        let dest = tempfile::tempdir().expect("a scratch directory");
        let err = generate(&spec, &dest.path().join("c")).expect_err("history 5 is refused");
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
    }

    /// The file the store publishes: staged under `.rdm/tmp`, linked into a record directory, the
    /// staged name removed; and the replace of a node by rename. `GenFs` and the plain file system
    /// must answer alike after each step, apart from the mtime, which `GenFs` reports an hour old
    /// (and the ctime, which the unlink of the staged name moves after the mirror looked).
    #[test]
    fn the_mirror_answers_as_the_plain_file_system_does() {
        let root = tempfile::tempdir().expect("a scratch directory");
        let (nodes, tmp) = (
            root.path().join("nodes"),
            root.path().join(".rdm").join("tmp"),
        );
        let fs = GenFs::new(root.path());
        let plain = RealFs;
        for dir in [&nodes, &tmp] {
            fs.create_dir_all(dir).expect("a directory");
        }
        let same = |label: &str, names: &[&str]| {
            assert_eq!(
                fs.list_dir(&nodes).expect("a listing"),
                names,
                "{label}: names"
            );
            for name in names {
                let (got, want) = (
                    fs.stat(&nodes.join(name)).expect("a mirrored stat"),
                    plain.stat(&nodes.join(name)).expect("a plain stat"),
                );
                assert_eq!(
                    (got.identity, got.size),
                    (want.identity, want.size),
                    "{label}: {name}"
                );
                assert_eq!(got.mtime, want.mtime - MIRROR_AGE, "{label}: {name} mtime");
            }
        };
        same("empty", &[]);
        fs.write_new(&tmp.join("a"), b"one").expect("staged");
        fs.hard_link(&tmp.join("a"), &nodes.join("n_a.json"))
            .expect("linked");
        fs.remove_file(&tmp.join("a")).expect("unlinked");
        same("one file", &["n_a.json"]);
        fs.write_new(&tmp.join("b"), b"three").expect("staged");
        fs.rename(&tmp.join("b"), &nodes.join("n_a.json"))
            .expect("replaced");
        same("replaced", &["n_a.json"]);
        fs.write_new(&tmp.join("c"), b"c").expect("staged");
        fs.hard_link(&tmp.join("c"), &nodes.join("n_b.json"))
            .expect("linked");
        same("two files", &["n_a.json", "n_b.json"]);
        fs.remove_file(&nodes.join("n_a.json")).expect("removed");
        same("one removed", &["n_b.json"]);
        let gone = fs
            .stat(&nodes.join("n_a.json"))
            .expect_err("a removed file has no stat");
        assert_eq!(gone.kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn hash_tree_counts_and_hashes_the_record_directories_only() {
        let root = tempfile::tempdir().expect("a scratch directory");
        let put = |dir: &str, name: &str, bytes: &[u8]| {
            std::fs::create_dir_all(root.path().join(dir)).expect("a directory");
            std::fs::write(root.path().join(dir).join(name), bytes).expect("a file");
        };
        put("nodes", "b.json", b"B");
        put("nodes", "a.json", b"A");
        put("_amendments", "x.json", b"X");
        put(".rdm", "lock", b"not a record");
        let tree = hash_tree(root.path()).expect("a tree");
        assert_eq!((tree.nodes, tree.amendments, tree.comments), (2, 1, 0));
        assert_eq!(tree.files(), 3);
        // The algorithm of record on `_amendments/x.json`, `nodes/a.json`, `nodes/b.json`, worked
        // out by hand with an independent FNV-1a.
        assert_eq!(tree.hash, "c3f84f9fa3c6b7e2");
        put("nodes", "a.json", b"changed");
        assert_ne!(hash_tree(root.path()).expect("a tree").hash, tree.hash);
    }
}
