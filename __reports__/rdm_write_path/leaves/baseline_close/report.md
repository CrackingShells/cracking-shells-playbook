# baseline_close: the Mac and dlb2 baselines audited, the CI grid priced

Data read: `crates/rdm-bench/study/data/write_path/baseline/{mac,dlb2}` (run version 1, harness e6b4f0659015) and `baseline_v2/{mac,dlb2}` (run version 2 of the concurrency cells, harness eb65fd1079a6). They are read together and never pooled.

## What it means for the next step

- The study_contract gap is closed without touching the check: the two `baseline_v2` manifests now name a dictionary for window-only datasets, `data/dictionary.concurrency.json`, and print `RESULT=OK`. Every other manifest is unchanged and stays green.
- Two Success Gates of `run_mac.md` and `run_dlb2.md` cannot pass as written: the coverage command reads the read path's `cells_expected.csv`, and the seams command ignores `--data`. Corrected text is below; the roadmap is the coordinator's to edit.
- The CI write grid fits the 6 h job limit on the model for all three runners, but Windows is the only one near it (4h00 per replicate job, generation 1h51 of it), and the model under-projects Windows. A split of the 16000 x 10 cells into their own job is the cheapest cut that loses no data.

## 1. study_contract

Cause: the runs dictionary declares `median_ns` and `p95_ns` as outcomes, and the checker refuses an outcome that is NA in a whole file. The `baseline_v2` datasets hold only window cells (`conc_*`), which have no per-iteration latency, so both columns are NA in all 36 rows. Nothing was fabricated: the columns are NA by construction. The same trap was met before for `reads_per_s`, which is a covariate for the opposite reason.

Fix, by the contract's own mechanism (a dataset names its dictionary, as `data/dictionary.v1.json` already does for older data): `study/data/dictionary.concurrency.json` is `dictionary.json` with `median_ns` and `p95_ns` as covariates and a description that says they are NA for a window-only dataset. `dictionary.json` is untouched. The check is not loosened. A guard test (`analysis/tests/test_simulate.py`) pins the two files to differ in those two roles only.

| manifest | before | after |
|:--|:--|:--|
| baseline/mac | RESULT=OK | RESULT=OK (unchanged) |
| baseline/dlb2 | RESULT=OK | RESULT=OK (unchanged) |
| baseline_v2/mac | RESULT=PROBLEMS 2 (`median_ns`, `p95_ns` entirely missing) | RESULT=OK |
| baseline_v2/dlb2 | RESULT=PROBLEMS 2 | RESULT=OK |

## 2. Gate audit of run_mac and run_dlb2

The five gates are the same text in both leaves.

| gate | mac | dlb2 | evidence |
|:--|:--|:--|:--|
| study_contract `RESULT=OK` on `baseline/<host>` | PASS | PASS | `RESULT=OK`, runs 441 rows, stages 5649 (mac) and 5505 (dlb2). v2 now also OK on both hosts. |
| check_coverage, as written (default grid) | FAIL | FAIL | `host=mac expected=151 rows=441 problems=126`; dlb2 `expected=153 problems=128`: the default grid is the read path's `cells_expected.csv`. Defect in the leaf text. |
| check_coverage, corrected (the grid the run used, n = 3) | PASS | PASS | v1: `--cells baseline/<host>/logs/grid_baseline.csv --runs 3` gives `expected=147 rows=441 problems=0` on both. v2: `--cells baseline_v2/<host>/logs/grid_r3.csv --runs 3` gives `expected=12 rows=36 problems=0` on both. The grids carry the skip reason of the cell the v1 off matrix skipped. |
| seams `--negative-control` | PASS (recorded, not re-run) | PASS (recorded, not re-run) | The mode measures on the host, ignores `--data`, and builds two binaries. Logs kept with the data: mac v1 `seams_2cells.log` `RESULT pass` rc=0 (replace +1.13% [-1.16, +2.96], batch_10 -0.29% [-2.04, +0.65], line +3%); dlb2 v1 `seams_12cells.log` `RESULT pass` on 12 cells; v2 `seams_2cells.log` `RESULT pass` on both hosts. UNCHECKED here for a re-run: it needs a build and a quiet host. |
| seams, data mode (`--data` and `--data-off`) | FAIL | FAIL | No profile-on or profile-off dir exists: each dataset is one directory with `on-` and `off-` rows. I split them in scratch (deleted). Both hosts fail `check_data` and `check_inputs` (v1 `throughput.csv` has no rows: no window cell), `check_stage_sites` (`snapshot.diagnostics_edit` is no site) and `check_today` (maps read-path ceilings). mac also fails `check_calls` (write_dryrun and write_refused: `load_file.stat` hits against CountingFs counts) and `check_off`. This mode is a read-path check; the leaf does not ask for it. Reported, not fixed. |
| projected and actual durations in the manifest | PASS (v1) | PASS (v1) | mac: on 6 min against 4, off 16 against 12. dlb2: on 3 against 4, off 8 against 11 (ratio 1.39). |
| same, v2 | FAIL | FAIL | The v2 manifests carry no projection (`--accept-projection`: the cell has no cost row). Actual only, from `logs/start.time` and `end.time`: mac 34 min, dlb2 24 min (bench_fix report). |
| release target dir and run copies deleted | PASS (v1, by report) | PASS (v1, by report) | `leaves/run_mac/report.md` and `leaves/run_dlb2/report.md` list what was deleted. UNCHECKED for v2: the bench_fix report records no clean-up of the hosts' v2 dirs; this session cannot reach the hosts. |

One finding from the logs, not a gate: mac v1 `seams_12cells.log` ends `RESULT undecided` rc=1 because `write_comment_process` measured +2.50% [+0.97, +5.87] against a +3% line at 40 pairs, on a loaded Mac. The mandated two cells pass, and a 12-pair rerun of the comment cell passed (-0.63% [-13.13, +2.10]).

### Corrected leaf text (for the coordinator)

- Coverage gate, both leaves, with `<host>` = `mac` or `dlb2`:
  `uv run crates/rdm-bench/study/check_coverage.py --host <host> --cells crates/rdm-bench/study/data/write_path/baseline/<host>/logs/grid_baseline.csv --runs 3 --data crates/rdm-bench/study/data/write_path/baseline/<host>` and the same with `baseline_v2/<host>` and `logs/grid_r3.csv` for the concurrency cells (run version 2 supersedes version 1 for those cells only).
- Seams gate: `uv run crates/rdm-bench/study/seams.py --negative-control --host <host>` (the mode ignores `--data` and `--data-off`; the recorded logs sit in `logs/seams_*.log` of each dataset).
- study_contract gate: add the `baseline_v2/<host>` manifest to the command list.

## 3. CI grid

How the read-path CI works (`.github/workflows/rust.yml`): `BENCH_HARNESS_SHA` (now `af514617ec3a`) is set in the `build` and `bench` jobs; each job runs `git diff --quiet "$BENCH_HARNESS_SHA" HEAD -- crates/rdm-bench/src crates/rdm-bench/study/cells_expected.csv crates/rdm-engine crates/stichotrope-rs Cargo.lock` and refuses on a difference. `workflow_dispatch` has the boolean `bench`, the string `bench_skip` and the boolean `bench_runtemp`; the grid is embedded in the binary (the `cells_expected.csv` rows of the runner's host), and each replicate job (nine per OS, one VM each) runs `matrix --runs 1` with no `--cells`. The 6 h limit is per job, so the price is one replicate job.

The write-path grid is new CSV `crates/rdm-bench/study/grids/write_path_ci.csv`, emitted by `budget.py --emit-grid ... --grid write_path_ci`: each runner takes the rows of the lab host it aliases (ubuntu is dlb2, macos is mac, windows is bic-msi), 147 rows each (123 battery cells at five sizes and both histories, profile off, plus the 24 stage-grid rows at 1.6k and 16k x 10, profile on), `runs` 9 as the read path's CI (the job passes `--runs 1`). `project_outline` carries its declared skip. It is passed as a file path (`--cells`), so no Rust change is needed.

Price per replicate job (model, `budget.py --emit-grid --grid write_path_ci`; generation of the ten masters is a job's own and is priced with the sharded generation cost at the model host's file-system factor on 4, 3 and 4 vCPUs, which is ASSUMED):

| runner | model host | matrix (147 runs) | generation (10 masters) | job | vs 6 h |
|:--|:--|--:|--:|--:|:--|
| ubuntu | dlb2 | 5m44 | 17m29 | 23m13 | within |
| macos | mac | 8m54 | 11m57 | 20m51 | within |
| windows | bic-msi | 2h08 | 1h51 | 4h00 | within on the model, under 5 h by 1 h |

Caveats that move the Windows number: the model under-projects Windows (bic-msi: unpack plus working copies about 1 h against 26 to 44 min modelled; the 16k warm open 199 s against 44 s extrapolated), and a hosted runner is not bic-msi. A x1.5 stress puts Windows at 6h. dlb2 under-projected by 1.39 on its v1 run; the Mac over-projected (0.75). The harness accepting a `host=ubuntu` file with write cells is UNCHECKED (no build here). Also open: whether the Windows write cells pass their signature check at 00e50419; fix 24339cdb is in, and the Windows run of bic-msi is still pending.

Cuts for Windows, priced on the model (none applied):

| option | job time | what it loses |
|:--|--:|:--|
| none | 4h00 | nothing |
| A: split 16000 x 10 into its own job (`--nodes 16000 --history 10`) | 1h15 + 2h44 | nothing; 9 more Windows jobs. Cheapest in data |
| B: drop 16000 x 10 on Windows | 1h15 | the 16k x 10 point of C1 on Windows and `conc_procs_p30_w4` (C5, C8) on Windows; C1's slope stays estimable over five sizes at history 1 and four at history 10 |
| C: A with 3 replicates of the 16k x 10 job instead of 9 | 1h15 (x9) + 2h44 (x3) | 6 fewer 2h44 jobs; the 16k x 10 point has 3 clusters |

## 4. Proposed `.github/workflows/rust.yml` diff (not applied)

Pin: `00e50419a0af` (its `crates/rdm-bench/src` and `crates/rdm-engine` equal those of the bench release build; note it differs from 678b4afc5a25, the harness the v2 manifests name, in `cells/concurrency.rs`, round 5). The pin moves the guard for the read-path grid too (`cells_expected.csv` stays the same file), so a read-path dispatch after this needs the old pin.

```diff
       bench:
         description: "Run the rdm-bench read-path matrix on the three runners"
...
+      bench_grid:
+        description: "With bench: run this grid file of the repository on every runner instead of the embedded read-path grid, e.g. crates/rdm-bench/study/grids/write_path_ci.csv"
+        type: string
+        default: ""
@@ build job and bench job env (4 places)
-      BENCH_HARNESS_SHA: af514617ec3a
-      RDM_BENCH_SHA: af514617ec3a
+      BENCH_HARNESS_SHA: 00e50419a0af
+      RDM_BENCH_SHA: 00e50419a0af
@@ bench job
-    timeout-minutes: ${{ fromJSON('{"ubuntu":20,"macos":30,"windows":60}')[matrix.host] }}
+    timeout-minutes: ${{ fromJSON(inputs.bench_grid != '' && '{"ubuntu":70,"macos":50,"windows":355}' || '{"ubuntu":20,"macos":30,"windows":60}')[matrix.host] }}
@@ bench job env
+      BENCH_GRID: ${{ inputs.bench_grid }}
@@ cells step
-        timeout-minutes: ${{ fromJSON('{"ubuntu":16,"macos":26,"windows":55}')[matrix.host] }}
+        timeout-minutes: ${{ fromJSON(inputs.bench_grid != '' && '{"ubuntu":65,"macos":45,"windows":350}' || '{"ubuntu":16,"macos":26,"windows":55}')[matrix.host] }}
@@ in matrix()
-              --run-location "$loc" --runs 1 "${skips[@]}" "$@" \
+              --run-location "$loc" --runs 1 "${skips[@]}" ${BENCH_GRID:+--cells "$BENCH_GRID"} "$@" \
@@ masters
-          for spec in 160:1 1600:1 160:10 1600:10 16000:1; do
+          specs="160:1 1600:1 160:10 1600:10 16000:1"
+          [ -z "$BENCH_GRID" ] || specs="160:1 500:1 1600:1 5000:1 16000:1 160:10 500:10 1600:10 5000:10 16000:10"
+          for spec in $specs; do
@@ pass 2
-          if [ "$RUNNER_OS" = Windows ] && [ "$BENCH_RUNTEMP" != false ]; then
+          if [ "$RUNNER_OS" = Windows ] && [ "$BENCH_RUNTEMP" != false ] && [ -z "$BENCH_GRID" ]; then
```

For option A, a second matrix entry would pass `--nodes 16000 --history 10` to the 16k job and `--nodes`-complement runs to the other (the harness filters by one size only, so the complement needs a grid file without the 16k x 10 rows); that is a larger change, to write if Eliott picks it. The `--cells` file path is relative to the checkout, so `BENCH_GRID` must be a repository path.

## 5. Left behind

Scratch under the session scratchpad `baseline_close/` (split datasets, priced grids, a pricing script): deleted. No build, no target dir, no remote host touched.
