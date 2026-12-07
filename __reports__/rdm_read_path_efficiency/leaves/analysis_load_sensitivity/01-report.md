# analysis_load_sensitivity: report

Leaf `analysis_load_sensitivity` of `rdm-read-path`, branch `task/rdm-read-path-analysis_load_sensitivity`, from `0d2b524`. Python only; Eliott's ruling of 2026-12-07 (no load gate, load recorded, order randomized, a starved run is a sensitivity analysis) is the premise and is not reopened.

## What exists

| Piece | Where |
|:--|:--|
| `load_trimmed_ci`, `load_slope_ci`, `_load_fields`, `_verdict_differs`; ten new `CellRow` fields (`load_trim_*`, `load_n_trimmed`, `load_slope*`, `load_adj_*`, `load_sensitive`, `load_note`) | `crates/rdm-bench/analysis/rdm_analysis/battery.py` |
| `start_load` (Unix `load_avg_1m`, Windows `cpu_busy_pct`), `session_pos` optional | `.../load.py` |
| `load_effect=` and `dictionary=` arguments, `session_pos` written only when declared | `.../simulate.py` |
| `load_effect` object (share 0.8, from 5000 nodes, 3 to 9 times the old gate, 0.15 log-time per gate, cells dlb2 `single_node_read` and bicmsi `warm_read_nochange`) | `crates/rdm-bench/study/planted.json` |
| Three evolution-log entries | `crates/rdm-bench/study/manifest.json` |

How a cell reads. The primary estimate is unchanged and uses every kept run (nothing filters on load). Beside it: (b) the same estimator without the runs above the host's 90th percentile of start load (per host and build); (c) the OLS slope of log(per-run value) on start load, size fixed effects taken out, with its cluster-bootstrap interval, and the estimate with every run read at the host's 10th-percentile load under that slope. `load_sensitive` is set when (b) or (c) reads differently against the line. Medians and cells with no line carry (b) and (c) with no verdict. A cell where a size loses every run in (b), or with no load spread, says so in `load_note`.

The flip rule is not a plain inequality. A decisive verdict that only becomes inconclusive counts only if the primary point lies outside the new interval: with it inside, the interval widened because 10% of the runs were set aside. Without that rule the 200-draw null failed (seed 1110: support to inconclusive on 7 dropped runs, trimmed interval [-0.011, 0.164] around a primary point of 0.016).

## Measured

| Quantity | Value |
|:--|:--|
| 200-draw null (`test_no_load_effect_flags_nothing`: 3 hosts, SQ paths and the SQ3 cell, B = 300, planted spread 0.15, every slope at 0) | 0 flagged; 20.3 s for the test, host load average about 16 |
| Same null, 400 other draws (scratch, 8 400 verdict rows) | 0 flagged at spread 0.15; 47 flagged (0.56%) at spread 0.30 |
| Planted effect, 16 seeds (scratch) and 4 seeds (test) | exactly the 4 slope rows of the 2 planted cells flagged, every seed |
| Battery on one full scenario (`sim_effect`, 528 rows, 10 097 runs, B = 2 000, 6 hosts) | 1.12 s with the load analysis, 0.40 s primary only; +0.72 s, 1.8 extra engine calls per cell |

At 16k x 10x (208 000 files) nothing changes: the analysis reads per-run numbers, not files. The cost per cell is two bootstrap calls (the trimmed estimate and the adjusted one) plus one on the counts kernel (the load slope, no gather).

## Mutants (all run against `2f44e43`; tests as of `baf1724`)

| Mutant | Failing test |
|:--|:--|
| M1 the loader drops runs above load 10 | `test_high_load_run_is_kept` |
| M2 the cut is the median of load, not the 90th percentile | `test_load_cut_and_reference_are_the_hosts_90th_and_10th_percentiles` (first survived `test_load_trimmed_interval`; the percentile test was added in `baf1724`) |
| M2b the reference is the median of load, not the 10th percentile | same |
| M3 trimming drops nothing | `test_load_trimmed_interval` |
| M4 the regression has no size fixed effects | `test_load_regression` |
| M5 the adjustment has the wrong sign | `test_load_sensitive_flag` |
| M6 any differing verdict is a flip | `test_load_sensitive_ignores_a_decisive_verdict_that_only_lost_power`; `test_no_load_effect_flags_nothing` |
| M7 the flag is never set | `test_planted_load_effect_is_flagged` |
| M8 the flag is set for every cell with a load slope | `test_no_load_effect_flags_nothing` |
| M9 a second resampling loop in the battery | `test_one_engine` |
| M10 the simulator's effect draws from the main generator | `test_load_effect_leaves_the_other_cells_alone` |
| M11 the simulator plants the effect in every cell | `test_planted_load_effect_is_flagged` |
| M12 the simulator always writes `session_pos` | `test_session_pos_is_written_only_when_the_dictionary_declares_it` |
| M13 the loader requires `session_pos` | `test_loader_tolerates_session_pos` |
| M14 start load ignores `cpu_busy_pct` | `test_start_load_is_the_unix_load_or_the_windows_cpu_share` |

## Reuse

The one engine `cluster_bootstrap` (all three new estimates, counts kernel for the slope), `median_ci`, `slope_ci`, `throughput_bound` and `classify` for every verdict; the toy `world` of `test_battery.py` for the battery tests; `cells_expected.csv` and `dictionary.json` for the simulated cells. The simulator reads the dictionary itself and imports nothing of the estimators (the G7 test still passes). New extra draws seed from `[seed, crc32(cell), 1..3]`, so no primary estimate moved: all 70 earlier tests pass unchanged, except two that compared `CellRow`s and the documented column set, which now ignore `nan` equality and list the new columns.

## Findings

1. **Trimming is not neutral at the verdict.** Dropping the host's busiest decile removes about 10% of every cell's runs, and on heavy-tailed data that alone widens an interval enough to turn a support into an inconclusive. The rule above keeps that out of `load_sensitive`; at twice the planted spread (0.30) there are still 0.56% flags on a clean null, which a reader of the flag should know. The pilot's real spread decides how often.
2. **Planted effect is not part of any committed scenario.** `load_effect` sits at the top of `planted.json` and is applied only when a caller passes it; `sim_null`, `sim_effect` and `sim_robust` and the datasets `bench_sessions` will regenerate are byte-identical to before (the effect has its own generator). If `analysis_truth` wants the effect in a committed scenario, that is a new scenario with its own manifest.
3. **The planted-cell test uses `sim_effect` with every slope at 0.** At the planted slope of 0.05 many unplanted cells sit on the 0.1 line, and their verdicts flip from resampling alone (observed: unplanted `warm_read_nochange` rows flagged); that is the real limit of what a verdict flag can say there.
4. **Simulator defect, fixed:** `simulate_dataset` crashed on a cell list with no `conc_` path (`np.char.rpartition` of an empty array). `test_cells_without_concurrency_simulate` was seen red on the old code, then green with the guard in `_simulate`; no throughput rows, no error.
5. **For `bench_sessions`:** the loader accepts `session_pos` absent, `NA` or numeric, but the dictionary entry should declare `missing_codes: ["NA"]`; the simulator places it after `order_index` in the CSV header. `check_coverage.py`'s old "kept row below the gate" rule is still in that file (not mine) and is the rule this leaf does not mirror.
6. **The three simulated manifests read `RESULT=PROBLEMS 3` on a clean tree** (their CSVs are gitignored and generated). With the data regenerated by `python -m rdm_analysis.simulate` all three print `RESULT=OK`.
7. The `id` of an evolution entry is not an allowed key of the contract schema, so the names `load_gate_removed`, `bicmsi_av_state_corrected` and `role_based_n` open each entry's `change` text. `role_based_n` records bic-msi's n at 16k aged as agreed with Eliott after phase C, with no number, as the leaf says.
