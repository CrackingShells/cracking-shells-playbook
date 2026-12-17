# Bench cells for the write path

**Goal**: `rdm-bench` measures every write the battery asks about, at the stages R01 names, with a signature asserted before any timing counts.
**Pre-conditions**:
- [ ] `../scaffold.md` is `done`
**Success Gates**:
- ⬜ [run] `cargo test --workspace --locked`, `cargo test --workspace --features rdm-engine/profile --locked` and `cargo +1.88 check --workspace --locked` pass
- ⬜ [run] `uv run crates/rdm-bench/study/hygiene.py bench_cells --base feat/rdm-write-path` passes
- ⬜ [static] Every guard this leaf adds or strengthens was seen red against a named or injected bug; the leaf report's mutant table lists mutant, commit and failing test
- ⬜ [static] Deletion list (R01 §5): a `colgrep` search scoped to the worktree finds none of this leaf's deleted symbols on the named path; confirms marked `// confirm:` are culled; probe code is deleted and its answer recorded
- ⬜ [static] The leaf built only its rows of R01 §4; any other symbol is an entry of R01's deviation log, dated and agreed by the coordinator. The leaf report gives lines added and removed
- ⬜ [run] The guards of R01 §8.2 listed as unchanged pass unmodified
- ⬜ [run] Every new cell asserts its `CountingFs` signature before its timings count, and `cargo test -p rdm-bench` checks each signature against its definition
- ⬜ [run] `uv run crates/rdm-bench/study/check_coverage.py --host mac --data crates/rdm-bench/study/data/write_path/baseline/mac` passes on a smoke run, with the projection cell excluded with its reason
- ⬜ [run] `uv run crates/rdm-bench/study/budget.py --emit-grid` prices the write-path grids per host from `cost_table.csv`
**References**: [R01 §8.1, §9](../../../__reports__/rdm_write_path/01-design_write_path_v0.md) — the ops and the battery the cells serve; `crates/rdm-bench/src/cells/write.rs` — today's write cells (the move cell renames a leaf); `crates/rdm-bench/src/cells/concurrency.rs` — the process cells

## Step 1: Design note
**Goal**: The coordinator agrees the cells before they are written.
**Implementation Logic**:
One page: the cells below, what each reuses (`write.rs`'s writer, `producer_header`, `CountingFs`, `matrix.rs`), each signature, its cost at 16k × 10, and what is not built. Wait for the coordinator's go.
**Deliverables**: `__reports__/rdm_write_path/leaves/bench_cells/00-design.md`
**Consistency Checks**: `test -f __reports__/rdm_write_path/leaves/bench_cells/00-design.md` (expected: PASS)
**Commit**: `docs(reports): design the write-path bench cells`

## Step 2: Write cells
**Goal**: Each question of the battery has its cell.
**Implementation Logic**:
Add, beside today's cells and reusing their writer: `write_move_dir_process` (moves a directory holding a subtree of `FANOUT` nodes to another parent: the subtree term W2 removes); `write_rename_dir_process`; `write_batch_1_process` and `write_batch_100_process` (with today's `write_batch_10`, the k sweep of C2(a)); `write_refused_batch_10_process` (the last op breaks a structural rule) and `write_dryrun_batch_10_process` (C2(b)). Each declares its signature. Add their rows to `cells_expected.csv` and `cost_table.csv`.
**Deliverables**: `crates/rdm-bench/src/cells/write.rs`: the six cells; `crates/rdm-bench/src/cells/mod.rs`: registry rows; `crates/rdm-bench/study/cells_expected.csv`; `crates/rdm-bench/study/cost_table.csv`
**Consistency Checks**: `cargo test -p rdm-bench --locked` (expected: PASS)
**Commit**: `test(rdm-bench): add the write cells the write-path battery needs`

## Step 3: Writers among readers, projection, grids
**Goal**: C5, C6 and C8 have their cells, and the per-leaf probe has its grid.
**Implementation Logic**:
1. A writer child role in `concurrency.rs`: `conc_procs_p30_w4`, 26 reader and 4 writer processes running today's write mix, recording per-process peak RSS (C5) and torn reads (C8) with the existing columns.
2. `project_outline`, a projection cell, registered and excluded in `cells_expected.csv` with the reason "needs `GraphView` (graph_view)".
3. Named grids in `matrix.rs`: `write_leaf_probe` (profile-on write cells at 1.6k and 16k × 10, n = 3) and one per dataset version.
4. Dataset versions `data/write_path/{baseline,after_a,after_b}/<host>/`, with manifests on the existing dictionaries.
**Deliverables**: `crates/rdm-bench/src/cells/concurrency.rs`: cell `conc_procs_p30_w4`, the writer role; `crates/rdm-bench/src/cells/read.rs`: cell `project_outline`; `crates/rdm-bench/src/matrix.rs`: grids `write_leaf_probe`, `write_path_*`; `crates/rdm-bench/study/budget.py`: the write-path grids in `--emit-grid`
**Consistency Checks**: `uv run crates/rdm-bench/study/check_coverage.py --host mac --data crates/rdm-bench/study/data/write_path/baseline/mac` (expected: PASS)
**Commit**: `test(rdm-bench): add the writer role, the projection cell and the write grids`
