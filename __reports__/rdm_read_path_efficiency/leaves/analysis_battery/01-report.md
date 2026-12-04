# analysis_battery: leaf report

Built on the approved note (`00-design.md`): `load.py` (the one loader), `battery.py` (the one bootstrap engine, the estimators, the classification, `run_battery`), `sizing.py`, and `tests/test_battery.py` (26 tests, 1.4 s). No contract file is touched: `manifest*.json` and `dictionary*.json` are unchanged, and `study_contract.py check manifest.json` prints `RESULT=OK`.

## Deviations from the note (all within the coordinator's amendments)

| Note said | Built | Why |
|:--|:--|:--|
| `stage_shares` reads the unattributed share | it derives it as `wall - sum(exclusive span time)` per run and never reads an `unattributed` or `syscall` row | amendment 1 (no contract edit, so E2 stays a proposal); pinned by `test_stage_shares_derive_the_unattributed_share_and_ignore_any_unattributed_row` |
| `rng: Generator` | `rng: Generator \| int \| Sequence[int]`; `run_battery` passes `[seed, ordinal]` | amendment 2: `numpy.random` appears nowhere outside `cluster_bootstrap`, `default_rng` included |
| `one_engine` forbids `random/integers/choice` | forbids every `Generator` method (taken from `dir(np.random.Generator)`, minus `spawn` and `bit_generator`), `numpy.random` and `random` imports, on the syntax tree of `battery.py`, `load.py` and `sizing.py` | amendment 2 |
| attrition: `n_excluded`, `n_kept` | one row per cell and reason, `n_runs`; the reason `kept` is the kept runs | simpler, same information |
| scipy not needed | scipy is used once: `sizing.spread_upper_limit` (`chi2.ppf`) | the upper confidence limit of a standard deviation |
| `BatteryResult`: rows, pattern, attrition | adds `.shares` (stage-share rows) and `.absent_hosts` | P1 and the "host absent" case have to be visible |
| extra names | `battery.pattern_of`, `battery.Outcome`, `battery.Pattern`, `battery.CellRow`, `battery.ShareRow`, `battery.Estimate`, `load.read_dictionary`, `load.read_expected`, `sizing.half_width`, `sizing.spread_upper_limit` | consumers need the types; `pattern_of` was accepted |

Cell reading: `MIN_CLUSTERS = 2` (an interval on one cluster is degenerate and is inconclusive, never a pass); a slope cell with any size missing is a row with `n_clusters = 0` and `INCONCLUSIVE`, and a missing size's median row has `n_clusters = 0` and no outcome; the four exploratory latency paths (`cold_open`, `warm_read_after_change`, `diagnostics`, `tree_rev`) get slope and median rows flagged `exploratory`, read against b = 0.1, and are left out of `pattern_of`.

## Engine cost

Measured with `run_battery(ds, B=10 000)` on a synthetic `Dataset` at the real cell counts: every row of `cells_expected.csv` for the six hosts, 10 runs per host cell, 3 dispatches x 3 runs on CI, Windows CI in both `run_location`s (11 748 runs, 142 560 stage rows, 10 560 series rows), written to CSV and read back with `load_dataset`. One core, this Mac, numpy 2.4.2, scratch script outside the worktree.

| Step | Measured |
|:--|--:|
| `load_dataset` (CSV parse and `from_columns`) | 0.65 s (`from_columns` on raw columns alone: 0.30 s) |
| `Dataset.cells()` (1 134 cells, one lexsort) | 0.008 s |
| `run_battery`, B = 10 000 | **1.98 s** (repeat 1.99 s) |
| `run_battery`, B = 2 000 | 0.50 s |
| rows returned | 98 slopes, 490 medians, 28 throughput, 252 share rows |
| under `cProfile` (inflates each call): `median_ci` 490 calls 0.62 s, `slope_ci` 98 calls 0.62 s, `stage_shares` 252 calls 0.72 s, `throughput_bound` 28 calls 0.04 s | |

**Against the note's 1.4 s estimate: 1.98 s, 41% more.** The per-call times of the note hold (slope 8.8 ms, median 1.2 ms); the count was short. The note counted 36 confirmatory slopes plus 24 exploratory ones and 216 share cells; the dataset has 98 slope groups (7 paths x 2 histories x 7 host and location groups, Windows twice) and 252 share cells. The estimate for G7 moves with it: **1 000 simulations at the full cell set take about 33 min at B = 10 000 (1 000 x 1.98 s), 8 min at B = 2 000**, one core, plus 0.3 s each if the simulator hands raw columns to `from_columns`; a simulated dataset that omits hosts or the exploratory paths costs less. Matrix memory comes from the shapes, not a measurement: `B x K` int64 index matrix at most 4 MB (K = 50 slots), the gather `B x K x m` at most 4 MB, chunked at 64 MB if it ever grows; stage shares use no gather. The 16k x 10x size does not enter the cost: the engine sees per-run summaries. Loops: over chunks of resamples, over strata (5), and over at most 868 engine calls per dataset (22 us overhead each); never over resamples.

## Mutants (guards seen red; the table analysis_truth's G7 builds on)

Each mutant was applied to the working tree on top of `7b75fe3` plus the step-5 files (`sizing.py` and the step-5 tests, which are the step-5 commit), the whole file `tests/test_battery.py` run, and the source restored. `M11` first survived: the SQ3 tests used a constant series and two clusters, on which the median and the minimum agree. It was triaged to a missing guard, not a row: the three-cluster hand case was added, and it is red now.

| Mutant | Commit | Failing tests |
|:--|:--|:--|
| M1 `median_ci` draws with `np.random.default_rng(0).integers` | 7b75fe3 + step 5 | `test_one_engine` |
| M2 `slope_ci` draws through `from numpy.random import default_rng` and `.choice` | same | `test_one_engine` |
| M3 flipped slope sign (`_ols_slope` negated) | same | `test_slope_ci_recovers_exact_line`, `test_slope_ci_closed_form_and_sign`, `test_mutant_a_flipped_slope_sign_changes_a_pinned_outcome`, `test_run_battery_returns_every_cell`, `test_run_battery_names_the_pattern_of_a_handle_limited_fleet` |
| M4 rows instead of clusters (the engine makes every row its own cluster) | same | `test_the_resampling_unit_is_the_cluster_not_the_row` |
| M5 excluded runs left in (`_kept_mask` keeps all) | same | `test_load_keeps_excluded_rows_out_of_the_estimators_but_in_attrition`, `test_mutant_excluded_runs_left_in_changes_the_estimate`, `test_run_battery_returns_every_cell_even_when_all_its_runs_were_excluded` |
| M6 signature failures left in | same | `test_load_keeps_excluded_rows_out_of_the_estimators_but_in_attrition` |
| M7 a dropped cell (`run_battery` forgets the first expected cell) | same | `test_run_battery_returns_every_cell`, `test_run_battery_returns_every_cell_even_when_all_its_runs_were_excluded`, `test_mutant_a_dropped_cell_changes_the_row_set`, `test_run_battery_names_the_pattern_of_a_handle_limited_fleet` |
| M8 SQ3 support read from the upper bound | same | `test_classify_follows_the_pattern_table` |
| M9 SQ1/SQ2 evidence against includes the line (`lo >= line`) | same | `test_classify_follows_the_pattern_table` |
| M10 stage shares take the unattributed share as 0 | same | `test_stage_shares_close_within_5_percent`, `test_stage_shares_derive_the_unattributed_share_and_ignore_any_unattributed_row` |
| M11 SQ3 bound on the minimum run instead of the median | same | `test_throughput_bound_of_constant_series` (after the three-cluster case; green before it) |
| M12 sizing from the observed spread (`spread_upper_limit` returns `sd`) | same | `test_size_runs_uses_the_upper_limit_not_the_observed_spread` |
| M13 slope half-width without `sqrt(Sxx)` | same | `test_size_runs_uses_the_upper_limit_not_the_observed_spread`, `test_min_detectable_slope_and_the_sensitivity_curve` |
| M14 strata ignored (clusters resampled across sizes) | same | `test_slope_ci_recovers_exact_line`, `test_slope_ci_closed_form_and_sign`, `test_strata_are_resampled_within_themselves_and_slots_follow_stratum_order`, `test_mutant_a_flipped_slope_sign_changes_a_pinned_outcome`, `test_run_battery_names_the_pattern_of_a_handle_limited_fleet` |

### Applying G7's four mutants to the battery without editing it

Each is a function of the test module that does it from outside, with its honest result pinned first.

| G7 mutant | Applied by | Pinned in |
|:--|:--|:--|
| flipped sign | `monkeypatch.setattr(battery, "_ols_slope", lambda y, xc, den: -real(y, xc, den))` (the slope statistic looks the function up at each call) | `test_mutant_a_flipped_slope_sign_changes_a_pinned_outcome`: a b = 1 slope is EVIDENCE_AGAINST honestly, SUPPORT mutated |
| iterations (or rows) instead of runs | `dataclasses.replace(ds, cluster=np.arange(ds.cluster.size))`: every row its own cluster. The battery sees only per-run summaries (`median_ns`), so a literal iterations-as-rows mutant means feeding the k iteration values as rows with one cluster each, which is the same replacement | `test_mutant_resampling_rows_instead_of_clusters_changes_the_cluster_count`: a CI-shaped cell (3 dispatches x 3 runs) has `n_clusters` 3 honestly and 9 mutated; the engine-level pin is `test_the_resampling_unit_is_the_cluster_not_the_row` |
| dropped cell | pass `expected=` without the cell. G7 must build its own expected list from the simulator's cell list or `cells_expected.csv` and compare it to the result rows: a dropped cell that is also dropped from the list given to `run_battery` is invisible to the battery | `test_mutant_a_dropped_cell_changes_the_row_set` (19 rows honest, 18 mutated) |
| excluded runs left in | `monkeypatch.setattr(load, "_kept_mask", lambda excluded, signature_ok: np.ones(excluded.shape, dtype=bool))` before `from_columns` | `test_mutant_excluded_runs_left_in_changes_the_estimate`: `n_rows` 3 honest, 4 mutated, and the interval's upper end becomes the outlier |

## Reuse

Reused: the contract as written (`dictionary*.json`: types, `missing_codes`, names; `manifest.json`: dataset ids, paths, dictionary paths; the sample CSVs through `load_dataset`), `study_contract.py` as the only validator, `cells_expected.csv` as the pre-specified cell list (through `load.read_expected`), `csv.rs`'s headers by dictionary name, and the scaffold's `[dependency-groups] dev = [pytest]`. colgrep found no bootstrap, loader or statistic in `rdm-bench` or the analysis package to reuse. Written once: one loader, one engine, one sizing module. Not built: any second loader, any loop over resamples, BCa, new dependencies, pandas.

## Findings

1. **CI's 3 dispatches x 3 runs undercover (reproducible).** Method: the real `battery.median_ci` (level 0.95, B = 2 000), 1 000 simulations per row, seeds `[20261204, s]`; each simulation draws a dispatch effect `N(0, 0.10)` (log scale) per cluster and within-dispatch noise `N(0, 0.15)` or Student t with 3 degrees of freedom times 0.15; a run's value is `exp(dispatch + noise)`, so the true median is 1 and coverage is the share of intervals containing 1. Result (the script stays in the scratchpad):

   | clusters x runs | normal noise | t3 noise |
   |:--|--:|--:|
   | 3 x 3 (9 runs, CI as planned) | 0.735 +/- 0.014 | 0.756 +/- 0.014 |
   | 9 x 1 (the same 9 runs) | 0.963 +/- 0.006 | 0.940 +/- 0.008 |
   | 10 x 1 (a host cell) | 0.943 +/- 0.007 | 0.929 +/- 0.008 |

   Not built around: CI cells keep their 3 clusters. The coordinator decides before the CI runs (more dispatches of fewer runs, or CI cells read as exploratory); G7 needs a CI-shaped (3 x 3) scenario either way. BCa does not repair three clusters.
2. **A host cell under heavy tails sits at the BCa trigger:** 0.929 +/- 0.008 for 10 x 1 with t3 noise against the 93% line (the note quoted 0.939 from a prototype; this is the real code and seeds). G7's robustness scenario decides whether BCa is added.
3. **Open decisions, left open:** which SQ3 cells are confirmatory (`run_battery` reads `conc_threads_t30` and `conc_procs_p30`, each `w0` and `w1`, so the strictest reading; narrowing is a constant, `SQ3_PATHS`); `power = 0.80` in `min_detectable_slope`, to be agreed with Eliott; B for G7 (about 33 min at 10 000, 8 min at 2 000, one core).
4. **Contract edits: none made, none needed by the code.** E1 stays proposed (`dictionary.json`, `cluster_id`: "on a host equal to `run_id`; on CI the dispatch id, shared by its runs within a cell"): the battery resamples `(cell, cluster_id)` either way, and a host with `cluster_id` shared across runs would resample as dispatches. E2 (`dictionary.stages.json`: say what the `unattributed` row carries) no longer affects the battery, which ignores that row, but figures or the regenerate script reading it would be guessing.
5. **Spec and contract defects (reported, not built around):** `warmup` is a per-run count, not a row marker (the loader checks `k > 0` on a kept row that has a median); `cells_expected.csv` has no `run_location` or `av_state` in its key, so Windows CI's two Defender passes are one expected cell for `check_coverage.py` while the battery treats them as two (it takes the `run_location`s of a host from the dataset, `default` when none); the manifest's `unit` is `run_id` on every dataset and overstates independence on CI; the spec said tests need `--with pytest`, but the dev group already holds it.
6. **SQ3's steady-state check is not made.** R01's validity condition (warm-up discarded, checked on the per-second series) needs a threshold nobody has agreed; the loader carries `Dataset.series` and `series_run` for it, and `run_battery` does not read them. A kept run with `excluded == 0` and no `signature_ok` raises in `from_columns`; `analysis_simulator`'s datasets must carry `signature_ok = 1` on kept rows.
