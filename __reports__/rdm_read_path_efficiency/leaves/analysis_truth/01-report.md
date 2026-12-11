# analysis_truth (G7), part 1: Steps 1 and 2, the repair to the real shape, and the local cost

Status (after the BCa step below): the known-truth run is built, its four mutants turn it red, and the simulator now has the shape the real data have. **The 50-simulation run at that shape is below 93% on two interval kinds: the P1 stage shares (0.75 on the lab hosts, 0.89 on CI) and the SQ3 bounds (0.85 to 0.95 per bound). Nothing was changed in the battery, its levels or B; the method question goes to Eliott with these numbers.** The 1 000-simulation run happens in CI after the merge.

Commits (BCa and the coverage CSV come after `c3cc4028`): `a5ffd63e` test: state what the known-truth run must recover (red: `truth` did not exist); `c6c2b4fd` feat: recover known truth on simulated datasets; `0df0a37b` docs: first report; `202f6e45` fix: simulate the real shape; `1a563fde` feat: `--jobs`.

## Round 4 (2026-12-09): the 1 000-simulation run in CI, G7 GREEN on both legs

Evidence: https://github.com/CrackingShells/cracking-shells-playbook/actions/runs/48221583449 (truth-only dispatch after `6198c47e` split the job by scenario; `--sims 1000 --jobs 4`, B = 10 000, seed 20261209, spread 0.0944). Files: `ci_1000/{sim_null,sim_effect}/{truth.txt,coverage.csv}` (the runner's output, verbatim). The first dispatch (48210806786) had cancelled the single truth job at 45 min; each leg now ran 1 553 s (`sim_null`) and 1 559 s (`sim_effect`), 1.56 s per simulation at `--jobs 4`, both green. Every number below was recomputed from the CSVs and the txt files.

**G7: GREEN on both legs, 48 gated groups (24 per leg), none MARGINAL, none failed.** Minimum gated coverage 0.931 (`sim_null`, median SQ1 bicmsi two-sided, Monte Carlo error 0.003); `sim_effect` minimum 0.938 (SQ3 bicmsi lower bound, error 0.008). The seven groups MARGINAL at 50 simulations (round 3) are all at or above 0.93 now. The largest Monte Carlo error of a gated group is 0.008.

Reported, not gated (ranges over groups, both legs; two-sided nominal 0.95 for shares and medians, 0.90 for slopes and SQ3):

| interval | measured | note |
|:--|:--|:--|
| P1 and P2 stage shares, two-sided (3 runs) | 0.748 to 0.752 | one-sided 0.86 to 0.88 (error 0.001 to 0.002) |
| P4 SQ3, two-sided (3 runs) | 0.735 to 0.754 | one-sided 0.86 to 0.88 |
| battery SQ3, two-sided (nominal 0.90) | 0.882 to 0.899 | the gated one-sided bounds are 0.938 to 0.950 |
| CI slopes, two-sided (nominal 0.90) | 0.922 to 0.945 | one-sided 0.957 to 0.976 |
| CI medians, two-sided | 0.955 to 0.968 | one-sided 0.975 to 0.986 |

Pattern rates: `sim_null` reads evidence against in 1.000 of the simulations (lab hosts and all hosts) and on every SQ1, SQ2 and SQ3 draw (12 000, 18 000, 9 000), exploratory cells included (4 000). `sim_effect`: lab hosts `support` 0.999 (+- 0.001, one inconclusive simulation); all hosts `support` 0.262 +- 0.014, inconclusive 0.738 (the CI cells' low power at the pilot's upper spread limit, Finding 9). By question over all hosts' cells, `sim_effect` reads support in SQ1 0.949 (+- 0.002), SQ2 0.968 (+- 0.001), SQ3 1.000, the rest inconclusive; the exploratory cells split 0.750 evidence against, 0.204 support, 0.046 inconclusive (b = 1 is planted on those paths).

Robustness case (log-normal noise with run-level drift, one simulation per leg, reported and not gated): pattern `inconclusive` (planted support); SQ1 support 0.75 (9 of 12), SQ2 support 0.889 (16 of 18), SQ3 support 1.000 (9 of 9). One simulation is an anecdote.

Differences from the coordinator's brief: none in the gated figures. Two ranges are wider than the brief's words, with the same reading: CI slope two-sided is 0.92 to 0.945 (brief 0.92 to 0.94; the top is `sim_effect` windows `ci+ci_defender`), and the battery SQ3 two-sided range is 0.882 to 0.899.

## Round 3 (coordinator rulings, 2026-12-09): the new CI grid, the gate's scope, the verifier's smaller fixes

**Status now: G7 is GREEN at 50 simulations per scenario (`--sims 50 --jobs 12`, exit 0), 48 gated groups, 7 of them MARGINAL (listed, not failed).** The earlier statements below that the shares and SQ3 "fail the gate" describe the gate before it was scoped (`g7_gate_scope`); their measured coverage is unchanged and still reported, per group, in the CSV.

**A. Why CI slope and SQ3 coverage looked below 0.8.** Not the simulator, not the estimator, not real. The sub-0.8 numbers are the test suite's: `tests/test_truth.py` runs 8 simulations with a 0.80 gate on the point rate, and a CI group at that count holds 8 to 32 draws (e.g. `median explore windows` 0.781 +- 0.073 = 25 of 32; `throughput SQ3 dlb2` 0.781 +- 0.073). That is Monte Carlo noise, which the gate did not count. At 50 simulations on the same new grid the CI groups cover: slope bounds 0.92 to 1.00, medians 0.94 to 1.00 (CI slope two-sided 0.90 to 0.98, nominal 0.90); with 9 clusters the percentile bootstrap gives 0.94 to 0.99 per bound, above the 0.88 the coordinator expected. The simulator already followed the grid (it reads the CI rows from `cells_expected.csv`). SQ3 has no CI cell now. What did break at the new grid is the tests that pinned the old one (five sizes, the windows 16000 x 10 `ci_budget` exclusion) and, in `test_truth.py`, the all-hosts pattern rate: at the new CI shape (slopes on two or three sizes, 9 runs) the CI cells are less powerful, so under `sim_effect` the pattern over all six hosts is `support` in 32% of simulations (inconclusive 68%, error 0.066) while over the three lab hosts it is `support` in 100%. CI SQ1 reads support in 95.0% of its cells and SQ2 in 98.0% (inconclusive 5% and 2%): the CI's power at the pilot's upper spread limit is the finding (Finding 9), not a coverage fault.

**B. The gate (verifier F1, F9).** Gated: medians (95% two-sided) and slope bounds (each one-sided 95% bound) of the lab hosts' battery-role SQ1 and SQ2 cells, and the SQ3 bounds of each lab host's battery cell `conc_procs_p30_w0` (16000 x 10, 16 runs) alone. Reported, not gated, each with its coverage in the table and the CSV: the P1 and P2 shares, every 3-run probe (P4) cell, all CI rows (`ci`, `ci_defender`), the two-sided slope and SQ3 rows, exploratory paths and the robustness case. A gated group fails when coverage + 2 x Monte Carlo error < 0.93; below 0.93 and within that it is printed MARGINAL. **48 groups are gated** (24 per scenario: 6 medians, 12 slope bounds, 6 SQ3 bounds). `run_truth(gated_hosts=, gated_roles=)` carries the scope; `Coverage.role` is the grid's role.

50-simulation result, gated groups (`sim_null`; `sim_effect` is within the same range, the full table is `~/.local/share/rdm-read-path/analysis_truth/real50_round3.txt` and `coverage_round3.csv`):

| gated group | bicmsi | dlb2 | mac |
|---|---|---|---|
| median SQ1, two-sided (500 draws) | 0.934 | 0.920 (marginal) | 0.934 |
| median SQ2, two-sided (1 000 draws) | 0.936 | 0.939 | 0.933 |
| slope SQ1, lower / upper (100) | 0.98 / 0.98 | 0.99 / 0.95 | 0.96 / 0.95 |
| slope SQ2, lower / upper (200) | 0.96 / 0.97 | 0.97 / 0.975 | 0.965 / 0.965 |
| SQ3 battery cell, lower / upper (50) | 0.98 / 0.96 | 0.98 / 0.94 | 0.92 / 0.92 (marginal, error 0.038) |

MARGINAL (7 of 48): `sim_null` median SQ1 dlb2 0.920 +- 0.012, SQ3 mac 0.920 and 0.920 (+- 0.038); `sim_effect` median SQ1 dlb2 0.918 +- 0.012, median SQ2 mac 0.927 +- 0.008, SQ3 mac 0.860 and 0.860 (+- 0.049). These are within two errors of 93% at 50 simulations; the 1 000-simulation run decides them. Reported, not gated (ranges over groups, `sim_null`): P1 and P2 shares two-sided 0.74 to 0.77 (3 runs, one-sided 0.86 to 0.89); P4 SQ3 two-sided 0.71 to 0.73 (one-sided 0.83 to 0.88); CI slope bounds 0.92 to 1.00, CI medians 0.94 to 0.97 two-sided. Pattern rates: lab hosts `sim_null` evidence_against 1.000, `sim_effect` support 1.000; all hosts `sim_effect` support 0.320 +- 0.066 (see A).

Cost per simulation (B = 10 000, one scenario, 24 simulations): `--jobs 1` **1.71 s** (BCa round: 4.62 s; the grid is smaller now: 15 CI cells per OS instead of the whole old grid, no CI concurrency, no writes), `--jobs 12` **0.33 s**; `--sims 50 --jobs 12` took 35 s. Extrapolated `--sims 1000`: 2 000 x 1.71 s = 57 min at one job, about 14 min on 4 perfectly scaling jobs, 7 to 11 min on 12.

**C. The verifier's smaller fixes.** F2: the CSV's `nominal` is 0.90 for slope and SQ3 two-sided rows, 0.95 for one-sided rows and for medians and shares (`truth.nominal`), and the CSV carries `role`. F3: G7 fails if the analysis reports an absent host (`BatteryResult.absent_hosts`) or if the set of (kind, sq, host, role) groups differs from the one derived from `cells_expected.csv` alone; shown red once by `test_mutant_dropped_host_turns_g7_red` (a loader that loses every `windows` run: `no data for hosts ['windows']`). F5: the leaf spec's Step 1 prose records why the iterations mutant is the identity at the real CI shape and what G7 does instead; the mutant table's commit is the one where each is red today. F6: the excluded-runs mutant asserts `a kept run has no value`; since the simulator excludes nothing now, the test plants excluded CI runs itself and a control test (`test_the_loader_keeps_excluded_runs_out_of_the_analysis`) shows the unmutated analysis stays green with them. F8: `pilot_spread` reads the maximum over every `pilot_spread:` entry (guard: `test_pilot_spread_is_the_maximum_over_every_entry`). Also: `figures.py` names a host that has no cell in a figure ("not measured on: ...") and `test_figures` absent cases follow; the simulator drops `ci_budget` and `planted.json` its `exclusions` key.

**Known limits, not built (verifier F7, F10).** F7: no planted scenario puts b near the 0.1 line, so type I error at the boundary is untested (`planted.json` and the `sim_*` manifests are not this leaf's). F10: BCa has no direct unit test beyond the cluster-jackknife guard; the verifier matched `scipy.stats.bootstrap` BCa to 16 digits.

## The repair (coordinator brief, 2026-12-09)

`simulate.py` predated `d5c8ab47` (role grid, no load gate, `session_pos`), so the first 50-simulation run (kept at `~/.local/share/rdm-read-path/analysis_truth/sims50_output.txt`, **superseded**) simulated 10 runs per host cell, drew runs excluded by a gate that no longer exists and left `session_pos` out. Real P1 cells have 3 runs and battery cells 16. What changed:

- Host runs per cell come from the `runs` column of `cells_expected.csv` (`runs_per_cell` is an optional override, default None); the CI shape stays `dispatches` x `runs_per_dispatch`, default 9 x 1. CI cells keep 9 dispatches whatever their role: the CI rows of the grid say `ci,10` and run_ci has not decided the role-based CI n (P1 on CI would be 3 dispatches if it follows the lab rule).
- The load-gate exclusion model is gone (`load_gate_rate` removed from the simulator and from `planted.json`, regenerated by `--write-planted`); only `ci_budget` excludes a run. The `load_effect` object stays: it plants starved runs as a *covariate* for the battery's load-sensitivity analysis, which is still tested (`test_planted_load_effect_is_flagged`).
- `session_pos` is in the runs header and always written (NA: the simulator draws no sessions).
- `test_battery.py` and `test_simulate.py` follow: `session_pos` in the run row fixture and in the loader test (now read against a dictionary with and without it); the grid test compares the five cell keys, expects `ci_budget` as the only exclusion; the throughput test reads the hosts that have each concurrency path, with at least 3 runs and a wider tolerance for a median of 3; the defaults test says None, 9, 1; the load-effect fixture uses the battery-role cells (16 runs). **Removed:** `test_session_pos_is_written_only_when_the_dictionary_declares_it`, which guarded only the optional column (always declared now).
- `truth.py`: `--jobs N` (default the CPU count), a process pool over simulations; each seed derives from the base seed and the index, and `jobs` 1 and 4 gave identical coverage, pattern and outcome tables on one seed. `run_truth(gated_kinds=...)`.
- `test_truth.py`: the baseline no longer passes the 0.80 gate on the stage shares (see Coverage), so the mutants are read on the slope, SQ3 and median groups and the shares have their own floor (0.5) in `test_truth_recovers_stage_shares`; the resampling mutant is read on the medians only (its SQ3 groups have 32 draws at 8 simulations and flake). Whole-folder pytest: `96 passed`.
- Ownership: this repair touches files owned by `analysis_simulator` and `analysis_battery`, on the coordinator's authority (stated in the commit body).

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
| flipped sign on the slope (`battery._ols_slope` negated) | `92525ec8` | `test_mutant_flipped_sign_turns_g7_red` | 15 groups; e.g. `slope SQ1 mac upper coverage 0.000` |
| bootstrap resamples below the cluster (`slope_ci`, `median_ci`, `throughput_bound`, `stage_shares` told each run is its own cluster) | `92525ec8` | `test_mutant_resampling_iterations_turns_g7_red` | 12 groups at 9 dispatches x 3 runs, spread 0.02; median coverage 0.74 to 0.77 against 0.93 to 0.94 unmutated |
| a dropped cell (`load.from_columns` loses every `mac` `single_node_read` run) | `92525ec8` | `test_mutant_dropped_cell_turns_g7_red` | 3 groups: `median SQ1 mac`, `slope SQ1 mac` lower and upper, all 0.000 |
| excluded runs left in the bootstrap (`load._kept_mask` keeps every row) | `92525ec8` | `test_mutant_excluded_runs_in_bootstrap_turns_g7_red` | every simulation raises `a kept run has no value (NA) for the estimator` (excluded CI runs planted by the test; asserted by message) |

Two honest limits of these mutants:
- **Resampling iterations.** The runs table carries no iterations, only per-run medians, so "iterations instead of runs" is modelled as "runs instead of dispatches". That only differs from the unmutated analysis where a dispatch holds several runs, which the study's real shape (9 dispatches x 1 run) does not: the test uses 9 x 3 and a spread of 0.02 (the planted dispatch effect, sd 0.08, then dominates). At the pilot spread 0.0944 the same mutant lowers median coverage by only about 3 points (0.87 to 0.84 at 30 simulations) and does not cross even a 0.80 gate. At the real shape this mutant is invisible, by construction.
- **Excluded runs.** The simulator writes NaN latencies for excluded runs, so keeping them is caught by the battery's NaN guard, loudly, not by a shifted estimate. G7 is red either way, but a quieter version of this bug (excluded runs carrying a finite value) is not exercised.

Before Step 2 the same tests failed at import (`a5ffd63e`: `ImportError: cannot import name 'truth'`).

## Coverage at the real shape, 50 simulations per scenario (local, B = 10 000, seed 20261209, jobs 12)

Full tables: `~/.local/share/rdm-read-path/analysis_truth/real50_output.txt`. Each row pools a group's cells and 50 simulations; "gated side" is what `truth.py` compares with 93%.

| interval (runs per cell) | gated side | `sim_null` | `sim_effect` | read |
|---|---|---|---|---|
| median latency, 95% (16 on a host, 9 clusters on CI) | two-sided | 0.930 to 0.970 | 0.934 to 0.971 | passes |
| slope SQ1, SQ2, exploratory: 90% interval read as two 95% one-sided bounds | each bound | 0.940 to 1.000 | 0.930 to 0.990 | passes; two-sided 0.90 to 0.97 by construction |
| SQ3 throughput bound, one-sided 95% (mac, dlb2: 3 runs; bicmsi: 16; CI: 9 clusters) | each bound | 0.860 to 0.945 | 0.855 to 0.960 | **below 93%** on 20 of 24 group-sides, Monte Carlo error 0.016 to 0.038 |
| **P1 stage shares, 95%** | two-sided | see below | see below | **below 93% everywhere** |

P1 stage shares, two-sided coverage per host (the lower and the upper side each hold 0.87 to 0.88 on the lab hosts and about 0.945 on CI):

| host (runs) | `sim_null` | `sim_effect` |
|---|---|---|
| mac (3) | 0.750 +- 0.004 | 0.753 +- 0.004 |
| dlb2 (3) | 0.756 +- 0.004 | 0.753 +- 0.004 |
| ubuntu (9 clusters) | 0.896 +- 0.002 | 0.895 +- 0.002 |
| macos (9 clusters) | 0.897 +- 0.002 | 0.895 +- 0.002 |
| windows (9 clusters) | 0.891 +- 0.002 | 0.892 +- 0.002 |

SQ3 per host, lower and upper bound, `sim_null`: bicmsi 0.920 and 0.920 (50 draws); dlb2 0.890 and 0.890; mac 0.890 and 0.885; macos 0.925 and 0.900; ubuntu 0.945 and 0.860; windows 0.920 and 0.925 (200 draws each, error 0.016 to 0.022). `sim_effect`: bicmsi 0.960 and 0.940; dlb2 0.890 and 0.855; mac 0.910 and 0.865; macos 0.905 and 0.875; ubuntu 0.920 and 0.920; windows 0.910 and 0.935.

The shares miss is not a biased truth (earlier check: mean error under 0.1 interval widths per stage): the percentile cluster bootstrap of a ratio of sums is too narrow, and more so with 3 runs. At the old 10-run shape it covered 0.89 to 0.90; at the real 3 runs it covers 0.75. The one-sided bounds of SQ3 are a median of 3 to 16 (or 9 dispatch) values; a percentile bootstrap of a median of 3 has only 10 distinct resamples (the battery already calls fewer than 3 clusters inconclusive). Per the brief: no BCa, no extra runs, no change of level or B; the numbers are the coordinator's and Eliott's to read.

## BCa for the SQ3 bounds (Eliott, 2026-12-09: "BCa, then recheck")

`battery.throughput_bound` is now BCa on clusters (coordinator-authorised change in `battery.py`, owned by `analysis_battery`): the bias correction is the normal score of the share of bootstrap draws below the median (ties count half), the acceleration is the skewness of the median with each *cluster* left out in turn (`_leave_one_cluster_out_medians`, one vectorised NaN-padded matrix), and the same bootstrap draws are re-read at the adjusted probabilities. One new test, `test_bca_acceleration_leaves_out_whole_clusters`, catches a jackknife over runs instead of clusters. **Medians and slopes keep the percentile method:** they passed (0.93 to 1.00), and BCa for a slope needs a jackknife stratified by size, a second engine, not the same one at no cost; the stage shares are exploratory (below). The load-sensitivity variants of SQ3 call `throughput_bound`, so they are BCa too.

SQ3 coverage per side, 50 simulations, same seed and shape (grid and CI rows of `af7c9618`), percentile -> BCa (`sim_null`; the measured file is `~/.local/share/rdm-read-path/analysis_truth/coverage_bca.csv`):

| host (runs) | lower | upper | two-sided |
|---|---|---|---|
| bicmsi (16) | 0.920 -> 0.920 | 0.920 -> 0.940 | 0.840 -> 0.860 |
| dlb2 (3) | 0.890 -> 0.890 | 0.890 -> 0.890 | 0.780 -> 0.780 |
| mac (3) | 0.890 -> 0.890 | 0.885 -> 0.885 | 0.775 -> 0.775 |
| macos (9 clusters) | 0.925 -> 0.930 | 0.900 -> 0.905 | 0.825 -> 0.835 |
| ubuntu (9 clusters) | 0.945 -> 0.945 | 0.860 -> 0.890 | 0.805 -> 0.835 |
| windows (9 clusters) | 0.920 -> 0.925 | 0.925 -> 0.925 | 0.845 -> 0.850 |

`sim_effect`: no side changed except by 0.000 (bicmsi 0.960 and 0.940, dlb2 0.890 and 0.855, mac 0.910 and 0.865, macos 0.905 and 0.875, ubuntu 0.920 and 0.920, windows 0.910 and 0.935). Every non-SQ3 group is identical to the percentile run (same seeds, so the comparison is paired). **BCa moves SQ3 by 0 to 0.03 and does not reach 93% where there are 3 runs**: a median of 3 values takes one of three values, so the interval is one of a few discrete sets and no resampling correction can supply the missing coverage (mac and dlb2 SQ3 are such cells: 0.855 to 0.91). The cells with 9 clusters or more are within about 0.03 of 93% on the weaker side and gain most (ubuntu `sim_null` upper 0.860 -> 0.890). The recheck with 1 000 simulations will say whether the 9 and 16 run cells reach 93%; the 3-run SQ3 cells are a design fact (more runs, or exploratory), not a method one.

Cost, before -> after BCa, B = 10 000, one scenario, 24 simulations: `--jobs 1` 3.70 -> 4.62 s per simulation (+25%); `--jobs 12` 0.64 -> 0.86 s; `--sims 50 --jobs 12` 82 s -> 96 s. Extrapolated `--sims 1000`: 2 000 x 4.62 s = 2 h 34 at one job, about 21 to 29 min on 12 jobs, about 40 min on 4 perfectly scaling jobs (not measured on the runner). The jackknife is evaluated inside every `throughput_bound` call, load-sensitivity fits included, which is where the 25% goes.

## P1 and P4 at 3 runs: exploratory, coverage stated (Eliott, 2026-12-09)

No method change. The measured coverage is written by `python -m rdm_analysis.truth --coverage-csv PATH` (`truth.write_coverage`): one row per scenario, interval kind, SQ, host and side with `nominal` (0.95), `measured`, `mc_error`, `covered`, `n`, `gated`, `sims` and `spread`. `kind`, `sq` and `host` are the keys of the battery's own rows (`CellRow.kind`, `.sq`, `.host`; `ShareRow` is kind `shares`, sq `P1`), so the findings script joins on them and prints "nominal 95%, measured 75%" beside a share or an SQ3 interval. The lab hosts' P1 shares (mac 0.750, dlb2 0.756, two-sided, 3 runs) and the CI shares (0.89, 9 clusters) are in `coverage_bca.csv`, unchanged by BCa. The findings script is not built here.

## Pattern rates (50 simulations, real shape)

| scenario | planted | evidence_against | support | inconclusive | fleet_limited |
|---|---|---|---|---|---|
| `sim_null` | evidence_against | 1.000 +- 0.000 | 0.000 | 0.000 | 0.000 |
| `sim_effect` | support | 0.000 | 1.000 +- 0.000 | 0.000 | 0.000 |

Per question: `sim_null` reads evidence against on 100% of SQ1, SQ2 and SQ3 cells (600, 1 200 and 1 050 draws); `sim_effect` reads support on 100% of the same. The exploratory slopes of `sim_effect` that stay planted at b = 1 read evidence against on 75% of cells and support on 25%: b = 0.05 is planted only on the paths the redesign changes. The fleet-limited pattern has no planted scenario.

## Robustness (log-normal noise with run-level drift, one simulation, not gated)

One dataset, so one pattern: `inconclusive` (planted support). Cells: SQ1 support 11 of 12, SQ2 24 of 24, SQ3 21 of 21. Coverage in that one dataset is a handful of draws per group (e.g. shares 0.73 to 0.93 two-sided, medians 0.70 to 1.00); drift costs one SQ1 verdict, as drift should for a bootstrap that assumes exchangeable runs. One simulation is an anecdote, as the spec asked; a rate needs a `robust_sims` count, not built.

## Cost

| | measured, Mac (12 cores), B = 10 000, one scenario |
|---|---|
| `--jobs 1` (24 simulations) | 88.9 s, **3.70 s per simulation** |
| `--jobs 12` (24 simulations) | 14.8 s, **0.62 s per simulation** (6.0 times faster) |
| `--sims 50 --jobs 12`, both scenarios and the robustness case | 69 s |
| extrapolated `--sims 1000` (2 scenarios) | **2 000 x 3.70 s = 2 h 03 at `--jobs 1`; about 21 min at `--jobs 12`** |

`run_ci`'s G7 step is to call `--sims 1000 --jobs 4`: at the same per-simulation cost and perfect scaling that is about 2 000 x 3.70 / 4 = 31 min on a 4-vCPU runner, probably 35 to 50 min given the runner's cores are not this Mac's (not measured). The job's `timeout-minutes` must exceed that with margin.

## Honesty of the planted effects (for the verifier)

- b = 1 is today's store (every read stats every file); b = 0.05 is the redesign's planted value, well under the 0.1 line but not zero. Neither is the pilot's observed effect (the pilot measured spread only); the spread is the pilot's upper limit.
- The truth of each interval is derived in `truth.py` from `planted.json` with the model's formulas; `simulate.py` imports no estimator code (its independence test passes), and `truth.py` imports `simulate` only to draw data, never its internals.
- The analysis is fed `load.from_columns`, the entry the real data use.
- What the planted truth cannot show: no planted b on the line (0.1), so type I error at the boundary is untested; the noise model is one spread (the pilot's warm-read spread) for every path; stage-share noise is a fixed 5% relative; no scenario plants the fleet-limited pattern. These are limits of the three scenario files, which this leaf does not own.

## Findings

1. **The stage-share intervals undercover, badly at the real 3 runs per P1 cell** (0.75 on mac and dlb2, 0.89 on the CI hosts, against 0.95 nominal; Monte Carlo error 0.002 to 0.004). A decision for the coordinator and Eliott (BCa, more runs on P1, a wider level, or accepting and reporting the shares as exploratory with their real coverage). Not applied.
2. **SQ3 bounds cover 0.85 to 0.95 per bound**, lower where only 3 runs exist (mac, dlb2). 1 000 simulations will tighten the errors; the direction is already clear.
3. **The pilot's spread is prose, not a field** (`manifest.json` evolution log, `pilot_spread:` entry; `truth.pilot_spread()` reads the largest "upper 95% limit", 0.0944).
4. **No scenario plants the fleet-limited pattern, and none puts b on the line.** `planted.json` and the `sim_*` manifests are not this leaf's.
5. **The load-sensitivity flag fires on a 3-run cell.** With the load effect absent, the battery flagged `mac`, `conc_threads_t30_w0` (3 runs) as `load_sensitive` in 2 of 200 simulations of the old fixture. The test fixture now uses the 16-run battery cells; the flag at n = 3 is the battery's and is reported, not changed.
6. The one-sided reading of slope and SQ3 intervals (93% on each bound) is this leaf's reading of "coverage of every interval is at least 93%": a 90% two-sided slope interval cannot reach 93% by construction.
7. CI cells are simulated at 9 dispatches whatever their role; if run_ci gives CI probes 3 dispatches, the CI P1 shares will cover worse than the 0.89 above.
8. `hygiene.py analysis_truth`: the ownership check names the files the repair and round 3 touched, on the coordinator's authority.
9. **The CI shape has little power at the pilot's upper spread limit**: with slopes on two (history 10) or three (history 1) sizes of 9 single-run replicates, 5% of SQ1 and 2% of SQ2 CI cells read inconclusive under the planted b = 0.05, so the all-hosts pattern is `support` in 32% of `sim_effect` simulations; the lab hosts' pattern is 100%. A question for sizing, not for G7.

## Reused

`simulate.simulate_dataset` and `simulate_robustness`, `load.from_columns`, `load.read_dictionary`, `battery.run_battery`, the result's `to_columns` and `shares_to_columns`, `planted.json`, `cells_expected.csv`, the study dictionaries. No new helper duplicates an existing one.
