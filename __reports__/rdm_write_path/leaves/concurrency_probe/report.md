# Leaf report: `concurrency_probe` (where multi-writer holds go)

Status: all three hosts done. bic-msi (Windows) ran P1 (1 h 31, exit 0) and the hold-timer A/B on 2026-12-20 after the coordinator's go; the Windows 252 to 285 s overrun is explained (section "The Windows overrun").

## What this means for `change_journal` and `engine_write`

1. **A write holds `.rdm/lock` for as long as it takes to catch the store up, not to apply the write.** Medians of accepted writes: with one writer the hold at 1.6k files is 65 ms (Mac), 76 ms (dlb2) and 134 ms (bic-msi); with four writers 574, 291 and 933 ms. At 16k files one writer holds 1.45 s, 0.48 s and 0.78 s and four writers 5.68 s (Mac; its mean is 4.2 s), 3.13 s and 10.9 s. The extra is the *rebuild* of the in-memory indexes after another process's write: `entries.build` is 66 to 82 % of the four-writer hold (Mac 74 % at 1.6k and 66 % at 16k, dlb2 82 and 77 %, bic-msi 72 and 81 %), `run.refresh` 79 to 91 %, and the reverse index alone 49 to 60 %. `engine_write` gets its capacity from removing that rebuild from under the lock (an incremental patch from the journal instead of a rebuild), not from a faster apply.
2. **30 writes/s cannot be met by any host at 1.6k files or above, with one writer or four.** It needs a hold under 33 ms; the best single-writer hold is 65 to 100 ms (the sustainable rate is 1/h: 10 to 11 writes/s at 1.6k, 0.45 to 1.3 writes/s at 16k). So the saturation share s* of exact-revision writes is 0 on every host and size: the lock is already saturated before any write is exact. Capacity (C11 "capacity at 30 writes/s") is therefore a target for the journal leaf, not a property of today's engine.
3. **On Mac every write pays a full node check** (`revalidate_nodes`: 16,022 stats and 208,016 listed entries at 16k, 0.62 s of a 1.45 s one-writer hold), by design, because FSEvents delivers late. dlb2 (inotify) rereads about 13 reported names and never walks. `change_journal` should replace the Mac walk with its own record; that is the largest single piece of the Mac hold at 16k.
4. **Journal sizing (`JOURNAL_CAP`):** a write touches 1 to 12 new files (p50 3; comment 1, delete 2, create/move/replace 3, batch 12) and the watcher reports 0 to 107 names per catch-up (p99 about 80 on Mac at 1.6k, 32 on dlb2 at 16k). A cap of 128 records covers the longest observed catch-up; a catch-up longer than the cap falls back to the existing full pass.
5. **Windows: the hold is the same kind of rebuild at a larger scale, and the 252 to 285 s overrun is not a hold at all.** On bic-msi the four-writer hold at 16k is 10.9 s (dlb2 3.1 s, Mac 5.7 s, medians), of which 81 % is the in-memory rebuild (`entries.build`); one writer holds 0.78 s. Windows never walks at catch-up (0 node checks, 0 full verifications), like dlb2. The overrun is one *reader* process: the one that takes the Builder role reopens the campaign and revalidates every file (208,046 files, each stat, read and decode; 250 of its 274 s), at about 1.2 ms a file, 80 % of it kernel time (the cause of that cost is untested; the host runs CrowdStrike). The Mac does the same in 37 to 46 s and dlb2 in 11 to 13 s. `change_journal` removes it only if a reader's catch-up reads the journal instead of revalidating the tree; `engine_write` alone does not touch it.

## Gates

| Gate | Result | Evidence |
|:--|:--|:--|
| every guard seen red | PASS | mutant table below |
| hold timer cost per host | PASS (Mac, dlb2, bic-msi) | below |
| P1 answered per host | PASS (Mac, dlb2, bic-msi) | below |
| first margin estimates | PASS (Mac, dlb2, bic-msi) | below |
| E3 rule tested | PASS | `test_sizing.py` hand-computed case (delta10 0.34710, delta12 0.25766) |
| `known_truth.md` | PASS | committed in step 3 |
| `study_contract.py check` | PASS | `RESULT=OK`, mac, dlb2 and bicmsi manifests (datasets runs, stages, throughput, writes) |
| op_cost row Red, seen failing as Green | PASS | commit 274899e8 |

Gate results on the tip of this report (after the verifier's fixes):

| Gate | Result |
|:--|:--|
| `cargo fmt --all -- --check` | clean |
| `cargo test --workspace --locked` | 338 passed, 0 failed |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | clean |
| `cargo +1.88 check --workspace --locked` | exit 0 |
| `cargo test -p rdm-bench --features rdm-engine/profile --locked` | 126 passed, 0 failed |
| analysis `pytest` (206) and `study/test_budget.py` (16) | 222 passed |
| `hygiene.py concurrency_probe --base feat/rdm-write-path` | ok |
| `study_contract.py check` of the mac, dlb2 and bicmsi manifests | `RESULT=OK` each |
| `check_coverage.py`, bicmsi, `--runs 3` | 4 expected, 12 rows, 0 problems, 0 warnings |
| `ruff check` run in `crates/rdm-bench/analysis` | 45 errors, the base branch's 45 (this leaf had added 10; fixed). `study/budget.py` 28 as on base, `study/check_coverage.py` clean |

## Mutant table

| Mutant | Commit | Failing test |
|:--|:--|:--|
| M1 `hold_ns` not summed | 34c7c9c2 | `lock::` test 2 |
| M2 role guard removed (records every role) | 34c7c9c2 | `lock::` test 1 |
| M3 refusals not counted | 34c7c9c2 | `lock::` test 2 |
| M4 `hold_max_ns` = last hold (first try was an equivalent no-op under the old pause order; order changed to 30, 20) | 34c7c9c2 | `a_refused_wait_is_recorded_and_the_holds_of_two_takes_are_summed` |
| M5 warm-up rows not dropped | 34c7c9c2 | `csv::the_writes_of_a_run_start_after_its_warm_up_and_carry_the_writers_of_the_window` |
| M6 `is_stale` ignores InBatch | 34c7c9c2 | `a_stale_tree_rev_is_told_from_a_lock_timeout_and_from_other_errors` |
| M7 `writers_for` ignores divisibility | 34c7c9c2 | `a_window_that_asks_for_a_rate_runs_the_most_writers_that_divide_it_and_fit` |
| M8, M9 `check_coverage` refused-take and no-row checks disabled | 34c7c9c2 | `check_coverage_holds_writes_csv_to_the_window_of_writers_that_made_it` |
| M10 hold probe: no Released edge | 274899e8 | `lock::the_hold_probe_sees_a_writers_take_and_release_around_what_is_done_under_it_and_no_other_role` |
| M11 hold probe: edge for every role | 274899e8 | same test |
| S1 saturation formula | 5aa71edb | `test_the_lock_saturates_at_the_share_the_hand_formula_gives` |
| S2 stale counted as refused | 5aa71edb | `test_a_host_with_no_recorded_margin...` family |
| S3 ceiling not applied | 5aa71edb | `test_a_margin_above_its_ceiling_is_not_judged_it_goes_to_the_owner` |
| S4 to S10 direction of reads/s, E3 power quantile, E3 reads/s formula, minimum runs per arm, simulator not planting ratio, slope | 5aa71edb | `test_battery.py`, `test_simulate.py`, `test_truth.py`, `test_sizing.py` (see `known_truth.md`) |

Verifier round: the exact-write guard now drives `Writing::once` with ticks of a loop that skips slots, half of them a delete of nothing (`the_exact_write_is_the_nth_asked_of_the_engine_and_not_the_nth_slot`); seen red with the call site counting slots (exact writes at calls 1, 2, 7, 8, ... instead of the 10th, 20th, 30th) and with `asked` counting every call to `once` (the exact write comes 5 engine writes early); the earlier unit test that passed its own counter is culled. `asked` now counts writes asked of the engine: a refused one counts, a delete of nothing does not.

This step adds one guard: `margins_of_dataset(..., build="on")` reads the profile-on runs of P1 and the default does not mix them in (`test_margins_read_the_profile_setting_asked_for_and_nothing_else`); seen red when the `build` argument is not passed through to `arm_runs`.

## P1: what each host's hold is made of

Medians of accepted writes in the measured window. w4 = four writer processes among 26 readers; wp1 = one writer among 29 readers (30 writes/s in total, 30/W each). Three runs per cell on every host; windows of 30 to 48 s on the Mac and dlb2, and on bic-msi 30 to 56 s at 1.6k and 252 to 285 s at 16k (the overrun below).

| Host, files | Cell | Hold | Refresh | Node check or watcher reread | Rebuild (reverse index) | Waits and refusals |
|:--|:--|--:|--:|--:|--:|:--|
| Mac, 1.6k | wp1 | 65 ms (p90 203) | 32 ms | 32 ms | none | |
| Mac, 1.6k | w4 | 574 ms (p90 731, max 1047) | 509 ms | 57 ms | 415 ms (327), 142 of 143 writes rebuilt | the lock saturates |
| Mac, 16k | wp1 | 1.45 s (p90 4.16) | | 0.62 s | none | |
| Mac, 16k | w4 | 5.68 s | 5.44 s | 0.99 s | 4.09 s (3.04) | 22 accepted, 36 refused, wait p50 2.4 s |
| dlb2, 1.6k | wp1 | 75 ms | | 13 stats, 13 reads | none | |
| dlb2, 1.6k | w4 | 293 ms | | | 226 ms (166) | wait p50 476 ms |
| dlb2, 16k | wp1 | 487 ms (p90 1.87 s) | | | none | |
| dlb2, 16k | w4 | 3.11 s | 2.83 s | | 2.37 s (reverse 1.74, campaign 0.23, amendments 0.22) | 29 accepted, 28 refused, wait p50 2.5 s |
| bic-msi, 1.6k | wp1 | 134 ms (p90 577, max 889) | 2 ms | 0 node checks | none | 90 accepted |
| bic-msi, 1.6k | w4 | 933 ms (p90 1297, max 1692) | 749 ms | 0 node checks | 517 ms reverse, 680 ms `entries.build` | 89 accepted, 11 refused, wait p50 1.7 s |
| bic-msi, 16k | wp1 | 775 ms (p90 4327, mean 1977) | | 0 node checks | none | 34 accepted |
| bic-msi, 16k | w4 | 10.9 s (max 12.3) | 9.6 s | 0 node checks | 8.6 s `entries.build`, 6.3 s reverse | 9 accepted, 43 refused, wait p50 5.0 s |

bic-msi ran three runs per cell (not two), 35 s windows, the full 1.6k and 16k grid, at commit 2dde6a1c.

Answers:
- **Does the hold grow with four writers?** Yes. On medians, at 1.6k 8.8 times on the Mac, 3.8 on dlb2 and 7.0 on bic-msi; at 16k 3.9 times on the Mac and 6.5 on dlb2, and 14 times on bic-msi (775 ms to 10.9 s; 5 times on the means, 1977 ms to 10,234 ms, because its one-writer holds are bimodal).
- **Where does it go?** Into the rebuild after another process's write (`entries.build` 66 to 82 % of the hold, `run.refresh` 79 to 91 %, the reverse index 49 to 60 %, on all three hosts), not into the apply and not into fs writes (3 new files at p50).
- **Is the catch-up walking the tree?** Mac: always (by design, every write). dlb2 and bic-msi: never (0 node checks, 0 verify-all in any cell).
- **CPU per role.** Mac: each reader burns 14 to 15 s of a 35 s window, 92 to 94 % kernel; 26 readers use about 11 of 12 cores, so the Mac is saturated and its reads/s comparison measures CPU competition. Writer CPU 3.7 s. dlb2: readers one core each, 41 to 51 % system.
- **Reads/s, one writer to four:** Mac 1.6k 30,421 to 28,150; Mac 16k 16,390 to 18,249; dlb2 1.6k 389,925 to 317,249 (-18.6 %); dlb2 16k 265,796 to 225,350 (-15.2 %). The one-writer arm had 29 readers and the four-writer arm 26, so these means are confounded by about -10 % and only their spreads stand.
- **Reads/s on bic-msi:** 1.6k 5,520 (wp1) to 4,925 (w4), -11 %; 16k 4,015 to 284, -93 % (same 29 against 26 readers caveat): the readers spend the window in the rebuild.
- **Windows 252 to 285 s overrun:** answered, see "The Windows overrun" below.

## The Windows overrun (252 to 285 s of wall time for a 35 s window; `window_ns` of the six 16k runs)

The window ends when every reader process has printed `end`, so one stuck reader call stretches the wall time. Three instrumented runs on bic-msi (a scratch build of 2dde6a1c that times every reader call; the patch is `probe_p1/bicmsi/logs/overrun/reader_call_timing.patch`, the lines are in the same folder):

| Window | Readers | Longest single call per reader (min / median / max) | Window wall |
|:--|--:|:--|--:|
| 1.6k, one writer | 29 | 112 / 157 ms / **57.7 s** | 57.8 s |
| 16k, four writers | 26 | 182 / 220 ms / **286.6 s** | 295.9 s |
| 16k, one writer | 29 | 193 / 230 ms / **278.6 s** | 279.2 s |
| 16k, one writer (second run, with spans) | 29 | | 269.4 s |

Exactly one reader per window has one long call; the others stay under 0.3 s. It is the reader that won the **Builder** role of the shared snapshot for the first time. Every other reader answers from the stale snapshot meanwhile, so the rebuild of 16k files is done by one process. That process's spans (second run, per-reader spans and `GetProcessTimes` added): `cached.open` 258.6 s of its 273.7 s call (94 %); inside it `entries.revalidate` 252.9 s, made of 208,046 `load_file` (250.1 s: stat 65.9 s, read 172.1 s, decode 9.9 s, digest 0.2 s); `entries.build` 14.6 s (reverse index 10.7 s). Spans cover the call to 94 %, so the gate for adding process CPU (spans below 90 %) was not met; the CPU figures were taken anyway: user 39.2 s, kernel 218.2 s, together 94 % of the call. A normal reader uses 1.2 s user and 7.6 s kernel in the window. The host stays 5 to 15 % busy because one process is working. So the cost is kernel time per file (stat and read at about 0.3 and 0.8 ms each), paid 208,046 times by one process. That a file-system filter (the EDR, CrowdStrike) is the cause is untested: no run was made with it off.

Across hosts, the Builder hold of the same event (readers.log, `hold_max_ns`, largest six): Mac 37 to 46 s, dlb2 11.5 to 13.2 s, bic-msi 256 to 287 s.

**For `change_journal`.** A reader's first snapshot costs 37 to 46 s on the Mac, 11.5 to 13.2 s on dlb2 and 256 to 287 s on bic-msi at 16k files. It is 208k `load_file` calls, 94 % of the call. The journal removes that cost only if a first open and a catch-up replay the journal instead of revalidating every file. The writer holds above (10.9 s at most) are a different cost: a writer's own rebuild under the lock, not this reader call. `change_journal` fixes the overrun only if the reader's first snapshot (and catch-up) replays the journal instead of revalidating every file; `engine_write` does not touch it.

## First margin estimates (E3 rule, profile-on P1 runs, three runs per cell)

Ceilings: C10 hold with 4 writers against 1: 0.25. C12 reads/s under writers: 0.10. "OVER" is above its ceiling and so INCONCLUSIVE as built. Spreads are sd of the log of the per-run median hold (s4, s1 for C10) or of reads/s (C12). Three runs per cell give a spread with 2 degrees of freedom, taken at its upper 80 % limit; treat these as first estimates.

| Host | Contract | Files | s4 | s1 | n=8 | n=12 | n=16 |
|:--|:--|--:|--:|--:|--:|--:|--:|
| Mac | C10 | 1.6k | 0.064 | 0.034 | 0.071 | 0.056 | 0.048 |
| Mac | C12 | 1.6k | 0.032 | 0.029 | 0.040 | 0.032 | 0.027 |
| Mac | C10 | 16k | 0.164 | 0.105 | 0.200 | 0.156 | 0.132 |
| Mac | C12 | 16k | 0.331 | 0.171 | **0.297 OVER** | **0.244 OVER** | **0.213 OVER** |
| dlb2 | C10 | 1.6k | 0.004 | 0.007 | 0.008 | 0.006 | 0.005 |
| dlb2 | C12 | 1.6k | 0.026 | 0.002 | 0.025 | 0.020 | 0.017 |
| dlb2 | C10 | 16k | 0.020 | 0.093 | 0.098 | 0.076 | 0.064 |
| dlb2 | C12 | 16k | 0.157 | 0.015 | **0.144 OVER** | **0.114 OVER** | 0.098 |
| bic-msi | C10 | 1.6k | 0.054 | 0.011 | 0.056 | 0.044 | 0.037 |
| bic-msi | C12 | 1.6k | 0.055 | 0.045 | 0.064 | 0.052 | 0.044 |
| bic-msi | C10 | 16k | 0.005 | 0.049 | 0.050 | 0.039 | 0.033 |
| bic-msi | C12 | 16k | 0.054 | 0.056 | 0.069 | 0.056 | 0.048 |

Every bic-msi margin is under its ceiling even at n = 8 (C10 0.056 and 0.050 against 0.25, C12 0.064 and 0.069 against 0.10); its C12 means are confounded by the 29 against 26 readers like the other hosts. So: on dlb2 n = 16 puts every margin under its ceiling; on the Mac the 16k reads/s margin stays over 0.10 at any n up to 16 (spread 0.33 and 0.17 is a Mac saturated by 26 readers, not a lack of runs). Power at the upper 80 % spread limits is about 0.30 to 0.31 everywhere, the known price of E3.

### C12 reader counts (decided by the coordinator, changed after P1)

P1's one-writer arm had 29 readers against 26 in the four-writer arm: a structural -10.3 % of reads/s, so P1's Mac and dlb2 C12 *means* are confounded (dlb2 per-reader change was only -9.2 % and -5.4 %). Their *spreads*, which the margins use, stand. Both arms now have 26 readers: the one-writer cell is `conc_procs_p27_wp1` (27 processes: 26 readers and 1 writer; it was `conc_procs_p30_wp1`), the four-writer cell stays `conc_procs_p30_w4`. The P1 data of the Mac and dlb2 keep the old name `conc_procs_p30_wp1` (their harness is 2dde6a1c); bic-msi's P1 also builds from 2dde6a1c, so the three hosts' P1 data share one harness, and the reader change lands on the tip after it. Guard: `the_two_arms_of_c12_have_the_same_26_readers`, seen red with the cell at 30 processes (`[26, 29]`).
The margin tables above are reproducible from the committed data: `margins_of_dataset` takes the one-writer arm from the dataset itself (`battery.reference_arm_of`: the one cell of the form `conc_procs_p<N>_wp1` in its runs), because the contract's manifest schema is closed (a top-level field, a dataset field and an evolution-log field were each tried and each refused by `study_contract.py check`). `test_a_published_margin_of_probe_p1_is_recomputed_from_its_committed_data` recomputes three published margins; it was seen red with the global arm. The shared dictionary lists exactly the harness's cell paths (`the_dictionary_enumerates_every_path_and_ceiling_mode` checks it), so the P1 runs dataset points at `probe_p1/dictionary.runs.2dde6a1c.json`, the runs dictionary as it was at 2dde6a1c, where the old name is a value. The dlb2 grid it ran is restored as `probe_p1/dlb2/logs/grid.csv` (evolution-log entry in its manifest).

## s* (saturation share of exact-revision writes), lambda = 30/s

h is the mean one-writer hold, h_e the mean four-writer hold (P1 has no exact writes, so this is an upper bound on the exact-class cost under contention).

| Host, files | h (1 writer) | h_e (4 writers) | 1/h | lambda*h | s* |
|:--|--:|--:|--:|--:|--:|
| Mac 1.6k | 88 ms | 581 ms | 11.3/s | 2.7 | 0 |
| Mac 16k | 2239 ms | 4223 ms | 0.45/s | 67 | 0 |
| dlb2 1.6k | 99 ms | 295 ms | 10.1/s | 3.0 | 0 |
| dlb2 16k | 765 ms | 3091 ms | 1.31/s | 22.9 | 0 |
| bic-msi 1.6k | 205 ms | 964 ms | 4.89/s | 6.1 | 0 |
| bic-msi 16k | 1977 ms | 10,234 ms | 0.51/s | 59.3 | 0 |

## Hold timer cost per host

`lock::take_writer_times` (public, ungated, per D3). Mac: write p50 30.3 ms with the timer against 31.0 ms without; reads/s 31,257 against 31,224 (3.6 % spread per arm): no cost. dlb2, clean A/B at one commit (tip 4f9599f9; arm A has the timer's clock read at the take and its thread-local update stubbed out by a scratch patch never committed, arm B is the tip; 5 interleaved runs per arm, 1.6k files, history 10, `--k 20 --warmup 2 --window-s 12`): write p50 11.184 ms (sd 0.69 %) without the timer against 11.242 ms (sd 1.05 %) with it, +0.5 %, Welch t 0.9; reads/s 410,918 (sd 0.24 %) without against 410,437 (sd 0.11 %) with, -0.12 %, t 1.0. Neither is beyond noise: no timer cost on dlb2. (The earlier -0.32 % compared two different code sets and is superseded.) bic-msi (tip ec8b1467 against the same scratch stub, 5 interleaved runs per arm of 1.6k files, history 10, then a second batch of 20 interleaved runs per arm, `--k 20 --warmup 2`, one write path and one read path at once): the first five runs gave write p50 122.6 ms (sd 11.8 %) without against 130.1 ms (sd 17.2 %) with, +6.1 %, Welch t 0.63, reads/s 11,080 against 11,016, -0.6 %, t -0.24. The 20-run batch: write p50 mean 125.1 ms (sd 17.8 %) without against 125.9 ms (sd 19.2 %) with, +0.6 %, t 0.11, medians +2.7 %; 95 % interval of the difference -11 % to +13 %. The host's write latency is noisy (sd 12 to 19 %; the cause is untested, CrowdStrike is active on the host), so only a cost above about 12 % could show, and none does; the timer is two clock reads in a write of about 125 ms and the read path (no timer) is unchanged. Verdict: no detectable timer cost on bic-msi, resolved to about 12 %, as expected by construction (about 100 ns of 125 ms). The Mac and dlb2 verdicts are the tighter ones.

## The one test failure of the gates: a defect of the exact-write schedule, fixed

`the_capacity_cell_offers_30_writes_a_second_and_one_in_ten_presents_a_tree_rev` (binary `tests/cells.rs`, the 53-test one) failed once in a full run on a busy Mac with `assertion failed: !exact.is_empty()`: no write of the window presented `expected_tree_rev`. A reformat of the sources during that run cannot have caused it (a running test binary does not read sources); it was load. Reproduced: the binary alone failed 8 of 8 runs with 16 busy processes beside it (and once more in a loop run of the whole binary with a build and pytest beside it).

Cause, in two parts. (1) The writer chose the exact write by `tick % 10 == 9`, where `tick` is the slot of the schedule. A write that overruns its slot makes the loop skip the slots it ran through (by design: a burst would not be the offered load), so a writer whose writes each take more than a slot never reaches slot 9: a saturated lock (30 writers, hold above 33 ms) or a loaded host dropped the exact writes altogether, and the "1 in 10" share of E5 was a share of slots, not of writes. Fixed: `is_exact_turn(nth, every)` counts the writes asked of the engine in the window (guard `the_exact_write_is_the_nth_asked_and_not_the_nth_slot`: with writes that overrun, the exact write is the 10th asked, at slot 18 or later; seen red with the slot count, where it picked the 4th and 11th). (2) The integration test asserted that the window held an exact write, which needs every writer to ask 10 writes in 14 s, which a loaded host does not. It now asserts, for each writer that asked at least 10 (the warm-up holds at most a few asks), that one of them is exact, and holds the share to 5 to 15 % only when every writer did. With the fix the test passed 3 of 3 with 16 busy processes beside it, where the old binary failed 5 of 5; the whole binary passed 5 loaded runs.

## Prices

P1 per host from `budget.py`: Mac 13 m 35, dlb2 5 m 34, bic-msi 1 h 48 (includes 16k). The battery grid (C9 to C12 study): Mac 1 h 52, dlb2 45 m 05, bic-msi 13 h 43 (earlier scratch figure 14.9 h).
Measured P1 runs: Mac 749 s, dlb2 about 520 s, bic-msi 5,479 s (1 h 31, against 1 h 48 priced); all exit 0, no Mac sleep in the window (`pmset -g log`).

## Deviations from the brief

- C12's one-writer arm has 26 readers like the four-writer arm (cell renamed `conc_procs_p27_wp1`); P1's C12 means on the Mac and dlb2 are confounded by the 29 against 26 readers, their spreads stand.
- **D1** a fourth outcome `stale`: C11's "0 refused" counts lock timeouts only; `stale` is the exact-revision class's conflict rate.
- **D2** W = min(30, what the memory gate and the leaves allow) writer processes at 30/W writes/s each, recorded in `writer_procs`. Writer memory today is the whole store, so W should rise after phase B.
- **D3** the recorder is ungated and public; its doc comment quotes the cost numbers.
- Hold contracts use a write's total hold; the longest single hold and the take count are extra columns (`writes.csv` has 13 columns).
- bic-msi P1 will run at 16k for the full 108 min, a deviation from the 1.6k probe cap, because P1 exists to answer the Windows overrun, a 16k question.
- `budget.py`, `load.py` and the dictionary move: writes load as a sibling table (`SIBLINGS`), the writes dictionary lives in `study/data/dictionary.writes.json`, and `budget.py` prices both new grids.
- The probe first interleaved log lines from concurrent writers; it now writes one `write_all` per line and the runs were redone. Superseded runs were deleted.
- The new cells have no profile-on rows in `cost_table.csv`; matrix runs used `--accept-projection`, as the baseline did.
- `writes.csv` has no warm-up writes (`discard_s`) by design; the probe log has them, so span tables match on (run, writer, seq).

## `cost_table.csv` drift

A full regeneration differs from the committed table in 257 of 746 rows; a regeneration from the base branch alone already differs in 251 of 742. The drift is therefore pre-existing: earlier model and measurement changes were never regenerated into the committed file (for example `single_node_read`, `warm_read_nochange` and `write_replace_process` rows differ by small amounts, and `conc_procs_p30` has 4 differing rows per host). It was not regenerated here. Only the 4 rows this leaf adds were hand-merged with the model's values: Mac c11 121.526, wp1 61.8105; dlb2 c11 30.8735, wp1 21.6519.

## Created and deleted

Created (all removed): probe code (commits 4629e11d, 29a334b6, 91d71ddd, 2dde6a1c, deleted by the next commit), remote `~/cp-probe` on dlb2, scratch tarballs and runs in the session scratchpad, the worktree's `target/`; on bic-msi the tarballs, four source copies, `cp-target`, four binaries, grids, scripts, logs, `cp-p1out`, `cp-about`, `cp-about2`, `cp-dbgout` and the working copies the runs left in `wp-home\work` (all removed; `wp-home\masters`, `gen16k` and `gen16k_win.ps1` untouched; no Windows CI run was made). Kept: `crates/rdm-bench/study/data/write_path/probe_p1/{mac,dlb2,bicmsi}` (logs, data, manifests; bicmsi also has `logs/overrun/` with the reader-call and span lines of the two instrumented runs and the scratch patch). The tables of this report come from each host's `logs/probe.log`, `readers.log` and `writes.csv`; the script that built them was scratch work and is not kept (it would need the deleted probe's line format).

Memory and disk: shared `~/wp-home/masters` on dlb2 and the Mac's `.rdm-bench` masters were already there and are untouched.
