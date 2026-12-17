# run_mac: the baseline write-path run on the Mac

Data: `crates/rdm-bench/study/data/write_path/baseline/mac/{runs,stages,throughput}.csv`, `manifest.json`, `logs/`. Built from the tag `rdm-write-path-baseline` (`e6b4f0659015`), release, profile-off and profile-on, one grid file (`logs/grid_baseline.csv`: `write_path` at n = 3 plus `write_leaf_probe` at n = 3) passed to both binaries.

## What it means for the next step

The Mac write cost at 16k x 10 is 230 ms per `write_replace_process`, and **63 % of it (145 ms) is one span, `sync_kind` (the `run.refresh` revalidation of the whole campaign), of which 98 ms is `list_dir` and 35 ms is `stat` (64 020 stat calls for 4 writes)**. That is the "unattributed ~140 ms" of R01: it is attributed now, and it is the leaf `engine_write` must remove first on macOS. The rest is `run.apply` 45 ms, `run.clone` 15 ms, `run.write_through` 9 ms. One cell of the grid cannot run on today's engine (below): `conc_procs_p30_w4`, so C5 and C8 have no baseline on any host.

## Projection against actual

| matrix | projected | actual | ratio |
|:--|:--|:--|:--|
| profile-on (24 cells, 72 runs) | 6 min | 4 min | 0.73 |
| profile-off, full grid (first attempt) | 16 min | stopped after 135 of 369 jobs (see Anything odd) | |
| profile-off, rerun with the skip (123 cells, 369 runs) | 16 min | 12 min | 0.76 |

The coordinator's price for the full off grid was 19m59 (which included the 3-run `conc_procs_p30_w4` window). Wall clock 05:25 to 05:59 including the stopped attempt.

## Load

`load_avg_1m` of the 432 kept rows: min 1.31, median 1.93, p95 2.61, max 4.20 (other sessions and the desktop; nothing of ours ran beside the matrix, cargo and generation were finished). Recorded as a covariate, no gate. The seams negative control ran later at load 4.9 to 5.8.

## Masters

Generated once, here, with `rdm-bench generate` (10 masters, 5 min 23 s, generator_sha `1e2fdc9d80265a58`, seed 20261204). The Mac held none. Their `master_hash` values equal the read-path campaign's (16k x 10 `bb0d5d525f93a003`, 16k x 1 `08cfa11ad8ecffdf`, 5000 x 10 `7b7e167acf76a39f`), so the generator is byte-identical to the read-path one although `generator.rs` changed text (`FANOUT` visibility: the generator sha differs from `c6c094b8`). Masters were packed (`rdm-bench pack`, 43 MB) and shipped to dlb2 and bic-msi; the Mac's masters are mtime-stamped here (clock-skew preflight passes).

## Gates

| Gate | Result |
|:--|:--|
| `study_contract.py check .../mac/manifest.json` | `RESULT=OK` (441 runs, 5 649 stages; `throughput.csv` is header-only, so the manifest declares runs and stages, as `manifest.sim_write_null.json` does) |
| `check_coverage.py --host mac --data ... --cells logs/grid_baseline.csv` | `expected=147 rows=441 problems=0 warnings=0`. The default `--cells` (`cells_expected.csv`, the read-path grid) reports 126 problems: the leaf's command line needs `--cells <the grid run> `, as bench_cells already noted |
| `seams.py --negative-control`, `--control-cells write_replace_process,write_batch_10_process` | **RESULT pass** |
| same, all 12 write cells | RESULT undecided: one cell, `write_comment_process`, +2.50 % [+0.97, +5.87] at the 40-pair cap; rerun alone with seed 1: -0.63 % [-13.13, +2.10], pass |
| projected and actual durations | in the manifest (`instrument`) and above |

Seams negative control, 500 x 1, line +3 %, 95 % interval of the median overhead (profile-on over profile-off):

| Control cell | 12-cell run | pairs |
|:--|:--|--:|
| `write_replace_process` | +0.30 % [-1.36, +2.93] pass (2-cell run: +1.13 % [-1.16, +2.96] pass) | 28 (32) |
| `write_batch_10_process` | -0.98 % [-2.18, +1.20] pass (2-cell run: -0.29 % [-2.04, +0.65] pass) | 12 |
| `write_create_process` | -2.02 % [-3.65, +2.08] pass | 20 |
| `write_move_process` | -1.03 % [-6.75, +0.90] pass | 12 |
| `write_comment_process` | +2.50 % [+0.97, +5.87] **undecided** (seed 1: -0.63 % [-13.13, +2.10] pass) | 40 (12) |
| `write_delete_subtree_10_process` | +0.93 % [-0.37, +2.77] pass | 16 |
| `write_move_dir_process` | -0.30 % [-1.83, +1.82] pass | 12 |
| `write_rename_dir_process` | -0.04 % [-2.05, +1.62] pass | 12 |
| `write_batch_1_process` | -2.25 % [-4.91, +1.12] pass | 12 |
| `write_batch_100_process` | -0.20 % [-1.76, +1.75] pass | 12 |
| `write_refused_batch_10_process` | -0.01 % [-0.39, +0.19] pass | 12 |
| `write_dryrun_batch_10_process` | -0.99 % [-3.48, +0.18] pass | 12 |

`write_batch_10_process` was decided this time (the scaffold's -1.49 % [-7.72, +4.76] was undecided). The 3 % line is untouched.

## Per-cell spread and stage split

Five largest CV of `median_ns` over the 3 runs (profile-off, kept rows; median CV of the 144 cells is 2.2 %): `write_move_process` 160 x 1 21.6 % (3.1 ms), `write_replace_process` 160 x 10 19.8 % (3.1 ms), `write_comment_process` 160 x 1 19.7 % (1.7 ms), `write_comment_process` 500 x 1 15.9 % (2.5 ms), `write_replace_process` 5000 x 1 14.7 % (37 ms). Small, fast cells.

Where a write's time goes, `write_replace_process` at 16000 x 10, profile-on, median of 3 runs, ms per write (wall 230.0 ms; spans overlap their parents, so the exclusive times add up, the syscall rows are inside them):

| Stage | ms | share |
|:--|--:|--:|
| `sync_kind` (the campaign revalidation, `run.refresh`) | 145.1 | 63.1 % |
| of which `list_dir` calls | 97.8 | 42.5 % |
| of which `stat` calls (16 005 per write) | 34.9 | 15.2 % |
| `run.apply` | 44.6 | 19.4 % |
| `run.clone` | 15.0 | 6.5 % |
| `run.write_through` | 8.9 | 3.9 % |
| `snapshot.tree_rev` + `rev.tree_rev` | 9.4 | 4.0 % |
| `run.plan` | 4.5 | 2.0 % |
| rest (`publish`, `intent`, `lock`, `write_new`, `rename`) | under 1.5 | under 1 % |
| unattributed | 0.02 | 0 % |

## Anything odd

1. **`conc_procs_p30_w4` (16000 x 10) fails on this build, deterministically.** The first full off matrix stopped at its first run of that cell (`child_failed: a reader or writer process failed`), after 135 of 369 jobs: the failed run leaves the 16k x 10 working copy dirty (`copy_dirty`), the next 16k x 10 session is excluded, and the matrix exits 2 without writing the other cells. One run of the cell alone reproduced it, and `rdm-bench cell` at 1600 x 10 shows the cause: `campaign locked by pid ... as writer`, so a writer process's 5 s lock wait (`Options::lock_timeout`) expired with 4 writers and 30 readers; 160 x 10 passes. The same failure happened on dlb2. The matrix was rerun with `--skip conc_procs_p30_w4 --reason ...` (the harness's own mechanism: 3 excluded rows, reason on each row, `check_coverage.py` passes). The first attempt's log is `logs/aborted_matrix_off.log`; its CSVs were not kept. Needs the coordinator: the cell cannot be a baseline cell as defined; C5 and C8 have no baseline until it runs.
2. `project_outline` is excluded (6 rows, `needs GraphView (graph_view)`), as declared in the grid.
3. A harness robustness defect: one failed child stops the whole matrix instead of finishing what it can, which the `run_matrix` doc says it does.
4. `throughput.csv` is header-only: the only window cell is the skipped one.
5. Write cells at 160 to 500 nodes have CV up to 22 % (ms-scale cells on a loaded Mac); n = 3 is too small there, and the 24 profile-off 16k cells (the claims' cells) all have CV under 2.8 % (median 1.2 %).

## Left behind

Deleted: the release target dir, the source copy, the run copies (`home/work`), the packed masters, the seams scratch (`--clean`), all under the session scratchpad. Kept for the next dataset version: the 10 masters (1.3 GB, `scratchpad/home/masters`). The worktree holds only the files under `data/write_path/baseline/mac/` and this report.
