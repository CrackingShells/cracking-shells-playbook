# windows_profile: why Windows is 4 to 5 times slower, and what removes it

Branch `task/rdm-write-path-windows_profile`, from `feat/rdm-write-path` at `0be878a3`. Code head `57b4f877` plus the round-2 fix of the same function (below). Measured on bic-msi (i7-12700H, Windows 11, NTFS), whose dataset is `baseline_v2/bicmsi` at harness `678b4afc5a25`, against dlb2 (Linux) and the Mac, whose figures are from `baseline/dlb2` and `baseline/mac` at harness `e6b4f0659015` (not from the v2 baseline): the comparison crosses harness versions, and the difference between the two harnesses is in failure paths and debug-only code, not in the write path (not re-measured). The engine is unchanged by this leaf. The harness source is not: the window fault of `concurrency.rs` changed (`57b4f877`, and again in round 2). Both changes are `#[cfg(debug_assertions)]`, the release build is identical, but the source differs, so the CI pin `BENCH_HARNESS_SHA` refuses a dispatch at this tip until the coordinator moves it at merge (`.github/` is not edited here).

## What it means for the next steps

1. **Windows is slow for two separate reasons, and only one is a file-system reason.** A 16000 x 10 write takes 665.0, 904.6 and 922.6 ms (the median of each run's writes) on bic-msi against 161.5, 184.5 and 199.8 ms on dlb2 and 230.1, 224.7 and 233.4 ms on the Mac (both from `baseline/{dlb2,mac}` at `e6b4f0659015`): 4.9 times dlb2, median to median. In the median Windows run (`on-00005-00`) 657 of 905 ms (73 %) is in-memory work (`run.apply`, `run.clone`, the revision walks, `run.plan`), 4.7 times dlb2's 140 ms in its median run, which does not touch the disk, and 230 ms (25 %) is file-bound stages, 5.2 times dlb2's 44 ms; `store.run`'s own time is 18 ms (2 %). The split moves from run to run: in-memory 79, 73 and 79 % and file-bound 20, 25 and 20 % in the three runs. Cutting in-memory work on Linux (phase A's `engine_write` and `derived_views`) cuts it about four to five times as much on Windows.
2. **The file-system cost has one cause that an engine layout change would remove: directory size.** On NTFS here every file operation costs 5 to 10 times more in a directory of 2000 entries or more than in one of 1000 or fewer. dlb2 shows no such step. The master keeps 160 000 files in `_amendments`, 32 000 in `_comments` and 16 000 in `nodes`, all flat. Cold open of the 16000 x 10 master takes 202 to 222 s on bic-msi against 3.2 s on dlb2, and its per-file cost (0.65 ms per read, 0.25 ms per stat) is the large-directory cost, not Windows's baseline. A fan-out to at most 1000 entries per directory is the one change that goes to the root. It changes the stored layout, so it is a Windows amendment for Eliott to approve, not a leaf's decision.
3. **Windows hosted CI cannot be cut much by file work alone.** Under `budget.py`'s model the Windows job is 3 h 59 (matrix 2 h 08, generation 1 h 51). With file operations as cheap as dlb2's the model gives 2 h 16: the generation falls to 17 min and the matrix to 1 h 58. The matrix is bound by 35 s windows and by `conc_procs_p30_w4` at 16000, whose window ran 261 to 289 s past its deadline in all six runs (the writers hold the lock for seconds). That last cost is an engine cost, and it is the one `derived_views` removes.
4. **The Windows test job is over its limit for the same reason, and four tests account for most of it.** See the duration table and the proposals below. None of them needs a Windows-specific mechanism: they build masters of 20 800 files in directories past the knee.
5. **A Windows test I wrote in round 5 was timing-dependent and is fixed** (`57b4f877`, 10 step runs of the test on bic-msi all exited 0; red on the old code on the Mac only, not on Windows). The verifier found the fault still skipped when the first write is refused for the lock; round 2 fixes that (below).

## Per-stage write, 16000 x 10, one process, profile on (`write_replace_process`)

Exclusive ms per write, every value from one run per host, the median run of that host's three: bic-msi `on-00005-00` (`baseline_v2/bicmsi`, harness `678b4afc5a25`; 3 profiled writes, mean 905.1 ms, recorded median 904.6 ms) and dlb2 `on-00003-06` (`baseline/dlb2`, harness `e6b4f0659015`; 5 profiled writes, mean 184.8 ms, recorded median 184.5 ms). A run's exclusive stages sum to its `store.run`, so the rows below sum to the write; the share is of that sum. (An earlier draft took the median of each stage over the three runs, which mixed runs and summed to 774 of 905 ms.)

| Stage | dlb2 ms | dlb2 share | bic-msi ms | bic-msi share | Windows / dlb2 |
|:--|--:|--:|--:|--:|--:|
| `run.apply` | 75.7 | 41.0 % | 322.0 | 35.6 % | 4.3 |
| `run.clone` | 33.3 | 18.0 % | 169.9 | 18.8 % | 5.1 |
| `run.write_through` | 42.2 | 22.8 % | 139.0 | 15.4 % | 3.3 |
| `snapshot.tree_rev` | 8.4 | 4.5 % | 67.9 | 7.5 % | 8.1 |
| `rev.tree_rev` (2 per write) | 7.2 | 3.9 % | 63.9 | 7.1 % | 8.9 |
| `run.plan` | 15.0 | 8.1 % | 33.2 | 3.7 % | 2.2 |
| `run.publish_snapshot` | 1.8 | 1.0 % | 31.2 | 3.4 % | 17.5 |
| `apply_plan.publish` | 0.15 | 0.1 % | 21.1 | 2.3 % | 142.7 |
| `store.run` (its own time) | 0.86 | 0.5 % | 18.0 | 2.0 % | 20.8 |
| `lock.acquire` | 0.055 | 0.0 % | 17.0 | 1.9 % | 309.3 |
| `apply_plan.intent` (2 per write) | 0.14 | 0.1 % | 12.4 | 1.4 % | 88.2 |
| `load_file.*` (3 per write) | 0.015 | 0.0 % | 7.7 | 0.9 % | 519.2 |
| `snapshot.find_files` | 0.043 | 0.0 % | 1.3 | 0.1 % | 30.2 |
| nine small stages (`run.refresh`, `run.read_touched`, `cached.replace`, `run.encode`, `snapshot.diagnostics_edit`, `run.apply_plan`, `run.tree_rev`, `run.check_whole`, `snapshot.splice_nodes`) | 0.053 | 0.0 % | 0.57 | 0.1 % | 10.7 |
| the sum of the rows (the run's `store.run` inclusive: 184.8 and 905.1) | 184.8 | 100 % | 905.2 | 100 % | 4.9 |

Grouped (same runs): the in-memory stages (`run.apply`, `run.clone`, the two revision walks, `run.plan`) are 656.8 ms of Windows's write (72.6 %) against 139.6 ms of dlb2's (75.5 %), 4.7 times; the file-bound stages (`run.write_through`, `apply_plan.publish`, `apply_plan.intent`, `lock.acquire`, `run.publish_snapshot`, `load_file.*`, `snapshot.find_files`) are 229.7 ms (25.4 %) against 44.4 ms (24.0 %), 5.2 times; `store.run`'s own time is 18.0 ms against 0.9 ms; the small stages are the remaining 0.6 ms. Across the three Windows runs the in-memory stages are 522, 657 and 745 ms and the file-bound stages 133, 230 and 194 ms. The counted file calls of one write in the median run (the `Fs` seam, 26 calls without the 10 flushes) cost 46.5 ms on Windows (write_new 3 calls 15.3 ms, rename 2 calls 7.4 ms, read 5 calls 7.0 ms, stat 5 calls 5.2 ms, list_dir 2 calls 3.5 ms, create_dir_all 6 calls 3.0 ms, remove_file 2 calls 2.7 ms, hard_link 1 call 2.2 ms; the 3 `sync_file` and 7 `sync_dir` are 0.001 ms) against 0.28 ms on dlb2 (25 calls). The file-bound stages hold about 183 ms more than the counted calls. That part is not separated here: it is work of those stages outside the counted calls, such as the lock file and the intent files, and also encoding and allocation, since `mimalloc` cuts `run.write_through` 2.4 times (below). So "file-bound" names the stages, not a pure file cost.

The three runs of bic-msi differ by 40 % (665 to 923 ms). A Windows number is a range here, and a gain under that range cannot be read from one run.

## Causes tested one at a time (no host setting was changed)

| Cause | Test | Answer |
|:--|:--|:--|
| Allocator (Windows system heap) | Same cell, same host, `--features profile,mimalloc`, 3 runs of the system allocator and 2 of mimalloc, alternating | The write falls from 635 to 649 ms (median 643) to 474 to 479 ms (median 477), 26 % less. By stage: `run.clone` 124 to 59 ms (2.1 times), `run.write_through` 69 to 28 ms (2.4 times), `rev.tree_rev` 24.3 to 10.7 ms (2.3 times); `run.apply` 298 to 267 ms (0.89), `run.plan` 0.88, `lock.acquire` and `run.publish_snapshot` unchanged. Cold open is not changed (system 202 and 216 s, mimalloc 197 and 222 s). |
| CPU | Not changeable without a host setting. The host reports the Balanced power plan on AC; the same `run.apply` is 76 ms on dlb2 and 45 ms on the Mac. | `run.apply` stays 3.5 times dlb2's with mimalloc: that remainder is CPU and memory speed of this machine. |
| Per-file create, open, rename | A timing loop (Python, 300 files of 10 KB in a fresh directory), same loop on dlb2 | Median us per operation, Windows / dlb2: create 822 / 23, create then fsync 4075 / 379, read 101 / 8.4, stat 22 / 2.0, rename over an existing file 440 / 24, hard link 203 / 8.7, remove 195 / 4.8, `create_dir_all` 2 deep 264 / 71. Two directories of the same host gave the same numbers (822 and 811 us create). |
| Directory size | Same loop with 500, 1000, 2000, 4000, 8000 and 16000 files already in the directory (Windows), and 300, 2000, 16000 (dlb2) | Windows: create 829 us at 500 and at 1000 entries, 6342 us at 2000, 6010 at 4000, 5819 at 8000, 5843 at 16000; stat 24 us at 1000, 162, 205 and 209 us at 2000, 4000 and 8000, and 114 us at 16000 (`probe/dirsize_knee_and_master_directories_bicmsi.txt`; the separate 16000-entry run of `probe/fs_dirsize_bicmsi.log` gave 227 us). In that run: create 5587 us, read 838 us, write-then-replace 8108 us against 1242 us at 300. So the step is 5 to 10 times per operation (stat at 16000 is 4.7 times in one run and 9.6 times in the other). dlb2, re-measured in round 2 (`probe/fs_dirsize_dlb2.log`, same operations on 10 KB files, 200 operations, median): create 25.0, 21.6 and 21.4 us, stat 2.6, 2.2 and 2.1 us at 300, 2000 and 16000 entries: no step. The step is between 1000 and 2000 entries on Windows. |
| Listing | 16000 entries | Names only: 67 ms Windows, 4.5 ms dlb2 (15 times). Names with the metadata the listing already returns (`scandir` and `stat`): 94 ms, 26 ms (3.6 times). A listing followed by one stat by path per entry: 3227 ms, 31 ms (100 times). |
| Flush and fsync | `create_fsync` above; the engine's own `sync_file` and `sync_dir` | The default tier makes the engine's flush calls near free on both hosts (3 `sync_file` and 7 `sync_dir` per write, 0.001 ms). An fsync of a new file costs 4 ms on Windows, 0.4 ms on dlb2; the write path does not use it at the default tier. |
| Defender | Read only | Real-time protection is off (`AntivirusEnabled`, `RealTimeProtectionEnabled`, `OnAccessProtectionEnabled` all false) and the exclusion lists (path, process, extension) are empty. A run under an excluded path and one not excluded cannot be compared: there is no excluded path. CrowdStrike Falcon (`CSFalconService`, five `CSFalconContainer`) runs and was left as found; its share of the 5 to 10 times cost cannot be separated from NTFS's own without a host setting I did not change. |

Cold open (`cold_open`, 16000 x 10, 208 000 files, a fresh handle on the master): 202.0, 196.5, 216.1 and 221.8 s on bic-msi (two builds, two repetitions), 3.17 and 3.16 s on dlb2. The counts of one run: 1 040 000 reads at 654 us and 1 040 000 stats at 247 us (five opens of 208 000 files). `warm_read_nochange` is 0.55 to 0.60 us on bic-msi (a read of memory); it does not depend on the file system.

Master generation (`generate`, 1600 x 10, 20 800 files): 366 s on bic-msi, 5.9 s on dlb2 (62 times); removing the result 35.0 s against 0.19 s. The 16000 x 10 run copy of `cell` (copy method `set_modified`, 208 000 files) took 1262 s on bic-msi, 6.07 ms per file. (The 16000 x 10 generation itself was not repeated: the masters exist, and one run is about 80 minutes.)

## Which stage, by how much, and what removes it

Prices are ms per write at 16000 x 10 on this host and are model values (stage ratios applied to measured stages), not measurements of a changed engine; none of these changes was implemented.

| # | Cost on Windows | Engine change that removes it | Price per write | Where it lands |
|:--|:--|:--|:--|:--|
| 1 | In-memory work, 657 ms (`apply` 322, `clone` 170, the two revision walks 132, `plan` 33): 4.7 times dlb2 | Do less of it per write: an incremental `apply` and `clone` (no full clone of the campaign per write), revisions maintained rather than walked | each ms removed on Linux removes about 4.7 on Windows in this run; `run.clone` alone is 170 ms (19 %) | phase A, `engine_write` and `derived_views` |
| 2 | Allocator, 26 % of the write (measured 643 to 477 ms in the probe) | A global allocator that is not the Windows heap for the CLI and any long-lived host process (`mimalloc` is already a feature of this crate, used by the ceiling cell) | 166 ms at the probe's 643 ms baseline (an estimate of about 234 ms if the 26 % scales to the 905 ms median run) | an engine or product amendment; the choice of allocator is the product's, not the bench's |
| 3 | Large directories, 5 to 10 times per file operation. File-bound excess over dlb2 185 ms per write (20 %: 229.7 against 44.4 ms); cold open 202 s | Fan out `_amendments`, `_comments` and `nodes` so that no directory holds more than 1000 entries (for example two hex digits of the id: 160 000 files over 256 directories is 625 each) | file-bound excess falls to about 1/6 of itself (an estimate), saving about 154 ms (17 %); cold open from 202 s to about 26 s (208 000 files at 100 us read plus 24 us stat) | Windows amendment; Eliott approves. It changes the stored layout and the generator's master hash |
| 4 | `create_dir_all`, 6 calls per write, 3.0 ms | Skip it when the directory is known to exist (one call per new directory, not per write) | 3.0 ms (0.3 %) | `engine_write` |
| 5 | `list_dir`, 2 calls per write, 3.5 ms; at 16000 entries a listing plus a stat by path costs 3.2 s against 0.09 s with the metadata the listing returns | Take the modification time and size from the directory listing (`scandir`: `FindNextFile` data) instead of one stat by path per entry; avoid listing a large directory on the write path | 3.5 ms per write; 3 s per full listing at 16000 | `derived_views`; the listing ceilings (`ceiling_list_with_meta` against `ceiling_list_stat_nodes`) already measure the two on the lab hosts |
| 6 | `rename`, 2 per write, 7.4 ms, and `hard_link` plus `remove_file`, 4.9 ms | Not a gain to price until the layout is fanned out: they are large-directory costs (440 us at 1000 entries, 3.7 ms in the engine) | included in 3 | with 3 |

Effect on the hosted Windows job under `budget.py`'s model (`--grid write_path_ci`, the model's `FS_FACTOR` of bic-msi scaled; the model's own value is 12.2 times the Mac, from a 45.9 min generation of 1.6k aged that the sharded generator no longer takes):

| bic-msi file-system factor | matrix | generation | job |
|:--|--:|--:|--:|
| 12.2 (the model today) | 2 h 08 | 1 h 51 | 3 h 59 |
| 6.1 (half) | 2 h 02 | 55 min | 2 h 58 |
| 1.92 (dlb2's; what a 6.5 times cut per operation gives) | 1 h 58 | 17 min | 2 h 16 |

Fixes 1 and 2 shorten the matrix (the window of `conc_procs_p30_w4` at 16000 x 10 overran its deadline by 261 to 289 s in all six runs, an engine cost: with 4 writers every accepted write rebuilds `entries.build` under the lock, see `bench_fix`); fix 3 shortens generation and the copies. A 6 h cap is met at every row; the goal of "a sustainable replicate" is met only with 1 and 3 together, and the matrix stays near 2 h until the 4-writer window stops overrunning.

## Windows test durations (bic-msi, debug build; hosted figures from the CI logs of dispatch 50298276535)

bic-msi: the wall time of each step (compile, startup and tests), the only durations recorded, in `probe/test_steps_bicmsi.log`: `rdm-engine` whole step 492 s, `op_cost` with `--features profile` 296 s, `cells` 607 s (at `57b4f877`) and 632 s (at `0be878a3`), `generator.rs` 1608 s, `rdm-bench` unit tests 959 s. Hosted windows-latest: from the CI logs of dispatch 50298276535, attempt 2 unless stated (head `47bf89bc`); `op_cost` is from the earlier dispatch 50278716347.

| Binary | bic-msi (step wall time) | hosted windows-latest (CI log) |
|:--|--:|--:|
| `rdm-engine` whole step, with compile | 492 s | |
| `rdm-engine` `op_cost` | 296 s (with `--features profile`) | cancelled inside it at 45 min (dispatch 50278716347) |
| `rdm-bench` `tests/generator.rs` (37 tests) | 1608 s | 1508 s |
| `rdm-bench` `tests/cells.rs` (48 tests) | 607 s, 632 s | 677 s (attempt 2), 542 s (attempt 1) |
| `rdm-bench` unit tests (63) | 959 s | 273 s |

Not recorded: the per-binary `finished in` lines of the other `rdm-engine` binaries (the nine small ones, `check_nodes`, `store`, `oracles`, `crash_prefix`, `crash_kill`) and the tests' own times for the rows above (an earlier draft quoted 627 and 604 s for `cells`, 284.6 and 282.9 s for `op_cost`); those outputs were read live and not kept, so no figure is given for them. The three `rdm-bench` binaries and `op_cost` add up to about 58 minutes (3470 s) of step wall time here (one after the other) and the three `rdm-bench` binaries are 41 of the 45 minutes on the hosted runner. bic-msi is not a model of hosted time for the unit tests (959 against 273 s): its file operations are slower than a hosted runner's, which is also why it is the host to profile on.

### Why `tests/generator.rs` is 25 minutes

Each of the 37 tests run alone in a fresh process (`--exact`, one thread), seconds:

| Test | s | What it builds |
|:--|--:|:--|
| `sharded_master_opens_cold_with_no_diagnostics` | 1062 | 1600 x 10 twice (once to open cold, once to assert the shard names): 41 600 files |
| `generator::tests::the_master_hash_is_the_same_for_every_worker_count` | 962 | 45 x 10 with 1, 3 and 20 workers (20 shards each repeating the spine) |
| `topology_is_independent_of_sharding` | 736 | 500 x 10 sharded and whole |
| `sharded_master_matches_brute_force_recount` | 545 | 1600 x 10 and a recount of every file |
| `a_mirrored_and_a_plain_campaign_are_the_same_bytes` | 405 | 160 x 10 three ways |
| `every_record_of_a_sharded_master_is_in_the_stores_own_encoding` | 231 | 500 x 10 sharded |
| `brute_force_recount_matches_the_cell` | 225 | 160 x 1, 160 x 10, 1600 x 1 |
| `generated_campaign_opens_cold_with_no_diagnostics` | 129 | 160 x 1 and 160 x 10 |
| `master_hash_is_recomputed_from_the_files` | 122 | 160 x 10 |
| the other 28 tests | 0.1 to 25.6 each | |

The same causes explain them, and they are the large-directory step plus plain file count: the 1600 x 10 master has 16 000 files in `_amendments`, past the 1000 to 2000 entry step, and one generation of it is 366 s (17.6 ms per file) against 5.9 s on dlb2. The five slowest tests all generate such masters or hundreds of spine files. Proposals (tests only, none applied; the owner of `generator` applies them):

1. **The shard tests do not need 1600 x 10.** `generate_with(spec, dest, Some(true))` forces sharding, which the 500 x 10 `SHARD_SPEC` tests already use. `sharded_master_opens_cold_with_no_diagnostics` and `sharded_master_matches_brute_force_recount` should take a forced-shard 160 x 10 (2080 files, every directory at or under 1600 entries) instead of the threshold-driven 1600 x 10, and keep one threshold test that only asserts that 1600 x 10 *chooses* sharding (the spec, not a generation). Estimate, not measured: on bic-msi 1062 and 545 s fall to about 20 s each.
2. **Take `SHARD_SPEC` from 500 x 10 to 160 x 10** for `topology_is_independent_of_sharding` and `every_record_of_a_sharded_master...`: an estimate: 736 and 231 s fall to about 20 to 40 s.
3. **`the_master_hash_is_the_same_for_every_worker_count` runs twice, and its 20-worker leg is the expensive one.** `tests/generator.rs` includes `src/generator.rs` with `#[path]`, so the module's 13 unit tests compile and run in `tests/generator.rs` as well as in the bin: this one test is 962 s here, twice. A shard count of 20 writes the spine of 21 nodes (273 files) 20 times. Change the worker counts to 1, 3 and 7 and keep the unit tests out of the integration binary (the integration test needs only the functions it calls). This one is a reading of the code and the per-test time, not a separate measurement.
4. **Do not raise the 45 minutes.** Items 1 to 3 remove an estimated 3300 s of the 4600 s that the 37 tests take one after the other here (and the duplicate of the 962 s test in the bin run); the engine's `op_cost.rs` (296 s step wall time here, where hosted was cancelled) and the cells test (about 10 min) stay.

A fan-out of the master's directories (cause 3) also shortens every one of these tests without changing them.

## Gates

- Dataset `crates/rdm-bench/study/data/write_path/baseline_v2/bicmsi/` (commit `f7d0d28f`): `check_coverage --host bicmsi` 13 expected cells, 39 rows, 0 problems, 0 warnings; `study_contract.py check` RESULT=OK (runs 39 against 42 variables, stages 714 against 13, throughput 1080 against 4); the analysis loader loads it (39 runs, 714 stage rows); `seams.py --negative-control --host bicmsi` on Windows RESULT pass (once at the `678b4afc5a25` build, in the dataset's logs, and again at the `0be878a3e6c2` build). The dataset is per `harness_sha` `678b4afc5a25` and is not pooled with the `1c0471c3` full run.
- Overrun and first read of the nine cells at `678b4afc5a25` (ms, three runs): the first read after warm-up is 0.3 to 0.5 ms in every cell. `harness.window_overrun`: `conc_procs_p30_w4` 1600 off 7.8, 64.3, 25 722; 1600 on 7.7, 483, 73.7; 16000 off 283 012, 261 046, 283 727; 16000 on 262 811, 289 147, 289 190. The eight `_w1` cells: processes 0.8 to 9.3, threads 76 to 1332. `write_replace_process` has no window.
- Windows tests at `0be878a3` (the step exit codes are in `probe/test_steps_bicmsi.log`; the pass counts that cargo printed were not kept): flake test of round 5, `rdm-engine` (492 s), `cells` (632 s), bin (959 s) and seams each exited 0.
- Windows tests at `57b4f877`: `a_writer_that_fails_mid_window_gives_the_copy_back_and_the_matrix_goes_on` ten step runs, each exit 0, about 155 s each with startup (`fault1` to `fault10` in the same log); `op_cost` with `profile` one step run, exit 0 (296 s) (an earlier draft said 10 of 10: only one run is recorded); `cells` exit 0 (607 s); `generator.rs` exit 0 (1608 s). The counts of tests (48, 37, 63) are those of the files and were not re-read from cargo output.

## The window fault (`57b4f877`, then round 2)

`RDM_BENCH_FAULT_WRITER=<i>:window` failed the writer at its second slot of the clock. On a loaded Windows runner a first write that ran through the window closed it before that slot, the fault never fired, and `conc_procs_p30_w4` came out `excluded=0` (hosted dispatch 50298276535, attempt 1; it passed in attempt 2, so it was intermittent). `57b4f877` moved the fault to the writer's first write and made the test use a one-second window, but it still ran `done?` first: a first write refused for the lock (the 5 s timeout) returned its error before the fault was looked at, so the fault was skipped and the window could still end clean.

Round 2: `writer_fault` now checks the slot first. At slot 0 of the named writer (`<i>:window`) it returns the error "a fault injected into a write" whatever the first write answered (accepted, no call made, refused for the lock, or another error); at every other slot, for another writer or for another fault, the answer passes through unchanged. It does not guarantee that the first write changed the copy. It is `#[cfg(debug_assertions)]`; the release `writer_fault` is the same one-line pass-through as before. The decision is a small function of the variable's value, `fault_at_first_slot`, so a unit test can hold it without the process environment.

Red and green: the unit test `the_window_fault_fires_at_slot_0_whatever_the_first_write_answered` (in `concurrency.rs`) feeds the four answers at slot 0 and the pass-through cases. Run with the previous ordering (`done?` before the slot check) it fails on the refused first write (Mac, debug build); with the new ordering it passes. The red was shown on the Mac only: there is no Windows red log, and no run on bic-msi was made in round 2 (the change is debug-only logic with no host dependence). The end-to-end test (`a_writer_that_fails_mid_window...`, one-second window) is the five-`a_writer` set run on the Mac for this round.

## What this leaf added

- `crates/rdm-bench/study/data/write_path/baseline_v2/bicmsi/` (the Windows dataset, `f7d0d28f`).
- `crates/rdm-bench/src/cells/concurrency.rs` (the window fault, `57b4f877` and round 2, with its unit test), `crates/rdm-bench/tests/cells.rs` (`57b4f877`).
- `__reports__/rdm_write_path/leaves/windows_profile/` (this report and `probe/`: the raw outputs of the probes, including `fs_dirsize_dlb2.log` re-measured in round 2; the probe code is deleted).

## Host cleanup

bic-msi: removed `wp-src`, `wp-target` (3.3 GB), `wp-run`, `wp5-run`, the seams scratch, the run, work and scratch contents of `wp-home`, every `rdm-bench-<sha>-{on,off,mi}.exe` (four harness builds), `wp-fix.bundle`, `wp-r2.bundle`, `wp-src4.tgz`, `wp5-src.tgz` to `wp7-src.tgz`, the grid files, and every `wp*-` script, log, exit and pid file of the earlier runs and of this one. Kept: `wp-home\masters` (ten masters). Left, not mine: `gen16k`, `gen16k_win.ps1`. dlb2: removed the probe's source, target, scripts and logs; `~/wp-home/masters` kept. The Mac: the scratch target directory and the pulled data are removed.
