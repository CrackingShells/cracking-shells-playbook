# bench_cells: report

## What it means for the next step

The baseline runs and every phase A probe can now time the six write cells (move dir, rename dir, batch of 1 and 100, refused batch, dry-run batch), the 26-reader plus 4-writer window, and the write grids. The projection cell `project_outline` is registered and excluded until `graph_view` lands. **The full write-path grid is over the hosts' caps at n = 16 (Mac 1 h 45, bic-msi 23 h 37; dlb2 46 min is inside); the coordinator and Eliott need to choose n or trim cells before the baseline run** (see Pricing).

## What was built (reuse first)

| Added | Reused |
|:--|:--|
| 6 `Kind`s in `cells/write.rs` and their `Plan` signatures | `Write` state, `prepare`, `settle_aged`, `subtree`, `edit`, `batch`, `write_calls`, the effect constants |
| `writer` child role, `Writers` set, `spawn_child`/`go`/`collect` helpers in `cells/concurrency.rs` | `ReaderPool`, the line protocol, `Series.peak_rss_bytes`, journal restore |
| `conc_procs_p30_w4` (`PathDef.writer_procs`) | `procs_window` |
| `project_outline` (stub, `read::PROJECT`) | `latency()` row builder |
| `NAMED_GRIDS`, `DEFERRED` in `matrix.rs` | `parse_expected`, `--skip`/`--reason` |
| `budget.py --emit-grid --grid {write_leaf_probe,write_path}`, `price_grid` | `role_grid`, `per_host`, `emit_grid`, `emit_cost_table` |

Rows: `cells_expected.csv` +58 (Mac +22, dlb2 +22, bic-msi +14); `cost_table.csv` +395 (keys not present only; existing rows untouched); grids `write_leaf_probe.csv` 60 rows, `write_path.csv` 369 rows. Registry 52 to 60 cells.

## Gates

| Gate | Result |
|:--|:--|
| `cargo test --workspace --locked` | PASS (exit 0) |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | PASS (exit 0) |
| `cargo test -p rdm-bench --locked` | PASS (45 unit, 3, 41 cells, 38 generator; the workspace run repeats it) |
| `uv run --with pytest pytest crates/rdm-bench/study/test_budget.py` | PASS (11) |
| `budget.py --emit-grid` reproduces `cells_expected.csv` | PASS (byte for byte, before and after) |
| Per-cell smoke on the Mac, 160 nodes: the four unseen cells and `conc_procs_p30_w4` | PASS, `signature_ok=1`, writes recorded per second, `peak_rss_bytes` recorded |
| `matrix --host mac --cells <tiny grid> --runs 3` (7 write cells at 160 x 1, plus `project_outline`) then `check_coverage.py --host mac --data <out> --cells <tiny grid>` | PASS: 0 failures over 6 sessions; `host=mac expected=8 rows=24 problems=0 warnings=0`; `project_outline` rows are excluded with `needs GraphView (graph_view)`, a declared skip |
| `cargo test --workspace --features rdm-engine/profile --locked`, `cargo +1.88 check` | NOT RUN here (another worktree was running the profile gate on the same host) |
| hygiene gate | NOT RUN (the coordinator runs it) |

## Finding: a restored copy can leave a stale shared handle

The first matrix smoke failed `write_refused_batch_10_process` right after `write_move_dir_process` in one session: `op 2 of the batch failed: not found: node n_...`. The shared handle a previous cell gives back still listed leaves of the subtree the restore had removed, and `prepare` took them as "the first leaves". Isolated `cell` runs and the integration test cannot show it (one cell per process). Fix: `prepare` keeps only leaves whose file exists. The stale listing itself (a removed directory subtree still in a handle's cache after `await_delivery`) is an engine or watcher question, not settled here: worth a look by the leaf that owns the cache, since a read cell could meet it too.

## Guards seen red

Mutant table.

| Mutant | Commit | Failing test |
|:--|:--|:--|
| `write_batch_100_process` expects 99 puts instead of 100 | working tree, reverted | `cells::signature_of_every_cell_holds_on_a_small_campaign`: `write_batch_100_process: signature differs: create_dir_all: 202, 204; write_new: 101, 102; sync_file ...; rename: 100, 101` |
| the shared-handle staleness above | found by the matrix smoke | none: no unit or integration test runs two write cells in one session (smoke only) |
| a refused batch with no effect calls was pure (`is_pure` ignoring `Family::Write`) | found in development | `cells::a_registered_cell_is_pure_unless_it_changes_the_copy` (fix: write cells are never pure) |
| row counts of the grid after adding cells | found in development | `matrix::the_grid_has_its_cells_per_host_and_build` |

## Pricing (A: assumptions, the model prices the new cells)

| Grid | Mac | dlb2 | bic-msi |
|:--|:--|:--|:--|
| `write_leaf_probe` (n = 3) | 5 min 18 | 4 min 01 | 13 min 05 |
| `write_path` (n = 16) | **1 h 45** (cap 1 h) | 46 min | **23 h 37** (cap 7 h 30) |

`--battery-runs` sets n; the first run refits the model.

## Deviations

- **One commit for steps 2 and 3.** They share hunks of `cells/mod.rs`, `matrix.rs`, `budget.py` and `cells_expected.csv`; without interactive staging a split would not build. Message: `test(rdm-bench): add the write cells, the writer role and the write grids`.
- `is_pure` now returns false for `Family::Write` (a refused or dry-run batch writes its prepare files, then publishes nothing).
- `generator::FANOUT` is `pub(crate)` (the move/rename subtree size).
- `study/dictionary.json`: additive allowed `path` values.
- The three dataset names `write_path_baseline`, `write_path_after_a`, `write_path_after_b` map to one file.
- `project_outline` is excluded by a built-in `DEFERRED` merged into `--skip`; a direct `cell` run reports unsupported with the same reason.
- Writers are spawned per window, not kept in the pool (a restore reverts the revs they hold).
- A torn read is a child failure (`child_failed`), already reported by `check_coverage.py`; no new column.
- The writer mix has a sixth step (delete of the created leaf) to keep its scratch directory bounded; ids carry the writer index so two writers never collide (a smoke found `name_collision` on `moved-N`, fixed).
- `check_coverage.py` recognises `_wN` (N >= 1) as a writer cell.

## Spec defects

- Step 1 says wait for a go; the brief says proceed.
- `data/write_path/{baseline,after_a,after_b}/<host>/` and manifests cannot be made without real runs; none was fabricated.
- The spec's `check_coverage.py` command uses the default `--cells`, the whole study grid; a smoke needs `--cells <tiny grid>`.
- `cells_expected.csv` has no exclusion-reason column, so the project_outline exclusion is applied at run time.
- `matrix` refuses to start while any `cargo`/`rustc` runs on the host; with other projects building, a smoke can wait indefinitely.

## Conflicts with scaffold

None in scaffold-owned files. `study/dictionary.json` and `study/cells_expected.csv` could conflict if scaffold touches them; resolve `cells_expected.csv` by rerunning `budget.py --emit-grid`.
