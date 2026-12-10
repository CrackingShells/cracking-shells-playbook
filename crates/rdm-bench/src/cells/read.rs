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
use rdm_engine::store::ReadPath;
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

/// Settle the handle of a run copy that has not been written to: its first read must make no `read`
/// call. The master is older than the cache's 2 s window (the generator waits 3 s), and the run copy
/// keeps its mtimes, so no entry is racy. A first read that reads files again means the copy lost
/// the mtimes, and this fails loudly where [`settle`] alone would wait the racy window out and hide it.
///
/// # Errors
///
/// The store's error, or an error naming a copy that does not keep mtimes.
pub(super) fn settle_copy(handle: &mut CachedCampaign, fs: &CountingFs) -> io::Result<()> {
    let before = fs.snapshot().read.calls;
    handle.read().map_err(store_error)?;
    let again = fs.snapshot().read.calls - before;
    if again > 0 {
        return Err(io::Error::other(format!(
            "the first read of a fresh run copy read {again} files again: the copy does not keep \
             the master's mtimes (a copy that resets them leaves every file racy)"
        )));
    }
    settle(handle, fs)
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
/// (a restore changed files under it; their mtimes are the master's, so no entry is racy and reads
/// follow at once until none is made), or a new one, opened and held to keep the master's mtimes.
///
/// # Errors
///
/// The store's error, or an error naming a copy that does not keep mtimes or never settles.
pub(super) fn settled_handle(
    dir: &Path,
    fs: &Arc<CountingFs>,
    tier: Durability,
) -> io::Result<CachedCampaign> {
    if let Some(mut handle) = super::take_shared(dir, tier) {
        for _ in 0..SETTLE_TRIES {
            let before = fs.snapshot().read.calls;
            handle.read().map_err(store_error)?;
            if fs.snapshot().read.calls == before {
                return Ok(handle);
            }
        }
        return Err(io::Error::other(
            "a shared handle never settled after the restore: its files keep being read again",
        ));
    }
    let mut handle = open(dir, fs, tier)?;
    settle_copy(&mut handle, fs)?;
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
    // FSEvents delivers the change to a `notify` handle late (`store.md`, §Cache): about 11 to 22 ms on a
    // quiet machine, and longer than 100 ms for the first change after a 208 000-file working copy was
    // made (measured, `01-report.md`), when fseventsd is still behind. The timed read would find nothing
    // to read, so the window is waited out here, outside the timing, with room to spare. Linux and
    // Windows read the events at the read and wait for nothing.
    if cfg!(target_os = "macos") && super::read_path().notifies() {
        std::thread::sleep(Duration::from_secs(2));
    }
    Ok(())
}

fn warm_read(_: &PathDef, state: &mut State) -> io::Result<()> {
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

/// A warm read with no change. Under `full` the three record directories are listed and every file
/// is statted, nothing is read (`Entries::revalidate` runs `sync_kind` once per directory). Under
/// `check_nodes` the three are listed and only the node files are checked: a stat each, except on
/// Windows, where the node listing carries the metadata (one `list_dir` and no `stat`, see
/// `CountingFs::list_dir_stat`). Under `notify` a read with no event makes no `Fs` call: the git
/// stamp is read with `std::fs`, and the OS has said nothing changed. The setting is the run's
/// (`super::read_path`).
pub(super) fn warm_calls(shape: &Shape) -> Calls {
    match super::read_path() {
        ReadPath::Full => Calls {
            list_dir: 3,
            stat: shape.files(),
            ..Calls::default()
        },
        ReadPath::CheckNodes => Calls {
            list_dir: 3,
            stat: if cfg!(windows) { 0 } else { shape.nodes },
            ..Calls::default()
        },
        ReadPath::Notify | ReadPath::Snapshot => Calls::default(),
    }
}

/// Cold open: the root is listed once to check it is a directory (`Store::open`), then the three
/// record directories, and every file is statted and read.
pub(super) fn cold_calls(shape: &Shape) -> Calls {
    Calls {
        list_dir: 4,
        stat: shape.files(),
        read: shape.files(),
        ..Calls::default()
    }
}

/// A warm read that finds one changed file: the warm read, and one read of that file.
pub(super) fn changed_calls(shape: &Shape) -> Calls {
    let warm = warm_calls(shape);
    // Under `check_nodes` the changed file, which the listing reported changed, is confirmed by one
    // more `stat` before it is read. Under `notify` the file the OS named is statted once and read.
    let confirm = u64::from(matches!(
        super::read_path(),
        ReadPath::CheckNodes | ReadPath::Notify | ReadPath::Snapshot
    ));
    Calls {
        read: 1,
        stat: warm.stat + confirm,
        ..warm
    }
}
