# bench_sessions: report

Branch `task/rdm-read-path-bench_sessions`, built on `feat/rdm-read-path` at 3c59d4a. The design note
is `00-design.md` in this directory. Host of every measurement below: the Mac (Darwin 25.6, APFS), release
build with `--features profile`, other agents running (load 4 to 10 at the start of the runs; load is a
recorded covariate, there is no gate).

## Mutants

Each guard was seen red against a plausible mutant, applied as an uncommitted edit on the tree of
`e69f186` (M10: on its parent) and reverted. The runner is a loop over `perl` edits and
`cargo test ... --features profile`; every row below failed with the named test.

| # | Mutant | Guard seen red | Commit |
|:--|:--|:--|:--|
| M1 | inner shuffle of a session's cells removed (table order) | `cells::session_order_is_randomized` | e69f186 |
| M2 | restore skips copying the master's bytes back | `cells::restore_returns_the_master` | e69f186 |
| M3 | `warm_read_after_change` registered pure (no restore) | `matrix`/`cells` unit `a_registered_cell_is_pure_unless_it_changes_the_copy` | e69f186 |
| M4 | preflight accepts a young mtime (age window times 0) | `cells::preflight_refuses_a_young_mtime` | e69f186 |
| M5 | projection ignores the working-copy time | `matrix::tests::projection_adds_copy_and_checkpoint_time` | e69f186 |
| M6 | `session_pos` written as the row's index | `cells::session_pos_is_written` | e69f186 |
| M7 | lab-host `cluster_id` set to the dispatch, not the run | `cells::lab_host_cluster_id_equals_run_id` | e69f186 |
| M8 | `pack` with `ustar` instead of `pax` (nanoseconds lost) | `cells::pack_unpack_keeps_nanosecond_mtimes` | e69f186 |
| M9 | builder scan fed an empty process list | `cells::matrix_refuses_while_our_builders_run` | e69f186 |
| M10 | session child refuses a lone planted-stat cell again | `cells::the_planted_stat_control_and_the_cold_open_each_run_in_a_session_of_their_own` | 6e82d0b |

M10 is the defect the first rehearsal found: `control_planted_stat` shared the `Solo` group with
`cold_open`, so a session held both and its child refused the control (3 failed rows in 64). It has a
group of its own (`Planted`) now; the second rehearsal has 0 failures.

## Rehearsal

| Step | Result |
|:--|:--|
| generate 1.6k aged master (1600 nodes, history 10) | 20 800 files, 21.5 s wall, `master_hash` f00ab432598d6095 |
| `pack` | 14.1 s wall, 3.7 MB, `files=20800`, SHA-256 in `.manifest` |
| `unpack` into a second home | 12.7 s wall; SHA-256 verified, file count checked, master re-hashed, preflight passed, working copy by `clonefile` in 1.26 s |
| `hash_tree` on the first unpack | 497.7 ms for 20 800 files = 23.93 us a file (4.98 s at 208 000 files) |
| walk of the master | 2.6 to 3.3 us a file (0.54 to 0.69 s a checkpoint walk at 208 000 files) |
| matrix, `mac`, 1600x10, `--runs 2` | 64 jobs, 14 sessions, 0 failures, 2 checkpoints in 0.11 s, 148 s wall |
| `check_coverage.py --host mac --runs 2` on the 32 profile-on cells of that size | 0 problems |
| `study_contract.py check` on the rows | runs and stages pass; the only problem is that `throughput.csv` is empty (this size has no window cell) |
| `seams.py --data` | fails by shape of the input, not by a defect: one size, no window cell, no build-off path at two sizes (`check_inputs`, `check_data`, `check_analysis_runs`); the six checks that read code pass |

The 1.6k-only subset could not satisfy `seams.py --data` (one size, no window cell, no build-off path at
two sizes). A second rehearsal widens it to the smallest input that can, on the same Mac:

| Step | Result |
|:--|:--|
| masters | 160x10 (2 080 files) and 1600x10 (20 800 files), same home; `clonefile` working copies in 0.1 s and 1.2 s |
| binaries | release without and with `--features profile`, one target dir |
| profile-on matrix | 160x10, 19 cells of the Mac grid (18 profile-on rows plus `ceiling_decode_value`, which `check_today` needs in the grid), `--runs 2`: 38 jobs, 10 sessions, 0 failures, 2 checkpoints in 0.01 s |
| profile-off matrix | `single_node_read`, `warm_read_nochange`, `write_replace_process` at 160 and 1600, plus one window cell `conc_threads_t1_w0` at 160 (a row added to the grid by hand: the Mac grid has window cells only at 16k), `--runs 2 --window-s 2`: 14 jobs, 10 sessions, 0 failures |
| `seams.py --data --data-off` on the rows (it runs `study_contract.py check` and `check_coverage.py` on the merged directory) | 10 of 10 checks PASS, `seams: 0 failure(s)` |

The first try of the on-matrix without `ceiling_decode_value` failed `check_today` only (the grid must
hold the cell `TODAY` maps `ceiling_decode_value_mimalloc` to): the shape of the input, not a defect.

`--ignore-builders` was passed (other agents' builds ran on the host); the refusal itself is tested.

## Projection against actual

Printed before the run: 54 s. Actual wall clock: 148 s (2 m 28 s), ratio 2.70, so outside 2x. The
printed breakdown against the measured time of each family:

| Family | Projected | Actual |
|:--|--:|--:|
| ceiling | 1.9 s | 7.1 s |
| control | 13.6 s | 7.4 s |
| read | 11.2 s | 13.9 s |
| write | 27.0 s | 116.3 s |

The gap is in the writes (4.3x) and the ceilings (3.7x), which the 2026-12-07 pilot table priced from
single-cell runs. Three cells have no row in the table. This is a finding for `cost_model`: price a write
cell per fsync tier with the restore it now takes, and add the missing cells. First run: 3.3 us a file walk
and a 3-failure run, projected 54 s, actual 2 m (ratio 2.77); same shape.

Second rehearsal, beside it:

| Matrix | Projected | Actual wall | Ratio |
|:--|--:|--:|--:|
| profile-on, 160x10, 38 jobs | 5 s | 70.0 s | 13.4 |
| profile-off, 160 and 1600, 14 jobs | 8 s | 30.5 s | 3.64 |

The profile-on miss is all in the writes (4.0 s projected, 68.3 s actual, 12 write cells x 2 runs):
the table prices a write at its own time at this size, and a write cell waits out the 2 s racy window
before it is measured. A fixed cost per write run is missing from the table, which matters most at the
small sizes. For `cost_model`.

After the verifier's fixes (below), the same runs: the write cell no longer waits out the racy window, and
the projection lies within 2x everywhere.

| Matrix | Projected | Actual wall | Ratio |
|:--|--:|--:|--:|
| 1.6k, profile-on, 1600x10, 64 jobs (first rehearsal again) | 54 s | 78 s (matrix) / 82 s (process) | 1.45 |
| profile-on, 160x10, 38 jobs | 5 s | 6 s | 1.21 |
| profile-off, 160 and 1600, 14 jobs | 8 s | 15 s | 1.85 |

Writes at 1600x10: 27.0 s projected, 116.3 s before and 45.3 s after. `seams.py --data` passes again on the
rows of the second rehearsal (10 of 10).

## Reuse

- The process scan of `seams_gate_free` moved to `src/builders.rs` (`scan`, `parse_windows`,
  `refuse_if_builders`), included by `matrix.rs` and `tests/seams.rs` rather than rewritten.
- `budget.py --emit-grid` writes `cells_expected.csv`; the grid is a fixed point under regeneration.
- `generate_master_in` and its sidecar check re-hash a shipped master.
- `CountingFs` carries the journal; the harness's own writes register through `touch`.
- SplitMix64 and the Fisher-Yates shuffle of the study's seed code order sessions and the cells inside them.
- `COST_TABLE` is the pilot's `cost_table.csv` by `include_str!`.

## Findings

1. `tests/ceilings_wide.rs` (line ~223) expects `unsupported:` for the mimalloc cell on a plain binary; the
   leaf says the reason is `allocator`. It also fails whenever another agent's builder runs, as it does not
   pass `--ignore-builders`. I may not edit that file; it is the one red test of `cargo test -p rdm-bench`
   and of `cargo test --workspace`.
2. The projection missed the 1.6k rehearsal by 2.70x (above). For `cost_model`.
3. At most 25 restores are unverified if a matrix is killed between checkpoints (`CHECKPOINT_EVERY`).
4. The reader pool opens lazily, at the first process window, not before the matrix starts.
5. `hash_tree` re-verification costs 23.9 us a file on each unpack: 5.0 s at 16k x 10 (measured at 20 800
   files, scaled; not measured at 208 000).
6. The Windows load reading costs about 1 s a run (not measured here; from the design note's probe).
7. Load recorded as a covariate includes the matrix's own residual load (the reader pool and the restore).
8. `tests/seams.rs` runs only with `--features profile`.
9. A directory named after a coloured `ls` listing and holding a copy of the 1.6k master was found at the
   repository root and committed by a `git add -A`; it was removed and the commit rewritten before hand-back.
   Likely cause (coordinator): on this machine `ls` writes ANSI colour codes even into a pipe (an alias), so
   a path built from `$(ls ...)` carried a coloured name and was read as relative. I could not reproduce it
   from `pack` with a bad name. Scripts use `/bin/ls` or a glob; a checkout of this branch holds none of it
   (`hygiene.py bench_sessions` passes).

Extrapolations to 16k x 10 (208 000 files), none measured there: `pack` about 140 s, `unpack` about 127 s,
`clonefile` working copy about 13 s, one checkpoint walk about 0.6 s.

## Verifier findings

The verifier's PASS WITH FINDINGS against b7632f15. Mutants were applied as uncommitted edits on af9ee70b
(the row-order guard on 5d76a580) and reverted; every guard was seen red. Commits are on the branch.

| # | Finding | Fix commit | Guard seen red (mutant) |
|:--|:--|:--|:--|
| 1 | `unpack` and `pack` verified a master generated here, not the extracted directory | 9340ade7 | `a_master_of_another_generator_is_checked_from_its_own_bytes`: a foreign `-g<sha>` archive with one corrupted file is refused with "hashes to"; the good one unpacks under its own name, no master generated, the matrix uses it (N1 hash comparisons off; N2 shipped master ignored). `the_hash_of_a_directory_is_the_generators_own` ties `hash_directory` to the generator's hash (N17 separator dropped) |
| 2 | no equivalence test of the shared handle after a restore; the pure-cells test compared names | 77cf0fbf | `a_shared_handle_reads_the_master_after_a_restore`: the calls of `tree_rev` and `single_node_read` after four writers equal those before and those of a fresh open (N3 restore leaves what the run created); `pure_cells_leave_the_copy_alone` compares record bytes |
| 3a | a write cell's prepare slept 2 s | 77cf0fbf | `a_write_cell_does_not_wait_out_the_racy_window` (N4 no backdating) |
| 3b | prepare made 12 delete batches up front | 77cf0fbf | `a_delete_cell_makes_the_subtrees_the_run_needs_and_no_more` (N5 extend makes nothing) |
| 4 | `--ignore-builders` allowed with `--origin real` | 95a412bf | `a_real_run_cannot_ignore_the_builders` (N6) |
| 5 | E/A shares by cells; a mostly unpriced grid never refused | 95a412bf | `the_shares_are_of_the_seconds_not_of_the_cells` (N7); `a_real_run_of_a_mostly_unpriced_grid_is_refused_unless_accepted` (N8) |
| 6 | a filtered rerun drew another inner order | af9ee70b | `a_filtered_grid_keeps_the_relative_order_of_its_cells_and_sessions` (N9 draw depends on the list length); `session_order_is_randomized` (N16) |
| 7 | a kill or a failed preflight left a master that looks shipped; not read-only | 9340ade7 | `a_young_shipped_master_is_refused_and_leaves_nothing`, run twice (N11 preflight off); the staging directory is removed (N10); read-only (N12) |
| 8 | `budget.py --emit-grid` drops the CI rows | af9ee70b | `the_grid_has_its_cells_per_host_and_build` now names the hazard (N13 ubuntu rows removed) |
| n1 | restore dropped a journaled path outside the copy | af9ee70b | `a_journaled_path_outside_the_copy_is_an_error` (N14) |
| n2 | journal files never deleted | af9ee70b | `restore_returns_the_master` asserts none is left (N15) |
| n3 | two copy walks | 9340ade7 | one: `copy_preserving_mtimes` uses `plan_copy` and `copy_file`; `copy_tree` is gone |
| n4 (found by 6) | a skipped or refused cell's row was written before the rows of the cells that ran, out of `order_index` | 5d76a580 | `every_run_is_a_row_and_every_kept_row_held_its_signature`, which failed on the new order; red again with the early write put back |

### Write-cell cost (3), on the 1.6k master

One session of the 12 write cells (6 kinds, two tiers) on a clonefile copy of the 1600x10 master, release build,
no profile, same host, the machine busy:

| | Before | After |
|:--|--:|--:|
| 12 write runs | 56.8 s | 21.5 s |
| one write run | 4.73 s | 1.79 s |
| saving | | 2.94 s a write run |

The medians of the iterations are unchanged (create 79.9 and 75.5 ms, replace 76.0 and 73.5, batch 106.4 and
104.6) and `signature_ok` is 1 on all 12. (a) Backdating the files prepare wrote (journaled, 10 s into the
past) then settling without waiting: the cache re-reads each file once for its new mtime and none after. If a
file still reads again the window is waited out as before. It accounts for the whole saving: with (a) alone,
and the 12 batches still up front, the 12 runs took 21.4 s. (b) saves nothing on this master: k is 10 and
the delete cells need 12 subtrees either way; it saves where k is smaller (the 16k x 10 cells, whose first
iteration is over 0.1 s).

### The 185 reads of the delete cells (found by the coordinator, explained and fixed)

On a 160x10 master, one `write_delete_subtree_10_process`, adaptive (warm-up 2, k 10), with a temporary per-call
read log (not committed) at 9340ade7 and at 797193a8: the timed iterations read the same `.rdm/.gitignore`
(10), `.rdm/intent` (10) and node files (110) in both, and differ in `_amendments`: 65 reads before, 55 after,
195 and 185 in all. Each iteration `i` re-reads `i` amendment files before and `i - 1` after: the amendment
of each delete already made, which the next iterations find inside the cache's 2 s racily-clean window and
read again. The one that went away is the first iteration's. Cause: `extend` aged every journaled file, and
the journal then held the delete the first iteration had just written, so its mtime was stamped 10 s into the
past and the engine no longer saw it as racy. That hid a read a real agent's second and later deletes make,
so the new count was wrong, and the 195 was the faithful one.

Fix (the commit after 797193a8): `extend` ages only what it writes itself (from a mark of the journal taken
before it), and takes the new mtimes into the cache with two untimed reads instead of settling to a read-free
read, which the first iteration's racy file would never allow. The same run reads 195 calls and 972 135 bytes
again (972 151 before; the 16 bytes are the ids), `signature_ok` 1. Guard seen red:
`a_delete_cell_makes_the_subtrees_the_run_needs_and_no_more` now runs the first iteration and asserts its
write keeps its mtime; with the mark taken as 0 it fails.

### Notes

- Wiring of finding 5: `refuse_above` takes `real` and is tested directly; the matrix passes
  `origin == "real"` to it, which no integration test can reach, because a real run cannot ignore the builders
  and the test helper always does.
- `budget.py --emit-grid` writes the three lab hosts only. Regenerating `cells_expected.csv` from it drops the
  ubuntu, macos and windows rows (role `ci`, runs 10). For `cost_model`: write them, or the guard above is
  the only thing that says so.
- Gates after the fixes: `cargo test -p rdm-bench --locked` with and without `--features profile`, clippy
  both ways, `hygiene.py bench_sessions`, `test_budget.py`, engine and workspace tests, `check_default_build.py`
  pass, except `tests/ceilings_wide.rs:223` (finding 1 above; not touched).

## CI on Linux and Windows

CI run 47891356862, after the merge: four defects, none of them in what the matrix measures. The Mac passed
everything. Fixed on `task/rdm-read-path-bench_sessions-ci` (49e0f17c, 1b717baa).

| # | Failure | Cause | Fix | Checked |
|:--|:--|:--|:--|:--|
| 1 | Linux, `matrix_refuses_while_our_builders_run`: the matrix exits 0 | Not the scan. The runner image is `ubuntu-26.04`, whose `sleep` is the uutils multicall binary. The test plants a builder by copying `/bin/sleep` to `rustc`, and a multicall binary run as `rustc` exits at once: no plant, nothing for the scan to see. dlb2 (Ubuntu 24.04, GNU coreutils) passed 4 times in 4, also pinned to 4 CPUs | the plant runs as `bash -c 'exec -a sleep <copy>'`: argv[0] is `sleep`, the process keeps the file's name `rustc`, which is what `ps comm` shows. The test now asserts the plant is alive (`kill -0`) before it starts the matrix. `builders.rs` is unchanged | dlb2: a fake multicall binary dies under the old plant and lives under the new one, and the test passes. Mac: with the plant made to exit, the new assertion is red. The real uutils case is not reproduced here: it needs the CI image |
| 2 | Windows, `a_master_of_another_generator...` and `pack_unpack_keeps_nanosecond_mtimes`: "stamps a file: Access is denied" | the test's `make_writable` was a no-op on Windows ("`remove_dir_all` removes read-only files"), so a read-only master could not be opened for writing to stamp it | it clears the read-only attribute. `a_master_of_another...` also called `shasum`, which Windows lacks: it tries `shasum`, `sha256sum`, then `certutil` | bic-msi: both tests pass |
| 3 | Windows, `restore_returns_the_master`: "one nanosecond of mtime is seen" | NTFS keeps 100 ns ticks: a 1 ns change is not stored | the test plants the smallest step the platform stores (`SMALLEST_MTIME_STEP`: 100 ns on Windows, 1 ns elsewhere), with the reason in a comment. The restore compares `mtime_ns` for equality on whatever the file system returns, so a 100 ns change is seen | bic-msi: passes |
| 4 | Windows, three tests: "a kept row with no load_avg_1m, the load of macos" | the tests passed `--host macos` on Windows, where the matrix records the CPU share. `check_coverage.py` is right: the load column is a property of the host. The tests were wrong | the tests that hold a matrix to the study's rules (`small_matrix_is_complete_and_conforms`, the `baseline` helper behind the two coverage tests) name the host they run on (`this_host`: macos, ubuntu or windows), and on Windows run the two passes, `runner_temp` and `workspace`, and merge them (`matrix_here`) | bic-msi: a real two-pass matrix of `windows` (4 jobs a pass, 0 failures) copied to the Mac passes `check_coverage.py --host windows --runs 2`, 0 problems. The tests themselves could not run on bic-msi: it has neither uv nor Python |

The other tests that name `macos` do so as a grid label and check no host rule (not the load, not the passes);
they were left as they are.

### Production paths on Windows (defect 2)

Nothing in the production paths sets times on, or opens for writing, a file that carries the read-only
attribute: the working copy and everything the harness stamps (`copy_file`, `arm_change`, the backdating) are
new files with default permissions; a master is only read. One real risk was found and covered: `unpack`
renames the extracted directory into place, and on Windows that rename is refused while the virus scanner or
the indexer holds one of the new files. `unpack` now retries a refused rename for ten seconds (Windows only).
Run on bic-msi (debug build), a 1.6k master unpacked without a refusal (pack 5.4 s, unpack 140.7 s with its
hash and its 13.9 s working copy); that run never met the case, so the retry itself is untested.

### Where it ran

| Host | What |
|:--|:--|
| Mac | `cargo test -p rdm-bench --locked` with and without `--features profile`, clippy `-D warnings` both ways, `hygiene.py bench_sessions`: all pass |
| dlb2 (Linux, ssh) | `matrix_refuses_while_our_builders_run` before and after, the whole `tests/cells.rs` 3 times pinned to 4 CPUs. `a_real_run_cannot_ignore_the_builders` fails there only because the copy of the tree has no git history, so no harness sha |
| bic-msi (Windows, ssh) | `a_master_of_another_generator...`, `pack_unpack_keeps_nanosecond_mtimes`, `restore_returns_the_master`, `a_young_shipped_master...`; a 1.6k pack and unpack; a two-pass `windows` matrix |

Not in my globs and not touched: `tests/ceilings_wide.rs`, `budget.py`.
