# analysis_gain_lens: report (v1)

**What this means for the next step.** The gain per OS is now an estimator that can fail and has been shown to cover. On known truth its 95% interval holds the planted ratio in 95.4% to 97.9% of simulations on every cell that rests on enough runs, at 1x, 2x, 6x and 15x, so `findings_redesign` and `architecture_v1` can print a ratio with its interval and read `lo` (not the point ratio) against a gate such as "2x or more on every OS". Cells that rest on three runs (the probe-sized concurrent cells) cover only about 90%: they are printed and flagged `low_k`, never read as a result.

## What was built

- `crates/rdm-bench/analysis/rdm_analysis/gain_table.py`: the estimator (`gain_ci`), the table (`gain_rows`, `write_gain_table`), the same-range readout (`vs_best`) and the command `python -m rdm_analysis.gain_table --baseline <manifest> --redesign <manifest> --out gain.csv`. One row per cell with `ratio, lo, hi, n_clusters_baseline, n_clusters_redesign, low_k, vs_best, note`. A cell with no ratio (redesign only, baseline only, fewer than 3 clusters, lost on both sides) is a row with a note.
- `gain_truth.py`: the known-truth run (`python -m rdm_analysis.gain_truth`) and the writer of the simulated pairs (`--write-manifests`).
- `tests/test_gain.py` (6 tests: recovery, `vs_best` and the redesign-only cell, three mutants, the v1 rule and the arm), `manifest.sim_gain_{base,x1,x2,x6,x15,mixed}.json` (the data they declare are generated under the ignored `data/simulated/sim_gain/`), and two small outputs beside this report: `coverage.csv` (the run below) and `gain_table_mixed.csv` (the table of the baseline against the per-OS mix, B = 10 000, seed 0).
- Two edits to files of mine, forced by the new manifests: `simulate.main` skips `manifest.sim_gain*` (those pairs are not scenarios of `planted.json`), and `test_main_writes_every_dataset_the_manifests_declare` excludes them from its count of three.

## Known truth

1000 simulations per planted scenario (5000 in all), at the pilot's largest spread (0.0944), B = 10 000, nine clusters of one run on the CI runners and 16 runs on lab cells. Each simulation draws two datasets with independent seeds; the redesign is the baseline with each host's `host_factor` divided by the planted ratio. Percentile intervals shipped; BCa was not needed.

| Planted | Latency cells, coverage by host (mac, dlb2, bicmsi, macos, ubuntu, windows) | Throughput, 16-run cells |
|:--|:--|:--|
| 1x | 0.966, 0.966, 0.965, 0.973, 0.970, 0.970 | 0.964 to 0.979 |
| 2x | 0.964, 0.965, 0.965, 0.970, 0.970, 0.968 | 0.959 to 0.970 |
| 6x | 0.967, 0.966, 0.966, 0.969, 0.973, 0.974 | 0.960 to 0.974 |
| 15x | 0.965, 0.965, 0.966, 0.971, 0.968, 0.973 | 0.958 to 0.970 |
| per-OS mix (15x, 6x, 2x) | 0.964 to 0.972 | 0.954 or above |

Monte Carlo error is at most 0.001 to 0.002 for latency groups (12 000 to 30 000 intervals) and 0.005 to 0.006 for the 16-run throughput cells (1000 intervals). Every gated group passes `coverage + 2 x error >= 0.93` (truth.py's rule). Latency is a little conservative (0.965 to 0.974 against the nominal 0.95), which is the safe side. `coverage.csv` holds every group. The intervals within one simulation are not independent, so the printed Monte Carlo errors are slightly optimistic; the margin to 0.93 is wide enough that it does not change a verdict.

**Few-run cells.** The concurrent cells other than 30 processes and 30 threads have 3 runs each. With three clusters a bootstrap has only a handful of distinct resamples, and the interval covers about 0.90 (0.896 to 0.902). They are not gated (the battery gates its 16-run cells the same way) and carry `low_k = True`. Reading them as a result needs more runs, not a different interval.

## Mutants (test_gain.py, reduced run: 12 simulations, B = 300)

- Resampling iterations instead of runs (each run its own cluster where runs share a dispatch): red. At 40 simulations the CI hosts' latency coverage falls to 0.79 to 0.81 while the lab hosts stay at 0.97.
- Dropped cell (a loader that loses every run of one cell): red; the lost cell is a miss, not a gap.
- Pairing by index: **the spec's form stays green.** Giving both sides the same resample indices on independent runs changed latency coverage only from 0.957 to 0.975 to 0.953 to 0.972, at spreads 0.5 and 1.0 over 60 simulations: independent values leave shared indices uncorrelated, so nothing shrinks. The coordinator allowed a larger spread, but the spread does not help (spreads 0.5 and 1.0, measured). What does bite is the bug that pairing by index becomes once both sides are ordered by value (the i-th fastest run of each side): the two draws are then the same order statistic and the interval collapses to coverage 0.52 to 0.67. The test uses that form and its docstring records the plain form's measurement.

## Cost

One simulation (two datasets, 161 cells each, B = 10 000) takes 0.46 s on one core, of which the bootstrap is 0.43 s: 322 calls of `cluster_bootstrap`, about 1.3 ms each. The known-truth run took 753 s of wall time on 4 worker processes (5000 simulations). The gain table of a pair takes 1.3 s of CPU (3.3 s wall, loading and the interpreter included). The 5 tests take 6 s; the whole package suite takes 72 s.

## Gates

- Note's go: given by the coordinator, with its rulings applied (the 93% rule is `truth.MC_SIGMAS`; BCa only on failure, and it was not needed; data under `data/simulated/sim_gain/`; `regenerate_findings.py` untouched).
- Reuse: `battery.cluster_bootstrap`, `_median_statistic`, `_interval`, `Estimate`, `MIN_CLUSTERS`, `LOW_K`; `load.load_dataset`, `from_columns`, `Dataset.cells`, `read_expected`; `simulate.simulate_dataset`, `write_dataset`; `truth.pilot_spread`, `coverage_with_mc_error`, `MC_SIGMAS`, `THRESHOLD`. No second simulator, loader or bootstrap engine; the simulator shares no code with the estimator.
- Slot in the read seam of the store: not applicable (the leaf is analysis only).
- `hygiene.py analysis_gain_lens`: ok.

## For the coordinator and the rebase

- The arm (done after the rebase onto the merged harness fixes). `read_setting` is the arm: `gain_table` takes `--baseline-arm` and `--redesign-arm` (default: every run) and `for_arm` keeps the runs of one setting, or fails naming the arms the dataset has. The loader applies the v1 rule next to `OPTIONAL_RUN_COLUMNS` (`V1_RUN_DEFAULTS`): a table read under `data/dictionary.v1.json` gets `read_setting = full` and `late_reads`, `peak_rss_bytes` as NA, so the loader reads the union of the two dictionaries and a v1 baseline and a v2 redesign load into the same columns. `simulate.py` emits the three columns (`late_reads` and `peak_rss_bytes` NA, `read_setting` from the planted scenario, `full` by default). `CELL_KEY` is unchanged and nothing else reads the column.
- A v1 baseline against a simulated v2 pair, run once: `gain_table --baseline data/real/mac/manifest.json --redesign manifest.sim_gain_x6.json --baseline-arm full --redesign-arm full` (B = 2000) gave 161 cells, 44 with a gain (the Mac's cells, about 11.7x to 18x at the planted 6x against the real baseline's different cost), and 117 rows noted "redesign only" or "baseline only", because the real data hold the Mac alone. The loader read the real v1 table without error. The known-truth run was not repeated: the rebase changed neither the estimator nor the simulator's draws (the three new columns are constants).
- The manifests `sim_null`, `sim_effect`, `sim_robust` and the six `sim_gain_*` pass `study_contract.py check` (`RESULT=OK`) on regenerated data; the data were then deleted.
- The table has no header comment lines (a comment would break `csv` readers); the winner's-curse note on `vs_best` lives in the module docstring and in this report. `vs_best` groups lab hosts and CI runners separately, since they are different hardware.
- `regenerate_findings.py` needs a call to `gain_table` and to the coverage CSV; recorded, not touched.

## Left behind and deleted

Deleted: the generated `data/simulated/sim_gain/`, the `.venv` that `uv` created in `analysis/`, the scratch under the session scratchpad. Left: the code, tests, the six manifests, `coverage.csv`, `gain_table_mixed.csv`.
