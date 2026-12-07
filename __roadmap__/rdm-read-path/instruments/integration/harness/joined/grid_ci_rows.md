# Grid CI rows

**Goal**: `budget.py --emit-grid` writes the whole grid, the CI runners' rows included, so that regenerating `cells_expected.csv` from it reproduces the file in the tree byte for byte. (Amendment A3)
**Pre-conditions**:
- [ ] [M] `bench_sessions` is merged into `feat/rdm-read-path`, and `uv run --with pytest pytest crates/rdm-bench/study/test_budget.py` passes on that tip
**Success Gates**:
- ⬜ [run] `uv run crates/rdm-bench/study/budget.py --emit-grid "$OUT" && cmp "$OUT" crates/rdm-bench/study/cells_expected.csv` passes, with `$OUT` in the scratchpad: the 896 rows, with mac 126, dlb2 128, bicmsi 82, ubuntu 188, macos 186 and windows 186, in the file's present order
- ⬜ [run] A test in `test_budget.py` regenerates the grid and compares it with `cells_expected.csv` byte for byte, and it was seen red: on a mutant that drops the CI rows (today's `emit_grid`), and on one that writes the CI rows with `runs` 3
- ⬜ [static] The CI rows come from what decides them, not from a copy of the file: the CI hosts' cell names (as `read_cells` reads them) and one role `ci` with `--ci-runs` (default 10); the lab hosts' rows are unchanged; `HOSTS` still means the three lab hosts wherever a cost is summed (the CI runners have no cost rows: "no model")
- ⬜ [static] `cells_expected.csv` and every `.rs` file are unchanged (`git diff --quiet feat/rdm-read-path -- crates/rdm-bench/study/cells_expected.csv 'crates/**/*.rs'`): both are built into the binary, and the pilot's tag comes after this leaf
- ⬜ [run] `uv run crates/rdm-bench/study/hygiene.py grid_ci_rows` passes
- ⬜ [static] Its consumers (the pilot's Step 2b, `run_ci`, every later regeneration of the grid) can use the output as it is
**References**: [Gap analysis A3](../../../../../../__reports__/rdm_read_path_efficiency/04-gap_cost_table_grid_v0.md) — why; `__reports__/rdm_read_path_efficiency/leaves/bench_sessions/01-report.md` — "`budget.py --emit-grid` writes the three lab hosts only"; `crates/rdm-bench/src/matrix.rs`, `the_grid_has_its_cells_per_host_and_build` — the counts it guards (read, never edited)

## Step 1: Emit the CI rows
**Goal**: The grid's generator writes every row `cells_expected.csv` holds.
**Implementation Logic**:
Extend `emit_grid` so that, after the three lab hosts, it writes the rows of the CI runners (`ubuntu`, `macos`, `windows`) as the file has them today: one row per cell name that runner runs, role `ci`, runs from a new `--ci-runs` argument (default 10). Find where `read_cells` and `role_grid` already know the CI hosts' cells before writing anything; reuse them. Keep the CI runners out of every cost sum (`total_of`, the sweep, `emit_cost_table`). Add the byte-for-byte test to `test_budget.py` and see it red on the two mutants before green. Python only: no cargo build is needed.
**Deliverables**: `crates/rdm-bench/study/budget.py`: `emit_grid` (CI rows), `CI_HOSTS`, `--ci-runs`; `crates/rdm-bench/study/test_budget.py`: `test_emit_grid_reproduces_cells_expected`; `__reports__/rdm_read_path_efficiency/leaves/grid_ci_rows/01-report.md`: what was reused, the mutant table (mutant, commit, failing test)
**Consistency Checks**: `uv run --with pytest pytest crates/rdm-bench/study/test_budget.py && uv run crates/rdm-bench/study/hygiene.py grid_ci_rows` (expected: PASS)
**Commit**: `fix(rdm-bench): emit the CI runners' rows of the grid`
