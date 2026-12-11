# Analysis: load as a covariate

**Goal**: The analysis uses every run, and shows beside each estimate how much it depends on the host's load: a trimmed estimate and a regression on load, with cells whose verdict flips flagged `load_sensitive`, never dropped. The manifest's evolution log records the three rulings of this amendment. Eliott, 2026-12-07: a benchmark never waits for an idle machine; load is recorded, order is randomized, and a starved run is a sensitivity analysis, not a silent exclusion.
**Pre-conditions**:
- [x] [M] `analysis_battery` and `analysis_simulator` are merged: `uv run --project crates/rdm-bench/analysis --with pytest pytest crates/rdm-bench/analysis/tests` passes on the tip
- [ ] [M] `uv run <designing-tests>/scripts/study_contract.py check crates/rdm-bench/study/manifest.json` prints `RESULT=OK` before the leaf starts
**Success Gates**:
- ⬜ [run] `uv run --project crates/rdm-bench/analysis --with pytest pytest crates/rdm-bench/analysis/tests/test_battery.py -k load` passes: (a) `run_battery` reads every kept run, with no filter on `load_avg_1m` or `cpu_busy_pct`; (b) per cell, a second median-of-medians interval after dropping the runs above the host's 90th percentile of start load (the percentile is per host and per build); (c) per cell, an OLS of log(per-run median) on load with its cluster-bootstrap interval, through the one `cluster_bootstrap` engine, with no second resampling loop (the `one_engine` test still passes); (d) a cell whose verdict against its line differs between the primary estimate and (b) or (c) carries `load_sensitive = True` in `BatteryResult.rows`; no row is removed
- ⬜ [run] `uv run --project crates/rdm-bench/analysis --with pytest pytest crates/rdm-bench/analysis/tests/test_simulate.py -k load` passes: the simulator plants a load effect (a share of runs whose time grows with load) beside the null, and the sensitivity analysis flags exactly the planted cells; with no planted load effect no cell is flagged at the pilot's spread, over 200 draws
- ⬜ [run] The load columns are read as covariates only: a test shows a run with `load_avg_1m` 99 is kept and moves the primary estimate, and `check_coverage.py`'s old "kept row below the gate" rule is not mirrored here
- ⬜ [run] The loader tolerates the new column `session_pos` (absent or `NA` in older data) and the simulator writes it only when the dictionary declares it, so that this leaf passes before `bench_sessions` adds the column; `bench_sessions` then regenerates the sample and simulated datasets with this leaf's command
- ⬜ [static] `crates/rdm-bench/study/manifest.json` carries three evolution-log entries, each with date, change, reason, `agreed_by` and `effect_on_claim`: (1) `load_gate_removed` (2026-12-07, Eliott: no load gate; load recorded per run; order randomized; only our own builds and generations are kept off a host during its matrix; the pilot's data taken under the gate stay as pilot data); (2) `bicmsi_av_state_corrected` (bic-msi runs CrowdStrike Falcon active, `CSAgent` with 7 instances in `fltmc`, with Defender real-time protection off; the pilot recorded Defender only; the Mac also runs CrowdStrike, dlb2 neither); (3) `role_based_n` (battery n = 10, probes n = 3, bic-msi's n at 16k aged agreed with Eliott after phase C)
- ⬜ [run] `uv run <designing-tests>/scripts/study_contract.py check` prints `RESULT=OK` for `manifest.json` and for each `manifest.sim_*.json`
- ⬜ [run] `uv run crates/rdm-bench/study/hygiene.py analysis_load_sensitivity` passes
- ⬜ [static] Its consumers (`findings_report`, `analysis_truth`, the redesign's rerun) can use the output as it is
**References**: [R01 Part 1, protocol and cohort](../../../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — the old load gate this replaces; [R02 Windows file cost findings](../../../../../__reports__/rdm_read_path_efficiency/02-findings_windows_file_cost_v0.md) — the CrowdStrike observation; `__reports__/rdm_read_path_efficiency/03-design_harness_budget_v0.md` §9 — what replaces the idle gate

**Cost at 16k × 10×.** Analysis cost does not depend on file counts. The two extra estimates per cell reuse the one bootstrap engine: about 2 extra `cluster_bootstrap` calls per cell, so the battery stays under 3 s per scenario at B = 2 000 (it is under 1 s today).

## Step 1: Tests first
**Goal**: The sensitivity analysis is specified by failing tests.
**Implementation Logic**:
Write the tests of the first, second and third gates against the current code: a planted load effect, a clean null, and a run at load 99 that is kept.
**Deliverables**: `crates/rdm-bench/analysis/tests/test_battery.py`: tests `test_load_trimmed_interval`, `test_load_regression`, `test_load_sensitive_flag`, `test_high_load_run_is_kept`; `crates/rdm-bench/analysis/tests/test_simulate.py`: tests `test_planted_load_effect_is_flagged`, `test_no_load_effect_flags_nothing`
**Consistency Checks**: `uv run --project crates/rdm-bench/analysis --with pytest pytest crates/rdm-bench/analysis/tests -k load` (expected: FAIL)
**Commit**: `test(rdm-analysis): specify the load sensitivity analysis`

## Step 2: The estimates and the planted effect
**Goal**: The primary estimate uses all runs, and the two sensitivity estimates exist.
**Implementation Logic**:
In `battery.py` add the trimmed and the regression estimates and the `load_sensitive` field. In `load.py` keep the load columns as covariates and accept `session_pos`. In `simulate.py` plant the load effect from `planted.json` (the load effect size is a new planted value, recorded there).
**Deliverables**: `crates/rdm-bench/analysis/rdm_analysis/battery.py`: fns `load_trimmed_ci`, `load_slope_ci`, field `load_sensitive`; `crates/rdm-bench/analysis/rdm_analysis/load.py`: `session_pos` optional; `crates/rdm-bench/analysis/rdm_analysis/simulate.py`: planted load effect; `crates/rdm-bench/study/planted.json`: `load_effect`
**Consistency Checks**: `uv run --project crates/rdm-bench/analysis --with pytest pytest crates/rdm-bench/analysis/tests` (expected: PASS)
**Commit**: `feat(rdm-analysis): report load sensitivity beside every estimate`

## Step 3: Manifest entries and the contract
**Goal**: The three rulings are on the study's record.
**Implementation Logic**:
Add the three evolution-log entries of the sixth gate to `manifest.json`. Run `study_contract.py check` on every manifest. Write the leaf report with what was reused and the findings.
**Deliverables**: `crates/rdm-bench/study/manifest.json`: evolution-log entries `load_gate_removed`, `bicmsi_av_state_corrected`, `role_based_n`; `__reports__/rdm_read_path_efficiency/leaves/analysis_load_sensitivity/01-report.md`: sections "Reuse", "Findings"
**Consistency Checks**: `uv run <designing-tests>/scripts/study_contract.py check crates/rdm-bench/study/manifest.json` (expected: PASS)
**Commit**: `docs(rdm-bench): record the gate removal, the CrowdStrike correction and role-based n`
