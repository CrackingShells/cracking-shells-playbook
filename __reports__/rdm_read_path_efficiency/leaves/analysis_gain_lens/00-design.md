# analysis_gain_lens: design note (v0)

**What this means for the next step.** Every later verdict of the redesign states a gain per OS. This note picks one estimator for it (baseline over redesign, per OS, path and size), says how we will know its intervals cover the truth, and names two things it needs from `harness_rerun_fixes`. Nothing is coded; the leaf waits for the coordinator's go.

## 1. The estimator

For each cell present in both datasets (`host, path, nodes, history, build_profile, run_location`, the key `Dataset.cells()` already builds), the gain is

`gain = median(median_ns of baseline runs) / median(median_ns of redesign runs)`

so 6x means the redesign is six times faster. The same estimator is read from `reads_per_s` for the 30-reader cell, inverted (redesign over baseline), so a larger number is a gain everywhere.

**Interval.** Two independent cluster bootstraps, one per dataset, each through `battery.cluster_bootstrap` with `_median_statistic` (the engine and kernel `median_ci` uses). Each gets its own seed stream (`[seed, crc32(cell key), side]`). The B draws of one side are divided by the B draws of the other, and the interval is the 2.5% and 97.5% percentiles (`_interval`), level 0.95 two-sided. Percentiles of a ratio are invariant to the log transform, so the interval is symmetric in log terms without a delta method.

**Why it fits the data.**
- The data are skewed and heavy-tailed (the simulator plants Student t, 4 degrees of freedom, with a lognormal robustness case). A median-based statistic is what the study already reads per cell (`median_ci`), so the gain and the lines describe the same number.
- Baseline and redesign runs are different runs on different builds, so they are independent. Independent resampling gives the sum of the two variances on the log scale, which is the correct one. Resampling clusters (the CI runner's nine dispatches, or a host's runs) keeps the study's unit of independence.
- It needs no distribution: ratios of 15x at nine clusters would break a delta-method or Fieller interval.

**Alternatives and why not.**
- Ratio of means or of sums (the kernel `counts=True` offers): one slow outlier moves it; it is not the number the lines read.
- Median of paired ratios, or the same resample indices on both sides: the runs are not paired. Shared indices correlate the two draws and shrink the interval. This is the "pairing by index" mutant.
- Delta method or Fieller: assume near-normal medians; fail at K = 9 to 16 with heavy tails.
- Interval of baseline against interval of redesign (overlap): says "different", not "how much".
- BCa instead of percentile (`_bca_interval` exists): kept as the fallback. Percentile intervals on a median of 16 sit near 0.93 to 0.94 coverage, which is on the gate, so the known-truth run decides, and BCa replaces the percentile only if the percentile fails (one extra argument, no new engine).

**Cells that cannot be computed are rows, not gaps.** A cell with fewer than `MIN_CLUSTERS` (3) clusters on either side, or absent on one side, is written with an empty ratio and a note. It is never dropped. The known case is the Mac's 30-process cell (no baseline, R07 section 8): it prints as "redesign only", and the Mac's 16-process cell carries the comparison. `low_k` (fewer than 5 clusters on either side) is flagged as in the battery. The expected cell list comes from `cells_expected.csv`, so a cell missing from both sides is still a row.

## 2. The second lens (Eliott's ruling of 2026-12-09)

For each (path, size, history): the best OS is the one with the highest point ratio; every OS gets `vs_best`: `best`, `within` (its ratio is inside the best OS's interval), `below` (under its lower limit), `above` (over its upper limit). It is a readout beside the study's lines, never a replacement for them. The best OS is chosen on its own point estimate, so its interval is optimistic (winner's curse); the bias pushes OSes towards `below`, the safe side for a "same range" claim, and the table says so in its header comment. An OS with no ratio reads `unknown`, never `within`.

## 3. Coverage on known truth

- **Planted ratios:** 1x (no gain; also catches a bias), 2x (the gate on B's warm read), 6x, 15x. The simulator (`simulate.simulate_dataset`) is called twice per simulation with independent seeds: the baseline with `planted["base_ns"]` as it is, the redesign with every `base_ns` divided by the ratio and the slopes copied, so the truth is the same ratio in every cell and every size. The simulator shares no code with the estimator: it stays the only thing that knows the truth.
- **Per-OS mix:** one extra pair with different ratios per OS (for example Mac 15x, dlb2 6x, bicmsi 2x) to prove `vs_best` reads each as planted.
- **Spread:** the pilot's, through `truth.pilot_spread` (upper 95% limit, as G7), shape as G7 (nine clusters of one run on the CI runner; 16 runs per lab cell).
- **Simulations:** 1000 per planted ratio (4000 in all), the number G7 uses. At 0.95 coverage the Monte Carlo error is 0.007.
- **Pass:** per planted ratio and per group of cells (latency, throughput; by OS), measured coverage plus 2 Monte Carlo errors is at least 0.93, the rule `truth.py` already applies (`MC_SIGMAS`, `coverage_with_mc_error`). The spec's words "93% or more with its Monte Carlo error" are read as this rule; a plain reading ("measured at least 0.93") would fail a true 0.95 about once in 40 runs at 1000 simulations (see section 7).
- **Mutants** (patched in through monkeypatch as `test_truth.py` does for G7): resampling iterations instead of runs; the same resample indices on both sides; a dropped cell. Each must turn the coverage group red while the baseline stays green.
- The coverage is written as a CSV next to the gain table (`COVERAGE_HEADER` of `truth.py`), so the findings report prints coverage beside its intervals as it does now.

## 4. The gain table and its consumers

`python -m rdm_analysis.gain_table --baseline <manifest> --redesign <manifest> --out gain.csv` (the named pair of manifests). One row per `os, host, path, nodes, history, run_location`: `ratio, lo, hi, level, n_clusters_base, n_clusters_redesign, low_k, vs_best, note`. A header comment gives both manifest ids, the seed and B, so a fresh run reproduces the bytes.
Consumers: `findings_redesign` (prints the table, joins its coverage CSV; "generated tables equal a fresh run" holds because the seed is fixed) and `architecture_v1` (reads `ratio, lo` against the gates, for example "2x or more on every OS" is `lo >= 2`, not `ratio >= 2`).

## 5. Columns read, from which dataset

From the `runs` dataset of each manifest (through `load.load_dataset`, the one loader): `host, os, path, nodes, history, build_profile, run_location, cluster_id, median_ns, reads_per_s, ceiling_mode, excluded, signature_ok`. Nothing from `stages`; `throughput` is not read (the per-run rate in `runs` is).
**Needed from `harness_rerun_fixes`:** the `runs.csv` column that carries the read setting (value from `ReadPath::name()`, today `full`), its exact name, and whether a manifest holds one setting or several. If one manifest holds all settings, the key must carry it; this note proposes the pair of manifests stays (baseline rows all `full`) and the loader gains one optional `read_path=` filter, an edit to `load.py` that is in my globs. Until the column exists the simulator emits none and the estimator ignores it. A second need: if the setting becomes part of `CELL_KEY` in `load.py`, the battery's cell keys change shape; I will not do that without the coordinator's word.

## 6. Cost

The hot loop is the bootstrap: per cell and side, B = 10 000 resamples of at most 16 clusters, one gather and one sort, and the ratio of two length-B vectors. Rows are the number of runs in the study, a few hundred per dataset, not the store size (16 000 x 10x is the campaign being timed, not the analysis input). The estimate is under 10 ms per cell and side, so about 100 cells give a gain table in about 1 to 2 s plus loading. The cost to measure, not argue, is the known-truth run: 4000 simulations, dominated by generating the tables, not the estimator. Measured before the run is launched, on one simulation and one cell, then sized to `--jobs` with at most the cores G7 uses. A measured number replaces this paragraph in the leaf report.

## 7. What is not built

No second simulator, loader or bootstrap engine (reuse: `battery.cluster_bootstrap`, `_median_statistic`, `_interval`, `_bca_interval`, `Estimate`; `load.load_dataset`, `Dataset.cells`; `simulate.simulate_dataset`; `truth.coverage_with_mc_error`, `pilot_spread`, `COVERAGE_HEADER`, `MC_SIGMAS`; the mutant shape of `tests/test_truth.py`). Not built: a gain per slope (the table is per size, the slope stays a study line); a ratio for stage shares; a gain for cells with no baseline (they are noted); a joint interval over OSes or a correction for the best-OS choice; any figure (analysis_figures owns figures); a hook in `regenerate_findings.py` (not my file; reported).

**Spec points to settle.** (1) The 93% gate is ambiguous (section 3). (2) The "pairing by index" mutant may stay green if the shared-index narrowing is small at the pilot's small spread; if so I will plant a larger spread for that mutant alone, and report it. (3) `data/sim_gain/**` is in my globs but not in `.gitignore` (only `data/simulated/` is); the root `.gitignore` is nobody's: ignore it or commit a small fixed-seed set.
