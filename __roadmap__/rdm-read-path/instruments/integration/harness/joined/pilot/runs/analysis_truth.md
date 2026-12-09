# Analysis: known-truth run (G7)

**Goal**: The real analysis code is run on the simulated datasets and recovers what was planted: coverage of its intervals and the rate of each outcome pattern over 1 000 simulations at the pilot's spread, with Monte Carlo errors, plus one robustness case the fitted model did not generate. G7 is the pipeline's guard and gates the findings report. **[verifier]** A fresh verifier attacks it (R01 verifier table, plus the sanity line).
**Pre-conditions**:
- [ ] The pilot's spread is recorded in `crates/rdm-bench/study/manifest.json`
- [ ] `analysis_battery` and `analysis_simulator` are merged, and `uv run <designing-tests>/scripts/study_contract.py check` prints `RESULT=OK` on each `crates/rdm-bench/study/manifest.sim_*.json` after the simulator has written them
- [ ] No matrix is running on the machine where the reduced local runs happen: G7 is never run on a host mid-matrix
**Success Gates**:
- ⬜ [run] `uv run --project crates/rdm-bench/analysis --with pytest pytest crates/rdm-bench/analysis/tests/test_truth.py` passes at a reduced simulation count: planted *b* = 1 is read as evidence against and *b* = 0.05 as support on the SQ1 line; SQ3 on each side of 300 reads/s gives the matching outcome; planted stage shares are recovered within their intervals
- ⬜ [run] G7 seen red against each of these mutants, applied in the test by patching `rdm_analysis.battery` or `rdm_analysis.load` in process (no mutant hook in production code), recorded with commit and failing test in `__reports__/rdm_read_path_efficiency/leaves/analysis_truth/01-report.md`: a flipped sign on the slope; a bootstrap that resamples iterations instead of runs; a dropped cell; excluded runs left in the bootstrap
- ✅ [run] The 1 000-simulation run, executed in CI through `run_ci`'s step (`uv run --project crates/rdm-bench/analysis python -m rdm_analysis.truth --sims 1000`), exits 0: the coverage of every interval is at least 93% with its Monte Carlo error, each outcome pattern's rate is reported with its Monte Carlo error, and the robustness case (log-normal noise with run-level drift) is reported; the run's URL and numbers are in the leaf report
- ⬜ [static] The simulator shares no code with the estimators (the independence test of `analysis_simulator` still passes), and the analysis is fed through `load.from_columns` or the written CSVs, the same entry the real data use
- ⬜ [static] A verifier attacks circularity between the simulator and the fitter, and whether the planted effects are honest (R01 verifier table, plus the sanity line: an equivalent of each new helper that already existed, leftovers in the diff, the run's measured cost at 1 000 simulations, fit to consumers)
- ⬜ [run] `uv run crates/rdm-bench/study/hygiene.py analysis_truth` passes
- ⬜ [static] Its consumers (`findings_report`) can use the output as it is
**References**: [R01 Part 1, "Known-truth run"](../../../../../../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — what is planted and what is reported; [R01 Part 2, G7](../../../../../../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — the mutants that must turn it red; [R01 Part 1, test-choices table](../../../../../../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — the coverage fallback (BCa or more runs below 93%)

## Step 1: Tests first
**Goal**: The recovery and the mutants are tests that fail before `truth.py` exists.
**Implementation Logic**:
Write `test_truth.py`: `truth_recovers_planted_slopes`, `truth_recovers_the_sq3_side`, `truth_recovers_stage_shares`, and one test per mutant (`mutant_flipped_sign_turns_g7_red`, `mutant_resampling_iterations_turns_g7_red`, `mutant_dropped_cell_turns_g7_red`, `mutant_excluded_runs_in_bootstrap_turns_g7_red`), each patching the battery or loader in process and asserting that `truth.run_truth` reports a failure. The tests use `--sims` small enough to run quickly. **Deviation (analysis_truth, 2026-12-09):** the runs table carries per-run medians, not iterations, and at the real CI shape (nine replicate jobs of one dispatch and one run per cell) every run is its own cluster, so a bootstrap that resamples "iterations instead of runs" is the identity there. `mutant_resampling_iterations_turns_g7_red` therefore resamples below the cluster (each run its own unit) on a shape where a dispatch holds three runs and the dispatch effect dominates (spread 0.02), which is where that bug exists; at the real shape that mutant cannot be told from the unmutated analysis and G7 does not claim to catch it. The excluded-runs mutant plants excluded CI runs in the test, because the simulator no longer excludes any, and asserts the loader's message.
**Deliverables**: `crates/rdm-bench/analysis/tests/test_truth.py`: tests `truth_recovers_planted_slopes`, `truth_recovers_the_sq3_side`, `truth_recovers_stage_shares`, `mutant_flipped_sign_turns_g7_red`, `mutant_resampling_iterations_turns_g7_red`, `mutant_dropped_cell_turns_g7_red`, `mutant_excluded_runs_in_bootstrap_turns_g7_red`
**Consistency Checks**: `uv run --project crates/rdm-bench/analysis --with pytest pytest crates/rdm-bench/analysis/tests/test_truth.py` (expected: FAIL)
**Commit**: `test(rdm-analysis): state what the known-truth run must recover`

## Step 2: The known-truth run
**Goal**: One command runs the real analysis on simulations and reports coverage and pattern rates.
**Implementation Logic**:
Implement `truth.py`: `run_truth(sims, spread, seed)` draws each simulation from `simulate.simulate_dataset` at the pilot's spread (read from the manifest), feeds it through `load.from_columns` and `battery.run_battery`, and accumulates, per cell and per interval, whether the planted value lies inside it and which outcome pattern came out; it reports coverage and the pattern rates each with its Monte Carlo error, then runs `simulate.simulate_robustness` once. `main` takes `--sims` (default 1 000) and exits non-zero if any coverage is below 93%. The loop over simulations is the only Python loop; everything inside a simulation is the battery's vectorised code.
**Deliverables**: `crates/rdm-bench/analysis/rdm_analysis/truth.py`: fns `run_truth`, `coverage_with_mc_error`, `pattern_rates`, `main`
**Consistency Checks**: `uv run --project crates/rdm-bench/analysis --with pytest pytest crates/rdm-bench/analysis/tests/test_truth.py` (expected: PASS)
**Commit**: `feat(rdm-analysis): recover known truth on simulated datasets`

## Step 3: The 1 000-simulation run in CI, mutant table, report
**Goal**: G7 is green on the full run, was seen red on its mutants, and the numbers are on record.
**Implementation Logic**:
Measure the cost of 50 simulations locally (on a machine with no matrix running) and extrapolate to 1 000 before dispatching. With Eliott's word to push, let `run_ci`'s G7 step run `truth.py --sims 1000` in CI and record its URL and output. If coverage is below 93%, the fallback is BCa or more runs, decided with the coordinator and recorded, not applied silently. Write `01-report.md` with the mutant table (mutant, commit, failing test), the coverage table with Monte Carlo errors, the pattern rates, the robustness case, what was reused, and the planted effects' honesty argument for the verifier.
**Deliverables**: `__reports__/rdm_read_path_efficiency/leaves/analysis_truth/01-report.md`: sections "Mutants G7", "Coverage", "Pattern rates", "Robustness", "Cost", "Findings"
**Consistency Checks**: `uv run --project crates/rdm-bench/analysis python -m rdm_analysis.truth --sims 50` (expected: PASS)
**Commit**: `docs(reports): record the known-truth run and its mutant table`
