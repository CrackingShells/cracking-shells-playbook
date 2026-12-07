# bench_sessions: design note

Leaf `bench_sessions` of the `rdm-read-path` harness level (amendment A2), branch
`task/rdm-read-path-bench_sessions` from `feat/rdm-read-path` at deddcfe. Written before any code; Steps 2 to 5 wait for the
coordinator's "go" or "change". Numbers marked (R03) are the harness-budget design's; every other number was measured or
counted for this note (the counts come from `budget.py --emit-grid` run on this tree, in the scratchpad).

## 0. What I need decided (everything else follows the leaf)

| # | Question | My default if you say "go" |
|:--|:--|:--|
| D1 | The process scan of `seams_gate_free` lives in `tests/seams.rs` (`scan`, `builders_among`, `refuse_if_builders`), an integration test that cannot be imported by `src/matrix.rs`; `seams.py` holds the interim filter the gate says goes with `GATES`. Neither file is in my globs. | Port the scan **verbatim** into `matrix.rs` (same names, same canned-listing tests) and report the two copies as a finding. I recommend instead: widen my globs by `tests/seams.rs`, `study/seams.py` and a new `src/builders.rs` that both include with `#[path]`, so there is one copy and I also remove the interim filter. Your call. |
| D2 | The archive's SHA-256: `rdm-bench` has no SHA-256 (`sha2 0.11.1` is a dependency of `rdm-engine` only; `rdm-engine` exposes no digest of arbitrary bytes). `Cargo.toml` belongs to no leaf. | Add `sha2 = "0.11.1"` to `rdm-bench` (already in `Cargo.lock`, one new dependency edge, no new package). If refused: the system hasher (`shasum -a 256`, `sha256sum`, `certutil -hashfile`) through `Command`, as `tar` is. |
| D3 | `cells_expected.csv` holds the three CI OS today (186 / 186 / 188 rows); `budget.py --emit-grid` writes the three lab hosts only (336 rows). | Lab hosts: the emitted grid, as is. CI hosts (`ubuntu`, `macos`, `windows`): their present rows kept, with `role = ci` and `runs = 10` until `run_ci` decides its n (its gate says it records `role` and `runs` in those rows). |
| D4 | `Prepare` (`cells/mod.rs`) and every `Action` literal are built in `cells/ceilings.rs`, which `cells_ceilings_wide` owns and I may not edit. A shared handle cannot go through a new field or argument. | The session reaches the cells through `Cell::prepare` of `mod.rs` and the family of the row (read, write, concurrency threads), not through `Action`. Ceilings and controls are untouched. If this proves not enough, it is a finding, not a patch. |
| D5 | A session's `k` is decided after prepare, but `delete_subtree_10` makes one subtree per iteration in `prepare`. | `prepare` makes the most the rule can ask for (2 + 10 = 12). One more batch of 10 nodes per unused iteration, untimed, undone by the restore. |
| D6 | The working-copy and checkpoint terms of the projection (leaf: "plus working-copy and checkpoint time") are not in `cost_table.csv` (they are the `extra` of `budget.py`, not rows). A rate constant per host would be a cost model in Rust. | Measure them: the clock-skew preflight stat-walks every master anyway, so the walk gives the host's seconds per file for a checkpoint; the first working copy (the smallest master's) gives its copy rate. Both are measured on the host, printed, and extrapolated linearly (§8). |

## 1. Dataflow

```
matrix (parent)                                         session child (rdm-bench session ...)
 plan: jobs -> sessions (seeded shuffles)                 open master's working copy
 preflight: walk every master  ---- manifest ---+         for cell in session order:
 working copy per master (clonefile / copy)     |            load reading, prepare (shared handle), measure (k rule)
 projection printed, refusal                    |            print one report block; restore from the journal
 for session in order: spawn child -----------> |         exit
   parse blocks -> rows (kept / excluded)       |
   every 25 restores and at the end:  walk copy, compare with manifest -> copy_dirty
```

One child per session (master, run index, cell group); the pure cells and the writing cells of a group run in one process, in the
session's random order; the parent keeps everything that is not a measurement (order, copies, checkpoints, rows, host facts), as
today.

## 2. What is reused

| What | Where (colgrep hit) | Use |
|:--|:--|:--|
| `Fs`, whose doc says the mutating methods are "the ones a `RecordingFs` logs" | `crates/rdm-engine/src/fs.rs:42-67` | the journal records exactly those five methods |
| `CountingFs` | `crates/rdm-bench/src/countingfs.rs` | carries the journal (a second field beside the counters; `reset` does not clear it) |
| `RecordingFs<F>` | `crates/rdm-engine/src/fs.rs:296-427` | **not reused**: built for tests and the `test-support` feature only (not in the product build or in this crate's dependency), it keeps the bytes of every write and clones the log on read. The journal needs paths only. The pattern (log after success, log what a failed write leaves) is kept. |
| `copy_preserving_mtimes`, `copy_tree` | `crates/rdm-bench/src/matrix.rs` (copy of the master) | fallback copy; its per-file body is the unit of the threaded working-copy copy; `tests/cells.rs::run_copy_preserves_mtimes` keeps guarding it |
| `make_writable`, `make_read_only` | `crates/rdm-bench/src/generator.rs:1389, 1414` | the `chmod -R u+w` after `clonefile`; masters stay read-only |
| `generate_master`, `master_path`, `hash_tree`, `Meta.master_hash`, the `<name>.hash` sidecar | `generator.rs:1776, 1379`, `hash_tree` | G5: `unpack` and the matrix start verify through them; `pack` writes them |
| `Report::parse`, `RunRow`, `append_runs`, the header test `headers_equal_the_dictionaries` | `crates/rdm-bench/src/csv.rs` | the child prints the blocks the parent already parses; `session_pos` joins the header and the dictionary together |
| `ProfilerResults` mapping (`span_rows`, `span_line`) in `csv.rs` and the `report` of `main.rs` | `csv.rs`, `main.rs` | unchanged; each block of a session carries its spans |
| `cost_table.csv`, `budget.py --emit-grid` | `crates/rdm-bench/study/` | embedded by `include_str!`; the grid regenerated by the script, not edited by hand |
| process scan | `tests/seams.rs` (`scan`, `builders_among`, `refuse_if_builders`), `seams.py:508` | see D1 |
| `Facts::probe`, `host::{load_average, cpu_busy_percent, max_rss_bytes, physical_memory_bytes}`, `SplitMix64`, `shuffle`, `order_seed`, `selected` | `matrix.rs` | kept; `Gate`, `gate_of`, `load_gate`, `Load::open` and the attempt loop go |
| the reader process and its `ready` / `go` protocol | `cells/concurrency.rs:250-340, 443` (`Readers`, `reader_main`) | extended into the pool (§6) |

No equivalent of the journal, of a tree manifest, or of a pack exists in the repository (colgrep, two searches).

## 3. Data layout of a session

**The unit.** `Session { master: (nodes, history), run: u32, group: Group, cells: Vec<&'static str> }`, built once, before the first
run, by `session_plan(rows, seed)`:

1. every row of the host's grid, one entry per run index `0..runs`, goes to the session `(master, build, run, group of its path)`;
   so a cell of n = 3 is in the sessions of run indexes 0 to 2 and a cell of n = 10 in those of 0 to 9;
2. the sessions are shuffled by `order_seed(host)` (the study's SplitMix64 Fisher-Yates, as now);
3. inside each session the cells are shuffled by a seed derived from the host seed and the session key (master, build, run, group),
   so a rerun with a filter draws the same inner order;
4. `order_index` of a run = the number of runs in the sessions before its session + its `session_pos`; `session_pos` = its
   0-based position in the session's cell order. Both are decided before the first run and written to the row: the draw is
   recorded and can be replayed from the seed.

**Identity (the study's unit, tested).** `run_id = {matrix}-{session:05}-{pos:02}` (`session_pos` is the last field).
Lab host (`mac`, `dlb2`, `bicmsi`): `cluster_id = run_id`, as the dictionary already says (the matrix wrote the matrix id
until now, so every row of a matrix was one cluster: this is a defect the leaf's gate corrects). CI host: `cluster_id` is the
dispatch (`--run-id`), the session is still the `run_id` prefix. No other column changes. `session_pos` is declared in
`dictionary.json` with `missing_codes ["NA"]` (older data have none).

**Groups** (the cells of each; `cold_open` and the mimalloc cell cannot share a process):

| group | cells | what the session opens | mutates |
|:--|:--|:--|:--|
| `read` | `warm_read_nochange`, `single_node_read`, `tree_rev`, `diagnostics`, `warm_read_after_change`, `control_closure`, `control_overhead` | one settled handle on the working copy, shared | `warm_read_after_change` only (the harness's own `std::fs::write` of one node, `read.rs::arm_change`) |
| `w_process` | the six `write_*_process` (`batch_10`, `comment`, `create`, `delete_subtree_10`, `move`, `replace`) | one handle at tier `Process` | all |
| `w_fsync` | the six `write_*_fsync` | one handle at tier `Fsync` (the tier is an `Options` field) | all |
| `conc_threads` | `conc_threads_t{1,4,16,30}_w{0,1}`: 8 windows | one handle for the 8 windows | the `_w1` windows (a comment a few times a second, at most 12 in a window) |
| `conc_procs` | `conc_procs_p{1,4,16,30}_w{0,1}`: 8 windows | the reader pool (§6) + the parent's handle | the `_w1` windows |
| `ceiling` | every `ceiling_*` of the host except `ceiling_decode_value_mimalloc` | nothing (no open) | no |
| `solo` | `cold_open`, `control_planted_stat` | one process each, as now (the open is the measurement; the planted delay is process-wide) | no |
| `alloc` | `ceiling_decode_value_mimalloc` | the other binary, `--bin-mimalloc` | no |

A host that cannot run a cell has no row for it (the grid), and a cell the binary does not support is an excluded `unsupported:`
row for the whole `(master, cell)`, as `refused` does today. The wide ceilings reach every host through the grid and the binaries:
`ceiling_decode_value_mimalloc` runs in the `alloc` group on `--bin-mimalloc PATH`; without the flag every one of its jobs is an
excluded row with the reason `allocator` (a declared skip for `check_coverage.py`); dlb2 and the Ubuntu job are given a binary
built with `--features uring`, a kernel that refuses io_uring is named cell by cell with `--allow-unsupported`, never globally.
The row's `harness_sha` for the mimalloc cell is read from that binary (a `version` subcommand printing `option_env!("RDM_BENCH_SHA")`
baked at build time, else the run-time probe as for the main binary), and a baked value that differs from the main binary's refuses
`--origin real`.

**Shared handle and the seam (D4).** A session owns `Shared { fs: Arc<CountingFs>, handles: BTreeMap<Tier, CachedCampaign> }`.
`Cell::prepare` in `mod.rs` hands the session's handle to `read::prepare_warm` / `write::prepare` / the window preparation in place
of opening one, and the first cell of a group opens it (`read::settle_copy`). After a restore the next cell does one settling read
(R03's `extra_settle`: one warm read, 0.78 s on the Mac at 208 000 files). The risk is a handle that, after the restore, differs from
a fresh open: the guard is a test that compares the shared handle's `tree_rev` and file counts after a restore with a fresh open's
(`restore_returns_the_master`). If it ever differs the fallback is to reopen after each restore (a finding with the cost: one cold
open, 6.0 s Mac, 3.1 s dlb2, 159 s bic-msi at 16k aged).

## 4. The working copy, the journal, the restore, the checkpoint

**One working copy per master per host**, at `bench_home()/work/<master name>`: made by `unpack` or, when absent, by the matrix.
`copy_method = clonefile` on the Mac (`clonefile(2)` of the directory through `libc`, then `make_writable`) and
`copy_set_modified` elsewhere (the threaded copy: 8 workers over the directory list, one `copy_tree` body per file, `set_modified` before
close; one thread costs 5.8 ms per file on bic-msi, eight 0.39 ms (R03 Appendix D)). The copy ends with a checkpoint against the
master's manifest, so a `clonefile` that lost a nanosecond is caught at once and falls back to the threaded copy (`copy_method` says
which). The working copy outlives the matrix: the `off` and `on` builds are two invocations of two binaries and share it, as R03's
totals assume (one copy per master); a start-up walk that finds it dirty recreates it.

**Pure and writing.** The class is data, derived once: a cell is *pure* when its `CountingFs` signature has
`write_new = rename = hard_link = remove_file = 0` **and** it is not one of the harness-write cells (`warm_read_after_change`).
A pure cell's run never touches the copy and takes no restore. The class is **not** what the restore trusts: the journal is.
A cell registered as pure whose journal is not empty is a defect that the next checkpoint reports as `copy_dirty` (mutant 3).

**The journal.** `CountingFs` gains `Journal { entries: Mutex<Vec<Mutation>> }`, `Mutation` being the path of every call to
`create_dir_all`, `write_new`, `rename` (both paths), `hard_link` (the link), `remove_file`, recorded before the call (a call that
fails after creating something is covered; a path never touched is harmless to restore). `reset()` clears the counters only: the
journal spans a cell's `prepare` (the scratch node, the subtrees of `delete_subtree_10`) as well as its iterations, and is cleared
by the restore. `sync_file` and `sync_dir` change no content and are not recorded.

**Coverage argument.** Every change a cell makes to the copy goes through one of three doors, and each registers:
(1) the `Fs` methods above, through the `CountingFs` that every handle of the harness is built over (`Options::fs`); the reader
processes only read; (2) the harness's own `std::fs` writes: today one, `read.rs::arm_change` (`std::fs::write` of one node
file), which calls `journal.touch(path)` and is in the `read.rs` I own; (3) the engine's writer lock (`lock.rs` calls
`std::fs::create_dir`/`OpenOptions` itself), which only ever creates `.rdm/` and the lock file under it, and `.rdm/` is removed by
every restore whether or not a journal says so. There is no fourth: `grep` of `std::fs::` in `rdm-engine/src` and in
`cells/*.rs` finds exactly these (the rest are reads, `read_dir`, `metadata`, `File::open`). The checkpoint is the proof that the
argument held, since it does not trust the journal.

**Restore** (child, after each writing cell, untimed): let T be the set of every path in the journal. Remove `.rdm/`. For each path
p in T: if the master has the file p, copy the master's bytes over the copy's p (creating its directories) and `set_modified(master
mtime)`; else, if the copy has p, remove it (a file, or a directory created by `create_dir_all` that the master does not have).
Cost O(|T|); |T| is a few dozen paths (12 writes of at most 4 paths, or 12 comments of one). Directory mtimes are not restored: the
engine never reads them (`Fs::stat` is called on files only), and the checkpoint compares directories by presence only.
The journal is also appended to a file in the session's scratch (one `write` per entry, not synced): if the child dies, the parent
restores from the file, so a crashed session does not leave a dirty copy.

**Checkpoint** (parent). The manifest of a master is built once per matrix start by the walk of the preflight: a sorted list of
`(relative path, size, mtime in ns)` per file and the presence of every directory, 12 MB at 208 000 files (R03). Every 25
restores of a copy, and for every copy at the end of the matrix, the parent walks the copy and compares. A mismatch aborts the
matrix, rewrites the rows of every run since the last good checkpoint of that copy as excluded `copy_dirty` (their rows are kept in
memory since the last checkpoint, rows are written as they come as today, and the three CSVs are rewritten from the in-memory log
on the abort path only), and exits non-zero. A matrix that is killed has no end-of-run checkpoint, so its last at most 25 restores
are unverified; that is a limit, stated in the report, not hidden (finding F3 below).

## 5. The child and its order

`rdm-bench session --campaign DIR --master DIR --group G --cells a,b,c --first-run-id ID --journal FILE [--warmup W --k K --window-s S]`
runs the cells in the order given (the parent's draw), prints per cell a block of the `key=value` lines `cell` prints today
plus `session_pos=` and the load reading taken just before the cell's `prepare`, separated by a line `---`, and restores after each
writing cell. A cell that errors is a block `child_failed: ...` and the next cell goes on after a restore. The reader pool's opens
come first in a `conc_procs` session (before any window, and before the first load reading, so the opens are not in a cell's
covariate).

`cell` and `reader` stay (`cell` is the `solo` and `alloc` child, and what the tests and one-off runs use). The load reading is the
one the host can take (`getloadavg`; `GetSystemTimes` over one second on Windows, so one second per run there: 1 s times about 480
runs, 8 minutes of the 7h16 of bic-msi); it never gates and never waits, and it includes the matrix's own residual load from the
previous cell. That is deliberate (a covariate), and is the point the verifier is asked to attack.

## 6. The reader pool

For the 8 process cells one pool of readers is opened per session: `Readers::spawn` starts the largest P of the session's cells
(30 for the full group), in parallel, and waits for each `ready`; a window wakes the first P with `go <seconds>` and reads their
series; a reader that has finished a window waits for the next `go` or for `quit`. The existing protocol (`ready`, `go`, then
`second=`, `late_reads=`, `stat_calls=` lines) gets a repetition and a `quit`; `reader_main` loops. Memory is the largest window's
today (the present check refuses a window whose `rss x (P + writer) > 70%` of RAM): the pool needs the same bytes as the P = 30 window,
so the same refusal applies, once per pool: a pool that does not fit is the cell's excluded `memory:` row, as now, and the smaller P
cells of that session run on a pool of the size that fits. After a `_w1` window the restore runs and the next window's readers
revalidate; the first seconds of the window are the discarded warm-up (5 of 35 s), as today.

## 7. The k rule

`measure` runs iteration 0 always, times it and holds it to the signature (as now); that time is *t*. Then (latency cells with no
`--warmup`/`--k`, never `cold_open`, never a window): *t* at most 0.1 s: 2 warm-up (iteration 0 is the first), k = min(10, max(3,
floor(1 s / t))); *t* at most 3 s: 1 warm-up (iteration 0 itself) and the same k; *t* above 3 s: iteration 0 is the measurement,
warm-up 0, k = 1. `cold_open` keeps 0 and 1. A `--warmup` or `--k` still overrides (the tests rely on it). `budget_k(t) -> (warmup, k)`
is a pure function with one unit test per row and per edge (0.1 s, 3 s, the floor and the cap). The `MIN_K`/`budget_s` stop is
replaced, as is `Measured.warmup`'s source; `runs.csv` keeps `warmup` and `k`. `Delete` kind: D5.

## 8. Projection, refusal, pack and unpack

`project(table, jobs, rates) -> Projection` is a pure function: the sum of `runs x per_run_s` over the selected jobs from the
embedded `cost_table.csv` (key host, build, path, nodes, history), plus for each master the working copy (files x the measured copy
rate) and its checkpoints (`ceil(restores / 25) + 1` walks at the measured walk rate), plus the per-session process starts
(counted, 0.01 s each, not modelled). It prints `projected 32m (120 cells, 591 runs; 6% E rows, 89% A rows; model of 2026-12-07
pilot)` and the five costliest cells; the percentages are the shares of `label` values in the rows used (`M`, `I`, `A`, `E`: a
row labelled `E` or `A` is an extrapolation, and the line says how much of the figure is one: that is the check against the
label misleading the refusal). It refuses above `--max-hours` (default 1 on `mac` and `dlb2`, 7.5 on `bicmsi`) unless
`--accept-projection`; a host with no rows in the table (`ubuntu`, `macos`, `windows`) prints "no model" and never refuses.
At the end `projected_vs_actual` prints both per family. The measured rates (D6): the preflight walk's seconds per file
and the smallest master's working-copy seconds per file, both linear in F (O(F) with exponent 1.1 to 1.2 measured by R03: the
projection is within a factor of 2 on that account, and the rehearsal reports the ratio).

`pack --master DIR --out FILE`: `tar --format=pax -czf` of the master directory and its sidecar through the system `tar` and gzip
(bsdtar on macOS and Windows, GNU tar on Linux); writes `FILE.manifest` (archive SHA-256, file count, `master_hash`, key).
`unpack --archive FILE --into HOME`: verifies the SHA-256, extracts, counts the files, recomputes `hash_tree` against the recorded
`master_hash` (G5), makes the master read-only, makes the working copy, runs the clock-skew preflight (every mtime at least 60 s older
than the host clock, else it names the file and refuses). Nanosecond mtimes: pax carries them; the guard is a stat walk of
a 1.6k aged master before and after, 0 mismatches (measured in Step 5, on APFS; on ext4 and NTFS by the first real unpack, reported).

## 9. Hot loops at 16k x 10x (208 000 files), multiplied out

| loop | count at 16k aged | cost per | total | scales as |
|:--|:--|:--|:--|:--|
| preflight walk = manifest (`stat` of every file) | 1 per matrix start, 2 builds | Mac 0.78 s, dlb2 0.56 s, bic-msi 36 s | Mac 1.6 s, dlb2 1.1 s, bic-msi 72 s | O(F) |
| working copy | 1 per host (shared by both builds) | Mac 4 s clone + chmod; dlb2 56 s; bic-msi 20 min one thread, **80 s** at 8 threads | as listed | O(F) |
| checkpoint (the same walk) | ~6 (off: 10 restores; on: ~50 restores at 16k) | as the walk | Mac 4.7 s, dlb2 3.4 s, bic-msi 3.6 min | O(F) per, O(restores / 25) |
| restore | ~60 writing runs at 16k | 0.05 s Mac (R03), O(touched) | Mac 3 s | O(touched), not F |
| journal | per mutating call | one `Vec` push under a mutex, ~50 ns | 12 writes x 4 paths per run, nothing | O(touched) |
| revalidation after a restore (the shared handle's settling read) | one per writing cell followed by a cell | one warm read: Mac 0.78 s | within the table's `extra_settle` | O(F) |
| reader pool opens | 30 per `conc_procs` session x 3 sessions at 16k | 3 waves x 7.6 s Mac | Mac 69 s | O(P) |
| session processes | 213 + 40 + 12 on the Mac (365 + 244 runs) | ~10 ms | 2.7 s | O(sessions) |
| `hash_tree` of an existing master, at each matrix start (existing behaviour of `generate_master`) | 2 per host | Mac 6.9 s (R03) | Mac 14 s; dlb2 and bic-msi **not measured**, to be reported by the first unpack | O(F), reads every byte |
| `plan` / `project` / `session_plan` | one pass over ~340 rows | microseconds | nothing | O(rows) |

Nothing here is superlinear at the largest cell, and nothing is O(runs x F) any more: the per-run copy of R03 §4 (29 s Mac, 6 min bic-msi)
is gone. The checkpoints on bic-msi are 3.6 min of 7h16 (0.8%); the Windows load reading is 8 min (1.8%). The leaf's matrix totals
(Mac 32m28, dlb2 28m00, bic-msi 7h16) stay the reference; the rehearsal compares the projection with the actual on a 1.6k aged
master, the 16k numbers above being the ones to confirm on the real hosts.

## 10. What is not built

Parallel cells on one host (they would be each other's load); idle detection or any wait for load; reflink on ext4 or NTFS;
a Rust tar or zstd (the system `tar` and gzip); a cost model in Rust (the table is data; the two rates are measured); a batch of
amendments inside one store call (`write.rs::plan` writes one per call; a batch would change the history shape); delta or
checkpoint masters; per-run adaptation of the table; a `session_id` column (the session is the `run_id` prefix); a pooled
`cold_open`; restoring directory mtimes; a second copy of the scan if D1 goes the recommended way.

## 11. Guards and the mutants they must catch (Step 5 records commits and failing tests)

| Mutant | Guard (a test of `tests/cells.rs` unless noted) |
|:--|:--|
| cells keep the table's order | `session_order_is_randomized` (permutation, repeats for a seed, differs by host and by session, not the table order) |
| restore skips a renamed-over file | `restore_returns_the_master`: the next checkpoint differs, the runs since the last good one are `copy_dirty` |
| a writing cell registered pure | `pure_cells_leave_the_copy_alone` (every cell classed pure leaves the manifest unchanged; a registry audit that `after_change` and the `_w1` and `write_*` cells are not pure) |
| a master with a 10 s old mtime accepted | `preflight_refuses_a_young_mtime` (names the file) |
| the projection ignores working-copy time | `projection_adds_copy_and_checkpoint_time` (a one-master table: the total moves with F) |
| `session_pos` written as the row index | `session_pos_is_written` (a session of 3 cells: positions 0, 1, 2, and unequal to the row index) |
| `cluster_id` set to the session on a lab host | `lab_host_cluster_id_equals_run_id`, and the CI case keeping the dispatch |

The other tests the leaf names: `load_is_recorded_on_every_kept_run` (a matrix run at a planted load of 10 keeps every row),
`matrix_refuses_while_our_builders_run` (canned listings, Unix and Windows), `k_follows_the_time_budget`,
`projection_above_budget_is_refused` (2 h table, 1 h, then `--accept-projection`), `pack_unpack_keeps_nanosecond_mtimes`, the
`csv.rs` header test, the grid test of `matrix.rs` (count per host: 126 `mac`, 128 `dlb2`, 82 `bicmsi` from the emitted grid, and the
three CI hosts' present rows, 186, 188 and 186), and `check_coverage.py`'s own: faults are `signature_mismatch` and `copy_dirty`, `runs` per cell,
no `GATES`. Seen red before green, each, as the brief requires.

## 12. Findings so far (not patched)

- **F1** `seams.py`'s interim filter and `tests/seams.rs`'s scan are outside the leaf's globs (D1).
- **F2** `budget.py --emit-grid` covers three hosts; the CI rows have no role (D3). Regenerating the grid reads each host's cell
  names back from `cells_expected.csv`: a name absent from the new file is lost to the next regeneration, so the CI rows must stay.
- **F3** Rows written before their checkpoint are unverified if the matrix is killed (§4). Cheaper than buffering, which would hold up to hours of rows.
- **F4** `test_budget.py` reads the live `cells_expected.csv` (coverage test); I run it after regenerating the grid and report if it moves.
- **F5** Re-verification of a master by `hash_tree` at each matrix start is O(F) bytes; unmeasured on dlb2 and bic-msi.
