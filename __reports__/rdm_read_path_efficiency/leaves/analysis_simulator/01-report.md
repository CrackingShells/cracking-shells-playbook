# analysis_simulator: report

Leaf `analysis_simulator` of `rdm-read-path`, branch `task/rdm-read-path-analysis_simulator`. Consumers: `analysis_truth` (G7, 1 000 simulations and mutants) and `analysis_figures` (the planned figures, first rendered on these data). Python only: `simulate.py` imports the standard library and numpy, nothing else.

## What exists

| Piece | Where |
|:--|:--|
| `simulate_dataset(planted, spread, seed, *, cells=None, runs_per_cell=10, dispatches=9, runs_per_dispatch=1)` | `crates/rdm-bench/analysis/rdm_analysis/simulate.py` |
| `simulate_robustness(...)`, the same arguments | same |
| `write_dataset(tables, paths)`, `main(argv)`, `default_planted()`, `RUNS_HEADER` / `STAGES_HEADER` / `THROUGHPUT_HEADER` | same |
| The planted truth | `crates/rdm-bench/study/planted.json` |
| Twenty-four tests | `crates/rdm-bench/analysis/tests/test_simulate.py` |
| The data (gitignored, regenerated) | `crates/rdm-bench/study/data/simulated/<scenario>/{runs,stages,throughput}.csv` |

`planted` is one scenario of `planted.json` (`planted["scenarios"]["sim_null"]`). `spread=None` takes the planted spread. The return value is `{"runs", "stages", "throughput"}`, each a dict of numpy columns in header order (text as `str` arrays, numbers as float64 with NaN for NA), so `analysis_truth` can run the battery on the tables or on the written files. `python -m rdm_analysis.simulate --out <dir>` reads `manifest.sim_*.json`, takes each dataset's id, path (relative to `data/simulated`), origin and seed from the manifest, and writes them; `--spread`, `--runs-per-cell`, `--dispatches`, `--runs-per-dispatch` change the parameters, `--write-planted <file>` rewrites `planted.json` from `default_planted()` (a test holds the committed file equal to it).

**The CI shape (Eliott, 2026-12-04):** the default is 9 dispatches x 1 run per CI runner and 10 runs per host cell, the same 9 runs as the earlier 3 x 3 (a 3 x 3 cluster bootstrap covers 0.735, 9 x 1 covers 0.963). `--dispatches` and `--runs-per-dispatch` stay, and a 3 x 3 (or any `runs_per_dispatch` > 1) dataset is still generated, with `cluster_id` shared by the runs of one dispatch (`ubuntu-d1`). `analysis_truth` needs such a scenario for G7's cluster-unit mutant: with one run per dispatch, resampling runs and resampling clusters are the same operation, so the run-versus-cluster mutant is a no-op on every default dataset and shows only on a 3 x 3 CI-shaped one (`simulate_dataset(planted, None, seed, runs_per_dispatch=3, dispatches=3)`, or `--dispatches 3 --runs-per-dispatch 3` on the CLI, written to a directory of its own). Under 3 x 3 the planted partial exclusion (dispatch 9) does not exist, since there is no ninth dispatch.

Same seed, same bytes. The seeds are the manifests' (1, 2, 3), never the code's.

## Planted values

### Which scenario carries which slope

R01 gives the baseline expectation: "today *b* is about 1" with "evidence against" on SQ1 to SQ3, and "the redesign must reach support". The known-truth run plants *b* = 1 and *b* = 0.05. The manifests fix the origins: `sim_null` is `simulated-null` (H0 true), `sim_effect` and `sim_robust` are `simulated-effect` (H1 true). So:

| Scenario | Origin | SQ1/SQ2 truth | Planted *b* on touch-bounded paths | SQ3 truth | Noise |
|:--|:--|:--|:--|:--|:--|
| `sim_null` (seed 1) | simulated-null | H0 true, *b* = 1 >= 0.1 | 1.0 | H0 true, 30 reads/s at 30 thread readers | Student-t, 4 df, spread 0.15 |
| `sim_effect` (seed 2) | simulated-effect | H1 true, *b* = 0.05 < 0.1 | 0.05 | H1 true, 900 reads/s | the same |
| `sim_robust` (seed 3) | simulated-effect | H1 true, *b* = 0.05 | 0.05 | H1 true | normal on the log scale, spread 0.15, drift sd 0.15 |

The robustness case carries the effect because its manifest says `simulated-effect` and the dictionary has no other origin for it. It tests whether coverage and power hold when the noise is not the one the fitted model assumes.

### `planted.json` schema (version 1)

```
{ "schema_version": 1,
  "lines": { "slope": 0.1, "reads_per_s": 300 },               # the two lines the battery reads against
  "scenarios": {
    "<scenario id>": {                      # sim_null | sim_effect | sim_robust; the manifest file is manifest.<id>.json
      "origin":  "simulated-null" | "simulated-effect",         # equals the manifest's origin (main checks)
      "generator": "fitted" | "robustness",                     # which function writes it
      "ref_files": 3200,                    # x where base_ns applies
      "files_per_node": {"1": 2, "10": 13}, # files = nodes * this, by history
      "truth": {"SQ1": str, "SQ2": str, "SQ3": str},            # prose: which hypothesis is true
      "noise": {"spread": 0.15, "family": "student_t"|"lognormal", "df": 4|null, "cluster_sd": 0.08},   # acts only when runs_per_dispatch > 1
      "drift": {"model": "none"|"moving_average_over_order_index", "window": int, "sd": float},
      "host_factor": {host: float},         # latency multiplier; throughput is divided by it
      "slope":   {"by_path": {path: b}},    # same b on every OS and history level
      "base_ns": {path: ns},                # latency at ref_files on a host with factor 1, profiler off
      "profile_overhead": 0.01,             # build_profile on costs 1 + this
      "planted_stat_ns": 50000,             # control_planted_stat adds this per file
      "closure": 0.98, "closure_sd": 0.004, # span exclusive times / wall time, planted and run-to-run sd
      "stage_shares": {path: {stage: share}},                   # each path's shares sum to `closure`
      "reads_per_s": {conc_path: value},    # at host_factor 1; the host's value is value / host_factor
      "throughput": {"window_s": 10, "writer_rate_per_s": 5.0},
      "exclusions": {"load_gate_rate": {host: p}, "ci_budget": [{"host","nodes","history","dispatch"}]}   # dispatch is 1-based, drops all its runs } } }
```

The model of one kept run: `median_ns = base_ns[path] * host_factor[host] * (1 + profile_overhead if on) * (files / ref_files)^b[path] * exp(cluster + noise [+ drift])`. `b` is planted per path, so SQ1 is `single_node_read`, SQ2 is `warm_read_nochange` and `write_replace_process`; `warm_read_after_change` and the other write kinds follow the same *b* because the redesign makes them touch-bounded. The whole-campaign paths (`cold_open`, `diagnostics`, `tree_rev`) keep *b* = 1 in both scenarios, because they touch every file by definition; the ceilings and controls keep their own *b* in both. `analysis_truth` reads a cell's expected slope as `slope.by_path[path]`.

| Quantity | Null (today) | Effect (redesign) | Why this is honest |
|:--|:--|:--|:--|
| *b* of SQ1, SQ2 paths | 1.0 | 0.05 | R01 states both (today ~1; the plan's second planted value 0.05) |
| Latency at 3 200 files, `warm_read_nochange`, Mac | 3.5 ms | 90 µs | one `list_dir` plus about 1 µs per stat today; a few dozen µs of fixed work after |
| SQ3 reads/s, 30 readers, 16k nodes x 10x | 30 (threads), 80 (processes) | 900, 1 400 | R01 measured about 66 reads/s at 1.6k nodes; 65 times more files at 16k x 10x lowers it; the effect value is 3 times the 300 line, so one-sided power is not the question |
| Hosts, as seen on the figure | factor 0.8 to 1.9 | the same | SQ3 stays on its side of 300 on every host: null at most 98, effect and robust at least 427 (medians) |
| Closure | 0.98 | 0.98 | within R01's 5%; the unattributed share is its own row |
| Spread (log-scale sd of the run noise) | 0.15 | 0.15 | **a placeholder: the pilot has not run, nobody has agreed it** (see Findings); `spread=` overrides it |
| `cluster_sd` (CI dispatch-by-cell effect) | 0.08 | 0.08 | invented, no source; it acts only when `runs_per_dispatch` > 1 (a dispatch-by-cell effect with one run per dispatch is indistinguishable from noise, so it is not drawn), where it makes the cluster bootstrap matter on CI |
| Drift sd, window (robust only) | n/a | 0.15, 50 runs | invented, no source |

What the data carry, measured on the written files (plain OLS of log median-of-runs on log files, off build, over the 36 host x history x path fits of the three SQ paths, default 9 x 1 CI shape): null 0.974 to 1.024, effect 0.022 to 0.078, robust 0.018 to 0.079. SQ3 medians per host: null 17.2 to 36.0 (threads) and 41.6 to 98.3 (processes); effect 467 to 1 148 and 775 to 1 837; robust 427 to 1 269 and 695 to 2 100.

### Layout

All six hosts of `cells_expected.csv` (1 068 cells, 178 per host, build profiles as the file says) are written: hosts get 10 runs per cell; each CI runner gets 9 dispatches x 1 run, with `cluster_id` = the dispatch (`ubuntu-d1` to `ubuntu-d9`; one run per cluster and cell), and on hosts `cluster_id` = `run_id`. The default writes about 10 400 runs, 64 000 stage rows and 8 960 throughput rows per scenario.

- **Attrition:** each host has a load-gate rate (Mac 8%, dlb2 and bicmsi 3%): a run above the gate is an extra row with `excluded=1`, `exclusion_reason=load_gate`, a load above the gate, and NA for everything the dictionary allows NA for. CI windows drops the 16k x 10x last dispatch (dispatch 9) for every path (`ci_budget`, 49 rows), leaving K = 8 dispatches there. The kept runs of a cell stay at n elsewhere.
- **Stages:** rows exist for `build_profile=on` runs of latency paths: spans (with inclusive time, exclusive time, hits, min, max, bytes, `mb_per_s` = bytes over inclusive seconds), the `Fs` syscalls (`list_dir`, `stat`, `read`, `sync_file`, `sync_dir`) mirroring their span, and one `unattributed` row. Per run, exclusive spans plus the unattributed row equal the wall time to the nanosecond rounding. P3 `ceiling_mode` rows carry the single stage of their ceiling.
- **Throughput:** the 16 concurrency shapes (threads and processes at 1, 4, 16, 30, with and without the writer) have a planted rate (`reads_per_s` table, scaling as readers^exponent, 0.9 with a writer), Poisson counts per second over a 10 s window; `reads_completed` is the series' sum.
- **`warmup` and `k`:** 5/20, 3/10, 2/5 or 1/3 by the cell's expected latency; 0/0 on throughput cells.

## Mutant

The independence guard `simulate_shares_no_code_with_the_estimators` walks the syntax tree of `simulate.py` for imports and fails on any name that has `load`, `battery`, `sizing` or `figures` as a component, any relative import, any dynamic import and anything outside the standard library and numpy. Applied as temporary patches on `66f42fc` (the head before this commit) with the new test in the working tree, then reverted (`git checkout`, the file compared byte for byte with the clean copy; nothing committed):

| Mutant | Commit it was applied on | Failing test | Message |
|:--|:--|:--|:--|
| `import rdm_analysis.load` added to `simulate.py` | 66f42fc | `test_simulate.py::test_simulate_shares_no_code_with_the_estimators` | `simulate.py imports estimator code: ['rdm_analysis.load']` |
| `from . import battery` added | 66f42fc | the same | `simulate.py imports estimator code: ['.battery']` |

Every guard was also seen red against a plausible bug before the leaf closed (temporary patches on the head of the leaf, reverted). Before the code existed, each step's tests were red as a whole: step 1, 14 tests, 1 failed and 13 errors (no `planted.json`, no `simulate_dataset`); step 2, 19 tests, 2 failed and 14 errors; step 3's guard passes on clean code and fails on the mutants above. The 9 x 1 change (see the CI shape above) was tests first too: 5 of the 24 failed before the code moved (the defaults, the 27 CI clusters, the planted dispatch 9, the K = 8, the cluster effect on one run per dispatch); the guard that a 3 x 3 dataset still shares `cluster_id` within a dispatch passes on both and went red (with two others) against a temporary patch that gives every CI run its own `cluster_id`.

| Mutant on `simulate.py` | Guard that went red |
|:--|:--|
| the slope term dropped (every cell has *b* = 0) | `planted_slope_is_recovered_by_plain_ols` (all three scenarios) |
| stage shares normalised to 1.0 instead of the planted closure | `stage_shares_sum_to_planted_closure` (all three) |
| throughput of every run multiplied by 20 (null crosses 300) | `throughput_on_each_side_of_300` |
| `default_rng()` without the seed | `same_seed_same_file` |
| `simulate_robustness` without its drift | `robustness_case_has_run_level_drift` |
| Student-t replaced by a normal | `spread_is_the_log_scale_sd_and_the_noise_is_heavy_tailed` and `robustness_noise_is_lognormal_not_heavy_tailed` |
| `spread` argument ignored | `spread_is_the_log_scale_sd_and_the_noise_is_heavy_tailed` |
| `files_per_node` for history 10 changed 13 to 12 | `files_follow_the_history_ladder` |
| excluded rows keep a latency value | `every_expected_cell_is_present_and_exclusions_carry_reasons` |

The tests derive every expected value from `planted.json`, `cells_expected.csv` and the dictionaries with numpy and the standard library (the OLS slope is written out in the test); none imports the loader or the battery.

## Reuse

Reused: `cells_expected.csv` (read with `csv`, the layout of the study), the dictionaries (their variable names, order, allowed values and missing codes are the column layout; a test holds the headers equal to them), the three `manifest.sim_*.json` (ids, paths, origins, seeds), `study_contract.py check` and `compare` as the only validator, and the sample rows for the shape of a row (320 files for 160 nodes at history 1). Colgrep scoped to `crates/rdm-bench` and `probes` found no existing simulator or Python CSV writer; the only other writer is `csv.rs` (Rust, owned by `bench_cells`), which the Python side cannot call and, by G7, would not share anyway.

Not reused, deliberately: `load.py`, `battery.py`, `sizing.py` and `figures.py`. G7 requires that the simulator share no code with the estimators, so the column layout, the CSV writer (stdlib `csv`, `\n` line ends, `NA` for missing) and the missing-value handling are written again here, even though a loader will implement the same layout. That duplication is the independence half of G7 and is held by the test above. The `stage_shares`, syscall names and span names are placeholders of the shape of the engine's spans, not its frozen sites (`engine_spans` freezes those).

## Cost

No loop runs over runs or cells: the loops are over distinct keys (at most 51 paths), the 6 hosts, the 23 stages and 20 000-row chunks of the writer. Row counts do not grow with node count (the simulator never builds a campaign), only with the run count. Measured on this Mac (M3 Pro, load low), median of five in-process runs at the default (10 per host, 9 x 1 per CI runner):

| What | Time |
|:--|:--|
| generate one scenario | 0.042 s |
| write one scenario (about 9.5 MB of CSV) | 0.245 s |
| all three scenarios, generate and write | 0.89 s (five runs: 0.84 to 0.92) |
| `python -m rdm_analysis.simulate` end to end, through `uv run` | 1.07 s, maximum resident set 304 MB |
| the same at 10 times the runs (100 per host, 100 x 1 per CI runner; 109 000 runs per scenario) | 9.6 s, maximum resident set 1.9 GB, 300 MB of CSV |

The writer dominates and is linear in rows; generation memory is not chunked, so a run count far above 100 per cell needs the scenarios written one at a time (the CLI already does that). Scratch and output of these measurements were written under the scratchpad and deleted.

## Findings

Spec and contract defects are reported, not built around.

1. **`planted.json` against R01.** R01's leaf-conditions row says planted values are "recorded in the manifest". The ownership map gives `manifest*.json` to `analysis_battery` and `planted.json` to this leaf, and the campaign README already says "planted values live in `study/planted.json`", so the values are in `planted.json`. R01's row is stale.
2. **Planted values are keyed by scenario id, not by dataset id.** The brief and the spec say "each dataset id's planted values", but all three manifests declare the same ids (`runs`, `stages`, `throughput`), so a dataset id cannot tell scenarios apart. The key is the manifest file's suffix (`sim_null`, `sim_effect`, `sim_robust`).
3. **SQ3 does not name its cell.** R01 says "30 concurrent readers at 16k nodes and 10x history", which matches four cells per host (threads or processes, with or without the writer). The simulator plants every shape and puts `conc_threads_t30_w0` and `conc_procs_p30_w0` on the planted side of 300 on every host (`w1` carries 0.9 of it); the battery must name the cell it reads.
4. **Excluded rows carry no outcomes by contract.** `median_ns` and `signature_ok` are NA when excluded, and a run excluded by the load gate or the CI budget did not start. G7's mutant "excluded runs left in the bootstrap" therefore shows as NaN, not as a shifted estimate: `analysis_truth` should expect a crash or NaN, or decide that a run excluded after starting (with values) is a case the dictionary should allow. The simulator follows the dictionary.
5. **Invented numbers with no agreed source.** `spread` 0.15, `cluster_sd` 0.08, the drift (sd 0.15, window 50), the writer rate, the host factors and the base latencies are my choices (the base latencies from R02's 66 reads/s and a micro-sense of stat cost, nothing measured on a host). The spread is the one R01 says comes from the pilot (P7): `analysis_truth` must rerun at the pilot's spread with `spread=`, and the pilot's upper confidence limit, not 0.15, should size n.
6. **Windows CI runs twice in R01, once in the data.** R01 runs each CI Windows cell in `RUNNER_TEMP` and in the workspace, but `cells_expected.csv` has one row per cell and no location. The simulator writes `run_location=default` and one pass; the dictionary's `workspace` and `runner_temp` levels are never exercised. `bench_cells` and the coverage script should decide whether the second pass is a cell or a stratum.
7. **Stage rows exist only for profiler-on runs.** `build_profile=off` runs (SQ1 to SQ3) carry no `stages.csv` rows here. `CountingFs` counts system calls on every build in R01, so the real harness may write `syscall` rows for off runs; if it does, the simulator under-reports them. `bench_cells` to say.
8. **The stage names, files and lines are placeholders.** `seams.py` asserts every stage in `stages.csv` has a site in the engine; that cannot hold for simulated rows (the names mimic the spans in R01's list, not `span_sites.rs`). `seams` should run it on real data only.
9. **`reads_per_s` is a covariate in the dictionary** (the checker rejects an all-NA outcome), so the SQ3 outcome is selected by name, not by role. The battery's loader must not rely on `role == "outcome"` to find it.
10. **`warmup` and `k` on throughput cells.** The dictionary calls them iterations; the simulator writes 0 and 0 there. Whether the harness writes seconds of warm-up instead is open.
11. **The three manifests' provenance is stale.** They carry `code_commit` `e897b19`, `instrument` "the file exists only once that leaf writes it" and one date; once this leaf merges, `analysis_battery` (owner of `manifest*.json`) should record the simulator's commit. `compare` of `manifest.json` with each `manifest.sim_*.json` says `RESULT=SWAPPABLE`, `sim_robust` included (its origin differs, which `compare` ignores by design).
12. **`simulate_dataset`'s signature gained keyword arguments** (`cells`, `runs_per_cell`, `dispatches`, `runs_per_dispatch`) beyond the spec's `(planted, spread, seed)`: R01 makes the run count a parameter and a test needs small cases. Their defaults are 10, 9 and 1. `planted` is one scenario with `ref_files` and `files_per_node` copied into it so it is self-contained; `lines` stays at the top.
13. **Heavy-tailed noise makes sample sd unstable.** Student-t with 4 degrees of freedom has a finite variance (the spread) and an infinite fourth moment, so a sample sd over a few hundred runs wanders by tens of percent; the tests check the sd at 15% over about 2 000 runs and the tails by excess kurtosis. `analysis_truth` should not read the sd of one dataset as the planted spread.
Gate result (not a finding): `uv run crates/rdm-bench/study/hygiene.py analysis_simulator`, run in full by the coordinator from this worktree, printed `hygiene ok` with exit 0, clippy with and without `profile` included. The implementer's own run had skipped clippy (`--skip clippy`, also exit 0).
