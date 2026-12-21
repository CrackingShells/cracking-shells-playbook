//! The cells: every path of R01 Part 1 as a row of one table behind the [`Cell`] trait.
//! Owner: `bench_cells`.
//!
//! A cell is data: a [`PathDef`] row of [`PATHS`] (its name, family, parameters and the system
//! calls one iteration must make). All 45 rows share the one [`Row`] type and the one kind of run
//! copy of a master; what differs is the functions of the row's [`Action`] and its `calls`
//! formula. The modules hold those functions by family only: [`read`], [`write`], [`concurrency`],
//! [`ceilings`] and [`controls`]. `nodes`, `history`, `build_profile` and `host` are the grid of
//! `cells_expected.csv`, never rows.

mod ceilings;
mod concurrency;
mod controls;
mod read;
mod write;

use std::cell::RefCell;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rdm_engine::cache::CachedCampaign;
use rdm_engine::fs::{Durability, Fs};
use rdm_engine::store::Options;
use rdm_schema::error::StoreError;

use crate::countingfs::{CountingFs, MethodCount, SyscallCounts};

pub use concurrency::{end_reader_pool, reader_main, writer_main};
#[cfg(test)]
pub(crate) use read::NEEDS_GRAPH_VIEW;

// ---------------------------------------------------------------------------------------------
// The session's shared handles

/// What a session keeps between its cells: the handles that a cell gave back, by campaign and
/// tier. Outside a session (`rdm-bench cell`) nothing is kept: every cell opens its own.
#[derive(Default)]
struct Shared {
    on: bool,
    handles: Vec<(PathBuf, bool, CachedCampaign)>,
}

/// The `Options` every cell opens a handle with: `fs` and the tier. The one place a cell's options
/// are made, so they reach the reader processes, the ceilings and the writes alike.
#[must_use]
pub fn options(fs: &Arc<CountingFs>, tier: Durability) -> Options {
    Options {
        durability: tier,
        // TRAIT_OBJECT: Options.fs is an Arc<dyn Fs>, the store's seam for every file effect
        fs: Arc::clone(fs) as Arc<dyn Fs + Send + Sync>,
        ..Options::default()
    }
}

thread_local! {
    static SHARED: RefCell<Shared> = RefCell::new(Shared::default());
}

thread_local! {
    static RESYNC: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Say that a writer process of the cell that ran died without saying what it changed: its journal
/// cannot be trusted, and the copy must be brought back to the master from the master itself.
pub(crate) fn request_resync() {
    RESYNC.with(|r| r.set(true));
}

/// Whether a cell asked for a resync since the last call; reading it clears it.
pub fn take_resync() -> bool {
    RESYNC.with(std::cell::Cell::take)
}

/// Start sharing handles between the cells that follow, on this thread: a session's.
pub fn begin_session() {
    SHARED.with(|s| s.borrow_mut().on = true);
}

/// Stop sharing and drop what was kept, and the reader pool with it.
pub fn end_session() {
    SHARED.with(|s| *s.borrow_mut() = Shared::default());
    end_reader_pool();
}

/// Whether cells share handles now: a session is running on this thread.
pub(crate) fn in_session() -> bool {
    SHARED.with(|s| s.borrow().on)
}

/// The handle a previous cell of the session gave back for `dir` at `tier`, if there is one.
pub(crate) fn take_shared(dir: &Path, tier: Durability) -> Option<CachedCampaign> {
    let fsync = tier != Durability::Process;
    SHARED.with(|s| {
        let mut shared = s.borrow_mut();
        let at = shared
            .handles
            .iter()
            .position(|(d, f, _)| d == dir && *f == fsync)?;
        Some(shared.handles.swap_remove(at).2)
    })
}

/// Wait until the watcher of every handle the session keeps, and of every reader process of its
/// pool, has delivered what happened before now
/// (a restore changed files under them): the next cell's reads must not meet those events.
///
/// # Errors
///
/// A marker that was not reported in time, naming the campaign.
pub fn await_delivery() -> io::Result<()> {
    concurrency::await_reader_delivery()?;
    SHARED.with(|s| {
        s.borrow_mut()
            .handles
            .iter_mut()
            .try_for_each(|(dir, _, handle)| delivered(handle, dir))
    })
}

/// The wait of one handle of the parent process for its watcher's delivery, and then
/// [`leave_no_private_dir`]. Not for a reader process: its siblings wait on the same `.rdm/`
/// at once, and one that took it away would fail the others' marker; the parent does it, once all
/// have answered ([`concurrency::await_reader_delivery`]).
///
/// # Errors
///
/// A marker that was not reported in time, or a `.rdm/` that cannot be taken away.
pub(crate) fn delivered(handle: &mut CachedCampaign, dir: &Path) -> io::Result<()> {
    handle.await_delivery().map_err(io::Error::other)?;
    leave_no_private_dir(dir)
}

/// Take away the `.rdm/` a delivery wait made in the working copy, when it holds only the
/// publish-form marker the engine writes with it: the copy must be the master's after a restore
/// (`copy_dirty`), and a wait made between cells has no writer beside it, which a reader's removal
/// of it would race. A `.rdm/` that holds anything else is somebody's store and stays.
pub(crate) fn leave_no_private_dir(dir: &Path) -> io::Result<()> {
    let rdm = dir.join(".rdm");
    let names: Vec<_> = match std::fs::read_dir(&rdm) {
        Ok(entries) => entries
            .map(|e| e.map(|e| e.file_name()))
            .collect::<Result<_, _>>()?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    if names.iter().all(|n| n == "publish-form.2") {
        for name in &names {
            std::fs::remove_file(rdm.join(name))?;
        }
        std::fs::remove_dir(&rdm)?;
    }
    Ok(())
}

/// Give a handle back to the session when a cell is done with it; outside a session it is dropped.
pub(crate) fn give_shared(dir: &Path, tier: Durability, handle: CachedCampaign) {
    let fsync = tier != Durability::Process;
    SHARED.with(|s| {
        let mut shared = s.borrow_mut();
        if shared.on {
            shared.handles.push((dir.to_path_buf(), fsync, handle));
        }
    });
}

/// Whether a cell can leave the working copy as it found it, without a restore: its signature
/// makes no `write_new`, `rename`, `hard_link` or `remove_file`, it has no concurrent writer, it is
/// not a write cell (a refused or a dry-run batch publishes nothing, but its `prepare` wrote the files
/// it works on), and it is not the one cell that rewrites a file through `std::fs` itself. Registration only: the
/// restore itself is driven by the journal, and the checkpoint is what proves the registration.
#[must_use]
pub fn is_pure(def: &PathDef) -> bool {
    let calls = (def.calls)(&Shape {
        nodes: 1,
        comments: 0,
        amendments: 0,
    });
    calls.write_new + calls.rename + calls.hard_link + calls.remove_file == 0
        && !def.writer
        && def.family != Family::Write
        && def.name != "warm_read_after_change"
}

/// The family of a path: the module that holds its functions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    Read,
    Write,
    Concurrency,
    Ceiling,
    Control,
}

/// The P3 ceiling a cell measures, `none` for every other cell: the `ceiling_mode` of `runs.csv`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ceiling {
    None,
    ListOnly,
    ListStatNodes,
    ReadUnchecked,
    ReverseIndexIncremental,
    PlanBatch,
    DecodeTyped,
    DecodeValue,
    RevOneEncode,
    RevTwoEncodes,
    Digest,
    ListWithMeta,
    StatByName,
    ListBulkAttr,
    ListStatxLoop,
    ListStatxUring,
    DecodeValueMimalloc,
}

impl Ceiling {
    /// The value of `ceiling_mode` in `runs.csv`.
    #[must_use]
    pub const fn mode(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::ListOnly => "list_only",
            Self::ListStatNodes => "list_stat_nodes",
            Self::ReadUnchecked => "read_unchecked",
            Self::ReverseIndexIncremental => "reverse_index_incremental",
            Self::PlanBatch => "plan_batch",
            Self::DecodeTyped => "decode_typed",
            Self::DecodeValue => "decode_value",
            Self::RevOneEncode => "rev_one_encode",
            Self::RevTwoEncodes => "rev_two_encodes",
            Self::Digest => "digest",
            Self::ListWithMeta => "list_with_meta",
            Self::StatByName => "stat_by_name",
            Self::ListBulkAttr => "list_bulk_attr",
            Self::ListStatxLoop => "list_statx_loop",
            Self::ListStatxUring => "list_statx_uring",
            Self::DecodeValueMimalloc => "decode_value_mimalloc",
        }
    }
}

/// The files of a campaign by record directory: what the expected calls depend on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shape {
    /// Node files.
    pub nodes: u64,
    /// Comment files.
    pub comments: u64,
    /// Amendment files.
    pub amendments: u64,
}

impl Shape {
    /// Every file the store lists and statts: the `files` of `runs.csv`.
    #[must_use]
    pub const fn files(&self) -> u64 {
        self.nodes + self.comments + self.amendments
    }
}

/// The calls of each `Fs` method a path must make: the expectation a `CountingFs` is held to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Calls {
    pub create_dir_all: u64,
    pub write_new: u64,
    pub sync_file: u64,
    pub sync_dir: u64,
    pub rename: u64,
    pub hard_link: u64,
    pub remove_file: u64,
    pub read: u64,
    pub list_dir: u64,
    pub stat: u64,
}

impl Calls {
    /// No call at all.
    pub const NONE: Self = Self {
        create_dir_all: 0,
        write_new: 0,
        sync_file: 0,
        sync_dir: 0,
        rename: 0,
        hard_link: 0,
        remove_file: 0,
        read: 0,
        list_dir: 0,
        stat: 0,
    };

    /// The sum of two expectations.
    #[must_use]
    pub const fn plus(self, o: Self) -> Self {
        Self {
            create_dir_all: self.create_dir_all + o.create_dir_all,
            write_new: self.write_new + o.write_new,
            sync_file: self.sync_file + o.sync_file,
            sync_dir: self.sync_dir + o.sync_dir,
            rename: self.rename + o.rename,
            hard_link: self.hard_link + o.hard_link,
            remove_file: self.remove_file + o.remove_file,
            read: self.read + o.read,
            list_dir: self.list_dir + o.list_dir,
            stat: self.stat + o.stat,
        }
    }

    /// This expectation `n` times.
    #[must_use]
    pub const fn times(self, n: u64) -> Self {
        Self {
            create_dir_all: self.create_dir_all * n,
            write_new: self.write_new * n,
            sync_file: self.sync_file * n,
            sync_dir: self.sync_dir * n,
            rename: self.rename * n,
            hard_link: self.hard_link * n,
            remove_file: self.remove_file * n,
            read: self.read * n,
            list_dir: self.list_dir * n,
            stat: self.stat * n,
        }
    }

    /// As the `SyscallCounts` a `Cell::signature` returns: calls only, no time and no bytes.
    #[must_use]
    pub fn counts(self) -> SyscallCounts {
        let calls = |calls: u64| MethodCount {
            calls,
            ..MethodCount::default()
        };
        SyscallCounts {
            create_dir_all: calls(self.create_dir_all),
            write_new: calls(self.write_new),
            sync_file: calls(self.sync_file),
            sync_dir: calls(self.sync_dir),
            rename: calls(self.rename),
            hard_link: calls(self.hard_link),
            remove_file: calls(self.remove_file),
            read: calls(self.read),
            list_dir: calls(self.list_dir),
            stat: calls(self.stat),
        }
    }
}

/// What one run of a cell holds between its steps: the state of one family.
pub enum State {
    // Boxed: a handle is large, and the other states should not carry its size.
    Cold(Box<read::Cold>),
    Warm(Box<read::Warm>),
    Write(Box<write::Write>),
    Window(Box<concurrency::Window>),
    Lists(ceilings::Lists),
    Bytes(ceilings::Bytes),
    Derived(Box<ceilings::Derived>),
    /// A cell that needs nothing before its first step.
    Nothing,
}

/// Opens a run copy and returns the state of the family and the shape of the campaign.
/// The last argument is how many iterations the run will make, warm-up included.
pub type Prepare = fn(&PathDef, &Path, &Arc<CountingFs>, u32) -> io::Result<(State, Shape)>;
/// One step of a cell on its state.
pub type Step = fn(&PathDef, &mut State) -> io::Result<()>;

/// The functions that make one row differ from another.
#[derive(Clone, Copy)]
pub struct Action {
    /// Open the run copy and warm what the path needs warm. Not counted.
    pub prepare: Prepare,
    /// Untimed, once before each iteration: the change the iteration finds.
    pub arm: Step,
    /// What the first iteration is held to its signature with: the path once. A window cell
    /// probes with one read, because its iteration is the whole window.
    pub probe: Step,
    /// The path once, its result consumed with `std::hint::black_box`.
    pub iterate: Step,
}

/// The whole identity of a cell: one row of [`PATHS`].
pub struct PathDef {
    /// A `path` of `cells_expected.csv`.
    pub name: &'static str,
    pub family: Family,
    pub action: Action,
    /// The tier of a write cell, `na` in `runs.csv` for the others.
    pub durability: Option<Durability>,
    /// Reader threads on one handle; 1 outside P4.
    pub threads: u32,
    /// Reader processes with their own handles; 1 outside P4.
    pub processes: u32,
    /// A concurrent writer (P4): one thread of the parent, or `writer_procs` processes.
    pub writer: bool,
    /// Writer processes among `processes` (P4); 0 when the writer, if any, is a thread of the parent.
    pub writer_procs: u32,
    /// Writes a second the writer processes offer together; 0 when each makes one a second. A window
    /// that asks for a rate runs the most processes, up to `writer_procs`, that the memory allows and
    /// that divide it, each offering its share at a phase of its own.
    pub offered_per_s: u32,
    /// Every n-th write of a writer process presents `expected_tree_rev`; 0 when none does.
    pub exact_every: u32,
    pub ceiling: Ceiling,
    /// Iterations discarded.
    pub warmup: u32,
    /// Iterations summarised, at most: the budget below can end a run earlier.
    pub k: u32,
    /// Seconds of timed iterations after which a run stops, with at least [`MIN_K`] iterations.
    pub budget_s: u32,
    /// Seconds of a throughput window; 0 for a latency cell.
    pub window_s: u32,
    /// The calls one iteration makes, from the shape of the campaign.
    pub calls: fn(&Shape) -> Calls,
}

impl PathDef {
    /// The value of `durability` in `runs.csv`.
    #[must_use]
    pub const fn durability_name(&self) -> &'static str {
        match self.durability {
            Some(Durability::Process) => "process",
            // EXPLICIT: `Durability` is non-exhaustive; the table uses `Process` and `Fsync` only.
            Some(_) => "fsync",
            None => "na",
        }
    }
}

/// The most `k` a row of `runs.csv` may hold: the upper bound of the dictionary's range. A cell that
/// counts lookups for its `k` stops iterating before it would pass it.
pub const K_MAX: u64 = 1_000_000;

/// Fewest timed iterations a budget may cut a run to.
pub const MIN_K: u32 = 5;

/// The seconds of a throughput window. A seventh of it is discarded as warm-up (5 of 35).
const WINDOW_S: u32 = 35;

fn no_step(_: &PathDef, _: &mut State) -> io::Result<()> {
    Ok(())
}

const fn latency(name: &'static str, family: Family, action: Action) -> PathDef {
    PathDef {
        name,
        family,
        action,
        durability: None,
        threads: 1,
        processes: 1,
        writer: false,
        writer_procs: 0,
        offered_per_s: 0,
        exact_every: 0,
        ceiling: Ceiling::None,
        warmup: 2,
        k: 10,
        budget_s: 30,
        window_s: 0,
        calls: read::warm_calls,
    }
}

const fn write_row(
    name: &'static str,
    kind: write::Kind,
    tier: Durability,
    calls: fn(&Shape) -> Calls,
) -> PathDef {
    PathDef {
        durability: Some(tier),
        calls,
        ..latency(name, Family::Write, write::action(kind))
    }
}

const fn window_row(
    name: &'static str,
    shape: concurrency::Sharing,
    n: u32,
    writer: bool,
) -> PathDef {
    let (threads, processes) = match shape {
        concurrency::Sharing::Threads => (n, 1),
        concurrency::Sharing::Processes => (1, n),
    };
    PathDef {
        threads,
        processes,
        writer,
        warmup: 0,
        k: 0,
        window_s: WINDOW_S,
        ..latency(name, Family::Concurrency, concurrency::action(shape))
    }
}

/// A window of processes of which `writers` are writer processes and the rest readers.
const fn procs_with_writers(name: &'static str, n: u32, writers: u32) -> PathDef {
    PathDef {
        writer_procs: writers,
        ..procs(name, n, true)
    }
}

/// A window of writer processes only, offering `per_s` writes a second together (C11, E2), 1 in
/// `exact_every` of them presenting `expected_tree_rev`: up to `writers` processes, fewer where the
/// memory says so.
const fn procs_offering(name: &'static str, writers: u32, per_s: u32, exact_every: u32) -> PathDef {
    PathDef {
        offered_per_s: per_s,
        exact_every,
        ..procs_with_writers(name, writers, writers)
    }
}

const fn ceiling_row(
    name: &'static str,
    ceiling: Ceiling,
    action: Action,
    calls: fn(&Shape) -> Calls,
) -> PathDef {
    PathDef {
        ceiling,
        calls,
        ..latency(name, Family::Ceiling, action)
    }
}

const fn control_row(name: &'static str, action: Action) -> PathDef {
    PathDef {
        calls: controls::calls,
        ..latency(name, Family::Control, action)
    }
}

const fn threads(name: &'static str, n: u32, writer: bool) -> PathDef {
    window_row(name, concurrency::Sharing::Threads, n, writer)
}

const fn procs(name: &'static str, n: u32, writer: bool) -> PathDef {
    window_row(name, concurrency::Sharing::Processes, n, writer)
}

/// Every path of the study, one row each; the names are the `path` values of `cells_expected.csv`.
pub static PATHS: [PathDef; 64] = [
    // Reads (P1): cold open, warm read, after one change, single node, diagnostics, tree_rev.
    PathDef {
        warmup: 0,
        k: 1,
        calls: read::cold_calls,
        ..latency("cold_open", Family::Read, read::COLD)
    },
    latency("warm_read_nochange", Family::Read, read::WARM),
    PathDef {
        calls: read::changed_calls,
        ..latency("warm_read_after_change", Family::Read, read::CHANGED)
    },
    latency("single_node_read", Family::Read, read::SINGLE),
    latency("diagnostics", Family::Read, read::DIAGNOSTICS),
    latency("tree_rev", Family::Read, read::TREE_REV),
    // The projection of C6: excluded until `GraphView` exists (the `skip_reason` column of the grid).
    latency("project_outline", Family::Read, read::PROJECT),
    // Writes (P2): each kind at the `Process` and `Fsync` tiers.
    write_row(
        "write_create_process",
        write::Kind::Create,
        Durability::Process,
        write::create_calls,
    ),
    write_row(
        "write_create_fsync",
        write::Kind::Create,
        Durability::Fsync,
        write::create_calls,
    ),
    // Report 06: the same create with the store's clock past the newest ULID of the master's history
    // (the tail) and at the middle of its range (the skew), so the cost of an id that sorts
    // anywhere is a cell of its own and does not drift with the date.
    write_row(
        "write_create_tail_process",
        write::Kind::CreateTail,
        Durability::Process,
        write::create_calls,
    ),
    write_row(
        "write_create_skew_process",
        write::Kind::CreateSkew,
        Durability::Process,
        write::create_calls,
    ),
    write_row(
        "write_replace_process",
        write::Kind::Replace,
        Durability::Process,
        write::replace_calls,
    ),
    write_row(
        "write_replace_fsync",
        write::Kind::Replace,
        Durability::Fsync,
        write::replace_calls,
    ),
    write_row(
        "write_move_process",
        write::Kind::Move,
        Durability::Process,
        write::move_calls,
    ),
    write_row(
        "write_move_fsync",
        write::Kind::Move,
        Durability::Fsync,
        write::move_calls,
    ),
    write_row(
        "write_comment_process",
        write::Kind::Comment,
        Durability::Process,
        write::comment_calls,
    ),
    write_row(
        "write_comment_fsync",
        write::Kind::Comment,
        Durability::Fsync,
        write::comment_calls,
    ),
    write_row(
        "write_delete_subtree_10_process",
        write::Kind::Delete,
        Durability::Process,
        write::delete_calls,
    ),
    write_row(
        "write_delete_subtree_10_fsync",
        write::Kind::Delete,
        Durability::Fsync,
        write::delete_calls,
    ),
    write_row(
        "write_batch_10_process",
        write::Kind::Batch,
        Durability::Process,
        write::batch_calls,
    ),
    write_row(
        "write_batch_10_fsync",
        write::Kind::Batch,
        Durability::Fsync,
        write::batch_calls,
    ),
    write_row(
        "write_move_dir_process",
        write::Kind::MoveDir,
        Durability::Process,
        write::move_dir_calls,
    ),
    write_row(
        "write_rename_dir_process",
        write::Kind::RenameDir,
        Durability::Process,
        write::rename_dir_calls,
    ),
    write_row(
        "write_batch_1_process",
        write::Kind::Batch1,
        Durability::Process,
        write::batch_1_calls,
    ),
    write_row(
        "write_batch_100_process",
        write::Kind::Batch100,
        Durability::Process,
        write::batch_100_calls,
    ),
    write_row(
        "write_refused_batch_10_process",
        write::Kind::Refused,
        Durability::Process,
        write::writes_nothing_calls,
    ),
    write_row(
        "write_dryrun_batch_10_process",
        write::Kind::DryRun,
        Durability::Process,
        write::writes_nothing_calls,
    ),
    // Concurrency (P4): T threads on one handle, P processes with their own, with and without a writer.
    threads("conc_threads_t1_w0", 1, false),
    threads("conc_threads_t1_w1", 1, true),
    threads("conc_threads_t4_w0", 4, false),
    threads("conc_threads_t4_w1", 4, true),
    threads("conc_threads_t16_w0", 16, false),
    threads("conc_threads_t16_w1", 16, true),
    threads("conc_threads_t30_w0", 30, false),
    threads("conc_threads_t30_w1", 30, true),
    procs("conc_procs_p1_w0", 1, false),
    procs("conc_procs_p1_w1", 1, true),
    procs("conc_procs_p4_w0", 4, false),
    procs("conc_procs_p4_w1", 4, true),
    procs("conc_procs_p16_w0", 16, false),
    procs("conc_procs_p16_w1", 16, true),
    procs("conc_procs_p30_w0", 30, false),
    procs("conc_procs_p30_w1", 30, true),
    // C5 and C8 of the write path: 26 readers and 4 writer processes.
    procs_with_writers("conc_procs_p30_w4", 30, 4),
    // C10 and C12 against it: the same six-kind mix from one writer process, not the comments of one
    // thread of the parent that `conc_procs_p30_w1` makes.
    procs_with_writers("conc_procs_p27_wp1", 27, 1),
    // C11 (capacity): 30 writes a second offered, 1 in 10 presenting `expected_tree_rev`, no readers.
    procs_offering("conc_procs_c11_r30", 30, 30, 10),
    // Ceilings (P3): what each option could gain at most.
    ceiling_row(
        "ceiling_list_only",
        Ceiling::ListOnly,
        ceilings::LIST_ONLY,
        ceilings::list_only_calls,
    ),
    ceiling_row(
        "ceiling_list_stat_nodes",
        Ceiling::ListStatNodes,
        ceilings::LIST_STAT_NODES,
        ceilings::list_stat_nodes_calls,
    ),
    ceiling_row(
        "ceiling_read_unchecked",
        Ceiling::ReadUnchecked,
        ceilings::READ_UNCHECKED,
        ceilings::no_calls,
    ),
    ceiling_row(
        "ceiling_reverse_index_incremental",
        Ceiling::ReverseIndexIncremental,
        ceilings::REVERSE_INDEX_INCREMENTAL,
        ceilings::no_calls,
    ),
    ceiling_row(
        "ceiling_plan_batch",
        Ceiling::PlanBatch,
        ceilings::PLAN_BATCH,
        ceilings::no_calls,
    ),
    ceiling_row(
        "ceiling_decode_typed",
        Ceiling::DecodeTyped,
        ceilings::DECODE_TYPED,
        ceilings::no_calls,
    ),
    ceiling_row(
        "ceiling_decode_value",
        Ceiling::DecodeValue,
        ceilings::DECODE_VALUE,
        ceilings::no_calls,
    ),
    ceiling_row(
        "ceiling_rev_one_encode",
        Ceiling::RevOneEncode,
        ceilings::REV_ONE,
        ceilings::no_calls,
    ),
    ceiling_row(
        "ceiling_rev_two_encodes",
        Ceiling::RevTwoEncodes,
        ceilings::REV_TWO,
        ceilings::no_calls,
    ),
    ceiling_row(
        "ceiling_digest",
        Ceiling::Digest,
        ceilings::DIGEST,
        ceilings::no_calls,
    ),
    ceiling_row(
        "ceiling_list_with_meta",
        Ceiling::ListWithMeta,
        ceilings::LIST_WITH_META,
        ceilings::no_calls,
    ),
    ceiling_row(
        "ceiling_stat_by_name",
        Ceiling::StatByName,
        ceilings::STAT_BY_NAME,
        ceilings::no_calls,
    ),
    ceiling_row(
        "ceiling_list_bulk_attr",
        Ceiling::ListBulkAttr,
        ceilings::LIST_BULK_ATTR,
        ceilings::no_calls,
    ),
    ceiling_row(
        "ceiling_list_statx_loop",
        Ceiling::ListStatxLoop,
        ceilings::LIST_STATX_LOOP,
        ceilings::no_calls,
    ),
    ceiling_row(
        "ceiling_list_statx_uring",
        Ceiling::ListStatxUring,
        ceilings::LIST_STATX_URING,
        ceilings::no_calls,
    ),
    ceiling_row(
        "ceiling_decode_value_mimalloc",
        Ceiling::DecodeValueMimalloc,
        ceilings::DECODE_VALUE_MIMALLOC,
        ceilings::no_calls,
    ),
    // Controls: the warm read, for closure, and on both builds.
    control_row("control_closure", read::WARM),
    control_row("control_overhead", controls::OVERHEAD),
];

/// A cell: one path of the study, run on one run copy.
pub trait Cell {
    /// The row this cell is.
    fn def(&self) -> &'static PathDef;

    /// The path's name: a `path` value of `cells_expected.csv`.
    fn name(&self) -> &'static str {
        self.def().name
    }

    /// Open the run copy at `campaign` through `fs`, so every call it makes is counted.
    ///
    /// # Errors
    ///
    /// Returns the error of opening or warming the campaign, or `Unsupported` for a cell that
    /// cannot be measured yet.
    fn prepare(&mut self, campaign: &Path, fs: Arc<CountingFs>) -> io::Result<()>;

    /// The change the next iteration finds. Untimed.
    ///
    /// # Errors
    ///
    /// Returns the error of making the change.
    fn arm(&mut self) -> io::Result<()>;

    /// The path once: the first iteration the signature is held to.
    ///
    /// # Errors
    ///
    /// Returns the store's error as an I/O error.
    fn probe(&mut self) -> io::Result<()>;

    /// Perform the path once and consume its result with `std::hint::black_box`.
    ///
    /// # Errors
    ///
    /// Returns the store's error as an I/O error; `Unsupported` when the cell cannot be measured
    /// yet, with the reason as its message.
    fn iterate(&mut self) -> io::Result<()>;

    /// The system calls one iteration of this path must make, from the campaign `prepare` opened.
    /// Only `calls` are set: an expectation has no time and no bytes.
    fn signature(&self) -> SyscallCounts;

    /// A cell that loops inside one iteration reports the loop's time per lookup, and how many
    /// lookups the loop made, instead of the time the runner measured.
    fn reported(&self) -> Option<Reported>;

    /// The per-second series of a window cell, after its iteration.
    fn series(&self) -> Option<&Series>;

    /// Replace the length of a window cell's window, in seconds, before `prepare`.
    fn set_window_s(&mut self, seconds: u32);

    /// Set how many iterations the run will make, warm-up included, before `prepare`: a cell that
    /// uses one thing up in each iteration (a delete) makes that many.
    fn set_iterations(&mut self, iterations: u32);

    /// The cell is done: give the handle it opened back to the session, which the next cell of its
    /// group takes instead of opening one. Nothing outside a session.
    fn release(&mut self);

    /// The run now knows it makes `total` iterations, warm-up included: a cell that uses one thing up
    /// in each iteration (a delete) makes what the first iteration did not leave. Untimed, and
    /// before the counts of the timed iterations start. Nothing for the other cells.
    ///
    /// # Errors
    ///
    /// The store's error.
    fn extend(&mut self, _total: u32) -> io::Result<()> {
        Ok(())
    }
}

/// The time of one iteration of a cell that loops inside it (see [`Cell::reported`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reported {
    /// Time per lookup, in ns, as a fraction: the unit allows what the timer cannot resolve per
    /// lookup, so the quotient keeps its decimals.
    pub ns: f64,
    /// Lookups the iteration made.
    pub lookups: u64,
}

/// Reads and writes completed in each second of a window.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Series {
    /// Reads completed in second `i`, from the start of the window.
    pub reads: Vec<u64>,
    /// Writes completed in second `i` by the concurrent writer.
    pub writes: Vec<u64>,
    /// Reads that finished after the window had closed: they made their calls and are in no second.
    pub late_reads: u64,
    /// The largest peak resident size among the reader processes of a window, in bytes; `None` when
    /// the readers are threads (the run's own process says it) or the OS gives none.
    pub peak_rss_bytes: Option<u64>,
    /// The time from the start of the window to the last reader's end, in ns: measured, not the
    /// nominal length.
    pub elapsed_ns: u64,
    /// Time the concurrent writer spent waiting for the handle's lock, when the readers share one
    /// handle behind a mutex; `None` where the writer has a handle of its own.
    pub writer_wait_ns: Option<u64>,
    /// Times the writer got the lock, after the wait of `writer_wait_ns` (a write blocked past the
    /// window still counts: it got the lock when the readers stopped).
    pub writer_locks: u64,
    /// What the engine's lock trace counted in the window, in every process of it: reopens of the
    /// snapshot, rebuilds installed, rebuilds dropped, rebuilds that found another in progress.
    /// Zeros in a build without `lock-trace`.
    pub rebuilds: [u64; 4],
    /// Writes of the writer processes that the engine refused because the campaign's lock was held
    /// past its timeout. They are in no second of `writes`.
    pub writes_refused: u64,
    /// How long each write of the writer processes took from the call to its answer, accepted or
    /// refused, in ns: the lock wait and the work behind it. Empty where the writer is not a process.
    pub write_ns: Vec<u64>,
    /// Slots of the writer processes' schedule (one write a second each) that went by while a write
    /// was still running, and were dropped rather than made up.
    pub write_slots_missed: u64,
    /// Writes of the writer processes whose `expected_tree_rev` was no longer the campaign's.
    pub writes_stale: u64,
    /// Every write of the writer processes with its lock wait and hold.
    pub write_rows: Vec<crate::csv::WriteRow>,
    /// Writer processes of the window and the writes a second each offered (0: not a rate window).
    pub writer_procs: u32,
    pub writes_per_s_each: u32,
    /// The longest first read any reader of the window made when it opened, in ns: what the window's
    /// length was sized by (0 for a fixed window).
    pub longest_first_read_ns: u64,
    /// Times the lock refused the writers' opening and it was tried again, and the time that took.
    pub open_lock_retries: u64,
    pub open_lock_retry_ns: u64,
}

/// The one struct behind every cell: a row of [`PATHS`] and the state of its run.
struct Row {
    def: &'static PathDef,
    state: State,
    shape: Shape,
    window_s: u32,
    /// Whether `--window-s` fixed the window: then it is not sized from the reads it sees.
    window_tuned: bool,
    iterations: u32,
}

impl Cell for Row {
    fn def(&self) -> &'static PathDef {
        self.def
    }

    fn prepare(&mut self, campaign: &Path, fs: Arc<CountingFs>) -> io::Result<()> {
        let (mut state, shape) =
            (self.def.action.prepare)(self.def, campaign, &fs, self.iterations)?;
        if let State::Window(window) = &mut state {
            window.seconds = self.window_s;
            window.sized = !self.window_tuned;
        }
        self.state = state;
        self.shape = shape;
        Ok(())
    }

    fn arm(&mut self) -> io::Result<()> {
        (self.def.action.arm)(self.def, &mut self.state)
    }

    fn probe(&mut self) -> io::Result<()> {
        (self.def.action.probe)(self.def, &mut self.state)
    }

    fn iterate(&mut self) -> io::Result<()> {
        (self.def.action.iterate)(self.def, &mut self.state)
    }

    fn signature(&self) -> SyscallCounts {
        (self.def.calls)(&self.shape).counts()
    }

    fn reported(&self) -> Option<Reported> {
        match &self.state {
            State::Warm(warm) => warm.reported,
            State::Derived(derived) => derived.reported(),
            _ => None,
        }
    }

    fn series(&self) -> Option<&Series> {
        match &self.state {
            State::Window(window) => window.series.as_ref(),
            _ => None,
        }
    }

    fn set_window_s(&mut self, seconds: u32) {
        self.window_s = seconds;
        self.window_tuned = true;
    }

    fn set_iterations(&mut self, iterations: u32) {
        self.iterations = iterations;
    }

    fn extend(&mut self, total: u32) -> io::Result<()> {
        write::extend(&mut self.state, total)
    }

    fn release(&mut self) {
        match std::mem::replace(&mut self.state, State::Nothing) {
            State::Warm(warm) => read::give_back(*warm),
            State::Write(write) => write::give_back(self.def, *write),
            State::Window(window) => concurrency::give_back(*window),
            _ => {}
        }
    }
}

/// Every cell, one per `path` of `cells_expected.csv`.
#[must_use]
pub fn registry() -> Vec<Box<dyn Cell>> {
    PATHS
        .iter()
        .map(|def| {
            // TRAIT_OBJECT: the registry holds every cell behind one trait, chosen at run time by name.
            Box::new(Row {
                def,
                state: State::Nothing,
                shape: Shape::default(),
                window_s: def.window_s,
                window_tuned: false,
                iterations: def.warmup + def.k,
            }) as Box<dyn Cell>
        })
        .collect()
}

/// A store error as the I/O error a cell returns.
pub(crate) fn store_error(e: StoreError) -> io::Error {
    // The error itself, not its text, so that a cell can tell a refusal by the lock from a failure.
    io::Error::other(e)
}

/// Whether an error of [`store_error`] is the engine refusing a write because another process held
/// the campaign's lock past the timeout: a measured outcome of a window with several writers, not a
/// failure of the cell.
pub(crate) fn is_lock_timeout(e: &io::Error) -> bool {
    e.get_ref()
        .and_then(|inner| inner.downcast_ref::<StoreError>())
        .is_some_and(|s| matches!(s, StoreError::Locked { .. }))
}

/// Whether an error of [`store_error`] is the engine refusing a write because the `expected_tree_rev`
/// it presented was no longer the campaign's: a conflict, not a refusal by the lock.
pub(crate) fn is_stale(e: &io::Error) -> bool {
    let stale = |s: &StoreError| match s {
        StoreError::Stale { .. } => true,
        StoreError::InBatch { source, .. } => matches!(**source, StoreError::Stale { .. }),
        _ => false,
    };
    e.get_ref()
        .and_then(|inner| inner.downcast_ref::<StoreError>())
        .is_some_and(stale)
}

/// The error of a step run on the state of another family: a bug of the table, never of the
/// campaign.
pub(crate) fn wrong_state(what: &str) -> io::Error {
    io::Error::other(format!(
        "{what}: the cell is in the state of another family"
    ))
}

/// How a run of a cell was asked to differ from its row: `None` keeps the row's value.
#[derive(Clone, Copy, Debug, Default)]
pub struct Tuning {
    pub warmup: Option<u32>,
    pub k: Option<u32>,
    pub window_s: Option<u32>,
}

/// What one run of a cell measured.
#[derive(Debug, Default)]
pub struct Measured {
    /// The first iteration made the cell's expected system calls.
    pub signature_ok: bool,
    /// The calls that differed, `method: expected, got`, when the signature did not hold.
    pub signature_diff: String,
    /// Why the cell cannot be measured, when it cannot (`Unsupported`).
    pub unsupported: Option<String>,
    /// Iterations discarded.
    pub warmup: u32,
    /// Iterations summarised; a cell that loops inside an iteration counts its lookups too.
    pub k: u64,
    /// The time of each summarised iteration, in ns.
    pub ns: Vec<f64>,
    /// The sum of the summarised iterations, or the measured part of a window, in ns.
    pub wall_ns: u64,
    /// Calls, time and bytes of the summarised iterations.
    pub counts: SyscallCounts,
    /// The per-second series of a window cell.
    pub series: Option<Series>,
    /// Seconds of the window discarded as warm-up.
    pub discard_s: u32,
    /// The spans of the summarised iterations.
    #[cfg(feature = "profile")]
    pub profile: Option<stichotrope::ProfilerResults>,
}

impl Measured {
    /// The median of the summarised iterations in ns, `None` without any.
    #[must_use]
    pub fn median_ns(&self) -> Option<f64> {
        let mut sorted = self.ns.clone();
        sorted.sort_by(f64::total_cmp);
        let mid = sorted.len() / 2;
        let high = *sorted.get(mid)?;
        if sorted.len() % 2 == 1 {
            return Some(high);
        }
        let low = *sorted.get(mid.checked_sub(1)?)?;
        Some(low.midpoint(high))
    }

    /// The 95th percentile by nearest rank, in ns, `None` without any iteration.
    #[must_use]
    pub fn p95_ns(&self) -> Option<f64> {
        let mut sorted = self.ns.clone();
        sorted.sort_by(f64::total_cmp);
        let rank = (sorted.len() * 95).div_ceil(100).max(1);
        sorted.get(rank - 1).copied()
    }
}

/// The methods whose calls differ from `times` signatures, as `method: expected, got`, joined by `; `.
fn signature_diff(expected: &SyscallCounts, got: &SyscallCounts, times: u64) -> String {
    expected
        .rows()
        .iter()
        .zip(got.rows())
        .filter(|((_, e), (_, g))| e.calls * times != g.calls)
        .map(|((name, e), (_, g))| format!("{name}: {}, {}", e.calls * times, g.calls))
        .collect::<Vec<_>>()
        .join("; ")
}

/// A write holds the path's stats and listings to the full path's counts as a ceiling, not as an
/// equality: under another read path they are the path's to decide, but not to make more of than
/// the full path does, so a notified write that fell back to a sweep still fails. Its `read` calls
/// are not held: a write rereads the files its handle's watcher and the journal name, so their
/// number is that of the changes made outside it (the stamps of a cell's `prepare` among them), not
/// a function of its shape. That it reads no sibling is held where the changes are known, by the
/// engine's `tests/read_set.rs` and `tests/op_cost.rs` (the same counts at 160 and at 16 000
/// nodes). The effect calls, the writes and the syncs stay held to the signature.
fn ceiling_for_reads(expected: &mut SyscallCounts, got: &SyscallCounts) {
    for (want, made) in [
        (&mut expected.stat, got.stat),
        (&mut expected.list_dir, got.list_dir),
    ] {
        if made.calls <= want.calls {
            *want = made;
        }
    }
    expected.read = got.read;
}

/// Hold the counts so far to the cell's signature, recording the result in `measured`.
fn hold_to_signature(cell: &dyn Cell, fs: &CountingFs, measured: &mut Measured) {
    let (mut expected, got) = (cell.signature(), fs.snapshot());
    if cell.def().family == Family::Write {
        ceiling_for_reads(&mut expected, &got);
    }
    measured.signature_diff = signature_diff(&expected, &got, 1);
    measured.signature_ok = measured.signature_diff.is_empty();
    if !measured.signature_ok {
        measured.counts = got;
    }
}

/// Hold the counts of every timed iteration to the cell's signature times their number: the
/// warm-up is not in the counts (they are reset when it ends, or never made when there is none), so
/// an iteration after the first that makes a call the first did not (a read every third
/// iteration) is seen. Not for a write: its later iterations re-read what the earlier ones
/// published (finding W1), and a window is held to its reads instead.
fn hold_to_all_iterations(cell: &dyn Cell, measured: &mut Measured) {
    if cell.def().family == Family::Write {
        return;
    }
    let n = measured.ns.len() as u64;
    let diff = signature_diff(&cell.signature(), &measured.counts, n);
    if !diff.is_empty() {
        measured.signature_ok = false;
        measured.signature_diff = format!("over {n} iterations: {diff}");
    }
}

/// The error of a step, as a result: `Unsupported` becomes a reason in `measured`, any other error
/// is returned.
fn settle_error(e: io::Error, mut measured: Measured) -> io::Result<Measured> {
    if e.kind() == io::ErrorKind::Unsupported {
        measured.unsupported = Some(e.to_string());
        Ok(measured)
    } else {
        Err(e)
    }
}

/// The slowest iteration that still gets two warm-up iterations, in seconds.
const WARMUP_2_MAX_S: f64 = 0.1;
/// The slowest iteration that is repeated at all, in seconds: above it one iteration is a pass over
/// more than 10^5 files and is the measurement.
const REPEAT_MAX_S: f64 = 3.0;
/// The time a run may spend on timed iterations, in seconds (R03 §5).
const BUDGET_S: f64 = 1.0;
/// The most iterations the rule can ask for, warm-up included: 2 and 10.
pub const MAX_ITERATIONS: u32 = 12;

/// The warm-up and the `k` of a latency cell, decided from the time `t` of its first iteration (R03 §5):
/// up to 0.1 s two warm-up iterations, up to 3 s one, and `k = min(10, max(3, floor(1 s / t)))` for
/// both; above 3 s no warm-up and `k = 1`, `prepare` having made an open and two revalidating reads.
/// `k` is at least 3 wherever `t` is at most 3 s, so there is always a median of three.
#[must_use]
pub fn budget_k(t: Duration) -> (u32, u32) {
    let s = t.as_secs_f64();
    if s > REPEAT_MAX_S {
        return (0, 1);
    }
    let warmup = if s <= WARMUP_2_MAX_S { 2 } else { 1 };
    // CAST: f64 -> u32; the quotient is not negative and the cast saturates, the cap below is 10.
    let fits = (BUDGET_S / s).floor() as u32;
    (warmup, fits.clamp(3, 10))
}

/// Run one cell on the run copy `campaign`: prepare it, hold its first iteration to the signature,
/// discard the warm-up and time the rest.
///
/// A latency cell runs `warmup + k` iterations, stopping once its budget is spent after
/// [`MIN_K`] timed ones. A window cell is probed once, then its single iteration is the window.
/// Calls and spans are counted from the end of the warm-up, so they cover the timed iterations.
/// A signature that does not hold returns at once: no timing counts without it.
///
/// # Errors
///
/// Returns the error of preparing the cell or of an iteration, except `Unsupported`, which is
/// reported in `Measured::unsupported`.
pub fn measure(
    cell: &mut dyn Cell,
    fs: &Arc<CountingFs>,
    campaign: &Path,
    tuning: &Tuning,
) -> io::Result<Measured> {
    let def = cell.def();
    let mut measured = Measured::default();
    if let Some(seconds) = tuning.window_s {
        cell.set_window_s(seconds);
    }
    // The rule decides after the first iteration; a tuned count, a window and `cold_open` (warm-up 0,
    // `k` 1 by its definition) keep what they were given.
    let adaptive = tuning.warmup.is_none()
        && tuning.k.is_none()
        && def.window_s == 0
        && def.name != "cold_open";
    let (mut warmup, mut k) = (
        tuning.warmup.unwrap_or(def.warmup),
        tuning.k.unwrap_or(def.k),
    );
    // An adaptive run knows its count after the first iteration, which `extend` then supplies.
    cell.set_iterations(if adaptive { 1 } else { warmup + k });
    if let Err(e) = cell.prepare(campaign, Arc::clone(fs)) {
        return settle_error(e, measured);
    }
    fs.reset();
    #[cfg(feature = "profile")]
    stichotrope::reset();
    if def.window_s > 0 {
        return measure_window(cell, fs, measured);
    }

    let budget = Duration::from_secs(u64::from(def.budget_s));
    let mut spent = Duration::ZERO;
    measured.warmup = warmup;
    let mut i = 0;
    while i < warmup + k {
        if let Err(e) = cell.arm() {
            return settle_error(e, measured);
        }
        let started = Instant::now();
        let outcome = cell.iterate();
        let elapsed = started.elapsed();
        if let Err(e) = outcome {
            return settle_error(e, measured);
        }
        if i == 0 {
            hold_to_signature(cell, fs, &mut measured);
            if !measured.signature_ok {
                return Ok(measured);
            }
            if adaptive {
                (warmup, k) = budget_k(elapsed);
                measured.warmup = warmup;
                if let Err(e) = cell.extend((warmup + k).min(MAX_ITERATIONS)) {
                    return settle_error(e, measured);
                }
            }
        }
        if i + 1 == warmup {
            fs.reset();
            #[cfg(feature = "profile")]
            stichotrope::reset();
        }
        if i >= warmup {
            let reported = cell.reported();
            measured.ns.push(reported.map_or_else(
                // CAST: u64 -> f64; an iteration of under 104 days is exact in ns.
                || u64::try_from(elapsed.as_nanos()).unwrap_or(u64::MAX) as f64,
                |r| r.ns,
            ));
            measured.k += reported.map_or(1, |r| r.lookups);
            spent += elapsed;
            if !adaptive
                && u32::try_from(measured.ns.len()).is_ok_and(|n| n >= MIN_K)
                && spent >= budget
            {
                break;
            }
            // A cell that counts lookups must not report more of them than a row may hold.
            if reported.is_some() && measured.k + reported.map_or(0, |r| r.lookups) > K_MAX {
                break;
            }
        }
        i += 1;
    }
    measured.counts = fs.snapshot();
    hold_to_all_iterations(cell, &mut measured);
    #[cfg(feature = "profile")]
    {
        measured.profile = Some(stichotrope::take());
    }
    measured.wall_ns = u64::try_from(spent.as_nanos()).unwrap_or(u64::MAX);
    Ok(measured)
}

/// A window cell: one probe held to the signature, then the window.
fn measure_window(
    cell: &mut dyn Cell,
    fs: &Arc<CountingFs>,
    mut measured: Measured,
) -> io::Result<Measured> {
    if let Err(e) = cell.probe() {
        return settle_error(e, measured);
    }
    hold_to_signature(cell, fs, &mut measured);
    if !measured.signature_ok {
        return Ok(measured);
    }
    fs.reset();
    #[cfg(feature = "profile")]
    stichotrope::reset();
    if let Err(e) = cell.iterate() {
        return settle_error(e, measured);
    }
    measured.counts = fs.snapshot();
    #[cfg(feature = "profile")]
    {
        measured.profile = Some(stichotrope::take());
    }
    measured.series = cell.series().cloned();
    let seconds = measured.series.as_ref().map_or(0, |s| s.reads.len());
    let discard = seconds / 7;
    measured.discard_s = u32::try_from(discard).unwrap_or(0);
    // The measured window, less the seconds dropped as warm-up (one nominal second each).
    let elapsed = measured.series.as_ref().map_or(0, |s| s.elapsed_ns);
    measured.wall_ns = elapsed.saturating_sub(u64::try_from(discard).unwrap_or(0) * 1_000_000_000);
    if measured.series.is_some() {
        let diff = concurrency::hold_window(cell.def(), &measured.counts);
        if !diff.is_empty() {
            measured.signature_ok = false;
            measured.signature_diff = format!("window: {diff}");
        }
    }
    Ok(measured)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secs(s: f64) -> Duration {
        Duration::from_secs_f64(s)
    }

    /// What a write holds itself to: `signature_diff` of the signature after `ceiling_for_reads`.
    fn write_diff(expected: Calls, got: Calls) -> String {
        let (mut expected, got) = (expected.counts(), got.counts());
        ceiling_for_reads(&mut expected, &got);
        signature_diff(&expected, &got, 1)
    }

    #[test]
    fn a_write_is_held_to_its_stats_and_listings_but_not_to_the_files_it_rereads() {
        let set = Calls {
            read: 8,
            stat: 20,
            list_dir: 5,
            write_new: 2,
            ..Calls::NONE
        };
        assert_eq!(write_diff(set, set), "", "the signature exactly");
        for read in [2, 9] {
            let named = Calls { read, ..set };
            assert_eq!(
                write_diff(set, named),
                "",
                "the files the watcher names are the write's"
            );
        }
        let sweep = Calls { stat: 21, ..set };
        assert_eq!(
            write_diff(set, sweep),
            "stat: 20, 21",
            "a stat above the ceiling"
        );
        let notified = Calls {
            stat: 3,
            list_dir: 1,
            ..set
        };
        assert_eq!(
            write_diff(set, notified),
            "",
            "fewer stats and listings are the path's"
        );
    }

    #[test]
    fn k_follows_the_time_budget() {
        // Up to 0.1 s: two warm-up iterations and k from a budget of 1 s, held between 3 and 10.
        assert_eq!(
            budget_k(secs(0.0)),
            (2, 10),
            "an instant iteration: the cap"
        );
        assert_eq!(budget_k(secs(0.0005)), (2, 10));
        assert_eq!(
            budget_k(secs(0.1)),
            (2, 10),
            "0.1 s is in the first row, and fits 10"
        );
        assert_eq!(budget_k(secs(0.0999)), (2, 10));
        // Up to 3 s: one warm-up iteration, the same k.
        assert_eq!(
            budget_k(secs(0.1001)),
            (1, 9),
            "just above 0.1 s: 1 s / t = 9"
        );
        assert_eq!(budget_k(secs(0.25)), (1, 4));
        assert_eq!(budget_k(secs(0.34)), (1, 3));
        assert_eq!(budget_k(secs(1.0)), (1, 3), "the floor of three");
        assert_eq!(budget_k(secs(3.0)), (1, 3), "3 s is in the second row");
        // Above 3 s: the iteration is the measurement.
        assert_eq!(budget_k(secs(3.0001)), (0, 1));
        assert_eq!(budget_k(secs(160.0)), (0, 1));
    }

    #[test]
    fn a_registered_cell_is_pure_unless_it_changes_the_copy() {
        for def in &PATHS {
            let writes =
                def.family == Family::Write || def.writer || def.name == "warm_read_after_change";
            assert_eq!(is_pure(def), !writes, "{}", def.name);
        }
    }
}
