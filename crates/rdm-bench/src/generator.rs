//! Campaign generation: a campaign written through the store's own create, replace and comment
//! calls, so that its files have the shape a real producer's have. Owner: `bench_generator`, and
//! for the sharded masters `bench_generator_shards`.
//!
//! One call writes one record, on one long-lived handle at `Durability::Process`, and the campaign
//! is written node by node: a `create` (which writes the node's first amendment), then, for an aged
//! campaign, nine noted `replace` calls (each one amendment, each checked against the revision the
//! previous call returned) and two `comment` calls. The names, ids and text come from a seeded
//! generator and the store's clock is a counter, so the same spec gives the same bytes on every
//! host and the master's hash can be compared across hosts.
//!
//! A master of 1 600 aged or 5 000 fresh nodes or more is written as 40 shards, two per level-1
//! subtree, by a pool of workers, and merged by renames (`write_shard`, `union_shards`): each
//! shard is its own store on its own directory and replays the same spine, and the tree, the
//! counts and every record's bytes are those the store writes for that topology, whatever the
//! number of workers.
//!
//! Every call costs a revalidation of all the files and a re-derivation of all the nodes, so the
//! whole pass is quadratic in the size of the campaign. `GenFs` answers the store's `list_dir` and
//! `stat` of the three record directories from a mirror of what the store itself wrote, and reports
//! mtimes an hour old so that no file counts as racy. It forwards every write byte for byte and
//! never writes anything itself; the test `a_mirrored_and_a_plain_campaign_are_the_same_bytes`
//! (`tests/generator.rs`) holds it to that.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rdm_engine::cache::CachedCampaign;
use rdm_engine::codec::decode;
use rdm_engine::fs::{Durability, FileStat, Fs, RealFs};
use rdm_engine::ids::{IdRng, mint_id};
use rdm_engine::store::Options;
use rdm_schema::error::StoreError;
use rdm_schema::ids::{CriterionId, Name, NodeId, OpId, OrderKey, Rev, StepId, ULID_ALPHABET};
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
pub(crate) const FANOUT: usize = 20;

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

/// The files of each mirrored record directory, by directory name.
type Mirror = BTreeMap<&'static str, BTreeMap<String, FileStat>>;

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
    /// The root as text, without a trailing separator. A path that is not UTF-8 is never one of
    /// the mirrored, so a root that is not is mirrored nowhere.
    root_text: String,
    dirs: Mutex<Mirror>,
}

impl GenFs {
    fn new(root: &Path) -> Self {
        Self {
            inner: RealFs,
            root_text: root
                .to_string_lossy()
                .trim_end_matches(std::path::MAIN_SEPARATOR)
                .to_owned(),
            dirs: Mutex::new(BTreeMap::new()),
        }
    }

    fn held(&self) -> MutexGuard<'_, Mirror> {
        self.dirs.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The record directory `text` (a path) is, when it is one of the campaign's: read from the text, which is what the store builds by joining names to the root, so that a lookup does
    /// not parse the path into components.
    fn record_dir(&self, text: &str) -> Option<&'static str> {
        let rest = text.strip_prefix(self.root_text.as_str())?;
        let name = rest.strip_prefix(std::path::MAIN_SEPARATOR)?;
        RECORD_DIRS.iter().copied().find(|dir| *dir == name)
    }

    /// The record directory and the file name, when `path` is a file of a record directory.
    fn entry<'a>(&self, path: &'a Path) -> Option<(&'static str, &'a str)> {
        let text = path.to_str()?;
        let (dir, name) = text.rsplit_once(std::path::MAIN_SEPARATOR)?;
        let dir = self.record_dir(dir)?;
        Some((dir, name))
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

    /// The exclusive rename, as the engine publishes a new record: the target is learned and the
    /// staged name forgotten. `Unsupported` where `RealFs` has none, and the engine links.
    fn rename_new(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.inner.rename_new(from, to)?;
        self.learn(to);
        self.forget(from);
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
        let Some(dir) = path.to_str().and_then(|text| self.record_dir(text)) else {
            return self.inner.list_dir(path);
        };
        let mut dirs = self.held();
        if let Some(files) = dirs.get(dir) {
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
        dirs.insert(dir, files);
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

    /// A stream unrelated to the others of the seed. The streams of [`SplitMix::new`] are the same
    /// sequence shifted (stream `a` at draw `k` is stream `b` at draw `k + a - b`, up to the
    /// seed's low bits), so shards drawing from neighbouring streams would draw the same ids;
    /// one draw of the stream is mixed into the start of this one.
    fn apart(seed: u64, stream: u64) -> Self {
        Self(Self::new(seed, stream).draw())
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

/// The store's clock: a counter that starts `offset_secs` after 2026-12-04 and moves one second a
/// reading.
// TRAIT_OBJECT: Options.clock is a boxed closure, the store's seam for the wall clock
fn counter_clock(offset_secs: u64) -> Box<dyn Fn() -> SystemTime + Send + Sync> {
    let ticks = AtomicU64::new(0);
    Box::new(move || {
        UNIX_EPOCH
            + Duration::from_secs(
                CLOCK_START_SECS + offset_secs + ticks.fetch_add(1, Ordering::Relaxed),
            )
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

/// The tree of a campaign: a function of the number of nodes alone, never of how the campaign is
/// written (coordinator ruling 2026-12-07, `bench_generator_shards/00-design.md`).
///
/// Node 0 is the root and nodes 1 to 20 are the level-1 nodes, the **spine**. Each level-1 node
/// then owns a subtree: the remaining nodes are shared among the 20 of them (the first
/// `(nodes - 21) % 20` subtrees one more), numbered locally by the fanout rule (local node `m`
/// has the parent `(m - 1) / 20`, local 0 being the level-1 node). Nodes are listed in creation
/// order, the spine first, then subtree after subtree, so a parent always precedes its children.
/// Below 21 nodes only the root and part of level 1 exist.
struct Layout {
    /// The parent of each node, by position in creation order.
    parents: Vec<Option<usize>>,
    /// Whether each node has children: a directory if so, a leaf if not (the root is always a
    /// directory).
    has_children: Vec<bool>,
    /// The nodes of the spine: positions `0..spine`.
    spine: usize,
    /// The positions of the nodes each level-1 subtree owns, apart from its level-1 node.
    own: Vec<Range<usize>>,
}

fn layout(nodes: usize) -> Layout {
    let spine = nodes.min(FANOUT + 1);
    let mut parents: Vec<Option<usize>> = Vec::with_capacity(nodes);
    parents.push(None);
    parents.extend((1..spine).map(|_| Some(0)));
    let rest = nodes - spine;
    let (share, extra) = (rest / FANOUT, rest % FANOUT);
    let mut own = Vec::with_capacity(FANOUT);
    let mut base = spine;
    for subtree in 0..FANOUT {
        let len = share + usize::from(subtree < extra);
        for m in 1..=len {
            let local = (m - 1) / FANOUT;
            parents.push(Some(if local == 0 {
                subtree + 1
            } else {
                base + local - 1
            }));
        }
        own.push(base..base + len);
        base += len;
    }
    let mut has_children = vec![false; nodes];
    for parent in parents.iter().flatten() {
        if let Some(flag) = has_children.get_mut(*parent) {
            *flag = true;
        }
    }
    Layout {
        parents,
        has_children,
        spine,
        own,
    }
}

/// What one shard writes of a level-1 subtree: the nodes it owns, and the earlier level-2 nodes it
/// only needs as siblings.
#[derive(Debug, PartialEq, Eq)]
struct Part {
    /// Level-2 nodes written first, with a `create` and nothing else, so that the order keys of the
    /// nodes after them are those they have in one campaign; their files are deleted when the
    /// shard is done.
    placeholders: Vec<usize>,
    /// The nodes the shard owns, in creation order (a parent before its children).
    nodes: Vec<usize>,
}

/// The shards of a layout, two per level-1 subtree (shard `2 s + p` is part `p` of subtree `s`),
/// and a function of the layout alone.
///
/// A subtree is cut at a level-2 boundary: part 0 owns the first `k` level-2 nodes (in creation
/// order) with all their descendants, part 1 the others, `k` being the cut that makes the two
/// closest in size (the first of equal cuts). A level-2 subtree is never split. Part 1 writes the
/// `k` level-2 nodes of part 0 as placeholders.
fn parts(layout: &Layout) -> Vec<Part> {
    let mut shards = Vec::with_capacity(2 * layout.own.len());
    for (subtree, own) in layout.own.iter().enumerate() {
        let level1 = subtree + 1;
        // The level-2 ancestor of each node of the subtree, by position, and the size under each.
        let mut level2: Vec<usize> = Vec::new();
        let mut ancestor: Vec<usize> = Vec::with_capacity(own.len());
        let mut sizes: Vec<usize> = Vec::new();
        for i in own.clone() {
            let parent = layout.parents.get(i).copied().flatten();
            let up = match parent {
                Some(p) if p == level1 => {
                    level2.push(i);
                    sizes.push(0);
                    level2.len() - 1
                }
                Some(p) => ancestor
                    .get(p.saturating_sub(own.start))
                    .copied()
                    .unwrap_or(0),
                None => 0,
            };
            ancestor.push(up);
            if let Some(size) = sizes.get_mut(up) {
                *size += 1;
            }
        }
        let total = own.len();
        let mut best = (usize::MAX, 0usize);
        let mut taken = 0usize;
        for k in 0..=level2.len() {
            let gap = (2 * taken).abs_diff(total);
            if gap < best.0 {
                best = (gap, k);
            }
            taken += sizes.get(k).copied().unwrap_or(0);
        }
        let cut = best.1;
        let (first, rest): (Vec<usize>, Vec<usize>) = own
            .clone()
            .partition(|i| ancestor.get(i - own.start).is_some_and(|a| *a < cut));
        shards.push(Part {
            placeholders: Vec::new(),
            nodes: first,
        });
        shards.push(Part {
            placeholders: level2.iter().copied().take(cut).collect(),
            nodes: rest,
        });
    }
    shards
}

/// The store on `dest`, at `Durability::Process`, with the ULIDs drawn from `rng` and a clock that
/// starts `clock_offset` seconds after [`CLOCK_START_SECS`].
fn open_store(
    dest: &Path,
    fs: Arc<dyn Fs + Send + Sync>,
    rng: SplitMix,
    clock_offset: u64,
) -> io::Result<CachedCampaign> {
    let options = Options {
        durability: Durability::Process,
        fs,
        // TRAIT_OBJECT: Options.rng is a boxed IdRng, the store's seam for the ULIDs it mints
        rng: Box::new(rng),
        clock: counter_clock(clock_offset),
        ..Options::default()
    };
    let slug = Name::parse(SLUG).map_err(io::Error::other)?;
    CachedCampaign::open(dest, &slug, options).map_err(store_error)
}

/// One writer of nodes: what it remembers between nodes (the ids minted so far, the number of
/// calls that makes the op ids) and the stream of the ids, names and text it draws.
struct Pass<'a> {
    spec: &'a Spec,
    layout: &'a Layout,
    dest: &'a Path,
    rng: SplitMix,
    ids: BTreeMap<usize, NodeId>,
    taken: BTreeSet<NodeId>,
    calls: u64,
    /// Makes this writer's op ids distinct from another shard's.
    infix: String,
}

impl<'a> Pass<'a> {
    fn new(spec: &'a Spec, layout: &'a Layout, dest: &'a Path, rng: SplitMix) -> Self {
        Self {
            spec,
            layout,
            dest,
            rng,
            ids: BTreeMap::new(),
            taken: BTreeSet::new(),
            calls: 0,
            infix: String::new(),
        }
    }

    /// Writes the nodes at the positions `nodes` of the layout through `store`, one by one, with
    /// their history, or with the `create` alone when `bare`.
    fn write(
        &mut self,
        store: &mut CachedCampaign,
        nodes: impl IntoIterator<Item = usize>,
        bare: bool,
    ) -> io::Result<()> {
        for i in nodes {
            self.write_one(store, i, bare)?;
        }
        Ok(())
    }

    fn write_one(&mut self, store: &mut CachedCampaign, i: usize, bare: bool) -> io::Result<()> {
        let taken = &self.taken;
        let id: NodeId =
            mint_id(&mut self.rng, |c: &NodeId| taken.contains(c)).map_err(io::Error::other)?;
        self.taken.insert(id.clone());
        let name = format!("{}-{i}", self.rng.pick(&WORDS));
        let parent = match self.layout.parents.get(i).copied().flatten() {
            None => None,
            Some(p) => Some(self.ids.get(&p).ok_or_else(|| {
                io::Error::other(format!("node {i} was listed before its parent {p}"))
            })?),
        };
        let node = match parent {
            None => dir_node(id.clone(), SLUG, None),
            Some(parent) if self.layout.has_children.get(i).copied().unwrap_or(false) => {
                dir_node(id.clone(), &name, Some(parent))
            }
            Some(parent) => leaf_node(id.clone(), &name, parent),
        };
        let header = producer_header(&self.op_id("create"), Some("create"));
        let created = store
            .create(Request {
                header,
                op: CreateOp {
                    node,
                    position: None,
                },
            })
            .map_err(store_error)?;
        self.ids.insert(i, id.clone());
        if bare || self.spec.history == 1 {
            return Ok(());
        }
        let mut node = stored_node(self.dest, &id)?;
        let mut rev: Rev = created.result.rev;
        for round in 1..self.spec.history {
            amend(&mut node, round, &mut self.rng)?;
            let header = producer_header(&self.op_id("amend"), Some("amend"));
            let done = store
                .replace(Request {
                    header,
                    op: ReplaceOp {
                        expected_rev: Some(rev),
                        node: node.clone(),
                    },
                })
                .map_err(store_error)?;
            rev = done.result.rev;
            if COMMENT_ROUNDS.contains(&round) {
                let text = vec![format!(
                    "{} {} noted",
                    self.rng.pick(&WORDS),
                    self.rng.pick(&WORDS)
                )];
                let header = producer_header(&self.op_id("comment"), None);
                store
                    .comment(Request {
                        header,
                        op: CommentOp {
                            node_id: id.clone(),
                            text,
                        },
                    })
                    .map_err(store_error)?;
            }
        }
        Ok(())
    }

    fn op_id(&mut self, kind: &str) -> String {
        self.calls += 1;
        format!("gen-{kind}-{}{}", self.infix, self.calls)
    }
}

/// Writes the records of `spec` into `dest` through the store, node by node, on one handle.
fn write_campaign(spec: &Spec, dest: &Path, fs: Arc<dyn Fs + Send + Sync>) -> io::Result<()> {
    let nodes = usize::try_from(spec.nodes).map_err(io::Error::other)?;
    let layout = layout(nodes);
    let mut store = open_store(dest, fs, SplitMix::new(spec.seed, 1), 0)?;
    Pass::new(spec, &layout, dest, SplitMix::new(spec.seed, 2)).write(&mut store, 0..nodes, false)
}

/// A cold open of the campaign at `dest` on the plain file system must show no diagnostics.
pub(crate) fn open_cold(dest: &Path) -> io::Result<()> {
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

// ---------------------------------------------------------------------------------------------
// Shards, and their union

/// Shards: two per level-1 subtree (see [`parts`]).
const SHARDS: usize = 2 * FANOUT;

/// The seconds of the store's clock one shard may use: the spine takes the first span, shard `s`
/// the span `s + 1`. A call reads the clock a handful of times and a shard makes about 10 000
/// calls, so a span of 2^17 seconds is far more than a shard needs; the union asserts it.
const SPAN_SECS: u64 = 1 << 17;

/// Aged masters of this many nodes or more are written as shards.
const AGED_SHARDED_FROM: u32 = 1_600;

/// Fresh masters of this many nodes or more are written as shards.
const FRESH_SHARDED_FROM: u32 = 5_000;

/// Whether the campaign is written as shards: `force` says so when the caller decides (the
/// tests do), else the thresholds of the study.
fn sharded(spec: &Spec, force: Option<bool>) -> bool {
    force.unwrap_or(
        spec.nodes
            >= if spec.history > 1 {
                AGED_SHARDED_FROM
            } else {
                FRESH_SHARDED_FROM
            },
    )
}

/// How many shards are written at once, a pure function of what the caller read from the
/// environment: `jobs` (the value of `RDM_BENCH_JOBS`, when set) if it parses as a number, else
/// the lesser of 6 and half the `cores`; never fewer than 1 and never more than the `shards`.
fn workers(shards: usize, cores: usize, jobs: Option<&str>) -> usize {
    jobs.and_then(|jobs| jobs.trim().parse::<usize>().ok())
        .unwrap_or_else(|| (cores / 2).min(6))
        .clamp(1, shards.max(1))
}

/// The worker count of this host: [`workers`] on its cores and its `RDM_BENCH_JOBS`.
fn host_workers(shards: usize) -> usize {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    workers(
        shards,
        cores,
        std::env::var("RDM_BENCH_JOBS").ok().as_deref(),
    )
}

/// The names (`dir/file`) of the record files of `dir`.
fn listed(dir: &Path) -> io::Result<BTreeSet<String>> {
    let mut names = BTreeSet::new();
    for record_dir in RECORD_DIRS {
        for name in record_names(&dir.join(record_dir))? {
            names.insert(format!("{record_dir}/{name}"));
        }
    }
    Ok(names)
}

/// Writes shard `shard` of the campaign of `spec` into `dir` (absent or empty) and returns the
/// names of its spine files. Every record goes through the store.
///
/// The shard replays the spine with the streams and the clock of an unsharded campaign, so every
/// shard's spine is the same files, byte for byte. It then opens the store again, with a stream of
/// its own for the ULIDs, the node ids and the text, and a clock that starts after the spine and
/// after the shards before it, writes the placeholders of its [`Part`] (a `create` each), then its
/// own nodes: its names are its own, and its ULIDs sort after the spine and the shards before it.
/// The placeholders' files are deleted at the end, so `dir` holds the spine and the shard's own
/// records.
pub(crate) fn write_shard(spec: &Spec, shard: usize, dir: &Path) -> io::Result<BTreeSet<String>> {
    prepare(dir)?;
    let nodes = usize::try_from(spec.nodes).map_err(io::Error::other)?;
    let layout = layout(nodes);
    let part = parts(&layout)
        .into_iter()
        .nth(shard)
        .ok_or_else(|| io::Error::other(format!("no shard {shard}")))?;
    let stream = u64::try_from(shard).map_err(io::Error::other)?;
    let mut pass = Pass::new(spec, &layout, dir, SplitMix::new(spec.seed, 2));
    let mut store = open_store(
        dir,
        Arc::new(GenFs::new(dir)),
        SplitMix::new(spec.seed, 1),
        0,
    )?;
    pass.write(&mut store, 0..layout.spine, false)?;
    drop(store);
    let spine = listed(dir)?;
    let mut store = open_store(
        dir,
        Arc::new(GenFs::new(dir)),
        SplitMix::apart(spec.seed, 1_000 + stream),
        (stream + 1) * SPAN_SECS,
    )?;
    pass.rng = SplitMix::apart(spec.seed, 2_000 + stream);
    pass.infix = format!("s{shard}-");
    pass.write(&mut store, part.placeholders.iter().copied(), true)?;
    let placeholders: Vec<String> = listed(dir)?.difference(&spine).cloned().collect();
    pass.write(&mut store, part.nodes.iter().copied(), false)?;
    drop(store);
    for name in placeholders {
        std::fs::remove_file(dir.join(name))?;
    }
    // The writer's scratch is not part of a campaign: no lock, no holder, no tmp, no intent.
    match std::fs::remove_dir_all(dir.join(".rdm")) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    Ok(spine)
}

/// The time in ms of a record named by a ULID (`<ULID>.json`), when it is one.
fn ulid_ms(name: &str) -> Option<u64> {
    let stem = name.rsplit('/').next()?.strip_suffix(".json")?;
    let mut ms = 0u64;
    for c in stem.chars().take(10) {
        ms = (ms << 5) | u64::try_from(ULID_ALPHABET.find(c)?).ok()?;
    }
    Some(ms)
}

/// Whether a record of `record_dir/name` is a ULID inside the clock span that starts `span`
/// spans after the clock's start.
fn in_span(name: &str, span: u64) -> bool {
    let from = (CLOCK_START_SECS + span * SPAN_SECS) * 1000;
    ulid_ms(name).is_some_and(|ms| (from..from + SPAN_SECS * 1000).contains(&ms))
}

/// Merges the shards, each given as its directory and the names of its spine files, into `dest`
/// by renaming every file.
///
/// A file of the spine is in every shard and must be the same bytes: the first copy is kept, the
/// others are compared with it, and a difference fails with the path. Any other name must be new.
/// This is checked before the rename, which would replace a file without a word. The ULIDs of the
/// own records of shard `s` must lie in its clock span, after the spine's and the earlier shards',
/// so that the amendments of the union are in the order they would have had in one campaign.
pub(crate) fn union_shards(dest: &Path, shards: &[(PathBuf, BTreeSet<String>)]) -> io::Result<()> {
    let mut placed: HashSet<String> = HashSet::new();
    let first = shards.first().map(|(_, spine)| spine);
    for (s, (dir, spine)) in shards.iter().enumerate() {
        if Some(spine) != first {
            return Err(invalid_data(format!(
                "the spine of {} is not the spine of the first shard",
                dir.display()
            )));
        }
        let own_span = u64::try_from(s).map_err(io::Error::other)? + 1;
        for record_dir in RECORD_DIRS {
            std::fs::create_dir_all(dest.join(record_dir))?;
            for name in record_names(&dir.join(record_dir))? {
                let key = format!("{record_dir}/{name}");
                let from = dir.join(&key);
                let to = dest.join(&key);
                let of_the_spine = spine.contains(&key);
                if record_dir != "nodes" && !in_span(&name, if of_the_spine { 0 } else { own_span })
                {
                    return Err(invalid_data(format!(
                        "{} is not in the clock span of {}",
                        from.display(),
                        if of_the_spine {
                            "the spine"
                        } else {
                            "its shard"
                        }
                    )));
                }
                if !placed.insert(key) {
                    if !of_the_spine {
                        return Err(invalid_data(format!(
                            "{} is already in the union and is not a spine file",
                            from.display()
                        )));
                    }
                    if std::fs::read(&from)? != std::fs::read(&to)? {
                        return Err(invalid_data(format!(
                            "{} differs from the spine file already in the union",
                            from.display()
                        )));
                    }
                    std::fs::remove_file(&from)?;
                    continue;
                }
                std::fs::rename(&from, &to)?;
            }
        }
    }
    Ok(())
}

/// Writes the campaign of `spec` as shards, a pool of `jobs` at a time, and merges them into
/// `dest`. The shard directories are `<dest>.shards`, a sibling, and are gone when this returns.
fn write_sharded(spec: &Spec, dest: &Path, jobs: usize) -> io::Result<()> {
    if spec.nodes <= u32::try_from(FANOUT).unwrap_or(u32::MAX) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} nodes are too few for {SHARDS} shards", spec.nodes),
        ));
    }
    let mut root = dest.as_os_str().to_os_string();
    root.push(".shards");
    let root = PathBuf::from(root);
    let built = write_pool(spec, &root, jobs).and_then(|shards| union_shards(dest, &shards));
    let removed = std::fs::remove_dir_all(&root);
    built?;
    removed
}

/// Writes every shard under `root`, and returns each shard's directory and spine names.
fn write_pool(
    spec: &Spec,
    root: &Path,
    jobs: usize,
) -> io::Result<Vec<(PathBuf, BTreeSet<String>)>> {
    prepare(root)?;
    let next = AtomicUsize::new(0);
    let failed = AtomicBool::new(false);
    let results: Mutex<Vec<(usize, io::Result<BTreeSet<String>>)>> = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..jobs {
            scope.spawn(|| {
                while !failed.load(Ordering::Relaxed) {
                    let shard = next.fetch_add(1, Ordering::Relaxed);
                    if shard >= SHARDS {
                        break;
                    }
                    let spine = write_shard(spec, shard, &root.join(format!("s{shard:02}")));
                    if spine.is_err() {
                        failed.store(true, Ordering::Relaxed);
                    }
                    results
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push((shard, spine));
                }
            });
        }
    });
    let mut done = results.into_inner().unwrap_or_else(PoisonError::into_inner);
    done.sort_by_key(|(shard, _)| *shard);
    let mut shards = Vec::with_capacity(SHARDS);
    for (shard, spine) in done {
        shards.push((root.join(format!("s{shard:02}")), spine?));
    }
    if shards.len() != SHARDS {
        return Err(io::Error::other("a shard was not written"));
    }
    Ok(shards)
}

/// `generate` on the file system `fs`; also returns the instant the last record was written.
fn generate_on(
    spec: &Spec,
    dest: &Path,
    fs: Arc<dyn Fs + Send + Sync>,
    force: Option<bool>,
    jobs: Option<usize>,
) -> io::Result<(Meta, Instant)> {
    check_spec(spec)?;
    prepare(dest)?;
    let started = Instant::now();
    if sharded(spec, force) {
        write_sharded(spec, dest, jobs.unwrap_or_else(|| host_workers(SHARDS)))?;
    } else {
        write_campaign(spec, dest, fs)?;
    }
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
/// `dest` must be absent or an empty directory. The store is driven one call per record, at
/// `Durability::Process`, on one handle for a campaign below the sharding threshold, and on a pair
/// of handles per shard for a larger one (40 shards written by a pool of workers, then merged into
/// `dest` by renames); the campaign is recounted from the files, hashed, and opened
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
    generate_on(spec, dest, Arc::new(GenFs::new(dest)), None, None)
}

/// `generate` on the plain file system, for the test that holds `GenFs` to the same bytes.
#[cfg(test)]
pub(crate) fn generate_plain(spec: &Spec, dest: &Path) -> io::Result<Meta> {
    generate_on(spec, dest, Arc::new(RealFs), Some(false), None).map(|(meta, _)| meta)
}

/// `generate` with `force` choosing whether to write shards, for the tests that hold the two to the same shape.
#[cfg(test)]
pub(crate) fn generate_with(spec: &Spec, dest: &Path, force: Option<bool>) -> io::Result<Meta> {
    generate_on(spec, dest, Arc::new(GenFs::new(dest)), force, None).map(|(meta, _)| meta)
}

/// `generate` written as shards by exactly `jobs` workers, for the test that the bytes do not
/// depend on the pool.
#[cfg(test)]
pub(crate) fn generate_sharded_by(spec: &Spec, dest: &Path, jobs: usize) -> io::Result<Meta> {
    generate_on(
        spec,
        dest,
        Arc::new(GenFs::new(dest)),
        Some(true),
        Some(jobs),
    )
    .map(|(meta, _)| meta)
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
    fn a_fresh_campaign_written_as_shards_has_the_cell_counts() {
        let spec = Spec {
            nodes: 45,
            history: 1,
            seed: 5,
        };
        let root = tempfile::tempdir().expect("a scratch directory");
        let meta = generate_with(&spec, &root.path().join("c"), Some(true)).expect("shards");
        assert_eq!((meta.nodes, meta.amendments, meta.comments), (45, 45, 0));
        assert!(
            !root.path().join("c.shards").exists(),
            "the shard directories are gone"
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

    fn spec_of(nodes: u32, history: u32) -> Spec {
        Spec {
            nodes,
            history,
            seed: 5,
        }
    }

    #[test]
    fn the_worker_count_is_the_rule_of_the_cores_and_the_environment() {
        // No override: half the cores, at most 6, at least 1, at most the shards.
        assert_eq!(workers(20, 12, None), 6);
        assert_eq!(workers(20, 64, None), 6);
        assert_eq!(workers(20, 8, None), 4);
        assert_eq!(workers(20, 3, None), 1);
        assert_eq!(workers(20, 1, None), 1);
        assert_eq!(workers(20, 0, None), 1);
        assert_eq!(workers(2, 12, None), 2);
        assert_eq!(workers(0, 12, None), 1);
        // RDM_BENCH_JOBS wins when it is a number, spaces ignored, then is clamped to 1..=shards.
        assert_eq!(workers(20, 12, Some("4")), 4);
        assert_eq!(workers(20, 12, Some(" 9 ")), 9);
        assert_eq!(workers(20, 2, Some("12")), 12);
        assert_eq!(workers(20, 12, Some("99")), 20);
        assert_eq!(workers(20, 12, Some("0")), 1);
        // Anything else is ignored, as if it were not set.
        assert_eq!(workers(20, 12, Some("")), 6);
        assert_eq!(workers(20, 12, Some("many")), 6);
        assert_eq!(workers(20, 12, Some("-2")), 6);
        assert_eq!(workers(20, 12, Some("2.5")), 6);
        assert_eq!(workers(20, 8, Some("x")), 4);
    }

    #[test]
    fn the_sharding_threshold_is_1600_aged_and_5000_fresh() {
        assert!(!sharded(&spec_of(1_599, 10), None));
        assert!(sharded(&spec_of(1_600, 10), None));
        assert!(sharded(&spec_of(16_000, 10), None));
        assert!(!sharded(&spec_of(4_999, 1), None));
        assert!(sharded(&spec_of(5_000, 1), None));
        // The aged threshold does not apply to a fresh campaign, nor the fresh to an aged one.
        assert!(!sharded(&spec_of(1_600, 1), None));
        assert!(sharded(&spec_of(1_600, 10), None) && sharded(&spec_of(5_000, 10), None));
        // A caller that decides is obeyed either way.
        assert!(sharded(&spec_of(3, 1), Some(true)));
        assert!(!sharded(&spec_of(16_000, 10), Some(false)));
    }

    /// The depth of node `i`: the length of its chain of parents.
    fn depth_in(layout: &Layout, mut i: usize) -> usize {
        let mut depth = 0;
        while let Some(Some(parent)) = layout.parents.get(i) {
            depth += 1;
            i = *parent;
        }
        depth
    }

    /// `(nodes at each depth)` of the nodes in `which`.
    fn per_depth(layout: &Layout, which: impl Iterator<Item = usize>) -> Vec<usize> {
        let mut counts = Vec::new();
        for i in which {
            let d = depth_in(layout, i);
            if counts.len() <= d {
                counts.resize(d + 1, 0);
            }
            if let Some(c) = counts.get_mut(d) {
                *c += 1;
            }
        }
        counts
    }

    /// The tree, derived by hand from the balanced fill and written out as numbers, not from
    /// `layout()`: 16 000 nodes are the root, 20 level-1 nodes, and 15 979 below them shared as
    /// 799 for each of the first 19 subtrees and 798 for the last (15 979 = 20 x 798 + 19). In a
    /// subtree of `L` nodes below its level-1 node, local nodes 1 to 20 are level 2 (20 nodes),
    /// 21 to 420 level 3 (400 nodes), 421 to `L` level 4 (`L - 420`: 379, or 378 in the last).
    /// Level-3 node `j` has the children `20 j + 1` to `min(20 j + 20, L)`: 18 level-3 nodes per
    /// subtree (21 to 38) have 20, node 39 has 19 (or 18 in the last subtree), the others none.
    #[test]
    fn the_layout_of_16k_nodes_is_the_balanced_fill_to_depth_4() {
        let l = layout(16_000);
        assert_eq!(l.parents.len(), 16_000);
        assert_eq!(l.spine, 21);
        assert_eq!(per_depth(&l, 0..16_000), [1, 20, 400, 8_000, 7_579]);
        // 1 + 20 + 400 directories above level 3, and 19 of the 40 level-3 nodes of each subtree.
        assert_eq!(
            l.has_children.iter().filter(|d| **d).count(),
            1 + 20 + 400 + 20 * 19
        );
        let mut kids = vec![0usize; 16_000];
        for parent in l.parents.iter().flatten() {
            if let Some(k) = kids.get_mut(*parent) {
                *k += 1;
            }
        }
        let histogram = |n: usize| kids.iter().filter(|k| **k == n).count();
        assert_eq!(
            (histogram(20), histogram(19), histogram(18), histogram(0)),
            (1 + 20 + 400 + 20 * 18, 19, 1, 16_000 - 801)
        );
        assert_eq!(l.own.len(), 20);
        for (s, own) in l.own.iter().enumerate() {
            let len = if s < 19 { 799 } else { 798 };
            assert_eq!(own.len(), len, "subtree {s}");
            // Its level-1 node (position s + 1) and its own nodes: 1, 20, 400, then the rest.
            let nodes = std::iter::once(s + 1).chain(own.clone());
            assert_eq!(
                per_depth(&l, nodes),
                [0, 1, 20, 400, len - 420],
                "subtree {s}"
            );
        }
        // Creation order: a parent always comes before its children, subtrees one after the other.
        assert_eq!(l.own.first().map(|r| r.start), Some(21));
        assert_eq!(l.own.last().map(|r| r.end), Some(16_000));
        for (i, parent) in l.parents.iter().enumerate() {
            assert!(parent.is_none_or(|p| p < i), "node {i}");
        }
    }

    #[test]
    fn the_layout_of_500_and_of_a_few_nodes() {
        // 500 = 21 + 479 = 21 + 20 x 23 + 19: 24 below the first 19 level-1 nodes, 23 below the
        // last; 20 at level 2 and the rest (4, or 3) at level 3.
        let l = layout(500);
        assert_eq!(per_depth(&l, 0..500), [1, 20, 400, 79]);
        assert_eq!(l.has_children.iter().filter(|d| **d).count(), 1 + 20 + 20);
        assert_eq!(l.own.iter().map(|r| r.len()).collect::<Vec<_>>(), {
            let mut v = vec![24; 19];
            v.push(23);
            v
        });
        // Below 21 nodes only part of level 1 exists, and the subtrees are empty.
        let l = layout(10);
        assert_eq!(per_depth(&l, 0..10), [1, 9]);
        assert!(l.own.iter().all(|r| r.is_empty()));
        assert_eq!(l.has_children.iter().filter(|d| **d).count(), 1);
        // 21 nodes: the spine and nothing else.
        assert_eq!(per_depth(&layout(21), 0..21), [1, 20]);
    }

    /// The bytes of a merged master do not depend on how many workers wrote its shards.
    #[test]
    fn the_master_hash_is_the_same_for_every_worker_count() {
        let spec = spec_of(45, 10);
        let root = tempfile::tempdir().expect("a scratch directory");
        let metas: Vec<_> = [1usize, 3, 20]
            .iter()
            .map(|jobs| {
                let dest = root.path().join(format!("w{jobs}"));
                (
                    jobs,
                    generate_sharded_by(&spec, &dest, *jobs).expect("sharded"),
                )
            })
            .collect();
        for (jobs, meta) in &metas {
            assert_eq!((meta.nodes, meta.amendments, meta.comments), (45, 450, 90));
            assert_eq!(
                Some(&meta.master_hash),
                metas.first().map(|(_, first)| &first.master_hash),
                "{jobs} workers wrote other bytes"
            );
        }
    }

    /// The shards of 16 000 nodes, by hand: every level-1 subtree holds the level-2 node 1 with
    /// its 20 children and its 379 (378 in the last subtree) grandchildren, and 19 level-2 nodes
    /// with 20 children each. Part 0 is the first (400, or 399, nodes), part 1 the 19 others (399
    /// nodes: 19 x 21), with the one level-2 node of part 0 as its placeholder.
    #[test]
    fn the_parts_of_16k_nodes_are_two_balanced_shards_per_subtree() {
        let l = layout(16_000);
        let shards = parts(&l);
        assert_eq!(shards.len(), SHARDS);
        for (s, own) in l.own.iter().enumerate() {
            let (first, second) = (&shards[2 * s], &shards[2 * s + 1]);
            let big = if s < 19 { 400 } else { 399 };
            assert_eq!(
                (first.nodes.len(), second.nodes.len()),
                (big, 399),
                "subtree {s}"
            );
            assert!(first.placeholders.is_empty(), "subtree {s}");
            assert_eq!(
                second.placeholders,
                [own.start],
                "subtree {s}: level-2 node 1"
            );
            // Part 0 starts with level-2 node 1, then its 20 children, then the level 4.
            assert_eq!(first.nodes.first(), Some(&own.start));
            // Together they are the subtree, once each, parents before children.
            let mut all: Vec<usize> = first.nodes.iter().chain(&second.nodes).copied().collect();
            all.sort_unstable();
            assert_eq!(all, own.clone().collect::<Vec<_>>(), "subtree {s}");
            for part in [first, second] {
                assert!(part.nodes.windows(2).all(|w| w[0] < w[1]));
                let placed: BTreeSet<usize> = part
                    .placeholders
                    .iter()
                    .chain(&part.nodes)
                    .copied()
                    .chain(std::iter::once(s + 1))
                    .collect();
                for i in &part.nodes {
                    let parent = l.parents[*i].expect("a parent");
                    assert!(
                        placed.contains(&parent),
                        "node {i} of subtree {s} lacks its parent"
                    );
                }
            }
        }
    }

    /// 500 nodes: a subtree of 24 is level-2 node 1 with 4 children (5 nodes) and 19 level-2 nodes
    /// alone. Cutting after `k` level-2 nodes leaves `k + 4` in part 0: 12 against 12 at `k = 8`.
    /// The last subtree has 23 (4 under level-2 node 1): `k + 3` against `20 - k`, a gap of 1 at
    /// `k = 8` (11 and 12) and at `k = 9`, of which the first is taken.
    #[test]
    fn the_parts_of_500_nodes_cut_where_the_halves_are_closest() {
        let l = layout(500);
        let shards = parts(&l);
        assert_eq!(shards.len(), SHARDS);
        for (s, own) in l.own.iter().enumerate() {
            let sizes = (shards[2 * s].nodes.len(), shards[2 * s + 1].nodes.len());
            let cut = shards[2 * s + 1].placeholders.len();
            assert_eq!(
                sizes,
                if s < 19 { (12, 12) } else { (11, 12) },
                "subtree {s}"
            );
            assert_eq!(cut, 8, "subtree {s}");
            assert_eq!(
                shards[2 * s + 1].placeholders,
                (own.start..own.start + cut).collect::<Vec<_>>()
            );
        }
        // An empty subtree gives two empty shards (the spine alone), as 45 nodes do for most.
        let few = parts(&layout(22));
        assert!(
            few.iter()
                .skip(2)
                .all(|p| p.nodes.is_empty() && p.placeholders.is_empty())
        );
        assert_eq!(few[0].nodes.len() + few[1].nodes.len(), 1);
    }
}
