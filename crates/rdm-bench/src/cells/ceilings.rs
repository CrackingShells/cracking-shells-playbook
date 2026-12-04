//! The P3 ceilings: the most each option could gain, measured on what the path touches.
//!
//! **A:** list only, and list plus a stat of node files only. **B:** a read without revalidation.
//! **D:** decode through `Value` against typed decode, `rev` with one encode against two, and the
//! digest in MB/s. The compute ceilings run over a preloaded sample of node files, so one iteration
//! is milliseconds, not one file of 20 µs, and they make no system call at all: a signature of zero
//! calls is itself the check that nothing revalidated.
//!
//! The two D ceilings (`ceiling_decode_typed`, `ceiling_digest`) were `Unsupported` until the engine
//! exposed its digest and `serde_json` became a dependency (findings D1 and E2 of the design note).
//! `ceiling_digest` compiles only in profile builds, where `digest_for_bench` exists; without the
//! feature it still answers `Unsupported`, which is right, since every ceiling cell is a
//! `build_profile = on` row of `cells_expected.csv`. Both cells check their own output against the
//! work they claim before the first timed iteration, so a cell that stopped doing it fails the run
//! instead of reporting a faster number.

use std::hint::black_box;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use rdm_engine::codec::{decode, encode};
use rdm_engine::fs::Fs;
use rdm_engine::rev::rev;
use rdm_schema::stored::{Directory, Leaf, Node};

use super::{
    Action, Calls, PathDef, Reported, Shape, State, no_step, read, store_error, wrong_state,
};
use crate::countingfs::CountingFs;

/// Node files in the preloaded sample of the compute ceilings.
const SAMPLE: usize = 1000;

/// Lookups of the loop of `ceiling_read_no_revalidate`: `k_inner`, recorded in the row's `k`.
const LOOKUPS: u64 = 100_000;

/// State of the listing ceilings: where to list, through which counted file system.
pub struct Lists {
    dir: PathBuf,
    fs: Arc<CountingFs>,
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
    let lists = Lists {
        dir: dir.to_path_buf(),
        fs: Arc::clone(fs),
    };
    Ok((State::Lists(lists), read::shape_of(dir)?))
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

/// One revalidating read to get the store, then [`LOOKUPS`] lookups of a node in what the read
/// returned: the cost of answering from memory. The store cannot be got without the read
/// (finding E1), so the iteration is the read plus the loop, and it reports the loop's time per
/// lookup. Its calls are none: the counters are reset after the read.
fn no_revalidate(_: &PathDef, state: &mut State) -> io::Result<()> {
    let State::Warm(warm) = state else {
        return Err(wrong_state("ceiling read without revalidation"));
    };
    let store = warm.handle.read().map_err(store_error)?;
    // The read is how the store is got, not what the cell measures: its calls and spans are left
    // out, so the cell's stage rows show the loop and nothing a revalidation made.
    warm.fs.reset();
    #[cfg(feature = "profile")]
    stichotrope::reset();
    let started = Instant::now();
    for _ in 0..LOOKUPS {
        black_box(store.campaign().get(black_box(&warm.node)));
    }
    // CAST: u128 -> f64 and u64 -> f64; the loop is under 104 days and LOOKUPS is far below 2^53.
    let ns = started.elapsed().as_nanos() as f64 / LOOKUPS as f64;
    warm.reported = Some(Reported {
        ns,
        lookups: LOOKUPS,
    });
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
pub(super) const NO_REVALIDATE: Action = Action {
    prepare: read::prepare_warm,
    arm: no_step,
    probe: no_revalidate,
    iterate: no_revalidate,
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
