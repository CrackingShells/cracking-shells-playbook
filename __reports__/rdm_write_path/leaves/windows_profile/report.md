# windows_profile: why Windows is 4 to 5 times slower, and what removes it

Branch `task/rdm-write-path-windows_profile`, from `feat/rdm-write-path` at `0be878a3`. Code head `57b4f877` (one test-harness fix, below). Measured on bic-msi (i7-12700H, Windows 11, NTFS) against dlb2 (Linux) and the Mac; engine and harness unchanged by this leaf.

## What it means for the next steps

1. **Windows is slow for two separate reasons, and only one is a file-system reason.** A 16000 x 10 write takes 665, 905 and 923 ms on bic-msi (median 905) against 162, 185 and 200 ms on dlb2 (median 185) and 225 to 233 ms on the Mac: 4.9 times dlb2. About two thirds of the write (585 of 905 ms) is in-memory work (`run.apply`, `run.clone`, the revision walks), which is 4.2 times slower on this CPU and allocator and does not touch the disk. About a fifth (179 ms) is file work, which is also 4 times slower. Cutting in-memory work on Linux (phase A's `engine_write` and `derived_views`) cuts it four times as much on Windows.
2. **The file-system cost has one cause that an engine layout change would remove: directory size.** On NTFS here every file operation costs 6 to 10 times more in a directory of 2000 entries or more than in one of 1000 or fewer. dlb2 shows no such step. The master keeps 160 000 files in `_amendments`, 32 000 in `_comments` and 16 000 in `nodes`, all flat. Cold open of the 16000 x 10 master takes 202 to 222 s on bic-msi against 3.2 s on dlb2, and its per-file cost (0.65 ms per read, 0.25 ms per stat) is the large-directory cost, not Windows's baseline. A fan-out to at most 1000 entries per directory is the one change that goes to the root. It changes the stored layout, so it is a Windows amendment for Eliott to approve, not a leaf's decision.
3. **Windows hosted CI cannot be cut much by file work alone.** Under `budget.py`'s model the Windows job is 3 h 59 (matrix 2 h 08, generation 1 h 51). With file operations as cheap as dlb2's the model gives 2 h 16: the generation falls to 17 min and the matrix to 1 h 58. The matrix is bound by 35 s windows and by `conc_procs_p30_w4` at 16000, whose window ran 262 to 289 s past its deadline in all six runs (the writers hold the lock for seconds). That last cost is an engine cost, and it is the one `derived_views` removes.
4. **The Windows test job is over its limit for the same reason, and four tests account for most of it.** See the duration table and the proposals below. None of them needs a Windows-specific mechanism: they build masters of 20 800 files in directories past the knee.
5. **A Windows test I wrote in round 5 was timing-dependent and is fixed** (`57b4f877`, 10 of 10 on bic-msi, red on the old code).

## Per-stage write, 16000 x 10, one process, profile on (`write_replace_process`)

Exclusive ms per write (median of 3 runs of the v2 baseline; the share is of the median write of that host).

| Stage | dlb2 ms | dlb2 share | bic-msi ms | bic-msi share | Windows / dlb2 |
|:--|--:|--:|--:|--:|--:|
| `run.apply` | 75.7 | 41.0 % | 322.0 | 35.6 % | 4.3 |
| `run.clone` | 33.3 | 18.0 % | 155.1 | 17.1 % | 4.7 |
| `run.write_through` | 42.2 | 22.9 % | 108.0 | 11.9 % | 2.6 |
| `snapshot.tree_rev` | 8.4 | 4.5 % | 50.3 | 5.6 % | 6.0 |
| `run.plan` | 15.0 | 8.1 % | 33.2 | 3.7 % | 2.2 |
| `rev.tree_rev` (2 per write) | 7.2 | 3.9 % | 24.8 | 2.7 % | 3.4 |
| `apply_plan.publish` | 0.15 | 0.1 % | 21.1 | 2.3 % | 145 |
| `run.publish_snapshot` | 1.8 | 1.0 % | 20.4 | 2.3 % | 11.5 |
| `apply_plan.intent` (2 per write) | 0.14 | 0.1 % | 12.4 | 1.4 % | 90 |
| `lock.acquire` | 0.055 | 0.0 % | 10.8 | 1.2 % | 197 |
| `store.run` (its own time) | 0.86 | 0.5 % | 9.4 | 1.0 % | 11 |
| `load_file.*` (3 per write) | 0.013 | 0.0 % | 4.9 | 0.5 % | 380 |
| the write (median `store.run` inclusive) | 184.5 | 100 % | 904.6 | 100 % | 4.9 |

Grouped: the in-memory stages (`apply`, `clone`, the two revision walks, `plan`) are 585 ms of Windows's write against 140 ms of dlb2's (4.2 times); the file-bound stages (`write_through`, `publish`, `intent`, `lock.acquire`, `publish_snapshot`, `load_file`, `find_files`) are 179 ms against 44 ms (4.1 times, 20 % of the Windows write). The counted file calls of one write (29 calls) cost 42.4 ms on Windows (write_new 3 calls 5.1 ms each, rename 2 calls 3.7 ms, read 5 calls 1.1 ms, stat 5 calls 0.6 ms, list_dir 2 calls 1.5 ms, create_dir_all 6 calls 0.5 ms, remove_file 2 calls 1.3 ms, hard_link 1 call 2.2 ms) against 0.28 ms on dlb2. The file-bound stages hold about 135 ms more than the counted calls: that part is file work that the engine does outside its `Fs` seam (the lock file, the intent files, the snapshot publish).

The three runs of bic-msi differ by 40 % (665 to 923 ms). A Windows number is a range here, and a gain under that range cannot be read from one run.

## Causes tested one at a time (no host setting was changed)

| Cause | Test | Answer |
|:--|:--|:--|
| Allocator (Windows system heap) | Same cell, same host, `--features profile,mimalloc`, 3 runs of the system allocator and 2 of mimalloc, alternating | The write falls from 635 to 649 ms (median 643) to 474 to 479 ms (median 477), 26 % less. By stage: `run.clone` 124 to 59 ms (2.1 times), `run.write_through` 69 to 28 ms (2.4 times), `rev.tree_rev` 24.3 to 10.7 ms (2.3 times); `run.apply` 298 to 267 ms (0.89), `run.plan` 0.88, `lock.acquire` and `run.publish_snapshot` unchanged. Cold open is not changed (system 202 and 216 s, mimalloc 197 and 222 s). |
| CPU | Not changeable without a host setting. The host reports the Balanced power plan on AC; the same `run.apply` is 76 ms on dlb2 and 45 ms on the Mac. | `run.apply` stays 3.5 times dlb2's with mimalloc: that remainder is CPU and memory speed of this machine. |
| Per-file create, open, rename | A timing loop (Python, 300 files of 10 KB in a fresh directory), same loop on dlb2 | Median us per operation, Windows / dlb2: create 822 / 23, create then fsync 4075 / 379, read 101 / 8.4, stat 22 / 2.0, rename over an existing file 440 / 24, hard link 203 / 8.7, remove 195 / 4.8, `create_dir_all` 2 deep 264 / 71. Two directories of the same host gave the same numbers (822 and 811 us create). |
| Directory size | Same loop with 500, 1000, 2000, 4000, 8000 and 16000 files already in the directory (Windows), and 300, 2000, 16000 (dlb2) | Windows: create 829 us at 500 and at 1000 entries, 6342 us at 2000, 6010 at 4000, 5819 at 8000, 5843 at 16000; stat 24 us at 1000, 162 to 209 us from 2000. In the 16000-entry run: create 5587 us, stat 227 us, read 838 us, write-then-replace 8108 us against 1242 us at 300. dlb2: create 21 to 48 us at all three sizes. The step is between 1000 and 2000 entries. |
| Listing | 16000 entries | Names only: 67 ms Windows, 4.5 ms dlb2 (15 times). Names with the metadata the listing already returns (`scandir` and `stat`): 94 ms, 26 ms (3.6 times). A listing followed by one stat by path per entry: 3227 ms, 31 ms (100 times). |
| Flush and fsync | `create_fsync` above; the engine's own `sync_file` and `sync_dir` | The default tier makes the engine's flush calls near free on both hosts (3 `sync_file` and 7 `sync_dir` per write, 0.001 ms). An fsync of a new file costs 4 ms on Windows, 0.4 ms on dlb2; the write path does not use it at the default tier. |
| Defender | Read only | Real-time protection is off (`AntivirusEnabled`, `RealTimeProtectionEnabled`, `OnAccessProtectionEnabled` all false) and the exclusion lists (path, process, extension) are empty. A run under an excluded path and one not excluded cannot be compared: there is no excluded path. CrowdStrike Falcon (`CSFalconService`, five `CSFalconContainer`) runs and was left as found; its share of the 6 to 10 times cost cannot be separated from NTFS's own without a host setting I did not change. |

Cold open (`cold_open`, 16000 x 10, 208 000 files, a fresh handle on the master): 202.0, 196.5, 216.1 and 221.8 s on bic-msi (two builds, two repetitions), 3.17 and 3.16 s on dlb2. The counts of one run: 1 040 000 reads at 654 us and 1 040 000 stats at 247 us (five opens of 208 000 files). `warm_read_nochange` is 0.55 to 0.60 us on bic-msi (a read of memory); it does not depend on the file system.

Master generation (`generate`, 1600 x 10, 20 800 files): 366 s on bic-msi, 5.9 s on dlb2 (62 times); removing the result 35.0 s against 0.19 s. The 16000 x 10 run copy of `cell` (copy method `set_modified`, 208 000 files) took 1262 s on bic-msi, 6.07 ms per file. (The 16000 x 10 generation itself was not repeated: the masters exist, and one run is about 80 minutes.)

## Which stage, by how much, and what removes it

Prices are ms per write at 16000 x 10 on this host and are model values (stage ratios applied to measured stages), not measurements of a changed engine; none of these changes was implemented.

| # | Cost on Windows | Engine change that removes it | Price per write | Where it lands |
|:--|:--|:--|:--|:--|
| 1 | In-memory work, 585 ms (`apply` 322, `clone` 155, the two revision walks 75, `plan` 33): 4.2 times dlb2 | Do less of it per write: an incremental `apply` and `clone` (no full clone of the campaign per write), revisions maintained rather than walked | each ms removed on Linux removes 4.2 on Windows; `run.clone` alone is 155 ms (17 %) | phase A, `engine_write` and `derived_views` |
| 2 | Allocator, 26 % of the write (measured 643 to 477 ms in the probe) | A global allocator that is not the Windows heap for the CLI and any long-lived host process (`mimalloc` is already a feature of this crate, used by the ceiling cell) | 166 ms at the probe's 643 ms baseline (about 235 ms if it scales to the 905 ms median) | an engine or product amendment; the choice of allocator is the product's, not the bench's |
| 3 | Large directories, 6 to 10 times per file operation. File-bound excess over dlb2 135 ms per write (15 %); cold open 202 s | Fan out `_amendments`, `_comments` and `nodes` so that no directory holds more than 1000 entries (for example two hex digits of the id: 160 000 files over 256 directories is 625 each) | file-bound stages fall to about 1/6 of their excess: about 110 ms (12 %); cold open from 202 s to about 26 s (208 000 files at 100 us read plus 24 us stat) | Windows amendment; Eliott approves. It changes the stored layout and the generator's master hash |
| 4 | `create_dir_all`, 6 calls per write, 3.0 ms | Skip it when the directory is known to exist (one call per new directory, not per write) | 3.0 ms (0.3 %) | `engine_write` |
| 5 | `list_dir`, 2 calls per write, 3.1 ms; at 16000 entries a listing plus a stat by path costs 3.2 s against 0.09 s with the metadata the listing returns | Take the modification time and size from the directory listing (`scandir`: `FindNextFile` data) instead of one stat by path per entry; avoid listing a large directory on the write path | 3.1 ms per write; 3 s per full listing at 16000 | `derived_views`; the listing ceilings (`ceiling_list_with_meta` against `ceiling_list_stat_nodes`) already measure the two on the lab hosts |
| 6 | `rename`, 2 per write, 7.4 ms, and `hard_link` plus `remove_file`, 4.9 ms | Not a gain to price until the layout is fanned out: they are large-directory costs (440 us at 1000 entries, 3.7 ms in the engine) | included in 3 | with 3 |

Effect on the hosted Windows job under `budget.py`'s model (`--grid write_path_ci`, the model's `FS_FACTOR` of bic-msi scaled; the model's own value is 12.2 times the Mac, from a 45.9 min generation of 1.6k aged that the sharded generator no longer takes):

| bic-msi file-system factor | matrix | generation | job |
|:--|--:|--:|--:|
| 12.2 (the model today) | 2 h 08 | 1 h 51 | 3 h 59 |
| 6.1 (half) | 2 h 02 | 55 min | 2 h 58 |
| 1.92 (dlb2's; what a 6.5 times cut per operation gives) | 1 h 58 | 17 min | 2 h 16 |

Fixes 1 and 2 shorten the matrix (the window of `conc_procs_p30_w4` at 16000 x 10 overran its deadline by 262 to 289 s in all six runs, an engine cost: with 4 writers every accepted write rebuilds `entries.build` under the lock, see `bench_fix`); fix 3 shortens generation and the copies. A 6 h cap is met at every row; the goal of "a sustainable replicate" is met only with 1 and 3 together, and the matrix stays near 2 h until the 4-writer window stops overrunning.

## Windows test durations (bic-msi, debug build; hosted figures from dispatch 50298276535)

| Binary | bic-msi | hosted windows-latest |
|:--|--:|--:|
| `rdm-engine` lib, `cache`, `codec`, `fs`, `intent`, `lock`, `notify`, `snapshot`, `watch_removals` (nine binaries) | 0.02 to 3.1 s each, 11 s together | |
| `rdm-engine` `check_nodes`, `store`, `oracles` | 22.5, 22.3, 25.8 s | |
| `rdm-engine` `crash_prefix`, `crash_kill` | 93.7, 3.7 s | |
| `rdm-engine` `op_cost` | 284.6 s (no `profile`), 282.9 s (`--features profile`) | cancelled inside it at 45 min |
| `rdm-engine` whole step, with compile | 492 s | |
| `rdm-bench` `tests/generator.rs` (37 tests) | 1603 s | 1508 s |
| `rdm-bench` `tests/cells.rs` (48 tests) | 627 s, 604 s | 677 s, 542 s |
| `rdm-bench` unit tests (63) | 955 s | 273 s |

The three `rdm-bench` binaries and `op_cost` are 58 minutes of test time here (they run one after the other) and the three `rdm-bench` binaries are 41 of the 45 minutes there. bic-msi is not a model of hosted time for the unit tests (955 against 273 s): its file operations are slower than a hosted runner's, which is also why it is the host to profile on.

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

1. **The shard tests do not need 1600 x 10.** `generate_with(spec, dest, Some(true))` forces sharding, which the 500 x 10 `SHARD_SPEC` tests already use. `sharded_master_opens_cold_with_no_diagnostics` and `sharded_master_matches_brute_force_recount` should take a forced-shard 160 x 10 (2080 files, every directory at or under 1600 entries) instead of the threshold-driven 1600 x 10, and keep one threshold test that only asserts that 1600 x 10 *chooses* sharding (the spec, not a generation). Expected, on bic-msi: 1062 and 545 s fall to about 20 s each.
2. **Take `SHARD_SPEC` from 500 x 10 to 160 x 10** for `topology_is_independent_of_sharding` and `every_record_of_a_sharded_master...`: 736 and 231 s fall to about 20 to 40 s.
3. **`the_master_hash_is_the_same_for_every_worker_count` runs twice, and its 20-worker leg is the expensive one.** `tests/generator.rs` includes `src/generator.rs` with `#[path]`, so the module's 13 unit tests compile and run in `tests/generator.rs` as well as in the bin: this one test is 962 s here, twice. A shard count of 20 writes the spine of 21 nodes (273 files) 20 times. Change the worker counts to 1, 3 and 7 and keep the unit tests out of the integration binary (the integration test needs only the functions it calls). This one is a reading of the code and the per-test time, not a separate measurement.
4. **Do not raise the 45 minutes.** Items 1 to 3 remove about 3300 s of the 4600 s that the 37 tests take one after the other here (and the duplicate of the 962 s test in the bin run); the engine's `op_cost.rs` (285 s here, where hosted was cancelled) and the cells test (about 10 min) stay.

A fan-out of the master's directories (cause 3) also shortens every one of these tests without changing them.

## Gates

- Dataset `crates/rdm-bench/study/data/write_path/baseline_v2/bicmsi/` (commit `f7d0d28f`): `check_coverage --host bicmsi` 13 expected cells, 39 rows, 0 problems, 0 warnings; `study_contract.py check` RESULT=OK (runs 39 against 42 variables, stages 714 against 13, throughput 1080 against 4); the analysis loader loads it (39 runs, 714 stage rows); `seams.py --negative-control --host bicmsi` on Windows RESULT pass (once at the `678b4afc5a25` build, in the dataset's logs, and again at the `0be878a3e6c2` build). The dataset is per `harness_sha` `678b4afc5a25` and is not pooled with the `1c0471c3` full run.
- Overrun and first read of the nine cells at `678b4afc5a25` (ms, three runs): the first read after warm-up is 0.3 to 0.5 ms in every cell. `harness.window_overrun`: `conc_procs_p30_w4` 1600 off 7.8, 64.3, 25 722; 1600 on 7.7, 483, 73.7; 16000 off 283 012, 261 046, 283 727; 16000 on 262 811, 289 147, 289 190. The eight `_w1` cells: processes 0.8 to 9.3, threads 76 to 1332. `write_replace_process` has no window.
- Windows tests at `0be878a3` (flake test of round 5 and the three suites): `an_opening_the_lock_refused_counts_its_retries_and_the_time_they_took` passed 5 of 5 alone and in the bin run; `rdm-engine` all passed; `cells` 48 of 48; bin 63 of 63; seams RESULT pass.
- Windows tests at `57b4f877`: `a_writer_that_fails_mid_window_gives_the_copy_back_and_the_matrix_goes_on` 10 of 10; `cells` 48 of 48 (604 s); `generator.rs` 37 of 37 (1603 s); `op_cost` with `profile` 10 of 10 (283 s).

## The window fault (`57b4f877`)

`RDM_BENCH_FAULT_WRITER=<i>:window` failed the writer at its second slot of the clock. On a loaded Windows runner a first write that ran through the window closed it before that slot, the fault never fired, and `conc_procs_p30_w4` came out `excluded=0` (hosted dispatch 50298276535, attempt 1; it passed in attempt 2, so it was intermittent). The fault now fires right after the writer's first write was made, whatever the clock says, and the test uses a one-second window, in which the first write is the only slot. Red under the old fault (`excluded` 0 where 1 was expected, the CI symptom exactly), green under the new, 10 of 10 on bic-msi. `cargo fmt --check` clean; `clippy -D warnings` clean (`-p rdm-bench` all targets and release); the five `a_writer...` tests pass on the Mac.

## What this leaf added

- `crates/rdm-bench/study/data/write_path/baseline_v2/bicmsi/` (the Windows dataset, `f7d0d28f`).
- `crates/rdm-bench/src/cells/concurrency.rs`, `crates/rdm-bench/tests/cells.rs` (the window fault, `57b4f877`).
- `__reports__/rdm_write_path/leaves/windows_profile/` (this report and `probe/`: the raw outputs of the probes; the probe code is deleted).

## Host cleanup

bic-msi: removed `wp-src`, `wp-target` (3.3 GB), `wp-run`, `wp5-run`, the seams scratch, the run, work and scratch contents of `wp-home`, every `rdm-bench-<sha>-{on,off,mi}.exe` (four harness builds), `wp-fix.bundle`, `wp-r2.bundle`, `wp-src4.tgz`, `wp5-src.tgz` to `wp7-src.tgz`, the grid files, and every `wp*-` script, log, exit and pid file of the earlier runs and of this one. Kept: `wp-home\masters` (ten masters). Left, not mine: `gen16k`, `gen16k_win.ps1`. dlb2: removed the probe's source, target, scripts and logs; `~/wp-home/masters` kept. The Mac: the scratch target directory and the pulled data are removed.
