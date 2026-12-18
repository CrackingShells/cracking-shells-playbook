# bench_fix: the harness corrections the baseline asked for

Head `1c0471c301ed` on `task/rdm-write-path-bench_fix`. Mac and dlb2 reruns are recorded; the bic-msi run is pending and will be appended under "bic-msi". This is round 2: the first version 2 (harness `4d5af278a283`) counted refused writes as accepted ones and is replaced, not added to.

## What it means for the next step

`conc_procs_p30_w4` completes at 1600 x 10 and 16000 x 10 on the Mac and on dlb2 (3 of 3 runs valid per size and build), and says what the writers got, counting only the writes they made. **The engine's write lock is unfair under 4 writers and 26 readers. At 16000 x 10 each of the 4 writers is offered one write a second for 30 s or more, and the window ends with 6 to 13 accepted writes, 13 to 17 refused after the lock timeout, and about 115 of the 120 offered slots dropped because a write ran through them.** That is the measured "before" for phase B's `fair_lock`, to be read against this same schedule: one write a second per writer, a slot a write ran through is dropped and counted (`harness.write_slots_missed`), never made up. The peak RSS of the 30 processes (C5) is 1.6 to 1.7 GB at 16000 x 10 and 0.18 to 0.21 GB at 1600 x 10.

The first version 2 reported 70 to 140 writes accepted per window. It was wrong: a refused create left no id, the delete tick that followed returned without calling the engine, and both were recorded as accepted writes of about 0 ns. Do not use it.

The other write-path cells keep their baseline rows (harness `e6b4f0659015`): the engine is untouched except `CountingFs`, which only the harness uses. The new rows are run version 2, read per `harness_sha` and never pooled. The mix of writes is the six kinds in turn by slot; once writes are refused or slots dropped it is no longer a strict cycle.

## The points

| # | Fix | Guard (red before, green after) |
|:--|:--|:--|
| 1 | `CountingFs::rename_new` counts a `rename` only when the platform did not refuse it; `CREATE_EFFECT` unchanged. | `a_refused_exclusive_rename_is_not_counted_as_a_rename` |
| 2 | `seams.py` removes its scratch with `remove_tree` (portable); exercised on a real read-only scratch on the Mac. | tested on a read-only tree |
| 3 | A writer refused after the lock timeout is an outcome. Stage rows: `harness.writes_accepted`, `harness.writes_refused_lock_timeout`, `harness.write_slots_missed`, `harness.write_latency_p50/p99/max`. | `only_a_lock_timeout_is_an_outcome_of_a_write_and_any_other_error_fails_it`, `the_writes_of_a_window_with_a_refusal_are_kept_as_outcomes`, `a_percentile_is_the_nearest_rank` |
| 4 | A failed window no longer ends the matrix (writers' touched paths journaled before any error propagates; child verifies master vs copy; parent restores, checkpoints, re-runs the unreached cells). | `a_child_that_fails_mid_matrix_...`, `a_child_that_dies_in_a_cell_...`, `a_copy_the_restore_cannot_prove_is_the_master_ends_the_matrix` |
| 5 | `check_coverage.py --grid <names>` | `test_check_coverage_reads_the_write_grid_by_name` |
| F1 | `Writing::once` says whether it called the engine; only engine calls are counted and timed. Local state (created id, goals, revs) changes only when the engine accepts: a refused delete keeps its id and retries at the next delete tick, a refused replace leaves the goal. | `a_writer_counts_only_the_calls_it_made_and_a_refusal_changes_nothing_it_remembers` (real engine, lock held by the test, 150 ms wait) |
| S1 | One write a second per writer is the offered rate. After a late write the next goes to the first slot after now; slots run through are dropped and counted in `harness.write_slots_missed`, not replayed. | `a_write_that_runs_past_its_slots_drops_them_...` (200 ms slots, deterministic) |
| S2 | A refused write's latency is not bounded by the 5 s timeout: it includes the work before the lock and a loaded host. Refusals took 5 to 23 s. `dictionary.stages.json` says so. | wording |
| S3 | `cells_begun` counts a failed child's cells from the ones that finished plus the one it failed in; a block with no `---` is the failed one, and the copy_dirty path no longer prints `---`. | `a_failed_child_is_credited_with_...` and the extended `a_copy_the_restore_cannot_prove_...` |
| S5 | the redundant `let failed = result_failed;` is gone. The debug-only hooks stay because guards use them: `RDM_BENCH_FAULT=<cell>=window` by `a_child_that_fails_mid_matrix_...`, `=journaled`/`unjournaled`/`die` by the three matrix guards, `RDM_BENCH_FAULT_WRITER` by `a_window_whose_writers_do_not_all_open_gives_the_copy_back`. | |
| A | `battery.py::_span_matrix` leaves out every `harness.*` row: they are the harness's counts and timings, not engine time. | `test_a_harness_row_is_not_engine_time_in_a_share` (red on the old code) |
| B | bic-msi found that at 16000 x 10 a writer did not get ready (4 writers make their directory under the one lock) and the directories the others made were not journaled, so the copy was dirty and the matrix stopped. Writers now say what they changed in opening before `ready`, the parent journals it whether or not every writer opened, a writer says why it failed to open, and the opening retries a lock timeout (setup is not measured). | `a_window_whose_writers_do_not_all_open_gives_the_copy_back` |

The campaign-shared `dictionary.stages.json` has extended description text for the `stage` column; no column was added.

## The probe (point 3)

A `lock-trace` build at 1600 x 10 (removed, not committed). The four writers queue on their first write (1.3, 2.3, 3.3 and 4.5 s), so the lock is served in series; each write holds the Writer lock once (longest hold 0.89 s); readers never take the Writer lock. One writer was refused after exactly 5.003 s while three others were served repeatedly: unfair try-lock polling with backoff in the engine (`lock.rs`, `acquire_as`). It is not a bench artifact.

## Rerun, Mac and dlb2 (n = 3 per size and build; profile on and off)

Data: `crates/rdm-bench/study/data/write_path/baseline_v2/{mac,dlb2}/`, grid `logs/grid_conc.csv`, harness `1c0471c301ed`. `--accept-projection` (the cell has no price in the cost table). Columns: `acc` accepted, `ref` refused after the lock timeout, `missed` dropped slots, latencies in ms (a refused write's latency includes the work before the lock and the load of the host, so it is not 5 s).

Mac:

```
on 16000 on-00000-00 excl 0 rps 10754.7 rss_MB 1673 acc 8 ref 15 missed 117 p50/p99/max ms [5006, 20287, 20287]
on 16000 on-00001-00 excl 0 rps 18393.4 rss_MB 1684 acc 9 ref 15 missed 116 p50/p99/max ms [5008, 10752, 10752]
on 1600 on-00002-00 excl 0 rps 28189.6 rss_MB 179 acc 31 ref 6 missed 103 p50/p99/max ms [2950, 6162, 6162]
on 16000 on-00003-00 excl 0 rps 19657.8 rss_MB 1650 acc 7 ref 16 missed 117 p50/p99/max ms [5006, 11267, 11267]
on 1600 on-00004-00 excl 0 rps 26826.1 rss_MB 183 acc 44 ref 2 missed 94 p50/p99/max ms [2082, 5630, 5630]
on 1600 on-00005-00 excl 0 rps 27881.9 rss_MB 179 acc 31 ref 8 missed 101 p50/p99/max ms [2548, 5862, 5862]
off 16000 off-00000-00 excl 0 rps 15580.8 rss_MB 1646 acc 6 ref 17 missed 117 p50/p99/max ms [5007, 11892, 11892]
off 16000 off-00001-00 excl 0 rps 20576.7 rss_MB 1650 acc 9 ref 16 missed 115 p50/p99/max ms [5006, 9428, 9428]
off 1600 off-00002-00 excl 0 rps 29599.5 rss_MB 180 acc 32 ref 6 missed 101 p50/p99/max ms [2748, 5162, 5162]
off 16000 off-00003-00 excl 0 rps 11148.0 rss_MB 1739 acc 7 ref 15 missed 118 p50/p99/max ms [5008, 10212, 10212]
off 1600 off-00004-00 excl 0 rps 23141.9 rss_MB 214 acc 40 ref 5 missed 93 p50/p99/max ms [2021, 5963, 5963]
off 1600 off-00005-00 excl 0 rps 27386.9 rss_MB 180 acc 30 ref 6 missed 103 p50/p99/max ms [3046, 6173, 6173]
```

dlb2:

```
on 16000 on-00000-00 excl 0 rps 229150. rss_MB 1598 acc 12 ref 14 missed 114 p50/p99/max ms [5000, 7665, 7665]
on 1600 on-00001-00 excl 0 rps 311473. rss_MB 179 acc 108 ref 0 missed 28 p50/p99/max ms [811, 1426, 1546]
on 16000 on-00002-00 excl 0 rps 282112. rss_MB 1598 acc 12 ref 14 missed 114 p50/p99/max ms [5000, 7485, 7485]
on 16000 on-00003-00 excl 0 rps 150643. rss_MB 1653 acc 13 ref 13 missed 114 p50/p99/max ms [5000, 8348, 8348]
on 1600 on-00004-00 excl 0 rps 315237. rss_MB 179 acc 110 ref 0 missed 27 p50/p99/max ms [746, 1467, 1929]
on 1600 on-00005-00 excl 0 rps 316558. rss_MB 179 acc 108 ref 0 missed 30 p50/p99/max ms [760, 1911, 1915]
off 16000 off-00000-00 excl 0 rps 210067. rss_MB 1653 acc 13 ref 14 missed 113 p50/p99/max ms [5000, 7551, 7551]
off 1600 off-00001-00 excl 0 rps 316514. rss_MB 179 acc 108 ref 0 missed 30 p50/p99/max ms [757, 1859, 1913]
off 16000 off-00002-00 excl 0 rps 187401. rss_MB 1598 acc 13 ref 13 missed 114 p50/p99/max ms [5000, 8348, 8348]
off 16000 off-00003-00 excl 0 rps 207568. rss_MB 1653 acc 12 ref 14 missed 114 p50/p99/max ms [5000, 7617, 7617]
off 1600 off-00004-00 excl 0 rps 291226. rss_MB 179 acc 112 ref 0 missed 25 p50/p99/max ms [732, 1458, 2174]
off 1600 off-00005-00 excl 0 rps 320308. rss_MB 179 acc 107 ref 0 missed 30 p50/p99/max ms [812, 1562, 1631]
```

## Gates

| Gate | Result |
|:--|:--|
| `cargo fmt --check`; `clippy --workspace --all-targets --locked -D warnings` (default and `rdm-bench/profile`); `clippy -p rdm-bench --release`; `cargo +1.88 check --workspace` | clean |
| `cargo test --workspace --locked` on the head rebased onto `c0d15642` (Mac) | 314 passed, 0 failed (the refusal-oracle fix is in) |
| `cargo test -p rdm-bench --test cells` (bic-msi, Windows, round 1 head) | 43 passed |
| analysis `tests/test_battery.py` | 68 passed. The rest of `analysis/tests` has 23 failures and 30 errors that are the same on the old `battery.py` (5 `test_gain`, 2 `test_write_truth` identical before and after my change; the others need data this checkout does not carry): outside this leaf |
| `test_budget.py` | 13 passed |
| `study_contract.py check baseline_v2/{mac,dlb2}/manifest.json` | schema, provenance and evolution log fine; the two outcomes `median_ns` and `p95_ns` are reported missing because the run version holds only the conc cell |
| `check_coverage.py --cells logs/grid_conc.csv --runs 3` | `expected=4 rows=12 problems=0` (mac, dlb2) |
| `seams.py --negative-control` (write_replace_process, write_batch_10_process; line +3 %) | mac pass (-0.86 % [-3.29, +1.89], +0.92 % [-2.13, +2.58]); dlb2 pass (+0.84 % [+0.33, +1.98], +0.62 % [+0.10, +0.86]) |

## Mutants (each red on the guard named)

| Mutation | Caught by |
|:--|:--|
| revert the `rename_new` counting | point 1 guard |
| a delete with nothing to delete reports a call | F1 guard |
| a refused delete forgets its id (`take`) | F1 guard |
| catch up on missed slots (`next = tick + 1`) | S1 guard |
| `cells_begun` counts blocks, not finished cells | S3 unit guard |
| the copy_dirty path prints `---` again | extended `a_copy_the_restore_cannot_prove_...` |
| the writers' opening paths are not journaled | B guard |
| the slots row is not emitted | the csv unit test |
| `harness.*` rows summed as engine time | A guard |
| touch-before-error order, `matrix.rs` stops on a failed child, `is_lock_timeout` always false, unknown `--grid` name | round 1 guards |

## Files touched

`crates/rdm-engine/src/fs/counting.rs`, `crates/rdm-bench/src/{main.rs,matrix.rs,csv.rs}`, `crates/rdm-bench/src/cells/{mod.rs,concurrency.rs}`, `crates/rdm-bench/tests/cells.rs`, `crates/rdm-bench/study/{seams.py,check_coverage.py,test_budget.py,dictionary.stages.json}`, `crates/rdm-bench/analysis/rdm_analysis/battery.py`, `crates/rdm-bench/analysis/tests/test_battery.py`, `crates/rdm-bench/study/data/write_path/baseline_v2/`, and this report.

## bic-msi

Pending: the full baseline at `1c0471c301ed`, both builds, running detached (`C:\Users\sshuser\wp-run`, `run.exit`). A first attempt at `4d5af278a283` ran 12 cells in the on matrix (the 12 probe cells at 1600 x 10 that the host's cap allows: the grid was as intended) and stopped in the off matrix on the writers' opening at 16000 x 10 (point B); it is discarded.
