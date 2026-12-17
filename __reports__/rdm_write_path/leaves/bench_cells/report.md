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
| `NAMED_GRIDS`, `declared_skips` in `matrix.rs` | `parse_expected`, `--skip`/`--reason` |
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

## Finding: a restored copy can leave a stale shared handle (engine defect, fixed by `watch_removals`)

FSEvents reports no removal for a node file published by hard link, so a long-lived handle lists deleted nodes. The matrix smoke met it as `write_refused_batch_10_process` failing right after `write_move_dir_process` in one session (`op 2 of the batch failed: not found: node n_...`). The workaround filter in `prepare` is removed; the guard `a_handle_kept_across_write_cells_does_not_list_what_a_restore_removed` (tests/cells.rs, 12 runs of the pair at 160 x 1) is red on this branch (4 of 12 runs failed with `child_failed ... not found: node ...`) and goes green on the engine fix.

## Reader tear check

Each snapshot reader of the windows now checks every node it reads is the one asked for, and on one read in 16 cross-checks the node's computed rev with `SnapshotReader::rev` (a mismatch is re-read once, so a writer's replace between the two calls is no tear); a tear fails the child (`torn read: ...`). Red under an injected tear (every leaf read given an extra word in its goal, deleted after): `conc_procs_p30_w4` failed with `torn read: node n_3gks8g6h has rev ..., the engine reports ...`. Unit tests: `a_read_of_another_node_is_a_torn_read`, `a_node_that_is_not_the_one_the_engine_reports_is_a_torn_read`. About 30 clean window runs showed no natural tear. Separately, 2 of about 36 four-writer windows failed on a `.rdm/intent/...json` read. Cause (found by the coordinator): `procs_window` quit the reader pool, which removes `.rdm`, before the writers were reaped, so a write in flight lost its intent file. Fixed: `Writers::finish` consumes the set and reaps every writer on every path before the pool closes, and `ReaderPool::quit(&Writers)` panics if a writer is alive (seen red by reversing the order once). 48 windows of `conc_procs_p30_w4` at 160 x 1 afterwards: 0 failures.

## Skip reason in the grid

`cells_expected.csv` and the named grids have a last column `skip_reason`, written by `budget.py` from `SKIP_REASONS` (`project_outline`: `needs GraphView (graph_view)`). `matrix` merges the grid's declared skips into `--skip`; `check_coverage.py` reads the column and requires such a cell's rows to be excluded with exactly that reason. The built-in `DEFERRED` list is gone.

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
- `project_outline` is excluded through the grid's `skip_reason` column; a direct `cell` run reports unsupported with the same reason.
- Writers are spawned per window, not kept in the pool (a restore reverts the revs they hold).
- A torn read is a child failure (`child_failed`), already reported by `check_coverage.py`; no new column.
- The writer mix has a sixth step (delete of the created leaf) to keep its scratch directory bounded; ids carry the writer index so two writers never collide (a smoke found `name_collision` on `moved-N`, fixed).
- `check_coverage.py` recognises `_wN` (N >= 1) as a writer cell.

## Spec defects

- Step 1 says wait for a go; the brief says proceed.
- `data/write_path/{baseline,after_a,after_b}/<host>/` and manifests cannot be made without real runs; none was fabricated.
- The spec's `check_coverage.py` command uses the default `--cells`, the whole study grid; a smoke needs `--cells <tiny grid>`.
- `matrix` refuses to start while any `cargo`/`rustc` runs on the host; with other projects building, a smoke can wait indefinitely.

## Conflicts with scaffold

None in scaffold-owned files. `study/dictionary.json` and `study/cells_expected.csv` could conflict if scaffold touches them; resolve `cells_expected.csv` by rerunning `budget.py --emit-grid`.
