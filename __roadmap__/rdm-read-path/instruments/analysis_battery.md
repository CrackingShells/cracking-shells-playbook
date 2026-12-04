# Analysis battery

**Goal**: `rdm_analysis` loads the contract's datasets and estimates SQ1 to SQ3 with one vectorised cluster-bootstrap engine, classifies each cell against its line, reads the stage shares, and sizes n from the pilot's upper spread limit. It is the only level-1 leaf that edits the contract. **[verifier]** A fresh verifier attacks it (R01 verifier table, plus the sanity line).
**Pre-conditions**:
- [ ] `scaffold` is merged into `feat/rdm-read-path`, so `rdm_analysis/` has its empty modules and the study contract exists
- [ ] For Steps 2 to 5: the (sub-)coordinator has read `__reports__/rdm_read_path_efficiency/leaves/analysis_battery/00-design.md` and said "go"
**Success Gates**:
- ✅ [static] The design note `__reports__/rdm_read_path_efficiency/leaves/analysis_battery/00-design.md` exists and answers R01's question: one bootstrap engine for every SQ, resampling vectorised with numpy rather than Python loops over resamples × cells
- ✅ [run] `uv run --project crates/rdm-bench/analysis --with pytest pytest crates/rdm-bench/analysis/tests/test_battery.py` passes: each estimator (`median_ci`, `slope_ci`, `throughput_bound`, `stage_shares`) against values computed by hand, the outcome classification against R01's pattern table, and `size_runs` against a hand-computed half-width
- ✅ [run] `uv run --project crates/rdm-bench/analysis --with pytest pytest crates/rdm-bench/analysis/tests/test_battery.py -k one_engine` passes: SQ1, SQ2, SQ3 and the stage shares all call `cluster_bootstrap`, and no module defines a second resampling loop
- ✅ [run] `uv run <designing-tests>/scripts/study_contract.py check crates/rdm-bench/study/manifest.json` still prints `RESULT=OK` on the sample after the contract edits, and each edit is an entry in the manifest's evolution log
- ✅ [static] Each test choice matches Part 1's table: median of per-run medians with a percentile bootstrap resampling runs (dispatches on CI); OLS of log median on log files over five sizes with a cluster-bootstrap 90% interval for SQ1 and SQ2; throughput per run with a lower one-sided 95% bound for SQ3; exclusive stage shares over wall time with closure within 5%
- ✅ [static] A verifier re-derives SQ1 independently with numpy and statsmodels (run ad hoc outside the repo with `uv run --with statsmodels`), attacks the one-sided bounds and the cluster unit (R01 verifier table, plus the sanity line: an equivalent of each new helper that already existed, leftovers in the diff, the hot path's measured cost on the largest simulated cell set, fit to consumers)
- ✅ [run] `uv run crates/rdm-bench/study/hygiene.py analysis_battery` passes
- ✅ [static] Its consumers (`analysis_truth`, `findings_report`, the redesign's rerun) can use the output as it is
**References**: [R01 Part 1, "Test choices, alternatives and validity" and the pattern-of-outcomes table](../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — the estimators and the classification; [R01 Part 1, "Sample size and budget"](../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — sizing from the upper confidence limit; `crates/rdm-bench/study/manifest.json` and `dictionary.json` — the contract this leaf may edit

## Step 1: Design note
**Goal**: The bootstrap engine and the loader's shape are decided and approved before code.
**Implementation Logic**:
Write one page. Cover: what exists and is reused (the scaffold's contract and `study_contract.py` as the only validator; numpy and scipy only: the analysis project's dependencies are frozen and no leaf owns `pyproject.toml`), with colgrep hits; the data layout (columns as numpy arrays keyed by the dictionary; a `Dataset` that holds kept rows, the attrition table and the cluster index); the hot path, a single `cluster_bootstrap(values, cluster_index, statistic, B, rng)` that draws a B × n_clusters index matrix once per cell and applies the statistic by array operations, with its cost at the largest cell set (5 sizes × 2 histories × 3 OS × 10 runs, B = 10 000) and an estimate of the 1 000-simulation known-truth run; what is not built (no Python loop over resamples or cells, no BCa until coverage falls below 93%, no second loader). The note freezes the names used by `analysis_truth`, `analysis_figures` and `regenerate_findings.py`: `load.load_dataset`, `load.from_columns`, `battery.cluster_bootstrap`, `battery.median_ci`, `battery.slope_ci`, `battery.throughput_bound`, `battery.stage_shares`, `battery.classify`, `battery.run_battery`, `sizing.size_runs`, `sizing.min_detectable_slope`, `sizing.sensitivity_curve`. The (sub-)coordinator answers "go" or "change" before Step 2. Two ambiguities the note settles and reports: SQ3's "evidence against" needs an upper bound (the plan names only the lower one-sided bound), and pytest is not in the analysis project's dependencies (the tests run with `--with pytest`).
**Deliverables**: `__reports__/rdm_read_path_efficiency/leaves/analysis_battery/00-design.md`
**Consistency Checks**: `test -s __reports__/rdm_read_path_efficiency/leaves/analysis_battery/00-design.md && grep -q 'cluster_bootstrap' __reports__/rdm_read_path_efficiency/leaves/analysis_battery/00-design.md` (expected: PASS)
**Commit**: `docs(reports): design the analysis battery`

## Step 2: The loader and the contract
**Goal**: One loader turns any contract dataset into the arrays the estimators use, and the contract carries what they need.
**Implementation Logic**:
Test first in `test_battery.py`: `load_applies_missing_codes`, `load_keeps_excluded_rows_out_of_the_estimators_but_in_attrition`, `from_columns_equals_load_dataset`. Implement `load.py` with `load_dataset(manifest, dataset_id)` and `from_columns(columns, dictionary)`, both yielding the same `Dataset`, with missing codes from the dictionary, `excluded` rows removed from the estimators' arrays and kept in an attrition table, and the cluster index from `cluster_id`. If an estimator needs a column or code the scaffold missed, add it to `manifest.json` and `dictionary.json` with its unit and an evolution-log entry, then run `study_contract.py check` until `RESULT=OK`.
**Deliverables**: `crates/rdm-bench/analysis/rdm_analysis/load.py`: fns `load_dataset`, `from_columns`, type `Dataset`; `crates/rdm-bench/analysis/tests/test_battery.py`: tests `load_applies_missing_codes`, `load_keeps_excluded_rows_out_of_the_estimators_but_in_attrition`, `from_columns_equals_load_dataset`; `crates/rdm-bench/study/manifest.json`, `crates/rdm-bench/study/dictionary.json`: only the edits the estimators need, each logged
**Consistency Checks**: `uv run --project crates/rdm-bench/analysis --with pytest pytest crates/rdm-bench/analysis/tests/test_battery.py -k load` (expected: PASS)
**Commit**: `feat(rdm-analysis): load contract datasets once`

## Step 3: The engine and the three estimators
**Goal**: SQ1, SQ2 and SQ3 are estimated by one vectorised cluster bootstrap.
**Implementation Logic**:
Write tests first with hand-computed values: the median of a known list; an exact line in log-log with slope 0.5 recovered with a degenerate interval; a constant throughput series with its lower bound equal to the constant; and `one_engine`, a source-level check that only `cluster_bootstrap` draws resamples. Implement `cluster_bootstrap`, `median_ci` (median of per-run medians, percentile interval resampling runs, or dispatches on CI), `slope_ci` (OLS of log median on log files over the five sizes, resampling clusters within each size, 90% interval, closed-form per resample) and `throughput_bound` (per-run throughput, lower one-sided 95% bound, and an upper bound for the evidence-against reading).
**Deliverables**: `crates/rdm-bench/analysis/rdm_analysis/battery.py`: fns `cluster_bootstrap`, `median_ci`, `slope_ci`, `throughput_bound`; `crates/rdm-bench/analysis/tests/test_battery.py`: tests `median_ci_matches_hand_value`, `slope_ci_recovers_exact_line`, `throughput_bound_of_constant_series`, `one_engine`
**Consistency Checks**: `uv run --project crates/rdm-bench/analysis --with pytest pytest crates/rdm-bench/analysis/tests/test_battery.py -k "median or slope or throughput or one_engine"` (expected: PASS)
**Commit**: `feat(rdm-analysis): estimate SQ1 to SQ3 with one cluster bootstrap`

## Step 4: Stage shares and the outcome classification
**Goal**: P1's shares close, and each cell is read against its line exactly as R01's table says.
**Implementation Logic**:
Tests first: `stage_shares_close_within_5_percent` (shares of a planted decomposition sum to the wall time, and an unattributed share is its own row), and `classify_follows_the_pattern_table` (an interval wholly below 0.1 is support, wholly above is evidence against, straddling is inconclusive and never a pass; SQ3 on its bounds; the combined pattern "SQ1 and SQ2 support, SQ3 fails" is named). Implement `stage_shares`, `classify` and `run_battery`, which returns one row per pre-specified cell (nulls included) with its estimate, interval, line and outcome.
**Deliverables**: `crates/rdm-bench/analysis/rdm_analysis/battery.py`: fns `stage_shares`, `classify`, `run_battery`; `crates/rdm-bench/analysis/tests/test_battery.py`: tests `stage_shares_close_within_5_percent`, `classify_follows_the_pattern_table`, `run_battery_returns_every_cell`
**Consistency Checks**: `uv run --project crates/rdm-bench/analysis --with pytest pytest crates/rdm-bench/analysis/tests/test_battery.py -k "stage or classify or every_cell"` (expected: PASS)
**Commit**: `feat(rdm-analysis): read each cell against its line`

## Step 5: Sizing and the report
**Goal**: n and the minimum detectable slope come from the pilot's upper spread limit, and the leaf's evidence is on record.
**Implementation Logic**:
Test first: `size_runs_uses_the_upper_limit_not_the_observed_spread`. Implement `sizing.py`: `size_runs(spread_ucl, expected, line)` so that the interval half-width at 16k is at most 10% of the distance from the expected value to the nearest line, `min_detectable_slope(n, spread_ucl)` and `sensitivity_curve(...)`. Write `01-report.md` with the engine's measured cost at the largest cell set, what was reused, and the findings (the SQ3 bound, the missing test dependencies).
**Deliverables**: `crates/rdm-bench/analysis/rdm_analysis/sizing.py`: fns `size_runs`, `min_detectable_slope`, `sensitivity_curve`; `crates/rdm-bench/analysis/tests/test_battery.py`: test `size_runs_uses_the_upper_limit_not_the_observed_spread`; `__reports__/rdm_read_path_efficiency/leaves/analysis_battery/01-report.md`: sections "Engine cost", "Reuse", "Findings"
**Consistency Checks**: `uv run --project crates/rdm-bench/analysis --with pytest pytest crates/rdm-bench/analysis/tests/test_battery.py` (expected: PASS)
**Commit**: `feat(rdm-analysis): size the run count from the upper spread limit`
