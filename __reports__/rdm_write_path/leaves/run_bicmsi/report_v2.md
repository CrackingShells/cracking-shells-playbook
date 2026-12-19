# run_bicmsi v2: the Windows write-path baseline is complete

Data: `crates/rdm-bench/study/data/write_path/baseline_v3/bicmsi/` (run version 3), harness `7cc8a78f87bb` (the CI pin), release builds made on the host, 405 runs (36 profile-on at 1600 x 10, 369 profile-off), 6 excluded, all `project_outline` at 16000 (declared: needs GraphView). Every kept row has `signature_ok` = 1: the v1 defect is gone.

## What it means for the next step

**The Windows baseline exists and is complete.** All 12 write cells run at 160 to 16000 nodes, history 1 and 10, n = 3, plus the stage grid at 1600 x 10 and `conc_procs_p30_w4` at 16000 x 10. The two matrices took 2 h 50 end to end, against 4 h 58 projected (ratios 0.52 and 0.54): the 7 h 30 cap is not a constraint, and a Windows replicate of this grid fits in about 3 h.

**Run version 3, not an addition to `baseline_v2/bicmsi`.** `windows_profile`'s 13 cells were measured at `678b4afc5a25`. Against the pin, the engine, `stichotrope-rs` and `Cargo.lock` are equal, but `crates/rdm-bench/src/cells/concurrency.rs` differs (165 lines, the writer-window fault; all but a release pass-through is `cfg(debug_assertions)`). By the rule a differing bench source is a new run version. It is recorded in the manifest's evolution log. `baseline_v2/bicmsi` is untouched and not pooled.

## Medians per write cell, profile-off, history 10 (ms per call of the cell, n = 3, [min to max], CV)

| cell | 1600 x 10 | 16000 x 10 |
|:--|:--|:--|
| write_replace | 105.3 [105.3, 106.5] 0.5 % | 647.4 [640.7, 648.2] 0.5 % |
| write_batch_1 | 107.0 [105.9, 107.7] 0.7 % | 638.3 [636.2, 641.1] 0.3 % |
| write_batch_10 | 410.7 [404.6, 424.2] 2.0 % | 3441.5 [3350.1, 4538.5] 14.3 % |
| write_batch_100 | 3339.0 [3261.6, 3372.9] 1.4 % | 36430 [31919, 38485] 7.7 % |
| write_create | 112.2 [103.6, 176.6] 24.9 % | 638.3 [605.2, 651.7] 3.1 % |
| write_comment | 60.2 [53.4, 112.2] 34.9 % | 252.7 [245.7, 291.0] 7.6 % |
| write_move | 111.8 [104.8, 145.1] 14.6 % | 645.0 [636.1, 661.1] 1.6 % |
| write_move_dir | 114.1 [105.1, 173.2] 23.1 % | 629.1 [604.7, 658.1] 3.5 % |
| write_rename_dir | 108.3 [107.1, 108.5] 0.6 % | 650.9 [635.9, 730.8] 6.2 % |
| write_delete_subtree_10 | 123.9 [123.8, 128.6] 1.8 % | 714.9 [669.4, 739.7] 4.1 % |
| write_dryrun_batch_10 (writes nothing) | 229.9 [229.5, 232.5] 0.6 % | 3180 [3070, 4924] 22.8 % |
| write_refused_batch_10 (writes nothing) | 225.4 [224.0, 417.9] 31.5 % | 3187 [3055, 4146] 14.0 % |

The three cells that check without writing (dryrun, refused) cost 225 ms at 1.6k and 3.2 s at 16k: that is the walk of the campaign, which a single write (105 and 647 ms) does not pay in full. A single-write cell at 16k is 6.2 times its 1.6k self for 10 times the nodes. Wide spreads (comment, create, move_dir, refused at 1.6k) are one slow run of three, a loaded host (cpu_busy 2 to 18 %, median 8 %, recorded as covariate): n = 3 cannot separate that from a cause.

## Against windows_profile

- 16000 x 10 `write_replace`: windows_profile's three profile-on runs were 665.0, 904.6 and 922.6 ms; this run's profile-off runs are 640.7, 647.4 and 648.2 ms. Its allocator probe (system allocator, same cell) read 635 to 649 ms. So **two of windows_profile's three runs sit 40 % above anything seen here, outside this run's 0.5 % spread**, and the profile-on overhead does not explain it (the 1.6k on and off medians differ by at most 10 % (under 3 % for the steady cells), and the `seams` negative control is -0.4 %). The likeliest reading is host load in those two runs; this run does not test it. Cost-split conclusions of windows_profile (in-memory share, stage ratios) stand on its runs and were not re-measured here (no profile-on cell at 16k in this grid). Its "a Windows number is a range" caution applies to its runs, not to this baseline.
- `conc_procs_p30_w4` 16000 x 10 reads_per_s: v3 1824, 1770, 272; v2 261, 3148, 269. Bimodal in both versions (0.1 to 1.8 k/s versus 3.1 k/s), so a difference is noise at n = 3.

## Gates

| Gate | Result |
|:--|:--|
| `study_contract.py check baseline_v3/bicmsi/manifest.json` | `RESULT=OK` (runs 405 against 42 variables, stages 4716 against 13, throughput 90 against 4) |
| `check_coverage.py --host bicmsi --data <v3> --cells <v3>/logs/grid_write_path.csv --runs 3` | `expected=135 rows=405 problems=0 warnings=0` (the grid is named `grid_write_path.csv`, not `grid_baseline.csv`) |
| every kept row `signature_ok` = 1 | 399 of 399 kept; the 6 others are the declared `project_outline` skips |
| `seams.py --negative-control` on `write_replace_process` and `write_batch_10_process` | `RESULT pass`, exit 0 (replace -0.43 % [-2.54, +0.34], batch_10 -0.26 % [-1.87, +2.15], line +3 %); log `logs/seams_2cells.log`. The Windows `chmod` defect of v1 did not recur |
| projection printed before start; projected and actual in the manifest | on 12m against 6m; off 4h46 against 2h35 (matrix_on.log, matrix_off.log, manifest) |
| cleanup | see below |

## Created and deleted

Mac: scratch tarball, grid and pulled copies under the session scratchpad (small, left for the session). Nothing built on the Mac.
bic-msi created: `wp3-src`, `wp3-target`, `wp3-run` (with `out_on`, `out_off`), `wp3-seams` scratch, `wp3-src.tar`, `wp3-grid.csv`, scripts, logs and exit files, `rdm-bench-7cc8a78f87bb-{on,off}.exe`, and the run copies under `wp-home\work`. All deleted. Kept: `wp-home\masters` (10 masters). Not ours and untouched: `gen16k`, `gen16k_win.ps1`, other sessions' python processes.
