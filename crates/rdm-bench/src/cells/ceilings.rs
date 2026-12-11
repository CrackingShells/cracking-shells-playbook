//! The P3 ceilings: the most each option could gain, measured on what the path touches.
//!
//! **A:** list only, and list plus a stat of node files only. **B:** `read_unchecked`, the call a
//! read still makes once the walk is gone. The two stages no option covers: the reverse index after
//! a change (`reverse_index_incremental`) and the plan of a batch applied in one pass (`plan_batch`).
//! **D:** decode through `Value` against typed decode, `rev` with one encode against two, and the
//! digest in MB/s. The compute ceilings run over a preloaded sample of node files, so one iteration
//! is milliseconds, not one file of 20 µs, and they make no system call at all: a signature of zero
//! calls is itself the check that nothing revalidated.
//!
//! **The redesign's three cells** (`ceilings_redesign`). Each is a lower or upper bound, and says which
//! in its own doc: `read_unchecked` can only pass B's 2x gate (B's real floor, the notification drain
//! and the fallback walk, is `store_b_notifications`' measurement); `reverse_index_incremental` times
//! `replace_record` against `ReverseIndex::build` on the same data in the same iteration, the rebuild
//! as the span `ceiling.reverse_index_rebuild`; `plan_batch` times one `Campaign::open` over the node
//! set with ten leaves replaced (a lower bound of a one-pass gain: `open` also validates every node)
//! against the ten sequential `Campaign::insert`s of today's application, as the span
//! `ceiling.plan_ten_inserts`. Both comparators are stage rows of the same run, so each ratio comes
//! from one host, size and session. The deleted `ceiling_read_no_revalidate` timed a map lookup.
//!
//! The two D ceilings (`ceiling_decode_typed`, `ceiling_digest`) were `Unsupported` until the engine
//! exposed its digest and `serde_json` became a dependency (findings D1 and E2 of the design note).
//! `ceiling_digest` compiles only in profile builds, where `digest_for_bench` exists; without the
//! feature it still answers `Unsupported`, which is right, since every ceiling cell is a
//! `build_profile = on` row of `cells_expected.csv`. Both cells check their own output against the
//! work they claim before the first timed iteration, so a cell that stopped doing it fails the run
//! instead of reporting a faster number.
//!
//! **The wide metadata and allocator ceilings** (`cells_ceilings_wide`) measure what each OS could
//! gain from cheaper metadata: `DirEntry` metadata from the listing (all hosts),
//! `GetFileInformationByName` by path (Windows), `getattrlistbulk` (macOS), `statx` as a plain loop
//! and batched through io_uring (Linux), and the `Value` decode under mimalloc. Each metadata cell
//! walks the three record directories through one [`Visit`] callback. A timed iteration hands every
//! file to a [`Sink`]; `prepare` runs the same walk into a [`Collect`] and holds what it saw to the
//! directory listing and to `Fs::stat`, so a cell that read no metadata, skipped a directory or
//! answered with a constant fails the run instead of reporting a faster number. These cells call
//! the OS below `CountingFs`, as the compute ceilings do: their signature is zero counted calls.

use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::fs::ReadDir;
use std::hint::black_box;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

#[cfg(unix)]
use std::os::unix::ffi::OsStrExt;

use rdm_engine::codec::{decode, encode};
use rdm_engine::fs::Fs;
use rdm_engine::links::{Record, ReverseIndex};
use rdm_engine::rev::rev;
use rdm_schema::campaign::Campaign;
use rdm_schema::links::RecordRef;
use rdm_schema::stored::{Amendment, Comment, Directory, Leaf, Node};

use super::{
    Action, Calls, PathDef, Reported, Shape, State, no_step, read, store_error, wrong_state,
};
use crate::countingfs::CountingFs;

/// Node files in the preloaded sample of the compute ceilings.
const SAMPLE: usize = 1000;

/// Calls of the loop of `ceiling_read_unchecked`: `k_inner`, recorded in the row's `k`.
#[cfg(feature = "profile")]
const CALLS: u64 = 100_000;

/// Replacements of the loop of `ceiling_reverse_index_incremental`, recorded in the row's `k`.
const UPDATES: u64 = 10_000;

/// Leaves a batch replaces: the "10" of `write_batch_10`.
const TEN: usize = 10;

/// State of the listing ceilings: where to list, through which counted file system.
pub struct Lists {
    dir: PathBuf,
    fs: Arc<CountingFs>,
    /// The ring of `ceiling_list_statx_uring`, opened in `prepare` so its setup is not timed.
    #[cfg(all(target_os = "linux", feature = "uring"))]
    ring: Option<io_uring::IoUring>,
    /// The buffer `getattrlistbulk` fills, kept across iterations as a reader of a directory would.
    #[cfg(target_os = "macos")]
    bulk: Vec<u8>,
}

/// State of the compute ceilings: a sample of node files as bytes and, for `rev`, decoded.
pub struct Bytes {
    files: Vec<(String, Vec<u8>)>,
    nodes: Vec<Node>,
    /// What the typed decode produced in its last iteration, kept so `prepare` can hold it to the
    /// `Value` decode of the same bytes. The previous iteration's records are dropped when the
    /// next one starts, so the drop stays in the timed work, as it is when a decode is consumed.
    typed: Vec<Node>,
    /// What the digest produced in its last iteration, one hash per file of the sample. Read only
    /// by the profile build's digest cell.
    #[cfg(feature = "profile")]
    digests: Vec<u64>,
    /// Bytes of the sample: what one digest iteration hashes, for its MB/s.
    #[cfg(feature = "profile")]
    total: usize,
}

fn prepare_lists(
    _: &PathDef,
    dir: &Path,
    fs: &Arc<CountingFs>,
    _: u32,
) -> io::Result<(State, Shape)> {
    Ok((State::Lists(lists_of(dir, fs)), read::shape_of(dir)?))
}

fn lists_of(dir: &Path, fs: &Arc<CountingFs>) -> Lists {
    Lists {
        dir: dir.to_path_buf(),
        fs: Arc::clone(fs),
        #[cfg(all(target_os = "linux", feature = "uring"))]
        ring: None,
        #[cfg(target_os = "macos")]
        bulk: Vec::new(),
    }
}

/// The first [`SAMPLE`] node files in the order of their names, as bytes, with the logical names
/// the codec reports in its errors.
fn sample(dir: &Path) -> io::Result<Vec<(String, Vec<u8>)>> {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(dir.join(read::NODES_DIR))? {
        names.push(entry?.file_name().to_string_lossy().into_owned());
    }
    names.sort();
    names
        .into_iter()
        .take(SAMPLE)
        .map(|name| {
            let bytes = std::fs::read(dir.join(read::NODES_DIR).join(&name))?;
            Ok((format!("{}/{name}", read::NODES_DIR), bytes))
        })
        .collect()
}

fn prepare_bytes(
    _: &PathDef,
    dir: &Path,
    _: &Arc<CountingFs>,
    _: u32,
) -> io::Result<(State, Shape)> {
    Ok((
        State::Bytes(bytes_of(sample(dir)?, Vec::new())),
        Shape::default(),
    ))
}

fn bytes_of(files: Vec<(String, Vec<u8>)>, nodes: Vec<Node>) -> Bytes {
    #[cfg(feature = "profile")]
    let total = files.iter().map(|(_, bytes)| bytes.len()).sum();
    Bytes {
        typed: Vec::with_capacity(files.len()),
        #[cfg(feature = "profile")]
        digests: vec![0; files.len()],
        #[cfg(feature = "profile")]
        total,
        files,
        nodes,
    }
}

fn prepare_nodes(
    _: &PathDef,
    dir: &Path,
    _: &Arc<CountingFs>,
    _: u32,
) -> io::Result<(State, Shape)> {
    let files = sample(dir)?;
    let nodes = files
        .iter()
        .map(|(file, bytes)| decode::<Node>(file, bytes).map(|d| d.value))
        .collect::<Result<Vec<_>, _>>()
        .map_err(store_error)?;
    Ok((State::Bytes(bytes_of(files, nodes)), Shape::default()))
}

/// The typed decode's sample, after one iteration of it held to the engine's decode of the same
/// bytes: the two ceilings of option D compare the same work only if they make the same records.
fn prepare_typed(
    def: &PathDef,
    dir: &Path,
    fs: &Arc<CountingFs>,
    iterations: u32,
) -> io::Result<(State, Shape)> {
    let (mut state, shape) = prepare_bytes(def, dir, fs, iterations)?;
    decode_typed(def, &mut state)?;
    let State::Bytes(sample) = &state else {
        return Err(wrong_state("ceiling decode typed"));
    };
    if sample.typed.len() != sample.files.len() {
        return Err(io::Error::other(format!(
            "ceiling decode typed made {} records from {} files",
            sample.typed.len(),
            sample.files.len()
        )));
    }
    for ((file, bytes), typed) in sample.files.iter().zip(&sample.typed) {
        let value = decode::<Node>(file, bytes).map_err(store_error)?.value;
        if *typed != value {
            return Err(io::Error::other(format!(
                "ceiling decode typed: {file} decodes to another record than through Value"
            )));
        }
    }
    Ok((state, shape))
}

/// The digest's sample, after one iteration of it held to the hash of each file taken apart from
/// the cell: a cell that hashed nothing would be the fastest ceiling of all.
#[cfg(feature = "profile")]
fn prepare_digest(
    def: &PathDef,
    dir: &Path,
    fs: &Arc<CountingFs>,
    iterations: u32,
) -> io::Result<(State, Shape)> {
    let (mut state, shape) = prepare_bytes(def, dir, fs, iterations)?;
    digest_bytes(def, &mut state)?;
    let State::Bytes(sample) = &state else {
        return Err(wrong_state("ceiling digest"));
    };
    for ((file, bytes), digest) in sample.files.iter().zip(&sample.digests) {
        if *digest != rdm_engine::cache::digest_for_bench(bytes) {
            return Err(io::Error::other(format!(
                "ceiling digest: {file} was not hashed from its bytes"
            )));
        }
    }
    Ok((state, shape))
}

/// Without the `profile` feature the engine does not expose its digest: nothing is opened, and
/// the iteration says why.
#[cfg(not(feature = "profile"))]
fn prepare_digest(
    _: &PathDef,
    _: &Path,
    _: &Arc<CountingFs>,
    _: u32,
) -> io::Result<(State, Shape)> {
    Ok((State::Nothing, Shape::default()))
}

fn list_only(_: &PathDef, state: &mut State) -> io::Result<()> {
    let State::Lists(lists) = state else {
        return Err(wrong_state("ceiling list only"));
    };
    for name in read::RECORD_DIRS {
        match lists.fs.list_dir(&lists.dir.join(name)) {
            Ok(names) => {
                black_box(names);
            }
            // A fresh campaign has no comment directory: the call was made and counted.
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

fn list_stat_nodes(_: &PathDef, state: &mut State) -> io::Result<()> {
    let State::Lists(lists) = state else {
        return Err(wrong_state("ceiling list and stat of node files"));
    };
    let mut path = lists.dir.join(read::NODES_DIR);
    for name in lists.fs.list_dir(&path)? {
        path.push(name);
        black_box(lists.fs.stat(&path)?);
        path.pop();
    }
    Ok(())
}

/// The call a B read still makes once the walk is gone: the view as of the last read, with no
/// revalidation, used as `warm_read_nochange` uses what it reads. Looped inside the iteration (it
/// is nanoseconds), reported per call. **It can only pass B's 2x gate**: B's real floor adds the
/// notification drain and the fallback walk after an overflow, which `store_b_notifications`
/// measures. Its signature is empty: no list, stat or read.
#[cfg(feature = "profile")]
fn read_unchecked(_: &PathDef, state: &mut State) -> io::Result<()> {
    let State::Warm(warm) = state else {
        return Err(wrong_state("ceiling read unchecked"));
    };
    let started = Instant::now();
    for _ in 0..CALLS {
        black_box(black_box(&warm.handle).read_unchecked_for_bench());
    }
    // CAST: u128 -> f64 and u64 -> f64; the loop is under 104 days and CALLS is far below 2^53.
    let ns = started.elapsed().as_nanos() as f64 / CALLS as f64;
    warm.reported = Some(Reported { ns, lookups: CALLS });
    Ok(())
}

#[cfg(not(feature = "profile"))]
fn read_unchecked(_: &PathDef, _: &mut State) -> io::Result<()> {
    Err(unsupported(
        "ceiling_read_unchecked needs a profile build: the engine exposes the unchecked view to the bench only with the profile feature",
    ))
}

#[cfg(feature = "profile")]
fn prepare_read_unchecked(
    def: &PathDef,
    dir: &Path,
    fs: &Arc<CountingFs>,
    iterations: u32,
) -> io::Result<(State, Shape)> {
    read::prepare_warm(def, dir, fs, iterations)
}

#[cfg(not(feature = "profile"))]
fn prepare_read_unchecked(
    _: &PathDef,
    _: &Path,
    _: &Arc<CountingFs>,
    _: u32,
) -> io::Result<(State, Shape)> {
    Ok((State::Nothing, Shape::default()))
}

/// State of the two derived-view ceilings: what a read leaves in memory, copied out of the warm
/// handle so no iteration reads, revalidates or touches a file.
pub struct Derived {
    campaign: Campaign,
    comments: Vec<Comment>,
    amendments: Vec<Amendment>,
    /// A node whose record holds a link, so the incremental update has an entry to drop and add.
    changed: Node,
    /// The [`TEN`] leaves a batch replaces, each already edited.
    tens: Vec<Node>,
    reported: Option<Reported>,
}

impl Derived {
    pub(super) fn reported(&self) -> Option<Reported> {
        self.reported
    }

    fn rebuilt(&self) -> ReverseIndex {
        ReverseIndex::build(&self.campaign, &self.comments, &self.amendments)
    }

    /// The nodes of the campaign with the ten replaced: the input of the one-pass open. Made outside
    /// the timed work, as today's `run.clone` is a stage of its own.
    fn nodes_with_tens(&self) -> Vec<Node> {
        let mut nodes: std::collections::BTreeMap<_, _> = self
            .campaign
            .nodes()
            .map(|n| (n.id().clone(), n.clone()))
            .collect();
        for node in &self.tens {
            nodes.insert(node.id().clone(), node.clone());
        }
        nodes.into_values().collect()
    }

    fn one_pass(&self) -> io::Result<Campaign> {
        Campaign::open(self.nodes_with_tens(), self.campaign.slug())
            .map(|opened| opened.campaign)
            .map_err(store_error)
    }

    fn sequential(&self) -> Campaign {
        let mut each = self.campaign.clone();
        for node in &self.tens {
            each.insert(node.clone());
        }
        each
    }
}

/// Open a warm handle, copy what its read left in memory, and give the handle back to the session.
fn prepare_derived(
    def: &PathDef,
    dir: &Path,
    fs: &Arc<CountingFs>,
    iterations: u32,
) -> io::Result<(State, Shape)> {
    let (state, shape) = read::prepare_warm(def, dir, fs, iterations)?;
    let State::Warm(mut warm) = state else {
        return Err(wrong_state("ceiling derived views"));
    };
    let store = warm.handle.read().map_err(store_error)?;
    let campaign = store.campaign().clone();
    let comments: Vec<Comment> = store.comments().values().cloned().collect();
    let amendments: Vec<Amendment> = store.amendments().values().cloned().collect();
    read::give_back(*warm);
    let index = ReverseIndex::build(&campaign, &comments, &amendments);
    let changed = index
        .entries()
        .flat_map(|(_, referrers)| referrers)
        .find_map(|r| match &r.from {
            RecordRef::Node(id) => campaign.get(id).cloned(),
            RecordRef::Comment(_) | RecordRef::Amendment(_) => None,
        })
        .or_else(|| campaign.nodes().next().cloned())
        .ok_or_else(|| io::Error::other("the campaign has no node"))?;
    let tens: Vec<Node> = campaign
        .nodes()
        .filter_map(|n| match n {
            Node::Leaf(leaf) => Some(leaf),
            Node::Directory(_) => None,
        })
        .take(TEN)
        .map(|leaf| {
            let mut edited = leaf.clone();
            edited.title.push_str(" edited");
            Node::Leaf(edited)
        })
        .collect();
    if tens.len() < TEN {
        return Err(io::Error::other(format!(
            "the campaign has {} leaves, a batch replaces {TEN}",
            tens.len()
        )));
    }
    let derived = Derived {
        campaign,
        comments,
        amendments,
        changed,
        tens,
        reported: None,
    };
    Ok((State::Derived(Box::new(derived)), shape))
}

/// The derived-view state, held before the first timed iteration to the work the cell claims: the
/// incremental update of one record leaves the index the rebuild makes.
fn prepare_reverse(
    def: &PathDef,
    dir: &Path,
    fs: &Arc<CountingFs>,
    iterations: u32,
) -> io::Result<(State, Shape)> {
    let (state, shape) = prepare_derived(def, dir, fs, iterations)?;
    let State::Derived(derived) = &state else {
        return Err(wrong_state("ceiling reverse index"));
    };
    let built = derived.rebuilt();
    let from = RecordRef::Node(derived.changed.id().clone());
    let mut each = built.clone();
    each.replace_record(from.clone(), None);
    each.replace_record(from, Some(&Record::Node(&derived.changed)));
    if each != built {
        return Err(io::Error::other(
            "ceiling reverse index: dropping and adding one record did not leave the rebuilt index",
        ));
    }
    Ok((state, shape))
}

/// The derived-view state, held to the work the cell claims: the one-pass open and the ten
/// sequential inserts make the same campaign, and it is not the one before the batch.
fn prepare_plan(
    def: &PathDef,
    dir: &Path,
    fs: &Arc<CountingFs>,
    iterations: u32,
) -> io::Result<(State, Shape)> {
    let (state, shape) = prepare_derived(def, dir, fs, iterations)?;
    let State::Derived(derived) = &state else {
        return Err(wrong_state("ceiling plan batch"));
    };
    let sequential = derived.sequential();
    if derived.one_pass()? != sequential {
        return Err(io::Error::other(
            "ceiling plan batch: one pass and ten inserts made different campaigns",
        ));
    }
    if sequential == derived.campaign {
        return Err(io::Error::other(
            "ceiling plan batch: the ten replacements left the campaign as it was",
        ));
    }
    Ok((state, shape))
}

/// The reverse index after one changed record: `replace_record` looped, reported per update. In the
/// same iteration the full rebuild of the index runs once on the same data, as the span
/// `ceiling.reverse_index_rebuild`, so the ratio is of one host, size and session. The rebuild is
/// given the copies of comments and amendments the state holds, where today's stage collects them
/// again, so the comparator is slightly below today's stage: the gain read from it is a lower bound.
fn reverse_index_incremental(_: &PathDef, state: &mut State) -> io::Result<()> {
    let State::Derived(derived) = state else {
        return Err(wrong_state("ceiling reverse index"));
    };
    let mut index = {
        rdm_engine::span!(rdm_engine::span::COMPUTE, "ceiling.reverse_index_rebuild");
        black_box(derived.rebuilt())
    };
    let from = RecordRef::Node(derived.changed.id().clone());
    let record = Record::Node(&derived.changed);
    let started = Instant::now();
    for _ in 0..UPDATES {
        index.replace_record(black_box(from.clone()), Some(&black_box(record)));
    }
    // CAST: u128 -> f64 and u64 -> f64; the loop is under 104 days and UPDATES is far below 2^53.
    let ns = started.elapsed().as_nanos() as f64 / UPDATES as f64;
    black_box(&index);
    derived.reported = Some(Reported {
        ns,
        lookups: UPDATES,
    });
    Ok(())
}

/// A batch of ten replaced leaves applied in one pass: one `Campaign::open` over the node set, which
/// is **a lower bound of the one-pass gain**, since `open` also validates every node. In the same
/// iteration the ten sequential `Campaign::insert`s of today's application run on a clone, as the
/// span `ceiling.plan_ten_inserts`. A pass of the bound (the open is well below the inserts) says a
/// one-pass application can gain at least that much; a fail says the bound is too coarse to decide,
/// not that a one-pass would not gain, because its real cost is below `open`'s.
fn plan_batch(_: &PathDef, state: &mut State) -> io::Result<()> {
    let State::Derived(derived) = state else {
        return Err(wrong_state("ceiling plan batch"));
    };
    let nodes = derived.nodes_with_tens();
    let started = Instant::now();
    let opened = Campaign::open(black_box(nodes), derived.campaign.slug()).map_err(store_error)?;
    // CAST: u128 -> f64; an open is under 104 days.
    let ns = started.elapsed().as_nanos() as f64;
    black_box(&opened);
    let mut each = derived.campaign.clone();
    {
        rdm_engine::span!(rdm_engine::span::COMPUTE, "ceiling.plan_ten_inserts");
        for node in &derived.tens {
            each.insert(node.clone());
        }
        black_box(&each);
    }
    derived.reported = Some(Reported { ns, lookups: 1 });
    Ok(())
}

fn decode_value(_: &PathDef, state: &mut State) -> io::Result<()> {
    let State::Bytes(sample) = state else {
        return Err(wrong_state("ceiling decode through Value"));
    };
    for (file, bytes) in &sample.files {
        black_box(decode::<Node>(file, bytes).map_err(store_error)?);
    }
    Ok(())
}

/// `rev` with one encode: the node is encoded once, inside `rev`.
fn rev_one(_: &PathDef, state: &mut State) -> io::Result<()> {
    let State::Bytes(sample) = state else {
        return Err(wrong_state("ceiling rev with one encode"));
    };
    for node in &sample.nodes {
        black_box(rev(node));
    }
    Ok(())
}

/// `rev` with two encodes: the canonical text is encoded for the file, then `rev` encodes it again.
/// This is what the write path does today.
fn rev_two(_: &PathDef, state: &mut State) -> io::Result<()> {
    let State::Bytes(sample) = state else {
        return Err(wrong_state("ceiling rev with two encodes"));
    };
    for node in &sample.nodes {
        black_box(encode(node));
        black_box(rev(node));
    }
    Ok(())
}

/// A node from its bytes straight into the types the engine decodes into, with no `Value` in
/// between. `Node` has no `Deserialize` (the engine reads `kind` from a `Value` to choose), so a
/// leaf is tried first and a directory after it: a directory fails the leaf at its `kind`, the
/// third field, before the rest of the file is read.
fn typed_node(bytes: &[u8]) -> serde_json::Result<Node> {
    match serde_json::from_slice::<Leaf>(bytes) {
        Ok(leaf) => Ok(Node::Leaf(leaf)),
        Err(_) => serde_json::from_slice::<Directory>(bytes).map(Node::Directory),
    }
}

/// The sample decoded straight into the record types: the same records as [`decode_value`], by
/// the shorter way. The scan for unknown keys, which the engine's decode also makes, is not part
/// of this ceiling.
fn decode_typed(_: &PathDef, state: &mut State) -> io::Result<()> {
    let State::Bytes(sample) = state else {
        return Err(wrong_state("ceiling decode typed"));
    };
    sample.typed.clear();
    for (file, bytes) in &sample.files {
        let node =
            typed_node(black_box(bytes)).map_err(|e| io::Error::other(format!("{file}: {e}")))?;
        sample.typed.push(node);
    }
    black_box(&sample.typed);
    Ok(())
}

/// The cache's own hash over the bytes of the sample, with the bytes counted on the span so the
/// profile reports MB/s (bytes over the span's seconds, as for every stage).
#[cfg(feature = "profile")]
fn digest_bytes(_: &PathDef, state: &mut State) -> io::Result<()> {
    let State::Bytes(sample) = state else {
        return Err(wrong_state("ceiling digest"));
    };
    rdm_engine::span!(
        rdm_engine::span::COMPUTE,
        "ceiling.digest",
        bytes = sample.total
    );
    for ((_, bytes), digest) in sample.files.iter().zip(sample.digests.iter_mut()) {
        *digest = rdm_engine::cache::digest_for_bench(black_box(bytes));
    }
    black_box(&sample.digests);
    Ok(())
}

#[cfg(not(feature = "profile"))]
fn digest_bytes(_: &PathDef, _: &mut State) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "ceiling_digest needs a profile build: the engine exposes its digest to the bench only with the profile feature",
    ))
}

/// What a metadata walk reports for one file: the record directory it is in, its name, its size
/// and its mtime in ns since the Unix epoch.
trait Visit {
    fn file(&mut self, dir: &'static str, name: &OsStr, size: u64, mtime_ns: i128);
}

/// The timed iteration's consumer: the result is used, as `black_box` consumes the other cells'.
struct Sink;

impl Visit for Sink {
    fn file(&mut self, dir: &'static str, name: &OsStr, size: u64, mtime_ns: i128) {
        black_box((dir, name, size, mtime_ns));
    }
}

/// `prepare`'s consumer: every file the walk reached, kept to be held to the directory and `Fs::stat`.
#[derive(Default)]
struct Collect(Vec<(&'static str, OsString, u64, i128)>);

impl Visit for Collect {
    fn file(&mut self, dir: &'static str, name: &OsStr, size: u64, mtime_ns: i128) {
        self.0.push((dir, name.to_owned(), size, mtime_ns));
    }
}

/// A walk of the three record directories: the code of one cell, run against a [`Visit`].
type Walk<V> = fn(&mut Lists, &mut V) -> io::Result<()>;

/// `t` in ns since the Unix epoch, negative before it.
fn ns_of(t: SystemTime) -> i128 {
    match t.duration_since(UNIX_EPOCH) {
        Ok(after) => i128::try_from(after.as_nanos()).unwrap_or(i128::MAX),
        Err(before) => -i128::try_from(before.duration().as_nanos()).unwrap_or(i128::MAX),
    }
}

/// The entries of `dir`, or `None` where the directory does not exist: a fresh campaign has no
/// comment directory.
fn read_dir_if_present(dir: &Path) -> io::Result<Option<ReadDir>> {
    match std::fs::read_dir(dir) {
        Ok(entries) => Ok(Some(entries)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn unsupported(reason: &str) -> io::Error {
    io::Error::new(io::ErrorKind::Unsupported, reason.to_owned())
}

/// Run `walk` into a [`Collect`] and hold it to the work the cell claims: every file of the three
/// record directories was visited exactly once, and the size and mtime it read are those of
/// `Fs::stat` for the same file.
fn check_walk(what: &str, lists: &mut Lists, shape: &Shape, walk: Walk<Collect>) -> io::Result<()> {
    let mut seen = Collect::default();
    walk(lists, &mut seen)?;
    let mut expected = BTreeSet::new();
    for dir in read::RECORD_DIRS {
        if let Some(entries) = read_dir_if_present(&lists.dir.join(dir))? {
            for entry in entries {
                expected.insert((dir, entry?.file_name()));
            }
        }
    }
    let visited: BTreeSet<_> = seen
        .0
        .iter()
        .map(|(dir, name, _, _)| (*dir, name.clone()))
        .collect();
    if visited.len() != seen.0.len() {
        return Err(io::Error::other(format!(
            "{what}: a file was visited twice ({} visits, {} distinct files)",
            seen.0.len(),
            visited.len()
        )));
    }
    if visited != expected {
        return Err(io::Error::other(format!(
            "{what}: visited {} of the {} files of the record directories",
            visited.intersection(&expected).count(),
            expected.len()
        )));
    }
    if u64::try_from(seen.0.len()).ok() != Some(shape.files()) {
        return Err(io::Error::other(format!(
            "{what}: visited {} files, the campaign has {}",
            seen.0.len(),
            shape.files()
        )));
    }
    for (dir, name, size, mtime_ns) in &seen.0 {
        let path = lists.dir.join(dir).join(name);
        let stat = lists.fs.stat(&path)?;
        if *size != stat.size || *mtime_ns != ns_of(stat.mtime) {
            return Err(io::Error::other(format!(
                "{what}: {} reads size {size}, mtime {mtime_ns} ns; Fs::stat says size {}, mtime {} ns",
                path.display(),
                stat.size,
                ns_of(stat.mtime)
            )));
        }
    }
    Ok(())
}

/// Open the run copy for a metadata cell: `setup` readies what the cell needs beyond the listing
/// (a ring, a resolved API; an error of kind `Unsupported` ends the cell with its reason), then one
/// walk is held to its own output.
fn prepare_walk(
    dir: &Path,
    fs: &Arc<CountingFs>,
    what: &str,
    setup: fn(&mut Lists) -> io::Result<()>,
    walk: Walk<Collect>,
) -> io::Result<(State, Shape)> {
    let mut lists = lists_of(dir, fs);
    setup(&mut lists)?;
    let shape = read::shape_of(dir)?;
    check_walk(what, &mut lists, &shape, walk)?;
    Ok((State::Lists(lists), shape))
}

fn run_sink(state: &mut State, what: &str, walk: Walk<Sink>) -> io::Result<()> {
    let State::Lists(lists) = state else {
        return Err(wrong_state(what));
    };
    walk(lists, &mut Sink)
}

fn no_setup(_: &mut Lists) -> io::Result<()> {
    Ok(())
}

/// `read_dir` of each record directory and `DirEntry::metadata()` of each entry. On Windows the
/// enumeration already carries size and times, so the call makes no system call of its own; on
/// Unix it is one `lstat` per file.
fn walk_list_with_meta<V: Visit>(lists: &mut Lists, visit: &mut V) -> io::Result<()> {
    for dir in read::RECORD_DIRS {
        let Some(entries) = read_dir_if_present(&lists.dir.join(dir))? else {
            continue;
        };
        for entry in entries {
            let entry = entry?;
            let meta = entry.metadata()?;
            visit.file(dir, &entry.file_name(), meta.len(), ns_of(meta.modified()?));
        }
    }
    Ok(())
}

fn prepare_list_with_meta(
    _: &PathDef,
    dir: &Path,
    fs: &Arc<CountingFs>,
    _: u32,
) -> io::Result<(State, Shape)> {
    prepare_walk(
        dir,
        fs,
        "ceiling list with metadata",
        no_setup,
        walk_list_with_meta::<Collect>,
    )
}

fn list_with_meta(_: &PathDef, state: &mut State) -> io::Result<()> {
    run_sink(
        state,
        "ceiling list with metadata",
        walk_list_with_meta::<Sink>,
    )
}

/// The Windows API of `ceiling_stat_by_name`, resolved at run time: no `windows-sys` release binds
/// `GetFileInformationByName` (0.61.2 and 0.101.0 checked on 2026-12-07). Declared from Microsoft's
/// documentation: `GetFileInformationByName` (winbase.h), `FILE_INFO_BY_NAME_CLASS`
/// (minwinbase.h, `FileStatBasicByNameInfo` is the fourth member, 3) and
/// `FILE_STAT_BASIC_INFORMATION` (ntifs.h).
#[cfg(windows)]
mod by_name {
    use std::ffi::c_void;
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::sync::OnceLock;

    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};

    /// `FileStatBasicByNameInfo`: members count from 0 in `FILE_INFO_BY_NAME_CLASS`.
    const FILE_STAT_BASIC_BY_NAME_INFO: i32 = 3;
    /// Windows 11 24H2: the first build that has the function.
    pub const MIN_BUILD: u32 = 26100;
    /// 100 ns intervals between 1601-01-01 and 1970-01-01.
    const EPOCH_DIFF_100NS: i128 = 116_444_736_000_000_000;

    /// `FILE_STAT_BASIC_INFORMATION`: times are 100 ns intervals since 1601.
    #[repr(C)]
    #[derive(Default)]
    struct FileStatBasicInformation {
        file_id: i64,
        creation_time: i64,
        last_access_time: i64,
        last_write_time: i64,
        change_time: i64,
        allocation_size: i64,
        end_of_file: i64,
        file_attributes: u32,
        reparse_tag: u32,
        number_of_links: u32,
        device_type: u32,
        device_characteristics: u32,
        reserved: u32,
        volume_serial_number: i64,
        file_id_128: [u8; 16],
    }
    const _: () = assert!(size_of::<FileStatBasicInformation>() == 104);

    /// `RTL_OSVERSIONINFOW`.
    #[repr(C)]
    struct OsVersionInfo {
        size: u32,
        major: u32,
        minor: u32,
        build: u32,
        platform: u32,
        csd: [u16; 128],
    }

    type GetFileInformationByName =
        unsafe extern "system" fn(*const u16, i32, *mut c_void, u32) -> i32;
    type RtlGetVersion = unsafe extern "system" fn(*mut OsVersionInfo) -> i32;

    /// The function, or why this host cannot answer: the build is older than [`MIN_BUILD`] (checked
    /// by build number through `RtlGetVersion`, which does not lie to an unmanifested process as
    /// `GetVersionEx` does) or kernel32 does not export it.
    pub struct Api(GetFileInformationByName);

    static API: OnceLock<Result<Api, String>> = OnceLock::new();

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn build_number() -> Result<u32, String> {
        let ntdll = wide("ntdll.dll");
        // SAFETY: `ntdll` is a NUL-terminated UTF-16 string that outlives the call; ntdll is loaded
        // in every process, and the returned handle is only passed to `GetProcAddress`.
        let module = unsafe { GetModuleHandleW(ntdll.as_ptr()) };
        if module.is_null() {
            return Err("ntdll.dll is not loaded".to_owned());
        }
        // SAFETY: `module` is a live module handle and the name is a NUL-terminated ASCII string.
        let Some(found) = (unsafe { GetProcAddress(module, c"RtlGetVersion".as_ptr().cast()) })
        else {
            return Err("ntdll does not export RtlGetVersion".to_owned());
        };
        // SAFETY: `RtlGetVersion` has the signature `NTSTATUS (PRTL_OSVERSIONINFOW)`; the two
        // function-pointer types differ only in signature.
        let rtl_get_version: RtlGetVersion = unsafe {
            std::mem::transmute::<unsafe extern "system" fn() -> isize, RtlGetVersion>(found)
        };
        let mut info = OsVersionInfo {
            size: u32::try_from(size_of::<OsVersionInfo>()).unwrap_or(0),
            major: 0,
            minor: 0,
            build: 0,
            platform: 0,
            csd: [0; 128],
        };
        // SAFETY: `info` is a valid `RTL_OSVERSIONINFOW` with its size field set, live for the call.
        let status = unsafe { rtl_get_version(&mut info) };
        if status == 0 {
            Ok(info.build)
        } else {
            Err(format!("RtlGetVersion failed with NTSTATUS {status:#x}"))
        }
    }

    fn resolve_uncached() -> Result<Api, String> {
        let build = build_number()?;
        if build < MIN_BUILD {
            return Err(format!(
                "GetFileInformationByName needs Windows 11 24H2 (build {MIN_BUILD}) or later; this host is build {build}"
            ));
        }
        let kernel32 = wide("kernel32.dll");
        // SAFETY: `kernel32` is a NUL-terminated UTF-16 string that outlives the call; kernel32 is
        // loaded in every process.
        let module = unsafe { GetModuleHandleW(kernel32.as_ptr()) };
        if module.is_null() {
            return Err("kernel32.dll is not loaded".to_owned());
        }
        // SAFETY: `module` is a live module handle and the name is a NUL-terminated ASCII string.
        let Some(found) =
            (unsafe { GetProcAddress(module, c"GetFileInformationByName".as_ptr().cast()) })
        else {
            return Err(format!(
                "kernel32 on build {build} does not export GetFileInformationByName"
            ));
        };
        // SAFETY: the documented signature is `BOOL (PCWSTR, FILE_INFO_BY_NAME_CLASS, PVOID, ULONG)`;
        // the two function-pointer types differ only in signature.
        Ok(Api(unsafe {
            std::mem::transmute::<unsafe extern "system" fn() -> isize, GetFileInformationByName>(
                found,
            )
        }))
    }

    /// The function, resolved once.
    ///
    /// # Errors
    ///
    /// Returns `Unsupported` with the reason when the build is older or the export is missing.
    pub fn resolve() -> io::Result<&'static Api> {
        API.get_or_init(resolve_uncached)
            .as_ref()
            .map_err(|reason| super::unsupported(reason))
    }

    impl Api {
        /// `(size, mtime in ns since the Unix epoch)` of `path`, with `wide` as the scratch buffer
        /// of its UTF-16 form. No handle is opened.
        pub fn stat(&self, path: &Path, wide: &mut Vec<u16>) -> io::Result<(u64, i128)> {
            wide.clear();
            wide.extend(path.as_os_str().encode_wide());
            wide.push(0);
            let mut info = FileStatBasicInformation::default();
            // SAFETY: `wide` is NUL-terminated and live for the call; `info` is a writable
            // `FILE_STAT_BASIC_INFORMATION` and the size passed is its size.
            let ok = unsafe {
                (self.0)(
                    wide.as_ptr(),
                    FILE_STAT_BASIC_BY_NAME_INFO,
                    std::ptr::from_mut(&mut info).cast(),
                    u32::try_from(size_of::<FileStatBasicInformation>()).unwrap_or(0),
                )
            };
            if ok == 0 {
                return Err(io::Error::last_os_error());
            }
            let size = u64::try_from(info.end_of_file).unwrap_or(0);
            let mtime = (i128::from(info.last_write_time) - EPOCH_DIFF_100NS) * 100;
            Ok((size, mtime))
        }
    }
}

/// `GetFileInformationByName` for every file, by path: the names come from `read_dir`, which
/// reads none of their metadata, so the stat is the call under test. No handle is opened.
#[cfg(windows)]
fn walk_stat_by_name<V: Visit>(lists: &mut Lists, visit: &mut V) -> io::Result<()> {
    let api = by_name::resolve()?;
    let mut wide = Vec::new();
    for dir in read::RECORD_DIRS {
        let root = lists.dir.join(dir);
        let Some(entries) = read_dir_if_present(&root)? else {
            continue;
        };
        for entry in entries {
            let file = entry?.file_name();
            let (size, mtime_ns) = api.stat(&root.join(&file), &mut wide)?;
            visit.file(dir, &file, size, mtime_ns);
        }
    }
    Ok(())
}

#[cfg(windows)]
fn setup_stat_by_name(_: &mut Lists) -> io::Result<()> {
    by_name::resolve().map(|_| ())
}

#[cfg(windows)]
fn prepare_stat_by_name(
    _: &PathDef,
    dir: &Path,
    fs: &Arc<CountingFs>,
    _: u32,
) -> io::Result<(State, Shape)> {
    prepare_walk(
        dir,
        fs,
        "ceiling stat by name",
        setup_stat_by_name,
        walk_stat_by_name::<Collect>,
    )
}

#[cfg(windows)]
fn stat_by_name(_: &PathDef, state: &mut State) -> io::Result<()> {
    run_sink(state, "ceiling stat by name", walk_stat_by_name::<Sink>)
}

#[cfg(not(windows))]
fn prepare_stat_by_name(
    _: &PathDef,
    _: &Path,
    _: &Arc<CountingFs>,
    _: u32,
) -> io::Result<(State, Shape)> {
    Err(unsupported(
        "ceiling_stat_by_name is GetFileInformationByName: Windows only",
    ))
}

#[cfg(not(windows))]
use no_step as stat_by_name;

/// Bytes `getattrlistbulk` may fill per call: 128 KiB holds about a thousand entries of this
/// campaign's names, so a directory of 20 000 files is some twenty calls.
#[cfg(target_os = "macos")]
const BULK_BUF: usize = 128 * 1024;

/// `fsobj_type_t` `VREG`, a regular file (`sys/vnode.h`).
#[cfg(target_os = "macos")]
const VREG: u32 = 1;

/// `N` bytes at `at`, or an error naming the short buffer: the kernel's reply is parsed with no
/// unchecked indexing.
#[cfg(target_os = "macos")]
fn field<const N: usize>(buf: &[u8], at: usize) -> io::Result<[u8; N]> {
    at.checked_add(N)
        .and_then(|end| buf.get(at..end))
        .and_then(|bytes| <[u8; N]>::try_from(bytes).ok())
        .ok_or_else(|| io::Error::other("getattrlistbulk: an entry runs past its buffer"))
}

/// One `getattrlistbulk` entry: length, the returned-attributes set, then name, object type and
/// modification time (common attributes in bit order) and the data length (file attribute).
/// Regular files are passed to `visit`; the rest are not records.
#[cfg(target_os = "macos")]
fn bulk_entry<V: Visit>(entry: &[u8], dir: &'static str, visit: &mut V) -> io::Result<()> {
    let returned_common = u32::from_ne_bytes(field(entry, 4)?);
    let returned_file = u32::from_ne_bytes(field(entry, 16)?);
    let wanted = libc::ATTR_CMN_NAME | libc::ATTR_CMN_OBJTYPE | libc::ATTR_CMN_MODTIME;
    if returned_common & wanted != wanted {
        return Err(io::Error::other(
            "getattrlistbulk: an entry came back without its name, type or mtime",
        ));
    }
    let name_at: i32 = 24;
    let at = usize::try_from(name_at).unwrap_or(0);
    let name_off = i32::from_ne_bytes(field(entry, at)?);
    let name_len = u32::from_ne_bytes(field(entry, at + 4)?);
    let kind = u32::from_ne_bytes(field(entry, at + 8)?);
    if kind != VREG {
        return Ok(());
    }
    let secs = i64::from_ne_bytes(field(entry, at + 12)?);
    let nanos = i64::from_ne_bytes(field(entry, at + 20)?);
    if returned_file & libc::ATTR_FILE_DATALENGTH == 0 {
        return Err(io::Error::other(
            "getattrlistbulk: a file came back without its data length",
        ));
    }
    let size = i64::from_ne_bytes(field(entry, at + 28)?);
    // The name is at `attr_dataoffset` bytes from the reference itself, NUL included in its length.
    let start = usize::try_from(name_at.saturating_add(name_off))
        .map_err(|_| io::Error::other("getattrlistbulk: a name offset before its entry"))?;
    let end = start + usize::try_from(name_len.saturating_sub(1)).unwrap_or(0);
    let name = entry
        .get(start..end)
        .ok_or_else(|| io::Error::other("getattrlistbulk: a name runs past its entry"))?;
    visit.file(
        dir,
        OsStr::from_bytes(name),
        u64::try_from(size).unwrap_or(0),
        i128::from(secs) * 1_000_000_000 + i128::from(nanos),
    );
    Ok(())
}

/// `getattrlistbulk` per directory: names, object type, mtime and data length for as many entries
/// as the buffer holds, in one call per buffer.
#[cfg(target_os = "macos")]
fn walk_list_bulk_attr<V: Visit>(lists: &mut Lists, visit: &mut V) -> io::Result<()> {
    use std::os::fd::AsRawFd;

    let mut wanted = libc::attrlist {
        bitmapcount: libc::ATTR_BIT_MAP_COUNT,
        reserved: 0,
        commonattr: libc::ATTR_CMN_RETURNED_ATTRS
            | libc::ATTR_CMN_NAME
            | libc::ATTR_CMN_OBJTYPE
            | libc::ATTR_CMN_MODTIME,
        volattr: 0,
        dirattr: 0,
        fileattr: libc::ATTR_FILE_DATALENGTH,
        forkattr: 0,
    };
    if lists.bulk.len() != BULK_BUF {
        lists.bulk = vec![0; BULK_BUF];
    }
    for dir in read::RECORD_DIRS {
        let handle = match std::fs::File::open(lists.dir.join(dir)) {
            Ok(handle) => handle,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        };
        loop {
            // SAFETY: `handle` is an open directory descriptor; `wanted` is a valid `attrlist`
            // and the buffer is writable for exactly the length passed, all live for the call.
            let made = unsafe {
                libc::getattrlistbulk(
                    handle.as_raw_fd(),
                    std::ptr::from_mut(&mut wanted).cast(),
                    lists.bulk.as_mut_ptr().cast(),
                    lists.bulk.len(),
                    0,
                )
            };
            if made < 0 {
                return Err(io::Error::last_os_error());
            }
            if made == 0 {
                break;
            }
            let mut at = 0;
            for _ in 0..made {
                let length =
                    usize::try_from(u32::from_ne_bytes(field(&lists.bulk, at)?)).unwrap_or(0);
                let entry = lists
                    .bulk
                    .get(at..at + length)
                    .ok_or_else(|| io::Error::other("getattrlistbulk: an entry past the reply"))?;
                bulk_entry(entry, dir, visit)?;
                at += length;
            }
        }
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn setup_bulk(lists: &mut Lists) -> io::Result<()> {
    lists.bulk = vec![0; BULK_BUF];
    Ok(())
}

#[cfg(target_os = "macos")]
fn prepare_list_bulk_attr(
    _: &PathDef,
    dir: &Path,
    fs: &Arc<CountingFs>,
    _: u32,
) -> io::Result<(State, Shape)> {
    prepare_walk(
        dir,
        fs,
        "ceiling list bulk attributes",
        setup_bulk,
        walk_list_bulk_attr::<Collect>,
    )
}

#[cfg(target_os = "macos")]
fn list_bulk_attr(_: &PathDef, state: &mut State) -> io::Result<()> {
    run_sink(
        state,
        "ceiling list bulk attributes",
        walk_list_bulk_attr::<Sink>,
    )
}

#[cfg(not(target_os = "macos"))]
fn prepare_list_bulk_attr(
    _: &PathDef,
    _: &Path,
    _: &Arc<CountingFs>,
    _: u32,
) -> io::Result<(State, Shape)> {
    Err(unsupported(
        "ceiling_list_bulk_attr is getattrlistbulk: macOS only",
    ))
}

#[cfg(not(target_os = "macos"))]
use no_step as list_bulk_attr;

/// What `statx` is asked for: the two fields the revalidation compares.
#[cfg(target_os = "linux")]
const STATX_MASK: u32 = libc::STATX_SIZE | libc::STATX_MTIME;

#[cfg(target_os = "linux")]
fn statx_ns(ts: &libc::statx_timestamp) -> i128 {
    i128::from(ts.tv_sec) * 1_000_000_000 + i128::from(ts.tv_nsec)
}

/// `statx` relative to the directory descriptor, one call per file: the control of the batched
/// variant. The names come from `read_dir`, which reads none of their metadata.
#[cfg(target_os = "linux")]
fn walk_list_statx_loop<V: Visit>(lists: &mut Lists, visit: &mut V) -> io::Result<()> {
    use std::os::fd::AsRawFd;

    let mut name = Vec::new();
    for dir in read::RECORD_DIRS {
        let root = lists.dir.join(dir);
        let Some(entries) = read_dir_if_present(&root)? else {
            continue;
        };
        let handle = std::fs::File::open(&root)?;
        for entry in entries {
            let file = entry?.file_name();
            name.clear();
            name.extend_from_slice(file.as_bytes());
            name.push(0);
            // SAFETY: `statx` is plain data that the kernel overwrites; all-zero is a valid value.
            let mut stx: libc::statx = unsafe { std::mem::zeroed() };
            // SAFETY: `handle` is an open directory descriptor, `name` is NUL-terminated, and `stx`
            // is a writable `statx`, all live for the call.
            let status = unsafe {
                libc::statx(
                    handle.as_raw_fd(),
                    name.as_ptr().cast(),
                    0,
                    STATX_MASK,
                    &mut stx,
                )
            };
            if status != 0 {
                return Err(io::Error::last_os_error());
            }
            visit.file(dir, &file, stx.stx_size, statx_ns(&stx.stx_mtime));
        }
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn prepare_list_statx_loop(
    _: &PathDef,
    dir: &Path,
    fs: &Arc<CountingFs>,
    _: u32,
) -> io::Result<(State, Shape)> {
    prepare_walk(
        dir,
        fs,
        "ceiling list statx loop",
        no_setup,
        walk_list_statx_loop::<Collect>,
    )
}

#[cfg(target_os = "linux")]
fn list_statx_loop(_: &PathDef, state: &mut State) -> io::Result<()> {
    run_sink(
        state,
        "ceiling list statx loop",
        walk_list_statx_loop::<Sink>,
    )
}

#[cfg(not(target_os = "linux"))]
fn prepare_list_statx_loop(
    _: &PathDef,
    _: &Path,
    _: &Arc<CountingFs>,
    _: u32,
) -> io::Result<(State, Shape)> {
    Err(unsupported("ceiling_list_statx_loop is statx: Linux only"))
}

#[cfg(not(target_os = "linux"))]
use no_step as list_statx_loop;

/// `statx` calls in flight at once: the ring's size and the batch of one submission.
#[cfg(all(target_os = "linux", feature = "uring"))]
const BATCH: usize = 128;

/// The same `statx` calls as the loop, [`BATCH`] per submission through io_uring: one
/// `io_uring_enter` per batch instead of one system call per file.
#[cfg(all(target_os = "linux", feature = "uring"))]
fn walk_list_statx_uring<V: Visit>(lists: &mut Lists, visit: &mut V) -> io::Result<()> {
    use io_uring::{opcode, types};
    use std::os::fd::AsRawFd;

    let Lists {
        dir: root, ring, ..
    } = lists;
    let ring = ring
        .as_mut()
        .ok_or_else(|| wrong_state("ceiling list statx uring"))?;
    // SAFETY: `statx` is plain data that the kernel overwrites; all-zero is a valid value.
    let mut stx: Vec<libc::statx> = (0..BATCH).map(|_| unsafe { std::mem::zeroed() }).collect();
    for dir in read::RECORD_DIRS {
        let path = root.join(dir);
        let Some(entries) = read_dir_if_present(&path)? else {
            continue;
        };
        let handle = std::fs::File::open(&path)?;
        // Every name of the directory, NUL-terminated, in one buffer that is not touched while a
        // submission that points into it is in flight.
        let mut names = Vec::new();
        let mut spans = Vec::new();
        for entry in entries {
            let file = entry?.file_name();
            let start = names.len();
            names.extend_from_slice(file.as_bytes());
            spans.push((start, names.len()));
            names.push(0);
        }
        for batch in spans.chunks(BATCH) {
            for (slot, (start, _)) in batch.iter().enumerate() {
                let (Some(name), Some(out)) = (names.get(*start..), stx.get_mut(slot)) else {
                    return Err(io::Error::other("a batch slot is out of its buffer"));
                };
                let entry = opcode::Statx::new(
                    types::Fd(handle.as_raw_fd()),
                    name.as_ptr().cast(),
                    std::ptr::from_mut(out).cast(),
                )
                .mask(STATX_MASK)
                .build()
                .user_data(u64::try_from(slot).unwrap_or(u64::MAX));
                // SAFETY: the name and the `statx` slot stay alive and untouched until the
                // completions of this batch are read below, and the descriptor is open until then.
                unsafe { ring.submission().push(&entry) }
                    .map_err(|_| io::Error::other("the submission queue is full"))?;
            }
            ring.submit_and_wait(batch.len())?;
            let mut done = 0;
            for completion in ring.completion() {
                if completion.result() < 0 {
                    return Err(io::Error::from_raw_os_error(-completion.result()));
                }
                done += 1;
            }
            if done != batch.len() {
                return Err(io::Error::other(format!(
                    "io_uring completed {done} of {} statx calls",
                    batch.len()
                )));
            }
            for ((start, end), out) in batch.iter().zip(&stx) {
                let name = names
                    .get(*start..*end)
                    .ok_or_else(|| io::Error::other("a name is out of its buffer"))?;
                visit.file(
                    dir,
                    OsStr::from_bytes(name),
                    out.stx_size,
                    statx_ns(&out.stx_mtime),
                );
            }
        }
    }
    Ok(())
}

/// The ring, or `Unsupported` with the kernel's reason when it cannot be made or lacks `statx`.
#[cfg(all(target_os = "linux", feature = "uring"))]
fn setup_uring(lists: &mut Lists) -> io::Result<()> {
    let ring = io_uring::IoUring::new(u32::try_from(BATCH).unwrap_or(128))
        .map_err(|e| unsupported(&format!("the kernel refuses io_uring: {e}")))?;
    let mut probe = io_uring::Probe::new();
    ring.submitter()
        .register_probe(&mut probe)
        .map_err(|e| unsupported(&format!("the kernel refuses an io_uring probe: {e}")))?;
    if !probe.is_supported(io_uring::opcode::Statx::CODE) {
        return Err(unsupported("this kernel's io_uring has no statx opcode"));
    }
    lists.ring = Some(ring);
    Ok(())
}

#[cfg(all(target_os = "linux", feature = "uring"))]
fn prepare_list_statx_uring(
    _: &PathDef,
    dir: &Path,
    fs: &Arc<CountingFs>,
    _: u32,
) -> io::Result<(State, Shape)> {
    prepare_walk(
        dir,
        fs,
        "ceiling list statx uring",
        setup_uring,
        walk_list_statx_uring::<Collect>,
    )
}

#[cfg(all(target_os = "linux", feature = "uring"))]
fn list_statx_uring(_: &PathDef, state: &mut State) -> io::Result<()> {
    run_sink(
        state,
        "ceiling list statx uring",
        walk_list_statx_uring::<Sink>,
    )
}

#[cfg(not(all(target_os = "linux", feature = "uring")))]
fn prepare_list_statx_uring(
    _: &PathDef,
    _: &Path,
    _: &Arc<CountingFs>,
    _: u32,
) -> io::Result<(State, Shape)> {
    Err(unsupported(
        "ceiling_list_statx_uring is io_uring: Linux, built with the uring feature",
    ))
}

#[cfg(not(all(target_os = "linux", feature = "uring")))]
use no_step as list_statx_uring;

/// The allocator of the second binary: process-wide, so only a build with the feature has it.
#[cfg(feature = "mimalloc")]
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// The sample of `ceiling_decode_value`, after its decode was held to the typed decode of the
/// same bytes. Without the feature the binary runs on the system allocator and the cell would
/// report the other cell's number under its own name: it answers `Unsupported` instead.
#[cfg(feature = "mimalloc")]
fn prepare_decode_mimalloc(
    def: &PathDef,
    dir: &Path,
    fs: &Arc<CountingFs>,
    iterations: u32,
) -> io::Result<(State, Shape)> {
    let (mut state, shape) = prepare_bytes(def, dir, fs, iterations)?;
    decode_value(def, &mut state)?;
    let State::Bytes(sample) = &state else {
        return Err(wrong_state("ceiling decode through Value under mimalloc"));
    };
    for (file, bytes) in &sample.files {
        let value = decode::<Node>(file, bytes).map_err(store_error)?.value;
        let typed = typed_node(bytes).map_err(|e| io::Error::other(format!("{file}: {e}")))?;
        if value != typed {
            return Err(io::Error::other(format!(
                "ceiling decode under mimalloc: {file} decodes to another record than typed"
            )));
        }
    }
    Ok((state, shape))
}

#[cfg(not(feature = "mimalloc"))]
fn prepare_decode_mimalloc(
    _: &PathDef,
    _: &Path,
    _: &Arc<CountingFs>,
    _: u32,
) -> io::Result<(State, Shape)> {
    Err(unsupported(
        "ceiling_decode_value_mimalloc needs a binary built with the mimalloc feature",
    ))
}

pub(super) const LIST_ONLY: Action = Action {
    prepare: prepare_lists,
    arm: no_step,
    probe: list_only,
    iterate: list_only,
};
pub(super) const LIST_STAT_NODES: Action = Action {
    prepare: prepare_lists,
    arm: no_step,
    probe: list_stat_nodes,
    iterate: list_stat_nodes,
};
pub(super) const READ_UNCHECKED: Action = Action {
    prepare: prepare_read_unchecked,
    arm: no_step,
    probe: read_unchecked,
    iterate: read_unchecked,
};
pub(super) const REVERSE_INDEX_INCREMENTAL: Action = Action {
    prepare: prepare_reverse,
    arm: no_step,
    probe: reverse_index_incremental,
    iterate: reverse_index_incremental,
};
pub(super) const PLAN_BATCH: Action = Action {
    prepare: prepare_plan,
    arm: no_step,
    probe: plan_batch,
    iterate: plan_batch,
};
pub(super) const DECODE_VALUE: Action = Action {
    prepare: prepare_bytes,
    arm: no_step,
    probe: decode_value,
    iterate: decode_value,
};
pub(super) const REV_ONE: Action = Action {
    prepare: prepare_nodes,
    arm: no_step,
    probe: rev_one,
    iterate: rev_one,
};
pub(super) const REV_TWO: Action = Action {
    prepare: prepare_nodes,
    arm: no_step,
    probe: rev_two,
    iterate: rev_two,
};
pub(super) const DECODE_TYPED: Action = Action {
    prepare: prepare_typed,
    arm: no_step,
    probe: decode_typed,
    iterate: decode_typed,
};
pub(super) const DIGEST: Action = Action {
    prepare: prepare_digest,
    arm: no_step,
    probe: digest_bytes,
    iterate: digest_bytes,
};
pub(super) const LIST_WITH_META: Action = Action {
    prepare: prepare_list_with_meta,
    arm: no_step,
    probe: list_with_meta,
    iterate: list_with_meta,
};
pub(super) const STAT_BY_NAME: Action = Action {
    prepare: prepare_stat_by_name,
    arm: no_step,
    probe: stat_by_name,
    iterate: stat_by_name,
};
pub(super) const LIST_BULK_ATTR: Action = Action {
    prepare: prepare_list_bulk_attr,
    arm: no_step,
    probe: list_bulk_attr,
    iterate: list_bulk_attr,
};
pub(super) const LIST_STATX_LOOP: Action = Action {
    prepare: prepare_list_statx_loop,
    arm: no_step,
    probe: list_statx_loop,
    iterate: list_statx_loop,
};
pub(super) const LIST_STATX_URING: Action = Action {
    prepare: prepare_list_statx_uring,
    arm: no_step,
    probe: list_statx_uring,
    iterate: list_statx_uring,
};
pub(super) const DECODE_VALUE_MIMALLOC: Action = Action {
    prepare: prepare_decode_mimalloc,
    arm: no_step,
    probe: decode_value,
    iterate: decode_value,
};

/// The three record directories are listed, and nothing is statted.
pub(super) fn list_only_calls(_: &Shape) -> Calls {
    Calls {
        list_dir: 3,
        ..Calls::default()
    }
}

/// The node directory is listed and every node file is statted: no other file.
pub(super) fn list_stat_nodes_calls(shape: &Shape) -> Calls {
    Calls {
        list_dir: 1,
        stat: shape.nodes,
        ..Calls::default()
    }
}

/// A compute ceiling makes no system call.
pub(super) fn no_calls(_: &Shape) -> Calls {
    Calls::default()
}
