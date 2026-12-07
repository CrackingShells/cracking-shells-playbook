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
