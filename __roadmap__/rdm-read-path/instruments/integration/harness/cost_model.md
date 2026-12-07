# Cost model: the per-cell cost table

**Goal**: `crates/rdm-bench/study/budget.py` (moved from the design scratchpad), the role-based grid it derives, `cost_table.csv` that `rdm-bench matrix` embeds, and `host_probe.py` exist, so that a matrix prints its projected duration before it starts and refuses above the host's budget. The model lives in Python; no modelling lives in Rust, so the two cannot drift.
**Pre-conditions**:
- [ ] [M] The coordinator has copied the design note and its tables to `__reports__/rdm_read_path_efficiency/03-design_harness_budget_v0.md` and the scripts `budget.py` and `host_probe.py` to the leaf's worktree (they are in the scratchpad: `budget/budget.py`, `budget/host_probe.py`)
- [x] [M] The pilot's CSVs for the Mac, dlb2 and bic-msi exist (the model's measured rows)
**Success Gates**:
- ⬜ [run] `python3 -I crates/rdm-bench/study/budget.py --full /dev/stdout` reproduces the design note's three totals with the defaults: Mac 32m28, dlb2 28m00, bic-msi 7h16 (recommended design: sessions, k from a 1 s budget, 12 s window, battery n = 10, probes n = 3), and the sweep reproduces rungs A to I; a test pins these six numbers
- ⬜ [run] `python3 -I crates/rdm-bench/study/budget.py --emit crates/rdm-bench/study/cost_table.csv` writes one row per host × build × path × size × history with `iter_s, warmup, k, setup_s, per_run_s, label` (534 rows for three hosts today; corrected to 319 by the leaf, which the role grid of 120, 120 and 79 cells gives; the 534 of the design note did not reproduce from it; coordinator, 2026-12-07), deterministically (two runs give identical bytes); every `ceiling_` row of `cells_expected.csv`, including the six wide ceilings, has a row labelled A
- ⬜ [run] `python3 -I crates/rdm-bench/study/budget.py --emit-grid` prints the role-based grid from the cell names alone (battery: warm read, warm read no change, single node, replace × 5 sizes × fresh and aged, plus `conc_procs_p30_w0` at 16k aged, n = 10, profile off; probes P1, P2, P3 at 160, 1.6k and 16k aged, P3 at 1.6k and above, n = 3, profile on; P4 at 16k aged, n = 3, 12 s window, profile off; `control_overhead` off and on at 1.6k aged n = 10; the other controls n = 3), with the host rule that bic-msi's probes stop at 1.6k aged and its P4 does not run; the columns are `host,nodes,history,path,build_profile,role,runs`; 120, 120 and 79 cells for the Mac, dlb2 and bic-msi
- ⬜ [static] Every row is tagged M measured, I interpolated, E extrapolated or A assumption, and the leaf report states the shares of projected seconds by tag (today about 5% M, 89% A), so that nobody reads an A row as a measurement
- ⬜ [run] `python3 -I crates/rdm-bench/study/host_probe.py --help` runs; run on a host it prints µs per file for the working copy, unpack and hash that replace `COPY_US`, `UNPACK_US` and `HASH_US` (the coordinator runs it on dlb2 and bic-msi; this leaf does not touch a host)
- ⬜ [static] The runtime table is in `__reports__/rdm_read_path_efficiency/leaves/cost_model/01-report.md` per host and family, as the root README's table cites it
- ⬜ [run] `uv run crates/rdm-bench/study/hygiene.py cost_model` passes (`uvx ruff check --select F` clean on the scripts; no absolute scratchpad path in either script: inputs come from arguments)
- ⬜ [static] Its consumers (`bench_sessions`, which embeds the table with `include_str!`, `pilot`, every run, the redesign's rerun) can use the output as it is
**References**: `__reports__/rdm_read_path_efficiency/03-design_harness_budget_v0.md` §6 and §7 — the model and the projection; the scripts' own docstrings — provenance letters

**Hot loop.** The script is O(cells × sizes): 534 rows, under a second. At 16k × 10× it models, it does not run, the loops of the matrix: revalidation 3 `list_dir` + 208 000 `stat` per read (Mac 0.78 s, dlb2 0.56 s extrapolated, bic-msi 36 s measured), cold open 6.0 s Mac, 3.1 s dlb2, 159 s bic-msi.

## Step 1: Move the scripts and pin the totals
**Goal**: The model is in the tree and its totals are pinned.
**Implementation Logic**:
Copy `budget.py` and `host_probe.py` into `crates/rdm-bench/study/`, replace the absolute scratchpad and worktree paths by arguments and by the study directory, and write `test_budget.py` pinning the six totals (red first against an empty script).
**Deliverables**: `crates/rdm-bench/study/budget.py`: `main`, `role_grid`, `total_of`, `VARIANTS`; `crates/rdm-bench/study/host_probe.py`: `main`; `crates/rdm-bench/study/test_budget.py`: tests `test_recommended_totals`, `test_sweep_rungs`
**Consistency Checks**: `python3 -I -m pytest crates/rdm-bench/study/test_budget.py` (expected: PASS)
**Commit**: `feat(rdm-bench): keep the runtime model in the study directory`

## Step 2: Emit the cost table and the grid
**Goal**: The two generated files are reproducible.
**Implementation Logic**:
Add `--emit` and `--emit-grid`, with a stable row order. The grid rule works from path-name prefixes (`ceiling_`, `write_`, `conc_`), so any new cell lands in its role without a code change. Write `cost_table.csv`; do not write `cells_expected.csv` (`bench_sessions` does, from this command, so that the harness and the grid change together).
**Deliverables**: `crates/rdm-bench/study/budget.py`: fns `emit_cost_table`, `emit_grid`; `crates/rdm-bench/study/cost_table.csv`; `crates/rdm-bench/study/test_budget.py`: tests `test_emit_is_deterministic`, `test_every_ceiling_has_a_row`, `test_grid_counts`
**Consistency Checks**: `python3 -I -m pytest crates/rdm-bench/study/test_budget.py` (expected: PASS)
**Commit**: `feat(rdm-bench): emit the cost table and the role-based grid`

## Step 3: Report
**Goal**: The runtime table is on record by host and family.
**Implementation Logic**:
Write the leaf report with the table, the shares by tag, the model's assumptions (rates assumed for dlb2 and bic-msi until `host_probe.py` runs) and the risk variant (growth of per-file cost forced to 0.4 per decade: Mac 47m03, dlb2 37m54, bic-msi 7h16).
**Deliverables**: `__reports__/rdm_read_path_efficiency/leaves/cost_model/01-report.md`: sections "Runtime table", "Shares by label", "Assumptions", "Findings"
**Consistency Checks**: `test -s __reports__/rdm_read_path_efficiency/leaves/cost_model/01-report.md` (expected: PASS)
**Commit**: `docs(reports): record the runtime table and what it rests on`
