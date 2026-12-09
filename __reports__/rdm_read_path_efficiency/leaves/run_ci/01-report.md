# run_ci: the CI leg of the study, first dispatch

---
type: findings
topic: rdm_read_path_efficiency/leaves/run_ci
date: 2026-12-09
version: v0
key-metric: 477 rows kept of 477 (135 ubuntu, 135 macos, 207 windows), 0 excluded; replicate medians 1.3 / 4.5 / 4.9 min against 3.4 / 3.0 / 19.5 projected
decision-required: none (Defender cannot be measured on the GitHub Windows image: finding 4, for findings_report)
---

Data: `crates/rdm-bench/study/data/real/ci/<os>/runs.csv`, the one dataset each CI manifest declares (`stages.csv` beside it is raw syscall evidence, not analysed) (origin `real`, `harness_sha` 1bbe4f395ce5 on every row), logs and Defender json in `.../ci/<os>/logs/` (`r<rep>-<name>`), manifest `.../ci/<os>/manifest.json`. Dispatch: https://github.com/CrackingShells/cracking-shells-playbook/actions/runs/48210806786 (`workflow_dispatch`, `bench` on, head 7ed2c272, 2026-12-09 02:09 to 02:55 UTC).

## Assembly

Per OS, the nine replicates' files were concatenated by header (identical in every file, checked), replicate by replicate r1 to r9, in the order `on`, `off` and, on Windows, `off-rt`; no row edited. Binaries (`bench-bin-*`) are not kept. Runner images: `ubuntu-latest` (AMD EPYC 9V45, ext4), `macos-latest` (Apple M1 virtual, apfs), `windows-latest` (AMD64 Family 25, ntfs on `D:`); rustc 1.100.1.

| OS | rows | cells expected | clusters | excluded | `signature_ok` not 1 |
|:--|--:|--:|--:|--:|--:|
| ubuntu | 135 | 15 (x 9) | 18 | 0 | 0 |
| macos | 135 | 15 (x 9) | 18 | 0 | 0 |
| windows | 207 | 17 (x 9; 6 of them also under `RUNNER_TEMP`) | 27 | 0 | 0 |

`check_coverage.py --runs 9`: `expected=15 rows=135 problems=0`, `expected=15 rows=135 problems=0`, `expected=17 rows=207 problems=0`.

## Runtime per OS

Job wall time from the run's job records, measured against the projection of the leaf (replicate, build; minutes).

| OS | replicate median (min / max) | projected | build | projected | 9 replicates summed |
|:--|:--|--:|--:|--:|--:|
| ubuntu | 1.3 (1.1 / 1.5) | 3.4 | 0.8 | 7 | 12.0 |
| macos | 4.5 (3.0 / 5.9) | 3.0 | 1.5 | 7 | 40.8 |
| windows | 4.9 (3.2 / 5.1) | 19.5 | 2.1 | 12 | 40.4 |

The whole dispatch was 45.4 min wall and 207.6 runner-minutes, counting the push-type jobs (msrv 7.0, tests 6.8 / 14.6 / 34.5, lint 0.6, analysis 1.4) and the `truth` job, cancelled at 45.3 min (see G7). The projection was pessimistic for ubuntu (2.6x) and windows (4x) and optimistic for macos (0.67x, the slowest replicate 5.9 min against 3.0 projected). Every replicate is well below the 30 minute bound and its `timeout-minutes`. The step "Generate the masters and run the cells" is one step, so the master generation time is not separate in the logs; the logs hold only the working-copy times, for example 8.7 s for the 16 000-node copy on Windows and 0.7 s on ubuntu.

## Defender (exploratory, descriptive only)

Median `median_ns` of the `ci_defender` cells, workspace pass (`off`, under the checkout on `D:`) against the `RUNNER_TEMP` pass (`off-rt`, `D:\a\_temp`), nine replicates each (one run per replicate); ms.

| cell (history 1) | workspace | RUNNER_TEMP | ratio rt / ws |
|:--|--:|--:|--:|
| cold_open 1 600 | 337.98 | 328.73 | 0.97 |
| cold_open 16 000 | 3 497.19 | 3 434.32 | 0.98 |
| single_node_read 1 600 | 62.96 | 62.32 | 0.99 |
| single_node_read 16 000 | 665.06 | 639.62 | 0.96 |
| warm_read_after_change 1 600 | 110.11 | 108.53 | 0.99 |
| warm_read_after_change 16 000 | 1 189.30 | 1 160.02 | 0.98 |

What Defender recorded (`Get-MpComputerStatus` before each pass, nine replicates, identical in `defender-ws.json` and `defender-rt.json`): `RealTimeProtectionEnabled` false, `OnAccessProtectionEnabled` false, `BehaviorMonitorEnabled` false, `DisableRealtimeMonitoring` true, `AntivirusEnabled` true, signature 1.465.8.0, and `ExclusionPath` `C:\` and `D:\` on the runner image. Both locations are therefore under the same state, with real-time protection off and both drives excluded: the contrast is two places on the same drive, not protected against unprotected. The rows' `av_state` reads `off` in both passes. The ratios sit between 0.96 and 0.99, the runner-temp pass slightly faster in every cell. This table is a description; the inference belongs to `findings_report`.

## Attrition

None: no row excluded on any OS, every kept row has `signature_ok` 1, no cell skipped by `bench_skip`, no replicate rerun.

## Findings

1. **No load gate on CI, load recorded.** Runners have none and nothing waited. The load average is recorded where the OS provides it: ubuntu `load_avg_1m` min 0.96, median 1.17, max 1.83; macos min 5.21, median 8.23, max 11.11 (high for a virtual M1, so every macos cluster ran under load; a covariate for `analysis_load_sensitivity`); windows has no load average and records `cpu_busy_pct`: min 0.8, median 3.1, max 45.3. The replicate (a VM) is the cluster.
2. **The CI manifests declare `runs` only** (coordinator's resolution). The first assembly declared `stages` and `throughput` too, and `study_contract.py check` printed `RESULT=PROBLEMS 2`: `exclusive_ns` entirely missing in `stages`, and `throughput` header-only. Both follow from the CI design: its profile-on matrix runs only the listing ceilings, whose stage rows are `syscall` and `unattributed` (no span time), and no concurrency cell runs on CI, which measures per-OS latency ratios and never stage shares or throughput. So `runs` is the only dataset, `stages.csv` stays as raw evidence named in the provenance, and the empty `throughput.csv` files are dropped. Each CI manifest now prints `RESULT=OK`.
3. **The projection table has no CI row.** The matrix log prints "no model: the cost table has no row for <os>" on every replicate, so the projected duration was not printed before the matrix on CI; the numbers above are the leaf's own projection.
4. **Defender is off on the GitHub Windows image**, with `C:\` and `D:\` excluded; the CI Defender contrast does not measure Defender's effect on this runner image. The result stays reported as a table.

## G7 truth job

The first dispatch ran `truth` as one job (`--sims 1000 --jobs 4`): it was cancelled at the 45 min limit at 1.71 s per simulation per scenario, 28.5 min per scenario, two scenarios in one job. Commit 6198c47e split it by scenario (`sim_null`, `sim_effect`); the truth-only dispatch https://github.com/CrackingShells/cracking-shells-playbook/actions/runs/48221583449 ran each leg in about 26 min, both green. Its evidence is `analysis_truth`'s.
