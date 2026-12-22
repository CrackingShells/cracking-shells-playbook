//! The read cells (P1): cold open, warm read with no change, warm read after one external change,
//! single-node read, `diagnostics()` and `tree_rev`.
//!
//! *Cold* is a fresh process on a warm OS page cache: each cold iteration is one
//! `CachedCampaign::open`. *Warm* re-uses a handle that `prepare` opened and settled, and each
//! iteration is one `read()`, which lists the three record directories and stats every file.

use std::hint::black_box;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use rdm_engine::cache::CachedCampaign;
use rdm_engine::fs::Durability;
use rdm_schema::campaign::node_file;
use rdm_schema::ids::{Name, NodeId};
use rdm_schema::stored::Node;

use super::{Action, Calls, PathDef, Reported, Shape, State, no_step, store_error, wrong_state};
use crate::countingfs::CountingFs;
use crate::generator::SLUG;

/// The three record directories of a campaign: their names are fixed by the on-disk format
/// (`store.md`, §Layout), and `rdm-engine` keeps them private. A test holds them to the directories
/// of a generated campaign.
pub(super) const RECORD_DIRS: [&str; 3] = ["nodes", "_comments", "_amendments"];

/// The directory of node files, the first of [`RECORD_DIRS`].
pub(super) const NODES_DIR: &str = "nodes";

/// Reads of an unsettled handle tried before a campaign is called racy for good, and the wait
/// between them: the cache reads again every file younger than its racily-clean window (2 s).
const SETTLE_TRIES: u32 = 10;
const SETTLE_WAIT: Duration = Duration::from_millis(500);

/// How long a cold open is held back on Windows, so that no record directory is within the 1 ms tick
/// of NTFS (the engine's `TICK` is 2 ms) when the open stats them. A directory that fresh makes the
/// open pause and stat the three again (`settled_dir_stats`): three more stats, and a pause, that
/// the signature of `cold_open` does not hold and that depend on how fast the copy was made.
const NTFS_TICK_SETTLE: Duration = Duration::from_millis(5);

/// State of the cold cell: where to open, and the handle the last iteration opened.
pub struct Cold {
    dir: PathBuf,
    fs: Arc<CountingFs>,
    open: Option<CachedCampaign>,
}

/// State of a warm cell: the open handle, and what its path needs besides.
pub struct Warm {
    pub(super) handle: CachedCampaign,
    /// The campaign the handle is on.
    dir: PathBuf,
    /// A leaf: the node of the single-node read, and the file the external change rewrites.
    pub(super) node: NodeId,
    change: Option<Change>,
    /// Set by a cell that loops inside its iteration.
    pub(super) reported: Option<Reported>,
    /// The counted file system of the handle, for a cell that must leave a read out of its counts.
    pub(super) fs: Arc<CountingFs>,
}

/// One file an external actor rewrites in place, and the bytes it had.
struct Change {
    file: PathBuf,
    original: Vec<u8>,
    changed: bool,
}

/// Open the campaign at `dir` through `fs`, at the tier `tier`.
///
/// # Errors
///
/// The store's error as an I/O error.
pub(super) fn open(
    dir: &Path,
    fs: &Arc<CountingFs>,
    tier: Durability,
) -> io::Result<CachedCampaign> {
    let slug = Name::parse(SLUG).map_err(io::Error::other)?;
    CachedCampaign::open(dir, &slug, super::options(fs, tier)).map_err(store_error)
}

/// Read until a read makes no `read` call, so no entry is racy and the first counted iteration
/// shows its path and nothing left over from `prepare`.
///
/// # Errors
///
/// The store's error, or an error when the files stay racy: they are written as the run goes.
pub(super) fn settle(handle: &mut CachedCampaign, fs: &CountingFs) -> io::Result<()> {
    for _ in 0..SETTLE_TRIES {
        let before = fs.snapshot().read.calls;
        handle.read().map_err(store_error)?;
        if fs.snapshot().read.calls == before {
            return Ok(());
        }
        std::thread::sleep(SETTLE_WAIT);
    }
    Err(io::Error::other(
        "the campaign never settled: its files keep being read again",
    ))
}

/// Read until a read makes no `read` call, without waiting between the reads: for a handle whose
/// files are all older than the racily-clean window, so that the reads that follow a change of
/// their mtimes are the only ones. `false` when it still reads after [`SETTLE_TRIES`] reads (some
/// file is racy), and [`settle`] then waits the window out.
///
/// # Errors
///
/// The store's error.
pub(super) fn settle_now(handle: &mut CachedCampaign, fs: &CountingFs) -> io::Result<bool> {
    for _ in 0..SETTLE_TRIES {
        let before = fs.snapshot().read.calls;
        handle.read().map_err(store_error)?;
        if fs.snapshot().read.calls == before {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Count the files of the campaign at `dir`, by record directory, with `std::fs`.
///
/// # Errors
///
/// The error of listing a record directory that exists.
pub(super) fn shape_of(dir: &Path) -> io::Result<Shape> {
    let count = |name: &str| -> io::Result<u64> {
        let entries = match std::fs::read_dir(dir.join(name)) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(0),
            Err(e) => return Err(e),
        };
        let mut files = 0;
        for entry in entries {
            if entry?.file_name().to_string_lossy().ends_with(".json") {
                files += 1;
            }
        }
        Ok(files)
    };
    let [nodes, comments, amendments] = RECORD_DIRS;
    Ok(Shape {
        nodes: count(nodes)?,
        comments: count(comments)?,
        amendments: count(amendments)?,
    })
}

/// A leaf of the opened campaign: the first in the order of ids.
pub(super) fn first_leaf(handle: &mut CachedCampaign) -> io::Result<NodeId> {
    let store = handle.read().map_err(store_error)?;
    store
        .campaign()
        .nodes()
        .find_map(|n| match n {
            Node::Leaf(leaf) => Some(leaf.id.clone()),
            Node::Directory(_) => None,
        })
        .ok_or_else(|| io::Error::other("the campaign has no leaf"))
}

fn prepare_cold(
    _: &PathDef,
    dir: &Path,
    fs: &Arc<CountingFs>,
    _: u32,
) -> io::Result<(State, Shape)> {
    let cold = Cold {
        dir: dir.to_path_buf(),
        fs: Arc::clone(fs),
        open: None,
    };
    Ok((State::Cold(Box::new(cold)), shape_of(dir)?))
}

/// A handle on `dir` at `tier`, settled: the one a previous cell of the session gave back, revalidated
/// (a restore changed files under it, and the events of the restore may still be on their way), or
/// a new one, opened; settled either way, by reads until one reads no file.
///
/// # Errors
///
/// The store's error, or an error naming a copy that never settles.
pub(super) fn settled_handle(
    dir: &Path,
    fs: &Arc<CountingFs>,
    tier: Durability,
) -> io::Result<CachedCampaign> {
    let mut handle = match super::take_shared(dir, tier) {
        Some(handle) => handle,
        None => open(dir, fs, tier)?,
    };
    // What happened to the files before the handle watched them may still be on its way: the reads
    // that settle it must take those events, not the cell's.
    super::delivered(&mut handle, dir)?;
    settle(&mut handle, fs)?;
    Ok(handle)
}

/// Give the handle of a warm cell back to the session.
pub(super) fn give_back(warm: Warm) {
    super::give_shared(&warm.dir, Durability::default(), warm.handle);
}

/// Open a handle, settle it, and pick a leaf.
fn warm_handle(dir: &Path, fs: &Arc<CountingFs>) -> io::Result<(Warm, Shape)> {
    let mut handle = settled_handle(dir, fs, Durability::default())?;
    let node = first_leaf(&mut handle)?;
    let warm = Warm {
        handle,
        dir: dir.to_path_buf(),
        node,
        change: None,
        reported: None,
        fs: Arc::clone(fs),
    };
    Ok((warm, shape_of(dir)?))
}

pub(super) fn prepare_warm(
    _: &PathDef,
    dir: &Path,
    fs: &Arc<CountingFs>,
    _: u32,
) -> io::Result<(State, Shape)> {
    let (warm, shape) = warm_handle(dir, fs)?;
    Ok((State::Warm(Box::new(warm)), shape))
}

fn prepare_changed(
    _: &PathDef,
    dir: &Path,
    fs: &Arc<CountingFs>,
    _: u32,
) -> io::Result<(State, Shape)> {
    let (mut warm, shape) = warm_handle(dir, fs)?;
    let file = dir.join(node_file(&warm.node));
    let original = std::fs::read(&file)?;
    warm.change = Some(Change {
        file,
        original,
        changed: false,
    });
    Ok((State::Warm(Box::new(warm)), shape))
}

/// The previous open is dropped here, outside the timed iteration.
fn arm_cold(_: &PathDef, state: &mut State) -> io::Result<()> {
    let State::Cold(cold) = state else {
        return Err(wrong_state("cold open"));
    };
    cold.open = None;
    if cfg!(windows) {
        std::thread::sleep(NTFS_TICK_SETTLE);
    }
    Ok(())
}

fn cold_open(_: &PathDef, state: &mut State) -> io::Result<()> {
    let State::Cold(cold) = state else {
        return Err(wrong_state("cold open"));
    };
    let opened = open(&cold.dir, &cold.fs, Durability::default())?;
    black_box(&opened);
    cold.open = Some(opened);
    Ok(())
}

/// An external actor edits one node file in place: a trailing space is added, then taken away.
/// The file stays valid and keeps its `rev`, its bytes, size and times change, so the next read
/// finds one changed file, reads and decodes it, and rebuilds the derived views.
fn arm_change(_: &PathDef, state: &mut State) -> io::Result<()> {
    let State::Warm(warm) = state else {
        return Err(wrong_state("warm read after change"));
    };
    let Some(change) = warm.change.as_mut() else {
        return Err(wrong_state("warm read after change"));
    };
    change.changed = !change.changed;
    let mut bytes = change.original.clone();
    if change.changed {
        bytes.push(b' ');
    }
    // The harness's own write: it registers with the journal, as every change to the copy does.
    warm.fs.touch(&change.file);
    std::fs::write(&change.file, bytes)?;
    // The timed read would find nothing to read before the OS has delivered the change: wait for
    // the delivery here, outside the timing (macOS delivers late, `store.md`, §Cache; elsewhere the
    // report is read at the read and the wait ends at once).
    super::delivered(&mut warm.handle, &warm.dir)?;
    Ok(())
}

pub(super) fn warm_read(_: &PathDef, state: &mut State) -> io::Result<()> {
    let State::Warm(warm) = state else {
        return Err(wrong_state("warm read"));
    };
    black_box(warm.handle.read().map_err(store_error)?);
    Ok(())
}

fn single_node(_: &PathDef, state: &mut State) -> io::Result<()> {
    let State::Warm(warm) = state else {
        return Err(wrong_state("single-node read"));
    };
    let store = warm.handle.read().map_err(store_error)?;
    black_box(store.campaign().get(&warm.node));
    Ok(())
}

fn diagnostics(_: &PathDef, state: &mut State) -> io::Result<()> {
    let State::Warm(warm) = state else {
        return Err(wrong_state("diagnostics"));
    };
    black_box(warm.handle.read().map_err(store_error)?.diagnostics());
    Ok(())
}

fn tree_rev(_: &PathDef, state: &mut State) -> io::Result<()> {
    let State::Warm(warm) = state else {
        return Err(wrong_state("tree_rev"));
    };
    black_box(warm.handle.read().map_err(store_error)?.tree_rev());
    Ok(())
}

pub(super) const COLD: Action = Action {
    prepare: prepare_cold,
    arm: arm_cold,
    probe: cold_open,
    iterate: cold_open,
};
pub(super) const WARM: Action = Action {
    prepare: prepare_warm,
    arm: no_step,
    probe: warm_read,
    iterate: warm_read,
};
/// Why the projection cell cannot be measured yet: the matrix writes this as the reason of its excluded
/// rows (the `skip_reason` column of the grid), so no run starts it. `graph_view` removes the reason and fills the body.
pub(crate) const NEEDS_GRAPH_VIEW: &str = "needs GraphView (graph_view)";

/// The projection of the outline the consumer handle serves (C6): a stub until `GraphView` exists.
/// It never runs: the matrix excludes it, and a run of the cell by name says why it cannot.
fn prepare_project(
    _: &PathDef,
    _: &Path,
    _: &Arc<CountingFs>,
    _: u32,
) -> io::Result<(State, Shape)> {
    Err(io::Error::new(io::ErrorKind::Unsupported, NEEDS_GRAPH_VIEW))
}

pub(super) const PROJECT: Action = Action {
    prepare: prepare_project,
    arm: no_step,
    probe: no_step,
    iterate: no_step,
};
pub(super) const CHANGED: Action = Action {
    prepare: prepare_changed,
    arm: arm_change,
    probe: warm_read,
    iterate: warm_read,
};
pub(super) const SINGLE: Action = Action {
    prepare: prepare_warm,
    arm: no_step,
    probe: single_node,
    iterate: single_node,
};
pub(super) const DIAGNOSTICS: Action = Action {
    prepare: prepare_warm,
    arm: no_step,
    probe: diagnostics,
    iterate: diagnostics,
};
pub(super) const TREE_REV: Action = Action {
    prepare: prepare_warm,
    arm: no_step,
    probe: tree_rev,
    iterate: tree_rev,
};

/// A warm read with no change makes no `Fs` call: the git stamp is read with `std::fs`, and the OS
/// has said nothing changed.
pub(super) fn warm_calls(_: &Shape) -> Calls {
    Calls::default()
}

/// Cold open: the root is listed once to check it is a directory (`Store::open`), then the three
/// record directories, and every file is statted and read. Besides, `Store::open` stats each
/// record directory (`RECORD_DIRS` of the engine) before its first walk, for the position in the
/// change journal the first write starts from. Without it the first write of every handle would
/// run the node check.
pub(super) fn cold_calls(shape: &Shape) -> Calls {
    Calls {
        list_dir: 4,
        // CAST: usize to u64, a count of three
        stat: shape.files() + rdm_engine::store::RECORD_DIRS as u64,
        read: shape.files(),
        ..Calls::default()
    }
}

/// A warm read that finds one changed file: the warm read, and one read of that file.
pub(super) fn changed_calls(shape: &Shape) -> Calls {
    let warm = warm_calls(shape);
    // The file the OS named is statted once, then read.
    Calls {
        read: 1,
        stat: warm.stat + 1,
        ..warm
    }
}
