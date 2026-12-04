# bench_cells: design note (Step 1)

**Question this note answers (R01):** how are the cells rows of **one table** behind the `Cell` trait, not one copied
file per cell? **Short answer:** a cell is data, `(name, family, parameters, expected calls)`. All 45 rows share one
`Run` state and one run copy of one kind of master. They differ only in three function pointers (`prepare`, `arm`,
`iterate`) and in a `calls(&Shape)` formula. Sizes, histories, hosts and build profile are the matrix grid
(`cells_expected.csv`), never rows.

Facts below come from reading `cache.rs`, `store.rs`, `fs.rs`, `write.rs`, `lock.rs` and the scaffold stubs in
`crates/rdm-bench/src/`. Costs are **estimates** until Step 5 measures them (how: section 4).

## 1. What exists and is reused (colgrep scoped to this worktree)

| Reused | Where (colgrep hit) | Use |
|:--|:--|:--|
| `Fs` trait (10 methods) | `rdm-engine/src/fs.rs:42-67` | `CountingFs<F: Fs = RealFs>` implements it, the way `RecordingFs<F>` does |
| `RecordingFs<F>` shape | `fs.rs:295-352` (test-support only: **not even linkable** from `rdm-bench`, which does not enable `test-support`) | the pattern only: wrap `inner`, forward, record. Nothing duplicated: it records effects in a log, `CountingFs` keeps 30 atomics |
| `Options.fs: Arc<dyn Fs + Send + Sync>`, `Options.durability` | `store.rs` (`pub struct Options`) | injects `CountingFs`, and picks the `Process` / `Fsync` tier of the write cells |
| `CachedCampaign::{open, read, create, replace, move_node, delete_subtree, comment, batch}` | `cache.rs` (the only public handle) | every read, write and concurrency cell. `read()` returns `&Store`: `campaign()`, `diagnostics()`, `tree_rev()`, `rev()` are public |
| `codec::{encode, decode}`, `rev::{rev, tree_rev}` | `codec.rs:113,130`, `rev.rs` | the P3 ceilings for D |
| `generate`, `master_path`, `Spec`, `Meta` (frozen); `generate_master(&Spec) -> io::Result<(PathBuf, Meta)>` (sibling, **not yet written**) | `generator.rs` | the only way a campaign is made. `files` and `master_hash` of `runs.csv` come from `Meta` |
| `ProfilerResults { name, wall_ns, tracks, blocks }`, `ProfileBlock::{mb_per_s, inclusive_ns, exclusive_ns, min_ns, max_ns, bytes, file, line, track, hits}`, `take()`, `reset()` | `stichotrope-rs/src/lib.rs:150-232` (stub bodies) | mapped **once** in `csv.rs` into `stages.csv` (`kind=span`). I rely on the **names and types above only**, never on a value. Behind `#[cfg(feature = "profile")]` |
| `RunRow`, `StageRow`, `ThroughputRow`, `write_runs/stages/throughput`, the header test | `csv.rs` (already written by the scaffold) | kept. Step 4 adds only the mappings into these rows. The headers are the contract: **I never edit them** |
| `MethodCount`, `SyscallCounts::rows()` | `countingfs.rs` | the 10 system-call rows of `stages.csv` |

Searched and **not found** (so nothing to duplicate): any tree copy that keeps mtimes, any load or CPU gate, any
seeded shuffle, any `getloadavg` / `GetSystemTimes` wrapper outside the stubs in `matrix.rs`.

## 2. Data layout: one table

```rust
// cells/mod.rs: the whole identity of a cell. 45 rows, one `const PATHS: &[PathDef]`.
pub struct PathDef {
    pub name: &'static str,        // = `path` of cells_expected.csv = runs.csv `path`
    pub family: Family,            // Read | Write | Concurrency | Ceiling | Control: picks the module
    pub action: Action,            // { prepare, arm, iterate }: three fn(&mut Run) -> io::Result<()>
    pub durability: Option<Durability>,        // runs.csv `durability` (na when None)
    pub threads: u32, pub processes: u32, pub writer: bool,   // runs.csv, 1/1/0 outside P4
    pub ceiling: Ceiling,          // runs.csv `ceiling_mode` (none, list_only, ..., digest)
    pub stat_delay_us: u32,        // 50 on control_planted_stat only
    pub warmup: u32, pub k: u32, pub budget_s: u32,           // see section 4
    pub calls: fn(&Shape) -> Calls,   // expected system calls; Shape { nodes, comments, amendments }
}
pub fn registry() -> Vec<Box<dyn Cell>> { PATHS.iter().map(Row::boxed).collect() }
```

`Row` is the one struct that implements `Cell`: it holds a `&'static PathDef` and a `Run`
`{ fs: Arc<CountingFs>, handle: Option<CachedCampaign>, ids, bytes, shape }`. Modules by family hold **functions and
their `Action` constants**, never a copy of a campaign or of a cell: `read.rs` (cold open, warm, after change, single
node, diagnostics, `tree_rev`), `write.rs`, `concurrency.rs`, `ceilings.rs`, `controls.rs`.

One example row per family (the rest of each family differs by one field):

| name | family | action | key fields | `calls(&Shape)`, `files = nodes + comments + amendments` |
|:--|:--|:--|:--|:--|
| `warm_read_nochange` | Read | warm handle, no `arm`, `iterate = read()` | warmup 2, k 10 | 3 `list_dir`, `files` `stat`, 0 `read` |
| `write_replace_fsync` | Write | warm handle, `iterate = replace(expected_rev)` | `durability: Fsync` | refresh (3 lists, `files` stats) plus the write's own calls, hand-derived in Step 3 from `write.rs` / `publish.rs` |
| `conc_procs_p16_w1` | Concurrency | `iterate` = one 35 s window, P children plus a writer | `processes 16, writer true` | asserted on the first read of one handle, before the writer starts |
| `ceiling_decode_typed` | Ceiling | `prepare` preloads bytes, `iterate` decodes the sample | `ceiling: DecodeTyped` | all zero (compute only: a non-zero count means an accidental revalidation) |
| `control_planted_stat` | Control | **the warm read's own `Action`** | `stat_delay_us: 50` | same as the warm read; the delay shows in `ns` of `stat` |

**The 45 names map to rows** (`cells_expected.csv`: 1068 rows, 45 distinct `path`; every one is a row):

- Read (6): `cold_open`, `warm_read_nochange`, `warm_read_after_change`, `single_node_read`, `diagnostics`, `tree_rev`.
- Write (12): `write_{create,replace,move,comment,delete_subtree_10,batch_10}_{process,fsync}`. The tier is part of the
  name, so it is a row field, not a matrix dimension.
- Concurrency (16): `conc_threads_t{1,4,16,30}_w{0,1}` and `conc_procs_p{1,4,16,30}_w{0,1}`.
- Ceiling (8): `ceiling_list_only`, `_list_stat_nodes`, `_read_no_revalidate`, `_decode_typed`, `_decode_value`,
  `_rev_one_encode`, `_rev_two_encodes`, `_digest`.
- Control (3): `control_planted_stat`, `control_closure`, `control_overhead`.

**Parametrised, not rows:** `nodes` (5 sizes), `history` (1, 10), `build_profile` (off, on), `host` (6). They are the
columns of `cells_expected.csv`, which is **not** a full cross product (for example the writes run at 1.6k and 16k
only, the concurrency cells at 16k × 10× profile off only). So the matrix reads that CSV (embedded with
`include_str!`, so a host binary carries it) as its work list, and the table holds only what a path *is*, not where it
runs. The scaffold's `SIZES × HISTORIES` loop would run cells that were never expected; Step 4 replaces it (finding C1).

**No file of its own:** every cell opens the same kind of thing, a writable run copy of a read-only master. What
differs is only:

| step | what it does, per kind |
|:--|:--|
| `prepare` | cold open: nothing (the open *is* the iteration). Warm kinds: `CachedCampaign::open`, then **settle** (below). Ceilings: preload bytes or decoded nodes of a sample. Writes: warm handle. Concurrency: spawn readers and writer |
| `arm` (untimed, once per iteration; default no-op) | after-change: toggle one trailing byte of one node file in place with `std::fs` (a valid JSON file, so a different digest and size, and the `rev` is unchanged: formatting does not count, `rev.rs`). Delete: create a 10-node subtree through `batch` |
| `iterate` | the path once, result through `black_box` |

## 3. Signatures, racy state and cold against warm

**Signature of the warm read, from the code (finding S1):** `Entries::revalidate` runs `sync_kind` once per record
directory (`nodes`, `_comments`, `_amendments`), and each starts with a `list_dir`. So a warm read with no change is
**3 lists + `files` stats + 0 reads**, not "1 list" as R01 and the brief say. Cold open is `Store::open`: 1 more list
(the root check), then 3 lists, `files` stats, `files` reads. After one external change: 3 lists, `files` stats,
1 read. The count of `files` comes from the opened store (`campaign().nodes()`, `comments()`, `amendments()`), so
`signature()` needs no `Spec`.

**Comparison:** `Cell::signature() -> SyscallCounts` carries `ns` and `bytes` that an expectation cannot give, so only
`calls` are compared. The scaffold's `main.rs` compares the cumulative snapshot, which includes `prepare`; Step 4
resets the counters after `prepare` and compares iteration 0's delta. A mismatch excludes the run
(`excluded 1`, `exclusion_reason signature_mismatch`, `signature_ok 0`): a timing never counts without it.

**Racy state (`RACY_WINDOW`, `cache.rs`, `store.md` §Cache).** A file whose mtime is within 2 s of its read is read
again on every validation, until a read finds it older. So:

- *Warm, no change.* The run copy keeps the master's mtimes, so no entry is racy. `prepare` still **settles**: after
  `open`, call `read()` until its `CountingFs` delta shows 0 reads (at most 10 tries, 0.5 s apart). This costs
  nothing if the master is old, and protects the first run on a freshly generated master. The counters are reset
  after the settle, so iteration 0 shows exactly 3 / `files` / 0.
- *A copy that resets mtimes* makes every entry racy: the warm signature then shows `files` reads. That is the
  mutant of the gate "run copy that resets mtimes".
- *After one external change.* The changed file's mtime is now, so it is racy until 2 s pass. `arm` changes it again
  before each iteration, so every iteration reads exactly that one file and rebuilds the derived views (the cost the
  cell is for). Signature: 3 / `files` / 1.
- *Writes.* `write_through` publishes racy entries, so iteration 1 of a write cell re-reads the files iteration 0
  wrote. That is real engine behaviour and stays in the timing; the signature is asserted on iteration 0 only, before
  any write by this process.
- *Concurrency with a writer.* The signature is asserted on the first read of one handle, before the writer starts.
- **No racy cell exists in `cells_expected.csv`** although R01 Part 1 and the leaf's gate list "racy" (finding C2). I
  build none. A touch-only variant (new mtime, same bytes: 1 read, same digest, no decode) would be a one-field
  change to the after-change `Action` if the coordinator adds `warm_read_racy` to the contract.

**Cold against warm.** *Cold* is a fresh process on a warm OS page cache: the run is one process, and `cold_open` has
`warmup 0, k 1`, so each run's single sample is one real `CachedCampaign::open` of a fresh process (replicates are the
runs, as the study defines them). *Warm* re-uses an already-open handle: `prepare` opened and settled it, and
`iterate` calls `read()`.

## 4. The hot loop and its cost at 16k × 10× (208 000 files)

**Hot loop A (latency cells), per run in one child process:** `for i in 0..warmup + k { arm(); t0 = Instant::now();
iterate(); ns[i] = t0.elapsed() }`, `black_box` inside `iterate`, `k` capped by `budget_s` (floor 5), so a cell that
takes seconds an iteration (Windows warm read) cannot run for an hour. `k` is in the contract, so a capped `k` is
recorded. The loop's own cost is two `Instant::now()` and one store: under 0.1 µs against at least 0.5 ms. **Hot loop
B (P4):** each of T threads (or P processes) loops `read()` until the deadline and bumps `reads[elapsed_s]` (35 s, the
first 5 discarded as warm-up, all 35 written to `throughput.csv`). **Hot loop C (ceilings):** decode, digest or `rev`
over a preloaded sample of 1 000 nodes, so one iteration is about 10 to 30 ms, not one file of 20 µs.

**Per-iteration estimate at 208k files** (Mac APFS, `stat` about 1.0 to 1.8 µs warm; a read of a 2 to 3 KB file about
8 µs; decode about 15 to 25 µs, digest about 1 µs per KB). Every `stat` is wrapped by `CountingFs`:

| cell | estimate | basis |
|:--|:--|:--|
| warm read, single node, `tree_rev` | 0.25 to 0.6 s (central 0.4 s) | 208k stats plus 208k name allocations and a `format!` per file in `load_file` |
| `diagnostics` | about 0.7 to 1.2 s | warm read plus `mark_diagnostics` (`serde_json::to_value` of each of 16k nodes, a scan of 160k changes) |
| after one change | about 1 to 2 s | warm read plus 1 decode plus a **full** `build` of the derived views |
| cold open | about 5 to 12 s | 208k stat, open, read, decode, digest, then `build` |
| write (either tier) | about 0.5 to 0.7 s | the refresh (a warm read) plus a full `campaign.clone()` and `revs.clone()` of 16k nodes; the write's own few files are milliseconds. Dominated by the read, so P2's stage split matters, not the total |
| P4 window | 35 s each | T threads share one `&mut` handle behind a `Mutex`, so about 2 reads/s whatever T is: the finding SQ3 expects |
| Linux ext4 / Windows NTFS | about 0.5× / 5 to 10× the Mac | NTFS `metadata` is 10 to 20 µs: a warm read of 2 to 4 s |

- **CountingFs overhead.** Two `Instant::now()` plus three relaxed `fetch_add` per call, about 60 to 80 ns on a
  1.5 µs `stat`: 3 to 5% of a warm read, **the same in both builds**, so it cancels in the negative control and in the
  slope. Step 2 measures it against a bare `RealFs` loop. If it exceeds 3% of the warm read, `CountingFs` gets an
  `armed` flag (one relaxed load per call) and runs disarmed in profile-off timing; nothing else changes.
- **Memory (risk, finding R1).** The cache keeps every decoded record, and `State` clones them: I estimate 1 to 2 GB
  per handle at 208k files. 30 processes is 30 to 60 GB on a 36 GB Mac, so `conc_procs_p16` and `_p30` at 16k × 10×
  may not fit. Step 3 measures `maxrss` of one handle; the matrix then refuses a P that needs more than 70% of
  physical memory and writes the row excluded with the reason `memory` instead of swapping a shared machine.

**The run copy.** Method `set_modified`, one method on all three OS (one method removes a confound): create the
directories, then per file `fs::read` the source, `File::create` the destination, `write_all`, `set_modified(src_mtime)`
on the **same handle**, close. About 8 syscalls and 25 to 40 µs per file on APFS: **about 6 to 10 s per 208k files**
(ext4 about 3 s, NTFS 10 to 20 s, to be measured). Masters are read-only; the copy is made with default modes, so a
writer can change it without touching the master.

- **`clonefile` / reflink:** not used. It exists on APFS only (not ext4, not NTFS), so it would make the Mac differ
  from the other hosts; whether it preserves the mtime to the nanosecond is not something I will assume, and R01
  already says it "may stat differently". It stays an option, as a **separate** `copy_method` value with its own
  mtime test, only if the measured copy makes the matrix infeasible.
- **Hard links:** rejected. The after-change `arm` writes **in place**, which through a hard link would modify the
  read-only master; `set_modified` would change the master's mtime; and the inode would be shared across copies.
  A rename-based writer would be safe, an in-place writer is not.
- **Directory mtimes** are not copied: the store stats files only.

**Matrix at 16k × 10× (Mac, n = 10, estimate).** 49 cells at that size, one copy plus one open each (about 15 s), plus
the cell: reads about 22 s, writes about 22 s, concurrency about 50 s, ceilings about 16 s. About **25 min per
replicate set, about 4 h for n = 10**, plus about 1 h for 16k × 1× and the smaller sizes: **about 5 h on the Mac**.
The copy is about 65 min of it (49 cells × 10 × 8 s), so the copy cost matters more than the loop. Windows is several
times longer. Step 5's `01-report.md` replaces these with measured figures: `cell` timed on the largest master
the Mac holds (208k files is about 1 GB, with 170 GB free), copy time at 1.6k × 10× and 16k × 10× (per-file slope),
`maxrss`, and `CountingFs` armed against a bare loop.

## 5. The shape of a run

1. **Work list:** rows of `cells_expected.csv` for `--host` and this build's `build_profile`, times `--runs` (default
   10). Shuffled with a seeded SplitMix64 (seed = `SEED` xor FNV-1a of the host, no new dependency); the position is
   `order_index`. `cluster_id` is the matrix invocation (the dispatch on CI).
2. **Load gate** before each run: `getloadavg()[0]` below 1.5 (Mac) or 1.0 (dlb2); bic-msi: CPU busy below 10% from
   two `GetSystemTimes` samples 1 s apart. CI hosts are recorded, **not gated** (R01 gives no gate; finding C4). A
   failure writes an excluded row (`load_gate`), sleeps 30 s and retries the same cell with a new `run_id`, up to 20
   attempts; the gate value goes into `load_avg_1m` or `cpu_busy_pct`.
3. **Copy** the master (`generate_master`, memoised per spec) to `bench_home()/runs/<run_id>`, record `copy_method` and
   `master_hash`, then spawn **one child**: `rdm-bench cell --cell N --campaign DIR ...`. The child does `prepare`,
   resets the counters, runs hot loop A or B, and prints `key=value` lines (no new dependency): counts per method,
   `ns[]`, per-second series, page faults (`getrusage` or `GetProcessMemoryInfo`), and the `ProfilerResults` blocks
   under `profile`. The parent maps them into rows, deletes the run copy at once, and goes on.
4. **Per run:** iteration 0's delta against `calls(&Shape)`, then warm-up, then `k` timed iterations; the profiler is
   `reset()` after the warm-up and `take()` after the last. `unattributed` is `wall_ns` less the root blocks' exclusive
   time (single-thread cells only, as R01 defines closure).
5. **Host facts:** `os` and `cpu` from the machine (`sysctl`, `/proc/cpuinfo`, `PROCESSOR_IDENTIFIER`); `rustc` from
   `rustc --version`; `harness_sha` from `RDM_BENCH_SHA` else `git rev-parse`; `filesystem` and `av_state` by flag
   where the frozen `windows-sys` features cannot give them (finding B1).

## 6. What is not built

- No per-cell copied file, no per-cell campaign, no cell-specific master. No second table or copy of the grid.
- No Python on a host: the gate, the order and the copy are Rust in `matrix.rs`. Python is only `check_coverage.py`,
  run by the checker through `uv`.
- Nothing that duplicates `RecordingFs`: `CountingFs` counts and times; it does not log effects.
- No racy cell, no `clonefile`, no hard links, no armed/disarmed switch (until Step 2 measures a need).
- No edit of `cells_expected.csv`, the dictionaries, the manifests or `Cargo.toml`.

## 7. Findings (reported, not edited)

**A. Engine entry points that are not public** (engine files belong to `engine_spans`):

| # | Cell | Missing | Workaround until it exists |
|:--|:--|:--|:--|
| E1 | `ceiling_read_no_revalidate` (B) | a `CachedCampaign` accessor that returns the `&Store` **without** revalidating (for example `fn store(&self) -> &Store`). `read()` always revalidates and `Store::open` / `refresh` are `pub(crate)` | one `read()` and a loop inside a single `iterate`: per-iteration timing is then a quotient, not a sample. I would rather have the accessor |
| E2 | `ceiling_digest` (D) | `cache::digest` is `pub(crate)` | the identical `std::hash::DefaultHasher` over the bytes, a 3-line copy that would silently diverge if `digest` changes. Needs `pub` (hidden is fine) |
| E3 | `ceiling_list_only`, `_list_stat_nodes` (A) | `layout::RecordKind::dir()` is `pub(crate)` (the dir names `nodes`, `_comments`, `_amendments`) | three literals in `ceilings.rs`, fixed by the on-disk format. Minor |

Every other cell uses public API only: cold open, warm read, after change, single-node, `diagnostics()`,
`tree_rev()`, the 12 writes, the concurrency cells, `ceiling_decode_value` (`codec::decode::<Node>`),
`ceiling_rev_one_encode` (`rev::rev(&node)` alone) and `ceiling_rev_two_encodes` (`codec::encode` plus `rev::rev`,
the write path today).

**B. Frozen `Cargo.toml`.**

- **D1** `ceiling_decode_typed` needs `serde_json` as a **normal** dependency (it is a dev-dependency of `rdm-bench`;
  already in the lock through the engine). Note `Node`'s `Deserialize` itself goes through `Value`, so the typed
  ceiling is measured on `Leaf` (`serde_json::from_slice::<Leaf>`); `#[serde(flatten)] extra` makes serde buffer
  anyway, so the measured gain is an honest bound, and is itself a finding for the architecture report.
- **B1** `GetVolumeInformationW` (the Windows `filesystem`) and a free-memory check need `Win32_Storage_FileSystem` and
  `Win32_System_SystemInformation`; not in the frozen `windows-sys` features. Fallback: `--filesystem` and
  `--max-processes` flags.

**C. Spec defects and gaps.**

- **S1** Warm read is 3 lists, not 1 (section 3). R01's example and my brief say "1 list".
- **C1** The scaffold `run_matrix` loops `SIZES × HISTORIES` over every cell; `cells_expected.csv` is not a cross
  product. The matrix follows the CSV.
- **C2** No racy cell in the 45 names, while R01 Part 1 and the leaf gate list one.
- **C3** `signature_ok` is "NA when excluded"; a signature mismatch needs `excluded 1` plus a way to say why. I use
  `exclusion_reason signature_mismatch` with `signature_ok 0`. The checker should accept it.
- **C4** Not specified: a load gate for the CI hosts; the retry count and wait after a gated run; the writer's rate
  and tier in `_w1` (I propose one `comment()` per second at the default `Fsync` tier, the call rate of one agent);
  the window (35 s, 5 discarded); `warmup` and `k` per cell (table, `budget_s` cap). All are fields of `PathDef`, so a
  change is one line.
- **C5** A cell with only `load_gate` exclusions is "present" for `check_coverage.py` as the leaf specifies; it still
  shrinks the conjunction. I suggest the checker warn on a cell with no kept row and no `ci_budget` skip.
- **C6** The `Cell` trait and `main.rs` change **additively**: `def()` (the row, for the run's columns), `arm()`
  (default no-op) and `series()` (default `None`), and the counter reset after `prepare`. `registry()` and
  `CountingFs::with_stat_delay`, which `seams` uses, keep their signatures.

**D. Coordination with `bench_generator`** (the sibling; none of this is in its frozen interface):

- **G1** The cells open a campaign by its slug (the root node's `name`, `Campaign::slug`), which they cannot know
  before opening. Need a `pub const SLUG` (or a `Meta` field).
- **G2** `create`, `batch` and the delete cell's 10-node subtree need valid `Node` values. The generator already builds
  them through the store: I would reuse **its** node builder (`pub(crate) fn leaf(...)`), not write a second. Else I
  clone a generated leaf with a minted id and name, and the store may refuse its history.
- **G3** The master must hold no stray `.rdm/tmp` or `.rdm/intent` files (recovery would redo or remove them in a
  run copy), and a freshly generated master is read within 2 s of its mtimes only on the first run (handled by settle).

## 8. Order of the Steps, and what waits for the generator

| Step | Needs `bench_generator`? | Notes |
|:--|:--|:--|
| 2 `CountingFs` + its two tests | **No** | tests drive `Fs` methods on a tree made with `std::fs` |
| 3 the table | **Code: no.** Tests: `registry_names_equal_cells_expected` no; `signature_of_every_cell_holds_on_a_small_campaign` **yes** | the table and `prepare` take a `&Path`, so they never name the generator. The signature test needs a real campaign, so a sibling branch with `generate` and G1, G2 |
| 4 CSV mapping and matrix | `run_copy_preserves_mtimes` **no** (a tree of files with set mtimes). `run_matrix` and `main.rs generate` **yes**: they call `generate_master`, which does not compile before it exists | the first code that names it |
| 5 coverage, G6, mutants, `01-report.md` | **Yes** (small matrix end to end, hot-loop cost at 16k × 10×) | |

Until the sibling lands, `main.rs` keeps the frozen `generate` and `master_path`; I switch to `generate_master` in
Step 4. I stop after Step 1 until the coordinator answers "go" or "change".
