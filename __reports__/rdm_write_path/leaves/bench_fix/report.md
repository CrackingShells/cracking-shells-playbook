# bench_fix: the harness corrections the baseline asked for

Head `4d5af278a283` on `task/rdm-write-path-bench_fix`. Mac and dlb2 reruns are recorded; the bic-msi run is pending and will be appended under "bic-msi".

## What it means for the next step

`conc_procs_p30_w4` now completes at 1600 x 10 and 16000 x 10 on the Mac and on dlb2, with 3 of 3 runs valid per build, and it records what the writers got. **The engine's write lock is unfair under 4 writers and 26 readers: at 16000 x 10, 17 to 21 writes of about 70 were refused after the 5 s lock timeout, and the p99 write latency is 7.5 to 23 s against a median of 0.3 to 5 s.** That is the measured "before" for phase B's `fair_lock`. Phase B should read it as: accepted writes, refused writes and write latency p50/p99/max, per run, in `stages.csv`. The peak RSS of the 30 processes (C5) is 1.6 to 1.7 GB at 16000 x 10 and 0.18 to 0.19 GB at 1600 x 10.

The other write-path cells keep their baseline rows (harness `e6b4f0659015`): the engine is untouched except `CountingFs`, which only the harness uses. The new rows are run version 2, harness `4d5af278a283`, read per `harness_sha` and never pooled.

## The five points

| # | Fix | Guard (red before, green after) |
|:--|:--|:--|
| 1 | `CountingFs::rename_new` counts a `rename` only when the platform did not refuse it (`Unsupported`); the refused attempt is no rename, the hard link plus unlink fallback is counted as itself. `CREATE_EFFECT` is unchanged. | `a_refused_exclusive_rename_is_not_counted_as_a_rename` (left 1, right 0 before) |
| 2 | `seams.py` removes its scratch with `remove_tree` (chmod u+rwx every non-symlink, then `shutil.rmtree`) instead of `chmod -R` / `rm -rf`; portable to Windows. Exercised on a real read-only seams scratch on the Mac. | tested on a read-only tree |
| 3 | A writer refused after the engine's lock timeout is an outcome, not a failure. Per window: `harness.writes_accepted`, `harness.writes_refused_lock_timeout`, `harness.write_latency_p50`, `_p99`, `_max` as stage rows (hits = counts, `inclusive_ns` = latency). Any other write error still fails the window. | `only_a_lock_timeout_is_an_outcome_of_a_write_and_any_other_error_fails_it`, `the_writes_of_a_window_with_a_refusal_are_kept_as_outcomes`, `a_percentile_is_the_nearest_rank` |
| 4 | A failed window no longer ends the matrix. The cause was the writers' touched files not being journaled when the window failed, so the restore left a dirty copy and the checkpoint aborted. Now: touched paths are journaled before any error propagates; the child compares master and copy after a failed cell; the parent restores, checkpoints, and re-runs the unreached cells in a fresh child. A copy the restore cannot prove clean still ends the matrix (`copy_dirty`). | `a_child_that_fails_mid_matrix_leaves_the_following_cells_rows_present_and_valid`, `a_child_that_dies_in_a_cell_does_not_take_the_cells_after_it`, `a_copy_the_restore_cannot_prove_is_the_master_ends_the_matrix` |
| 5 | `check_coverage.py --grid <names>` reads a named grid (`study`, `write_leaf_probe`, `write_path`, `write_path_baseline`, `write_path_after_a`, `write_path_after_b`; comma-joined allowed); `--cells <csv>` still wins. | `test_check_coverage_reads_the_write_grid_by_name` |

The campaign-shared `dictionary.stages.json` has extended description text for the `stage` column (the five new names); no column was added.

## The probe (point 3)

A `lock-trace` build at 1600 x 10 (removed, not committed). The four writers queue on their first write (1.3, 2.3, 3.3 and 4.5 s), so the lock is served in series; each write holds the Writer lock once (longest hold 0.89 s); readers never take the Writer lock. One writer was refused after exactly 5.003 s while three others were served repeatedly: unfair try-lock polling with backoff in the engine (`lock.rs`, `acquire_as`). It is not a bench artifact.

## Rerun, Mac and dlb2 (n = 3 per size and build; profile on and off)

Data: `crates/rdm-bench/study/data/write_path/baseline_v2/{mac,dlb2}/`. Grid: `logs/grid_conc.csv` (the cell only). The cell has no price in the cost table, hence `--accept-projection`.

Mac (`rps` = reads per second of the 26 readers):

```
on 16000 on-00000-00 excl 0 rps 3041.74 rss_MB 1648 acc 8 ref 21 p50/p99/max ms [5004, 23027, 23027]
on 16000 on-00001-00 excl 0 rps 4629.77 rss_MB 1641 acc 6 ref 20 p50/p99/max ms [5005, 19893, 19893]
on 1600 on-00002-00 excl 0 rps 20127.5 rss_MB 182 acc 80 ref 14 p50/p99/max ms [198, 7728, 7728]
on 16000 on-00003-00 excl 0 rps 10483.9 rss_MB 1643 acc 18 ref 20 p50/p99/max ms [5003, 7489, 7489]
on 1600 on-00004-00 excl 0 rps 17520.7 rss_MB 189 acc 91 ref 11 p50/p99/max ms [245, 5795, 6223]
on 1600 on-00005-00 excl 0 rps 25479.1 rss_MB 189 acc 90 ref 13 p50/p99/max ms [209, 5946, 6431]
off 16000 off-00000-00 excl 0 rps 13427.8 rss_MB 1690 acc 22 ref 20 p50/p99/max ms [4301, 11576, 11576]
off 16000 off-00001-00 excl 0 rps 14468.7 rss_MB 1691 acc 21 ref 20 p50/p99/max ms [5002, 12264, 12264]
off 1600 off-00002-00 excl 0 rps 26309.6 rss_MB 193 acc 103 ref 14 p50/p99/max ms [192, 5588, 6612]
off 16000 off-00003-00 excl 0 rps 9330.40 rss_MB 1740 acc 22 ref 18 p50/p99/max ms [5000, 10546, 10546]
off 1600 off-00004-00 excl 0 rps 17319.6 rss_MB 191 acc 76 ref 14 p50/p99/max ms [254, 5597, 5597]
off 1600 off-00005-00 excl 0 rps 18807.3 rss_MB 185 acc 71 ref 12 p50/p99/max ms [289, 6285, 6285]
```

dlb2:

```
on 16000 on-00000-00 excl 0 rps 218417. rss_MB 1598 acc 52 ref 18 p50/p99/max ms [316, 8671, 8671]
on 1600 on-00001-00 excl 0 rps 294774. rss_MB 180 acc 140 ref 0 p50/p99/max ms [639, 2332, 2339]
on 16000 on-00002-00 excl 0 rps 243179. rss_MB 1598 acc 54 ref 17 p50/p99/max ms [313, 9512, 9512]
on 16000 on-00003-00 excl 0 rps 231195. rss_MB 1654 acc 49 ref 18 p50/p99/max ms [319, 8249, 8249]
on 1600 on-00004-00 excl 0 rps 295950. rss_MB 180 acc 140 ref 0 p50/p99/max ms [647, 2176, 2182]
on 1600 on-00005-00 excl 0 rps 291566. rss_MB 180 acc 140 ref 0 p50/p99/max ms [669, 1942, 2136]
off 16000 off-00000-00 excl 0 rps 212158. rss_MB 1598 acc 54 ref 17 p50/p99/max ms [311, 8492, 8492]
off 1600 off-00001-00 excl 0 rps 282159. rss_MB 179 acc 140 ref 0 p50/p99/max ms [622, 1976, 1979]
off 16000 off-00002-00 excl 0 rps 253303. rss_MB 1598 acc 49 ref 17 p50/p99/max ms [319, 8056, 8056]
off 16000 off-00003-00 excl 0 rps 253020. rss_MB 1653 acc 57 ref 18 p50/p99/max ms [322, 8620, 8620]
off 1600 off-00004-00 excl 0 rps 278956. rss_MB 179 acc 140 ref 0 p50/p99/max ms [644, 2143, 2231]
off 1600 off-00005-00 excl 0 rps 291215. rss_MB 180 acc 140 ref 0 p50/p99/max ms [596, 1872, 2278]
```

Columns: `acc` accepted writes, `ref` writes refused after the lock timeout, latencies in ms. The p50 of 5000 ms at 16000 x 10 is a writer that waited out the whole timeout.

## Gates

| Gate | Result |
|:--|:--|
| `cargo fmt --check`; `clippy --workspace --all-targets --locked -D warnings` (default and `rdm-bench/profile`); `clippy -p rdm-bench --release`; `cargo +1.88 check --workspace` | clean |
| `cargo test --workspace --locked` (Mac) | all green except `rdm-engine --test oracles`, `a_refusal_changes_nothing`: it fails identically on the base commit `5b47c201` with the same seed (`cc 18aee88aadbd...`). A defect in the engine, outside this leaf; reported to the coordinator, not fixed here |
| `cargo test -p rdm-bench --test cells` (bic-msi, Windows) | 43 passed |
| `test_budget.py` | 13 passed |
| `study_contract.py check baseline_v2/{mac,dlb2}/manifest.json` | the two dataset-level outcomes `median_ns` and `p95_ns` are reported missing because this run version holds only the conc cell, which fills neither; no schema or provenance problem |
| `check_coverage.py --host H --data baseline_v2/H --cells logs/grid_conc.csv --runs 3` | `expected=4 rows=12 problems=0` (mac, dlb2) |
| `seams.py --negative-control --control-cells write_replace_process,write_batch_10_process` | mac pass (+0.27 % [-0.46, +2.01], +0.70 % [-0.15, +1.86]); dlb2 pass (+0.23 % [-1.76, +2.98], -1.16 % [-1.78, +0.49]); line +3 % |

New coverage command for the `run_*` leaf files: `check_coverage.py --host H --data D --grid write_path,write_leaf_probe --runs 3` for the baseline (147 expected, 441 rows, 0 problems on the committed baseline), or `--grid write_path` alone.

## Mutants

| Mutation | Caught by |
|:--|:--|
| revert the `rename_new` counting | the point 1 guard |
| write the writers' touched paths after the error return instead of before | `a_child_that_fails_mid_matrix...` (`copy_dirty`) |
| revert `matrix.rs` to stop on a failed child | `a_child_that_dies_in_a_cell...` |
| `is_lock_timeout` always false | the point 3 unit test |
| an unknown `--grid` name | a parser error (tested) |

## Files touched

`crates/rdm-engine/src/fs/counting.rs`, `crates/rdm-bench/src/{main.rs,matrix.rs,csv.rs}`, `crates/rdm-bench/src/cells/{mod.rs,concurrency.rs}`, `crates/rdm-bench/tests/cells.rs`, `crates/rdm-bench/study/{seams.py,check_coverage.py,test_budget.py,dictionary.stages.json}`, the data under `crates/rdm-bench/study/data/write_path/baseline_v2/`, and this report.

## bic-msi

Pending: the full baseline at `4d5af278a283`, both builds, running detached (`C:\Users\sshuser\wp-run`).
