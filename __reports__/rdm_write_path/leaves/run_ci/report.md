# run_ci: the baseline write-path run on CI hosted runners (Linux and macOS)

Data: `crates/rdm-bench/study/data/write_path/baseline/ci/{ubuntu,macos}/{runs,stages,throughput}.csv`, `manifest.json`, `logs/`, laid out as the read path's `data/real/ci/<os>/`. Both runs are `workflow_dispatch` runs at harness pin `00e50419a0af` (every row's `harness_sha`), grid `grids/write_path_ci.csv` (147 rows a runner), one run of every cell per replicate job.

## What it means for the next step

CI now has a Linux and a macOS "before" for the write path, per OS and never across OS (Eliott's ruling). Linux is complete (9 replicates, every cell). macOS is complete for 8 replicates and has **no baseline for `conc_procs_p30_w4` at 16000 x 10**: the hosted runner has 3 to 3.5 GB and four handles of that cell need 4.8 GB, so the harness excludes it with its reason in every replicate (8 excluded rows). The lab Mac's `baseline_v2/mac` is the reference for that cell. Windows is not run, by ruling.

| | Linux (`ubuntu`) | macOS |
|:--|:--|:--|
| dispatch | 50278716347 | 50298276535 (attempt 2) |
| head SHA | `0be878a3e6c27db85d0de421d4b94aee9d14ec7a` | `47bf89bc3c8ad11dff9cf17d2f2c4159cfdc0006` |
| harness pin | `00e50419a0af` | `00e50419a0af` |
| replicates kept | r1 to r9 (all succeeded) | r1 to r8 succeeded; r9 cancelled, not an error |
| rows | 1323 (18 excluded: `project_outline` needs GraphView) | 1176 (24 excluded: `project_outline` 16, `conc_procs_p30_w4` 16000 x 10 memory 8) |
| runner | AMD EPYC 9V45, ext4 | Apple M1 (Virtual), APFS |

Ignored on purpose: the failed macOS bench jobs of dispatch 50278716347 (r1 to r9, failed or cancelled), its cancelled Windows test job, and the earlier attempt's failed macOS jobs of 50298276535. Only the `bench-ubuntu-r*-50278716347` and `bench-macos-r1..r8-50298276535` artifacts were taken.

## Projection against actual

The dispatch does not print a projection; the figures are `budget.py --grid write_path_ci` on the model host (baseline_close report, section 3).

| runner | projected per replicate job | actual per replicate job | ratio |
|:--|--:|--:|--:|
| ubuntu (model host dlb2) | 22m50 (matrix 5m21, generation 17m29) | 11.9 to 15.7 min | 0.52 to 0.69 |
| macos (model host mac) | 20m28 (matrix 8m31, generation 11m57) | 22.2 to 43.2 min | 1.08 to 2.11 |

## Gates

| Gate | Result |
|:--|:--|
| `study_contract.py check` ubuntu and macos manifests | PASS: both `RESULT=OK` (ubuntu 1323 runs, 16596 stages, 270 throughput; macos 1176 runs, 15064 stages) |
| `check_coverage.py --host <os> --grid write_path_ci --data ... --runs n` | PASS: ubuntu `expected=147 rows=1323 problems=0 warnings=0` (`--runs 9`); macos `expected=147 rows=1176 problems=0 warnings=0` (`--runs 8`, the replicates that ran). Windows rows of the grid are not checked: no data, ruling recorded in `windows_exclusion.txt` and the manifests |
| `seams.py --negative-control` | NOT RUN, the data do not allow it: the mode measures on the host and builds two binaries (it ignores `--data`), and the hosted runners are gone. Data mode (`--data`, `--data-off` split by build, ubuntu): FAIL, 20 failures in 3 checks (`check_stage_sites`, `check_today`, `check_off`); the same read-path structural failures as on the lab hosts (baseline_close section 2), plus `check_off`: `write_delete_subtree_10_process` 16000 x 10 call counts per iteration differ by one value between on and off. The negative control of the two builds is the lab hosts' (`run_mac`, `run_dlb2`), same pin family |
| projected duration printed before the run | not met as worded: the dispatch prints none; the model price and the actual are recorded in the manifests and above |
| release target dir and run copies deleted | PASS by construction: hosted runners are discarded; nothing of ours is left on a host. Masters are not kept on CI |
