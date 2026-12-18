# bench_fix: the harness corrections the baseline asked for

Code head `678b4afc5a25` on `task/rdm-write-path-bench_fix` (round 4; the data and report commits above it add no code). The rows of `baseline_v2/{mac,dlb2}` were measured at harness `eb65fd1079a6` (round 3) and stay under that version. Mac and dlb2 are re-measured at that version; the bic-msi Step B is pending (see "bic-msi"). Rounds 1 and 2 are replaced, not added to: `baseline_v2/` holds harness `eb65fd1079a6` only. Harness `4d5af278a283` (refused writes counted as accepted writes) and `1c0471c301ed` (round 2) never landed.

## Round 4 (verifier findings on round 3)

Code head `678b4afc5a25`. The Mac and dlb2 data stay at `eb65fd1079a6`: round 4 changes failure paths and parsing only, no recorded run hit them (0 refusals in the `_w1` writers and in the parent's writer, 0 opening retries, 0 failed windows), and the manifests say so in one `evolution_log` line each. `git diff e3d48c1e 678b4afc` lists exactly the files that differ (`concurrency.rs`, `mod.rs`, `main.rs`, `matrix.rs`, `csv.rs` (one constant), `tests/cells.rs`, `battery.py`, `test_battery.py`, the two dictionaries); `check_coverage` still passes (expected 12, rows 36, problems 0, both hosts).

| # | Change | Guard (red under the mutant named) |
|:--|:--|:--|
| 1 | A writer that ends without `end` (killed, panicked before the print, pipe broken) cannot say what it changed. `Writers::finish` (and `start`, on an EOF at opening) asks for a resync; after the normal restore the session walks master and copy and gives back every path that differs (`matrix::resync`, which calls `restore`), prints `copy_resynced=<paths>`, and the failed run's exclusion reason carries `harness.copy_resynced=<paths>` (a failed run has no stage rows). The writer also catches a panic and says what it changed first. The measured write path is untouched. | `a_writer_that_dies_mid_window_gives_the_copy_back_from_the_master_and_the_matrix_goes_on` (renamed in round 5; new debug-only `RDM_BENCH_FAULT_WRITER=<i>:die`, which ends that writer after an accepted write); red with `copy_dirty` when the resync request is removed. Unit: `a_resync_gives_back_what_the_master_has_that_the_copy_changed_lost_or_made` |
| 2 | The thread cells' writer and the parent's writer of `procs_window` map a write's result with `outcome_of`; no inline `Some(true)` is left, and `Wrote` counts refusals (`writes_refused`). | `a_write_that_made_no_call_leaves_no_outcome_...` holds `outcome_of` itself (red when its lock-timeout arm is off); round 5 added `a_window_writer_refused_for_the_lock_counts_it_and_the_window_goes_on`, which holds the two callers (see Round 5) |
| 3 | `open_lock_retries=` is parsed by `parse_retries`; a malformed line is an error. | `a_malformed_open_lock_retries_line_is_an_error_not_a_zero`; red under `unwrap_or(0)` |
| 4 | `battery._span_matrix(harness=True)` names a `harness.*` stage that is in neither `HARNESS_COUNT_STAGES` nor `HARNESS_TIME_STAGES` as an error. | `test_a_harness_stage_that_is_neither_a_count_nor_a_time_is_an_error_not_a_zero`; red when the check is off |
| 5 | The stray `crates/rdm-bench/data/write_path/baseline_v2/mac/` (a copy of `study/data/...` without a manifest) is gone, folded into the data commit by fixup and autosquash. | |
| 6 | This report and the two dictionaries: first reads 0.010 to 0.975 ms (Mac) and 0.0028 to 0.778 ms (dlb2); the 689 s answer says what it knows; the slots span 35 s and the reads 30 s; `window_overrun` is `wall_ns` less the nominal window and includes the collecting from every reader. | |
| 7 | The `rdm-bench-test-*` caveat of round 3 was wrong and is dropped: `Home` removes its tree on drop. Twelve directories of 08:27 to 08:28 JST in `$TMPDIR` were left by the test processes I killed at 08:27 (my transcript shows the `pkill` then); deleted, 12 directories, 87 752 KB. One directory of a test running at the time was left alone. | |

A finding for `hygiene.py` (not changed): its `filenames` check matches file names against attempt and scratch patterns, so a duplicate data directory cannot trip it. The `ownership` check would have (a path outside the leaf's globs), but I run it with `--skip ownership` until the coordinator adds the `baseline_v2` entry. Once the entry exists, run it without the skip.

Gates, round 4 (Mac): fmt clean; `clippy --workspace --all-targets --locked -D warnings` clean (default and `profile`) and `-p rdm-bench --release`; `cargo test --workspace --locked --no-fail-fast` 323 passed, 0 failed; analysis suite 167 passed; `test_budget.py` 13 passed. The first workspace run had one failure of the new die test under load that I did not capture (the filtered log kept no message) and could not reproduce in 3 loaded runs. The likely cause, not shown, is that the first version ended a writer at its second slot even if its first write had been refused or had changed nothing, so there was nothing to resync; it now ends after an accepted write. After that change the three tests of the writer faults pass 3 of 3 alone and the whole workspace passes.

## What it means for the next step

The baseline for `fair_lock` is a measurement of one cell and its eight siblings, at one harness version, and it says two things about the engine, not about the harness.

1. **Under 4 writers and 26 readers at 16000 x 10 the engine's write lock is unfair.** The 4 writers are together offered 140 slots (4 x 35 s, one write a second each); the counts below are totals of the 4 writers for the window, not per writer. The window ends with 5 to 7 writes accepted on the Mac and 11 to 14 on dlb2, 12 to 16 refused after the 5 s lock timeout, and 113 to 120 slots dropped because a write ran through them. At 1600 x 10 dlb2 refuses nothing (105 to 110 accepted); the Mac refuses 4 to 10.
2. **At 16000 x 10 on the Mac a read can outlast the window by 8 to 23 s** (`harness.window_overrun`; dlb2 none). The window is 35 s offered; the readers' last read finished up to 23 s after the deadline. bic-msi's single-cell rerun ran a 689 s window: this is the same effect, 30 times larger. It is not the sizing rule (below). A read that long is a read that rebuilds the snapshot behind the writers, and it is a finding for the engine phases, not noise: `reads_per_s` now counts the reads completed by the deadline over the nominal window, so it is no longer lowered by the straggle, and the straggle is its own row.

## The 689 s window of bic-msi

The single-cell rerun's data was deleted when the full run started, so the answer is read from what was kept: 4 accepted + 16 refused + 120 slots missed = 140 slots, which is 4 writers x 35 s. The writers ran the nominal 35 s window; the window was not lengthened by the sizing rule (that would have offered 4 x 800 slots; the verifier confirmed this from the code). What held the window open for the other ~650 s is not shown by this data: the slot count rules out the sizing rule and nothing more. "A straggling read" is an inference; a reader process that hung would look the same, and so would any other reason `pool.run` did not return. The Step B rerun on bic-msi records the overrun and the first reads; it does not tell a slow read from a hung process either. The sizing rule is also not near its cap in any cell measured here: the longest first read of a reader at open is 0.010 to 0.975 ms on the Mac and 0.0028 to 0.778 ms on dlb2 (`harness.warmup_first_read_max`, 36 of 36 runs on each host), because readers open the published snapshot, so `window_seconds` returns the 30 s minimum measured part everywhere in this grid. No cap or median is added: nothing in the data calls for it. `harness.window_overrun` is `wall_ns` less the nominal window: it contains the time `pool.run` takes to collect from every reader, not only the end of the last read, so an overrun is an upper bound on the straggle. The new row `harness.warmup_first_read_max` records what each window was sized by, so the claim stays checkable; the bic-msi Step B rerun records the window, its overrun and the first reads.

## What changed in this round (3), and the cells it touches

| # | Change | Guard (red under the mutant named) |
|:--|:--|:--|
| 1 | A writer that fails mid-window prints what it changed (`touched=`) and then `error=<why>` and `end`; `Writers::finish` reads every writer and returns them all with the first failure; the parent journals everything it read, whatever the outcome. | `a_writer_that_fails_mid_window_gives_the_copy_back_and_the_matrix_goes_on` (new `RDM_BENCH_FAULT_WRITER=<i>:window`); red when the error path does not print `touched=`, and red when `finish` stops at the first failure |
| 2 | The closure's mapping is `outcome_of`: no engine call means no outcome and no line, a lock timeout a refused outcome, success an accepted one. | `a_write_that_made_no_call_leaves_no_outcome_and_a_timeout_is_a_refused_one`; red under `Ok(false) => { push; Some(true) }` |
| 3 | `reads_per_s` = reads completed by the deadline / the nominal window (`csv::reads_per_s`, `Report::nominal_window_ns`); `harness.window_overrun` (inclusive_ns = measured - nominal) is written for every window; `harness.warmup_first_read_max` records what a window was sized by. | `the_rate_of_a_window_is_...`, `a_window_that_ran_long_says_by_how_much_...` (csv), and the matrix guard `every_run_is_a_row_...` (reads / rate = 3 s); red when `matrix.rs` divides by `wall_ns` |
| 4 | `battery._span_matrix` keeps `harness.*` out of the shares; the per-stage gain table (`gain_table.stage_gain_rows`) reports them as rows of their own (counts from `hits`, times from `inclusive_ns`), from the unprofiled build of the window cells. | `test_the_gain_table_reports_the_harness_rows_as_rows_of_their_own_apart_from_the_shares` (TypeError on the old `_span_matrix`) |
| 5 | The in-process writer (threads cells and `conc_procs_*_w1`) keeps its slots missed and the latency of its writes, like the writer processes: `write_loop_at` times each call. | the `write_slots_missed`/latency rows of the `_w1` cells in `baseline_v2` (0 and p50 0.07 to 0.9 s) |
| 6 | A create slot finds its last leaf still pending (its delete was refused or has not come): it deletes it and creates nothing. | `a_create_tick_with_a_leaf_pending_deletes_it_and_makes_no_new_one`; red when the arm is off |
| 7 | `harness.open_lock_retries`: hits are the refusals of a writer's opening that were tried again, inclusive_ns the time spent. Written only when there was one. | `an_opening_the_lock_refused_counts_its_retries_and_the_time_they_took`; red when the count is not incremented. No run of this baseline retried: the row is absent in all 36 runs on each host. |
| 8 | `split_blocks` moved back under its own doc comment; the report said 120 slots, a 35 s window offers 140 for 4 writers. | cosmetic |

**Cells whose semantics changed in this leaf.** Read per `harness_sha`, never pooled across versions:

| Cells | What changed | Re-measured in `baseline_v2` |
|:--|:--|:--|
| `conc_procs_p30_w4` | refusals are outcomes; only engine calls are writes; one write a second per writer, dropped slots counted; a pending leaf is deleted at the create slot; rate over the nominal window | Mac, dlb2: 1600 and 16000 x 10, profile on and off, n = 3 |
| `conc_threads_t{1,4,16,30}_w1`, `conc_procs_p{1,4,16,30}_w1` (8 cells) | their one writer shares `write_loop`: after a late write the next goes to the first slot after now, slots a write ran through are dropped and counted (before: made up in a burst); they now record slots missed and write latency; rate over the nominal window | Mac, dlb2: 16000 x 10, profile off (the grid of `data/real`), n = 3 |
| the 8 `_w0` cells (`conc_threads_t*_w0`, `conc_procs_p*_w0`) | no writer, so nothing offered changed; only `reads_per_s` counts over the nominal window | **not re-measured**: their rows in `data/real` divide by the measured window, which a straggling read stretches (a run is not excluded for it); recompute from `throughput.csv`, or read `reads_completed` / the nominal seconds, rather than `reads_per_s` |

The CountingFs counting of `rename_new` (round 1, point 1) changes the call counts of the write cells that rename; it is the engine's `fs/counting.rs`, which only the harness uses, and the write-path baseline `baseline/` holds those cells at harness `e6b4f0659015` (unchanged by this round).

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

## Round 5 (test code only)

The round-4 verifier's findings, fixed in test code and in debug-build fault hooks (`#[cfg(debug_assertions)]` or `#[cfg(test)]`; a release build compiles none of them). The run version stays `678b4afc5a25`.

| Finding | Guard | Red when |
|:--|:--|:--|
| the two callers of `outcome_of` were unguarded | `a_window_writer_refused_for_the_lock_counts_it_and_the_window_goes_on`: `RDM_BENCH_FAULT_WRITER=parent:timeout` refuses every write after the first in the thread cell `conc_threads_t1_w1` and in the process cell `conc_procs_p1_w1`; both rows must be kept, with refusals counted and one write accepted | either call site is put back to an inline `result.map(\|_\| Some(true))` (red on its own cell, each) |
| the opening-retry test could still lose its race | the lock is let go on the first refusal of the opening, through a `#[cfg(test)]` hook at `open_retries += 1`; 60 s cap with a message | the hook is never called (red after the cap); the test no longer sleeps 4 s (3.95 s whole, 3 s of it the cache's racy window) |
| the `open_lock_retries=` wiring of `Writers::start` was unguarded | `a_writer_whose_opening_retry_count_is_garbled_...`: `1:badretries` | the `Err` arm swallows the error |
| a stage could sit in the wrong set | `test_each_harness_stage_is_read_as_what_it_means_...`: every stage gets `hits=3` and `inclusive_ns=7e6`, and must read 3 (a count) or 7e6 (a time) | `harness.writes_accepted` moves to the times (the older gain-table test is red too) |
| the resync paths | the existing death guard is now `a_writer_that_ends_mid_window_or_in_opening_...`, over `1:die`, `1:eof` (gone while opening: `request_resync` in `start`) and `1:panic` (caught: said, no resync) | `finish` or `start` stops asking for a resync; `catch_unwind` is removed |

## Probe: what a write holds the lock for

Question: what does an accepted write spend while it holds the lock, with 4 writers against 1. Setup: dlb2 only, `conc_procs_p30_w4` and `conc_procs_p30_w1` at 16000 x 10, profile build, n = 3 each (one matrix per run, so each run has its own span files), probe binary labelled `probe-w4spans` (not a baseline run: nothing of it is in `baseline_v2`). To read the writer processes' spans, a 20-line `#[cfg(feature = "profile")]` addition to `writer_main` resets the profiler at `go` and, when `RDM_BENCH_WRITER_SPANS=<dir>` is set, writes the spans of the window to `<dir>/writer-<i>.spans` after the loop (the profile build records them in every writer already and used to drop them; nothing is printed to the parent, the write loop and the throughput build are untouched, no row moves). I did not keep it in the harness: committing it changes the harness SHA that the round-4 manifests name. It can be added in one small commit if you want it.

Caveat on the comparison: the single writer of `conc_procs_p30_w1` is the parent's own and writes comments only; the writer processes of `_w4` write the six-kind mix (create, delete, move, batch, replace, comment). So the w1 column is the cost of a comment with nothing foreign to rebuild; the `run.refresh` row is comparable, the apply rows are not.

Per accepted write, in ms, from the 3 runs pooled (w1: 105 accepted; w4: 38 accepted and 38 refused; the refused attempts spend their time in `lock.acquire` and nothing else, so everything but `lock.acquire` and `store.run` is the work of accepted writes):

| span | w1 hits | w1 ms | w4 hits | w4 ms |
|:--|--:|--:|--:|--:|
| `store.run` (lock wait + work under the lock) | 1.00 | 230.0 | 2.00 | 9831.2 |
| `lock.acquire` (wait for the lock; includes the 5 s of each refusal) | 1.03 | 0.3 | 2.00 | 6862.8 |
| held: `store.run` less `lock.acquire` | | 229.7 | | 2968.4 |
| `run.refresh` | 1.00 | 0.1 | 1.00 | 2430.1 |
| of which `entries.build` (a full rebuild) | 0.00 | 0.0 | 1.03 | 2255.5 |
| of which `entries.build.reverse` | 0.00 | 0.0 | 1.03 | 1656.2 |
| `entries.build.amendments` / `.campaign` / `.ops` / `.comments` | | 0.0 | | 224 / 219 / 125 / 21 |
| `run.apply` | 1.00 | 0.0 | 1.00 | 392.1 |
| `run.clone` | 1.00 | 95.1 | 1.00 | 46.8 |
| `run.write_through` | 1.00 | 52.8 | 1.00 | 45.7 |
| `run.publish_snapshot` | 1.00 | 31.7 | 1.00 | 21.3 |
| `run.plan` / `run.apply_plan` / `run.tree_rev` | 1.00 each | 24 / 10 / 13 | 1.00 each | 15 / 8 / 6 |

What it says:

1. **The hypothesis holds on dlb2.** Every accepted write of the 4-writer window runs `entries.build` once (1.03 a write): a full rebuild of the derived state, under the lock, because another writer changed the files since this process last looked. With one writer `run.refresh` costs 0.1 ms and never builds.
2. **That rebuild is 2.3 s of the 3.0 s the lock is held** (76 %; `run.refresh` 2.4 s, 82 %), and `entries.build.reverse` alone is 1.7 s (56 %). Everything the write itself does (apply, clone, write-through, publish, plan) is about 0.5 s.
3. **The lock is serialised by that hold, not by the polling.** 13 accepted writes in 35 s at 3.0 s held each is 38 s: the lock is held for the whole window. The 5 s refusals are the others waiting behind it (`lock.acquire` 6.9 s per accepted write, 5 s of it the refusals' own).
4. So for the decision: `rebuild_if_stale` applying only the changes (`derived_views`) removes the part that is 76 to 82 % of the hold, and should lift the 4-writer throughput roughly in proportion (about 5 times the accepted writes if the hold falls to 0.5 to 0.6 s, a prediction, not measured here) and shorten the waits under the 5 s timeout, which is what the refusals are. The fairness of the polling is second-order until the hold is short. It supports keeping the order of phase A (`derived_views` first), not moving `fair_lock` earlier. Not measured: the Mac (`revalidate_nodes` comes on top there; its 5.8 s an accepted write is bigger than dlb2's 2.97 s), a writer with the six-kind mix alone, 1600 x 10.

## The probe (point 3)

A `lock-trace` build at 1600 x 10 (removed, not committed). The four writers queue on their first write (1.3, 2.3, 3.3 and 4.5 s), so the lock is served in series; each write holds the Writer lock once (longest hold 0.89 s); readers never take the Writer lock. One writer was refused after exactly 5.003 s while three others were served repeatedly: unfair try-lock polling with backoff in the engine (`lock.rs`, `acquire_as`). It is not a bench artifact.

## Rerun, Mac and dlb2 (n = 3 per size and build; harness `eb65fd1079a6`)

Read the columns with one thing in mind: the writers are offered slots over the whole nominal window of 35 s, the 5 s warm-up included (4 writers x 35 = 140 slots in total; `accepted`, `refused` and `missed` are totals over all the writers of the run, not per writer), while reads count over the 30 measured seconds only. `accepted + refused + missed` is therefore 140 per window for `conc_procs_p30_w4` and 35 for a `_w1` cell (one writer), but the rate beside it is reads over 30 s.

Data: `crates/rdm-bench/study/data/write_path/baseline_v2/{mac,dlb2}/`, grid `logs/grid_r3.csv` (12 cells: `conc_procs_p30_w4` at 1600 and 16000 x 10 on and off, the 8 `_w1` cells at 16000 x 10 off), `--accept-projection` (no row in the cost table), 36 runs a host, none excluded. Mac 10:31 to 11:05 JST (34 min), dlb2 10:32 to 10:57 (24 min). Ranges are over the 3 runs; times in seconds. Peak RSS of the in-process cells is the process's, of the process cells the largest reader's.


mac

| cell | size | build | n | reads/s (median) | window overrun s | accepted | refused | missed | write p50 s | write p99 s | peak RSS GB |
|:--|:--|:--|--:|--:|:--|:--|:--|:--|:--|:--|--:|
| procs_p30_w4 | 1600 | off | 3 | 30539 | 0.0-0.0 | 16-24 | 7-10 | 109-113 | 4.41-5.00 | 6.9-7.5 | 0.18-0.20 |
| procs_p30_w4 | 1600 | on | 3 | 28171 | 0.0-0.2 | 25-38 | 4-6 | 96-108 | 2.38-4.63 | 6.2-6.5 | 0.18-0.21 |
| procs_p30_w4 | 16000 | off | 3 | 15221 | 19.1-22.6 | 5-7 | 15-16 | 117-119 | 5.00-5.01 | 15.5-17.0 | 1.62-1.63 |
| procs_p30_w4 | 16000 | on | 3 | 13164 | 8.4-17.3 | 5-6 | 15-16 | 118-120 | 5.00-5.00 | 13.2-21.5 | 1.63-1.64 |
| procs_p16_w1 | 16000 | off | 3 | 21552 | 0.0-0.0 | 35 | 0 | 0 | 0.35-0.47 | 0.5-0.9 | 0.01-0.01 |
| procs_p1_w1 | 16000 | off | 3 | 31664 | 0.0-0.0 | 35 | 0 | 0 | 0.18-0.19 | 0.2-0.2 | 0.01-0.01 |
| procs_p30_w1 | 16000 | off | 3 | 22218 | 0.0-0.0 | 27-31 | 0 | 4-8 | 0.76-0.93 | 1.3-1.6 | 0.01-0.01 |
| procs_p4_w1 | 16000 | off | 3 | 55593 | 0.0-0.0 | 35 | 0 | 0 | 0.19-0.19 | 0.2-0.3 | 0.01-0.01 |
| threads_t16_w1 | 16000 | off | 3 | 241145 | 0.0-0.0 | 35 | 0 | 0 | 0.18-0.19 | 0.6-0.8 | 1.21-1.76 |
| threads_t1_w1 | 16000 | off | 3 | 532663 | 0.0-0.0 | 35 | 0 | 0 | 0.18-0.19 | 0.5-0.6 | 1.76-1.78 |
| threads_t30_w1 | 16000 | off | 3 | 244595 | 0.0-0.0 | 35 | 0 | 0 | 0.18-0.19 | 0.5-0.7 | 1.65-1.77 |
| threads_t4_w1 | 16000 | off | 3 | 269157 | 0.0-0.0 | 35 | 0 | 0 | 0.18-0.19 | 0.5-0.6 | 1.21-1.78 |

dlb2

| cell | size | build | n | reads/s (median) | window overrun s | accepted | refused | missed | write p50 s | write p99 s | peak RSS GB |
|:--|:--|:--|--:|--:|:--|:--|:--|:--|:--|:--|--:|
| procs_p30_w4 | 1600 | off | 3 | 318131 | 0.0-0.2 | 105-110 | 0 | 26-32 | 0.72-0.82 | 1.6-1.9 | 0.18-0.18 |
| procs_p30_w4 | 1600 | on | 3 | 311736 | 0.0-0.3 | 107-109 | 0 | 28-30 | 0.75-0.82 | 1.4-1.9 | 0.18-0.18 |
| procs_p30_w4 | 16000 | off | 3 | 243297 | 0.0-0.0 | 12-13 | 13-14 | 113-115 | 5.00-5.00 | 7.4-7.9 | 1.56-1.56 |
| procs_p30_w4 | 16000 | on | 3 | 246006 | 0.0-0.0 | 11-14 | 12-15 | 114 | 5.00-5.00 | 7.8-9.8 | 1.56-1.56 |
| procs_p16_w1 | 16000 | off | 3 | 328060 | 0.0-0.0 | 35 | 0 | 0 | 0.12-0.12 | 0.1-0.2 | 1.08-1.26 |
| procs_p1_w1 | 16000 | off | 3 | 30961 | 0.0-0.0 | 35 | 0 | 0 | 0.09-0.09 | 0.1-0.2 | 1.08-1.08 |
| procs_p30_w1 | 16000 | off | 3 | 348972 | 0.0-0.0 | 35 | 0 | 0 | 0.22-0.24 | 0.3-0.4 | 1.56-1.56 |
| procs_p4_w1 | 16000 | off | 3 | 107530 | 0.0-0.0 | 35 | 0 | 0 | 0.09-0.10 | 0.1-0.2 | 1.26-1.56 |
| threads_t16_w1 | 16000 | off | 3 | 1119139 | 0.0-0.0 | 35 | 0 | 0 | 0.07-0.07 | 0.6-0.7 | 1.14-1.87 |
| threads_t1_w1 | 16000 | off | 3 | 4390832 | 0.0-0.0 | 35 | 0 | 0 | 0.09-0.09 | 0.6-0.7 | 1.83-1.87 |
| threads_t30_w1 | 16000 | off | 3 | 382844 | 0.0-0.0 | 35 | 0 | 0 | 0.10-0.10 | 0.6-0.7 | 1.68-1.87 |
| threads_t4_w1 | 16000 | off | 3 | 1742259 | 0.0-0.0 | 35 | 0 | 0 | 0.07-0.07 | 0.6-0.6 | 1.14-1.68 |


The Mac and dlb2 rates of the `_w1` cells are the reads completed by the deadline over 30 s; load was recorded per run (covariate, no idle gate).

## Gates (round 3, Mac)

| Gate | Result |
|:--|:--|
| `cargo fmt --check`; `clippy --workspace --all-targets --locked -D warnings` (default and `rdm-bench/profile`); `clippy -p rdm-bench --release` | clean |
| `cargo test --workspace --locked --no-fail-fast` (Mac) | 320 passed, 0 failed, rc 0 |
| analysis suite `uv run pytest` equivalent (`python3 -m pytest tests`), all of `analysis/tests` | 166 passed (it was 23 failed and 30 errors before `analysis_fix` merged) |
| `test_budget.py` | 13 passed |
| `hygiene.py bench_cells --skip ownership` (ownership is the coordinator's entry) with the new `analysis` check | `hygiene ok`, 66 s: dependencies, clippy, markers, python, filenames, analysis |
| `study_contract.py check baseline_v2/{mac,dlb2}/manifest.json` | the two outcomes `median_ns` and `p95_ns` reported missing (the run version holds window cells only); no other problem |
| `check_coverage.py --cells logs/grid_r3.csv --runs 3` | `expected=12 rows=36 problems=0` (mac, dlb2) |
| `seams.py --negative-control` (write_replace_process, write_batch_10_process; line +3 %) | mac pass (-1.78 % [-10.63, +2.87], -0.57 % [-3.04, +1.19]); dlb2 pass (+0.22 % [-0.82, +1.45], +0.34 % [-1.55, +1.57]) |

`cargo +1.88 check --workspace` was clean at round 2 and this round adds no dependency or language feature; not rerun.

## Mutants round 3 (each red on the guard named)

| Mutation | Caught by |
|:--|:--|
| `Ok(false) => { outcomes.push; Some(true) }` in `outcome_of` (the surviving mutant of the verifier) | `a_write_that_made_no_call_...` |
| the error path of a writer does not print `touched=` | `a_writer_that_fails_mid_window_...` |
| `Writers::finish` stops at the first failure | `a_writer_that_fails_mid_window_...` |
| the create arm for a pending leaf is off | `a_create_tick_with_a_leaf_pending_...` |
| the opening's retries are not counted | `an_opening_the_lock_refused_counts_...` |
| `matrix.rs` divides the reads by `wall_ns` | `every_run_is_a_row_and_every_kept_row_held_its_signature` |
| `_span_matrix` without the `harness=` option (old code) | the new gain-table test (TypeError) |

## Rounds 1 and 2: mutants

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

`crates/rdm-engine/src/fs/counting.rs`, `crates/rdm-bench/src/{main.rs,matrix.rs,csv.rs}`, `crates/rdm-bench/src/cells/{mod.rs,concurrency.rs}`, `crates/rdm-bench/tests/cells.rs`, `crates/rdm-bench/study/{seams.py,check_coverage.py,test_budget.py,dictionary.json,dictionary.stages.json}`, `crates/rdm-bench/analysis/rdm_analysis/{battery.py,gain_table.py}`, `crates/rdm-bench/analysis/tests/test_battery.py`, `crates/rdm-bench/study/data/write_path/baseline_v2/`, and this report.

## bic-msi

Pending (Step B). The full baseline at `1c0471c301ed` is running detached (`C:\Users\sshuser\wp-run`, `run.exit`, started 09:46:49 JST, projected end about 14:25 JST); its non-concurrency cells stay valid. When it lands: gates on Windows at the round-3 head, the `write_replace_process` stage split, the CVs, seams control (exercises `remove_tree`), then the nine cells above and conc at harness `eb65fd1079a6` (recording the window, the overrun and the first reads), and cleanup of the host. The first attempt at `4d5af278a283` ran 12 cells in the on matrix and stopped in the off matrix on the writers' opening (round 2, point B); it is discarded.
