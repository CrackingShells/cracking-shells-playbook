# run_dlb2: the baseline write-path run on dlb2

Data: `crates/rdm-bench/study/data/write_path/baseline/dlb2/{runs,stages,throughput}.csv`, `manifest.json`, `logs/`. Built on the host from the tag `rdm-write-path-baseline` (`e6b4f0659015`, shipped as a `git bundle`, no push), release, `RDM_BENCH_SHA=e6b4f0659015`, rustc 1.100.1; same grid file as the Mac (`logs/grid_baseline.csv`).

## What it means for the next step

On Linux a write at 16k x 10 costs about 185 ms (profile-on; 140 to 183 ms profile-off), and there is no revalidation span: the time is in the engine's own work, **`run.apply` 41 %, `run.write_through` 23 %, `run.clone` 18 %, `run.plan` 8 %, the two tree-rev spans 8 %**, i.e. the whole-campaign clone, apply and rev recomputation that section 4 of R01 removes. So on dlb2 the order of leaves follows the compute stages (clone, apply, rev), where on the Mac it follows the revalidation. Same blocker as the Mac: `conc_procs_p30_w4` fails (below).

## Projection against actual

| matrix | projected | actual | ratio |
|:--|:--|:--|:--|
| profile-on (24 cells, 72 runs) | 3 min | 4 min | 1.39 |
| profile-off, full grid (first attempt) | 8 min | stopped after 208 rows of 369 jobs | |
| profile-off, rerun with the skip (123 cells, 369 runs) | 8 min | 11 min | 1.39 |

Priced at 9m56 by the coordinator for the full off grid. All within the 1 h cap. Detached (`setsid nohup`, `run.exit`); the waits re-armed on the exit files.

## Load

Host: Ubuntu 24.04.2, kernel 7.0.0-42, ext4 on `/dev/sda2`, i9-10940X (28 logical CPUs), 128 GB, no antivirus (`av_state` na). `load_avg_1m` of the 432 kept rows: min 0.16, median 0.90, p95 1.00, max 1.07. Idle host, nothing else ran (`uptime` 0.00 before the start).

## Masters

The host held none (no `RDM_BENCH_HOME`; the read-path masters had been removed). Shipped from the Mac: 10 packs (43 MB, sha256 verified by `unpack`, file counts and `master_hash` verified, `.shipped` markers, clock-skew preflight passed for every master: `rdm-bench preflight`). Unpack plus working copies took under 10 min. The `master_hash` values are those of the Mac's masters and of the read-path campaign's.

## Gates

| Gate | Result |
|:--|:--|
| `study_contract.py check .../dlb2/manifest.json` | `RESULT=OK` (441 runs, 5 505 stages; `throughput.csv` header-only, so runs and stages are declared) |
| `check_coverage.py --host dlb2 --data ... --cells logs/grid_baseline.csv` | `expected=147 rows=441 problems=0 warnings=0` |
| `seams.py --negative-control`, 12 write cells (the two mandatory ones included, run on the host from the tag's source) | **RESULT pass** |
| projected and actual durations | in the manifest (`instrument`) and above |

Seams negative control on dlb2, 500 x 1, line +3 %, 95 % interval of the median overhead:

| Control cell | median [95 % interval] | pairs |
|:--|:--|--:|
| `write_replace_process` | +0.28 % [-0.93, +0.99] | 12 |
| `write_batch_10_process` | +0.07 % [-0.43, +1.23] | 12 |
| `write_create_process` | +0.17 % [-0.89, +0.84] | 12 |
| `write_move_process` | +0.06 % [-0.52, +0.74] | 12 |
| `write_comment_process` | +1.25 % [+0.48, +2.29] | 20 |
| `write_delete_subtree_10_process` | +0.18 % [-0.91, +1.48] | 12 |
| `write_move_dir_process` | -0.18 % [-1.38, +0.62] | 12 |
| `write_rename_dir_process` | -0.41 % [-0.88, -0.13] | 12 |
| `write_batch_1_process` | -0.06 % [-0.78, +1.22] | 12 |
| `write_batch_100_process` | +0.08 % [-0.47, +0.37] | 12 |
| `write_refused_batch_10_process` | -0.09 % [-0.25, +0.14] | 12 |
| `write_dryrun_batch_10_process` | -0.10 % [-0.26, +0.08] | 12 |

## Per-cell spread and stage split

Five largest CV of `median_ns` over 3 runs (profile-off; median CV of the 144 cells 4.4 %): `write_comment_process` 16000 x 1 28.0 % (74.8 ms), `write_comment_process` 160 x 1 27.7 % (1.7 ms), `write_move_process` 160 x 1 25.1 % (1.6 ms), `write_comment_process` 160 x 10 22.6 % (0.85 ms), `write_comment_process` 500 x 10 20.8 % (1.9 ms). Unlike the Mac, dlb2's 16k cells are not tight (24 cells, max CV 28 %, median 7.1 %): `write_replace_process` at 16k ranges 140 to 197 ms over its six profile-off runs. `write_comment_process` is the noisiest cell on this host at every size.

Where a write's time goes, `write_replace_process` at 16000 x 10, profile-on, median of 3 runs (161.5, 184.5, 199.8 ms), ms per write, wall 184.8 ms:

| Stage | ms | share |
|:--|--:|--:|
| `run.apply` | 75.7 | 41.0 % |
| `run.write_through` | 42.2 | 22.8 % |
| `run.clone` | 33.3 | 18.0 % |
| `run.plan` | 15.0 | 8.1 % |
| `snapshot.tree_rev` + `rev.tree_rev` | 15.6 | 8.4 % |
| `run.publish_snapshot` (exclusive) | 1.8 | 1.0 % |
| rest (`store.run`, `publish`, `intent`, `rename`, `write_new`, `lock`) | under 1.5 | under 1 % |

## Anything odd

1. **`conc_procs_p30_w4` (16000 x 10) fails on this build**, as on the Mac (see `run_mac/report.md`, Anything odd 1): `child_failed`, then `copy_dirty`, and the matrix stops (208 rows written of 369 jobs). Rerun with `--skip conc_procs_p30_w4 --reason ...`: 3 excluded rows with the reason, coverage passes. `logs/aborted_matrix_off.log` is the first attempt.
2. `project_outline` excluded: 6 rows, `needs GraphView (graph_view)`.
3. The profile-on runs of `write_replace_process` at 16k x 10 spread 161 to 200 ms (CV 11 %): the stage split above is a median of three.
4. `throughput.csv` header-only (the only window cell is skipped).

## Left behind

Deleted on dlb2: the release target dir (151 MB), the source clone, the bundle, the packs, the run copies (1.4 GB `work`), the run directory, the two binaries, scripts and logs. Kept: the 10 masters in `~/wp-home/masters` (1.4 GB, `.shipped` markers) for the next dataset version. `~/gen16k*` were not ours and were left.
