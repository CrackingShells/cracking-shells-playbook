# analysis_truth (G7), part 1: Steps 1 and 2 and the local cost

Status: the known-truth run is built and its four mutants turn it red. The 1 000-simulation run has not happened (it runs in CI after the merge). **The 50-simulation local run is already below 93% on one interval kind (the P1 stage shares), so Step 3's fallback question is open and goes to the coordinator; nothing was changed in the battery.**

Commits: `a5ffd63e` test(rdm-analysis): state what the known-truth run must recover (red: `truth` did not exist); `c6c2b4fd` feat(rdm-analysis): recover known truth on simulated datasets.

## What `truth.py` does

`run_truth(sims, spread, seed)` draws `sims` datasets of `sim_null` (H0 true) and of `sim_effect` (H1 true) from `simulate.simulate_dataset`, loads each through `load.from_columns` and runs `battery.run_battery` (B = 10 000, the battery's default). It asks of every interval whether it holds the planted value, derived here from `planted.json` alone (`b` for a slope, `base * host_factor * (files / ref)^b` for a median, `reads_per_s / host_factor` for SQ3, `stage_shares` and `1 - closure` for P1). It then runs `simulate_robustness` once. The loop over simulations is the only Python loop.

- The spread is the pilot's: the largest *upper 95% limit* of the `pilot_spread` entry of the manifest's evolution log, 0.0944 (bicmsi, 1600 x 10).
- Coverage is reported per group (kind, SQ, host, side) pooled over the group's cells and the simulations, with the binomial Monte Carlo error. A cell the analysis did not estimate counts as a miss; a simulation the analysis cannot read is a failure with its message.
- What is gated, at 93%: slope and SQ3 intervals are read as two **one-sided 95% bounds** (that is how their verdicts use them), so each bound is gated and the two-sided coverage is reported only; median and share intervals are 95% two-sided and gated as such. `sim_robust` is reported and never gated.
- `main --sims N` exits 1 if any gated group is below the threshold, and prints the tables, the elapsed time and the cost per simulation.

## Mutants G7

All four are applied in the test by patching `rdm_analysis.battery` or `rdm_analysis.load` in process (`monkeypatch`); production code has no mutant hook. Each test first asserts the unmutated analysis is green on the same shape, so the red is the mutant's. Reduced run: 8 simulations, B = 400, threshold 0.80 (the 93% gate is noisy at that count; every mutant is far below 0.80).

| mutant | commit seen red | failing test | what turned red (8 simulations) |
|---|---|---|---|
| flipped sign on the slope (`battery._ols_slope` negated) | `c6c2b4fd` | `test_mutant_flipped_sign_turns_g7_red` | 15 groups; e.g. `slope SQ1 mac upper coverage 0.000` |
| bootstrap resamples below the cluster (`slope_ci`, `median_ci`, `throughput_bound`, `stage_shares` told each run is its own cluster) | `c6c2b4fd` | `test_mutant_resampling_iterations_turns_g7_red` | 12 groups at 9 dispatches x 3 runs, spread 0.02; median coverage 0.74 to 0.77 against 0.93 to 0.94 unmutated |
| a dropped cell (`load.from_columns` loses every `mac` `single_node_read` run) | `c6c2b4fd` | `test_mutant_dropped_cell_turns_g7_red` | 3 groups: `median SQ1 mac`, `slope SQ1 mac` lower and upper, all 0.000 |
| excluded runs left in the bootstrap (`load._kept_mask` keeps every row) | `c6c2b4fd` | `test_mutant_excluded_runs_in_bootstrap_turns_g7_red` | every simulation raises `a kept run has no value (NA) for the estimator` |

Two honest limits of these mutants:
- **Resampling iterations.** The runs table carries no iterations, only per-run medians, so "iterations instead of runs" is modelled as "runs instead of dispatches". That only differs from the unmutated analysis where a dispatch holds several runs, which the study's real shape (9 dispatches x 1 run) does not: the test uses 9 x 3 and a spread of 0.02 (the planted dispatch effect, sd 0.08, then dominates). At the pilot spread 0.0944 the same mutant lowers median coverage by only about 3 points (0.87 to 0.84 at 30 simulations) and does not cross even a 0.80 gate. At the real shape this mutant is invisible, by construction.
- **Excluded runs.** The simulator writes NaN latencies for excluded runs, so keeping them is caught by the battery's NaN guard, loudly, not by a shifted estimate. G7 is red either way, but a quieter version of this bug (excluded runs carrying a finite value) is not exercised.

Before Step 2 the same tests failed at import (`a5ffd63e`: `ImportError: cannot import name 'truth'`).

## Coverage, 50 simulations per scenario (local, B = 10 000, seed 20261209)

Full tables: `~/.local/share/rdm-read-path/analysis_truth/sims50_output.txt`. Range of the group coverages (6 hosts; each group pools its cells and 50 simulations):

| interval | side gated | `sim_null` | `sim_effect` | note |
|---|---|---|---|---|
| median latency (95%) | two-sided | 0.944 to 0.966 | 0.931 to 0.970 | passes |
| slope SQ1, SQ2, exploratory (90%, read as 95% one-sided) | lower, upper | 0.950 to 0.995 | 0.930 to 0.990 | passes; two-sided 0.885 to 0.980 by construction |
| SQ3 throughput bound (95% one-sided) | lower, upper | 0.900 to 0.980 | 0.900 to 0.960 | **borderline**: 4 of 12 group-sides below 0.93 with Monte Carlo error 0.02 to 0.04 (200 draws, 50 for bicmsi); 1 000 simulations will decide |
| **P1 stage shares (95% two-sided)** | two-sided | **0.892 to 0.901** | **0.890 to 0.904** | **below 93%**, Monte Carlo error 0.002 to 0.003 (10 600 to 21 400 draws): not noise |

The shares miss is a real undercoverage, not a biased truth: the mean error of the point estimate is under 0.1 interval widths in every stage checked (mac, 40 simulations), and each *one-sided* side holds about 0.945 to 0.955, which is what a 90% interval would give. The percentile cluster bootstrap on a ratio of sums over 9 to 10 runs is too narrow here. Per the brief, no BCa and no extra runs were tried; the options (BCa, more runs, a wider level) are the coordinator's decision with Eliott.

## Pattern rates (50 simulations)

| scenario | planted | evidence_against | support | inconclusive | fleet_limited |
|---|---|---|---|---|---|
| `sim_null` | evidence_against | 1.000 +- 0.000 | 0.000 | 0.000 | 0.000 |
| `sim_effect` | support | 0.000 | 0.980 +- 0.020 | 0.020 +- 0.020 | 0.000 |

Per question (cell outcomes): `sim_null` reads evidence against on 100% of SQ1, SQ2 and SQ3 cells; `sim_effect` reads support on 100% of SQ1 (b = 0.05), 99.9% of SQ2 and 100% of SQ3. The exploratory slopes of `sim_effect` that stay planted at b = 1 read evidence against on 75% of cells and support on 25%: planted b = 0.05 appears only on the paths the redesign changes, so this is the planted truth and not an error. The fleet-limited pattern (SQ1 and SQ2 support, SQ3 fails) has no planted scenario (finding 3).

## Robustness (log-normal noise with run-level drift, one simulation, not gated)

One dataset, so one pattern: `inconclusive` (planted support). Cells: SQ1 support 7 of 12, SQ2 support 23 of 24, SQ3 support 21 of 21. Interval coverage in that one dataset: P1 shares 0.88 to 0.92 two-sided, median 0.80 to 1.00, SQ3 lower 0.75 to 1.00 per host (few draws per group). With drift sd 0.15 along a host's run order the verdict of some SQ1 cells is lost (inconclusive, not wrong), which is what drift should do to an exchangeable-runs bootstrap; one simulation is an anecdote, and the 1 000-simulation run reports one only too (the spec says "once"). If the robustness case is to carry a rate, `run_truth` needs `robust_sims`; not built.

## Cost

| | measured |
|---|---|
| one simulation of one scenario (simulate 0.05 s, load 0.03 s, battery 3.1 s at B = 10 000, 381 cell rows) | 3.6 s |
| `--sims 50` (2 scenarios + 1 robustness) | 366 s on the Mac, single process, no matrix running |
| extrapolated `--sims 1000` | 2 x 1000 x 3.6 s + 4 s = **7 200 s, about 2 h** on the Mac |

Expected CI time: about 2 to 3 h on a 4-vCPU `ubuntu-latest` runner (one process uses one core; the runner's per-core speed against this Mac was not measured, so the 2 to 3 h is an estimate). `run_ci`'s G7 step needs a `timeout-minutes` above that. The simulations are independent, so a process pool would cut it by the core count; it is not built (the spec says the simulation loop is the only Python loop). A bootstrap of B = 1 000 runs 7 times faster (0.43 s per simulation) but is not the battery's B.

## Honesty of the planted effects (for the verifier)

- b = 1 is today's store (every read stats every file); b = 0.05 is the redesign's planted value, well under the 0.1 line but not zero. Neither is the pilot's observed effect (the pilot measured spread only); the spread is the pilot's upper limit.
- The truth of each interval is derived in `truth.py` from `planted.json` with the model's formulas; `simulate.py` imports no estimator code (its independence test passes), and `truth.py` imports `simulate` only to draw data, never its internals.
- The analysis is fed `load.from_columns`, the entry the real data use.
- What the planted truth cannot show: no planted b on the line (0.1), so type I error at the boundary is untested; the noise model is one spread (the pilot's warm-read spread) for every path; stage-share noise is a fixed 5% relative; no scenario plants the fleet-limited pattern. These are limits of the three scenario files, which this leaf does not own.

## Findings

1. **Stage-share intervals cover 0.89 to 0.90 at 95% nominal** (50 simulations, Monte Carlo error 0.003). The decision is the coordinator's (BCa, more runs, or accept and widen the level); not applied.
2. **The pilot's spread is prose, not a field.** The manifest records it in an evolution-log entry (`pilot_spread: ... upper 95% limit ...`) and `truth.pilot_spread()` reads it with a pattern (largest limit, 0.0944); a structured field in `manifest.json` would be sturdier. The pre-condition ("recorded in the manifest") is met, but the manifest is not mine to change.
3. **No scenario plants the fleet-limited pattern, and none puts b on the line.** `planted.json` and the `sim_*` manifests are not mine; a coordinator amendment if wanted.
4. **28 tests fail on the branch's base, outside this leaf** (not run by this leaf's gates): 23 in `tests/test_battery.py` (`KeyError: 'session_pos'`: the study dictionary now declares it, the tests' fixture does not) and 5 in `tests/test_simulate.py` (cells of `cells_expected.csv` after `d5c8ab47` no longer found, e.g. no SQ3 `conc_*_t30_w0` run on some host, headers against the dictionaries, `session_pos`). They import nothing from `truth`; `test_simulate_shares_no_code_with_the_estimators` passes. Evidence: `uv run --project crates/rdm-bench/analysis --with pytest pytest crates/rdm-bench/analysis/tests -q` gives `28 failed, 69 passed`.
5. The one-sided reading of slope and SQ3 intervals (and the 93% gate on each bound) is this leaf's reading of the spec's "coverage of every interval is at least 93%": the slope interval is 90% two-sided, which cannot reach 93% by construction. Say if the coordinator wants another rule.

## Reused

`simulate.simulate_dataset` and `simulate_robustness`, `load.from_columns`, `load.read_dictionary`, `battery.run_battery`, `BatteryResult.to_columns` and `shares_to_columns`, `planted.json`, `cells_expected.csv`, the study dictionaries. No new helper duplicates an existing one.
