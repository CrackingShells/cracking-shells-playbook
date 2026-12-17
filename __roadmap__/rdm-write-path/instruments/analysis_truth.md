# Battery and known truth for C1, C2, C6

**Goal**: The battery judges C1, C2 and C6 against their lines, the per-leaf probe compares stages, and is seen failing and passing on known truth before any real data.
**Pre-conditions**:
- [ ] `../scaffold.md` is `done`
**Success Gates**:
- ⬜ [run] `uv run --project crates/rdm-bench/analysis pytest` passes
- ⬜ [run] `uv run <designing-tests>/scripts/study_contract.py check` prints `RESULT=OK` on each simulated write-path manifest
- ⬜ [static] The known-truth report gives, for C1 (slope 0.1 and 0), C2(b) (ratio 1.10 and 1) and C6(b) (±10 % and 0), the false-pass rate and the power, each with its Monte Carlo interval, and each figure of R01 §9.3 rendered on the simulations
- ⬜ [run] `uv run crates/rdm-bench/study/hygiene.py analysis_truth --base feat/rdm-write-path` passes
**References**: [R01 §9](../../../__reports__/rdm_write_path/01-design_write_path_v0.md) — the battery, its lines (C2 δ = 0.10, C5 32 MB, C6 ε = ±10 %, agreed 2026-12-17) and the known-truth runs; `crates/rdm-bench/analysis/rdm_analysis/{battery,simulate,truth,sizing}.py` — the SQ2 slope estimator and the read-path simulator this extends

## Step 1: The battery's new tests
**Goal**: C2 and C6 have their tests beside C1's slope.
**Implementation Logic**:
In `battery.py`, reuse the SQ2 log-log slope estimator for C1 and C2(a). Add a one-sided non-inferiority test on the log ratio (C2(b): refusal or dry run against accepted, margin 1.10) and a TOST on the log ratio (C6(b), ±10 %), both on the existing loader. The judgement is an intersection-union over hosts and cells (Berger 1982): no correction, every outcome reported.
**Deliverables**: `crates/rdm-bench/analysis/rdm_analysis/battery.py`: fns `noninferiority_log_ratio`, `tost_log_ratio`, `judge_write_path`, and a `__main__` taking `--judge <dataset dir>`; `crates/rdm-bench/analysis/tests/test_battery.py`
**Consistency Checks**: `uv run --project crates/rdm-bench/analysis pytest` (expected: PASS)
**Commit**: `feat(rdm-analysis): judge the write-path contracts`

## Step 2: The per-leaf and sizing entry points
**Goal**: The per-leaf probe and `findings_baseline` run on commands, not ad hoc notebooks.
**Implementation Logic**:
`gain_table` today compares whole runs between two manifests. Add `--per-stage`: the same bootstrap per span name over `stages.csv`, reusing its loader and its interval code. `sizing.py` has `size_runs` and no entry point: add a `__main__` taking `--manifest` that reads the per-cell spread and prints n per cell at the agreed lines, with its sensitivity curve. Both are tested on the `data/sample` dataset.
**Deliverables**: `crates/rdm-bench/analysis/rdm_analysis/gain_table.py`: flag `--per-stage`; `crates/rdm-bench/analysis/rdm_analysis/sizing.py`: `__main__` with `--manifest`; `crates/rdm-bench/analysis/tests/test_gain.py`, `test_sizing.py`
**Consistency Checks**: `uv run --project crates/rdm-bench/analysis pytest` (expected: PASS)
**Commit**: `feat(rdm-analysis): compare runs per stage and size n from a manifest`

## Step 3: Known truth
**Goal**: The battery is seen failing under H0 and passing under the effect.
**Implementation Logic**:
Extend `simulate.py` and `truth.py` to plant the scenarios in the gate, in the study contract's shape, with the read-path variances as placeholders until the baseline replaces them. Write the manifests and run `check` on them first. Render the pre-specified figures on the simulations.
**Deliverables**: `crates/rdm-bench/analysis/rdm_analysis/simulate.py`, `truth.py`: the write-path scenarios; `crates/rdm-bench/study/manifest.sim_write_*.json`; `__reports__/rdm_write_path/leaves/analysis_truth/report.md`
**Consistency Checks**: `uv run <designing-tests>/scripts/study_contract.py check crates/rdm-bench/study/manifest.sim_write_null.json` (expected: PASS)
**Commit**: `test(rdm-analysis): see the write-path battery fail on known truth`
