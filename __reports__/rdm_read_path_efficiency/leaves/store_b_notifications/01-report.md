# store_b_notifications: report (option B, ask the OS what changed, option A as the fallback)

**What this means for the next step.** Option B is kept on all three OS. A warm read with no change inside a git repository costs
1.73 us on the Mac, 1.30 us on Linux (`dlb2`) and 340 us on Windows (`bic-msi`), against 205.7 ms, 120.7 ms and 528.8 ms for option A
at 16 000 nodes with 10x history, measured in the same session: 119 000x, 93 000x and 1 556x over A. It does not move with the size
of the campaign on the hosts that were measured at three sizes (slope 0.00 on the Mac and `dlb2`, against the 0.1 line). **The
engine suite is green on all three OS:** on `bic-msi` it first failed one test, `rev_tracks_value_not_formatting`, because the host had
no `jq`; Eliott then installed a standalone `jq.exe` and the test passes there (section 2). On Windows the measurement is thinner than
on the other two (section 3): the 16 000-node `warm_read_after_change` and `tree_rev` cells and the 16 000-node slope were not run, for
time (the k probe alone took 80 minutes there), and `full` was not run, as the coordinator ruled; the warm read, the 1 600-node pairs,
the stamp, the slopes at two sizes and the k probe were. The k probe finds no k where A's check beats B's reread on any of the three
hosts, so `BURST` stays at 2 048 with the reason in its comment. A read after a change is still bound by the rebuild of the derived
views (1 104 ms on the Mac and 1 413 ms on `dlb2` at 16 000 nodes), so B does not move the line that option E and the rebuild leaves own.
The residual of the last fix round, a recreate after a legacy `rmdir /s /q` under an open store, did not fail on `bic-msi`.

**Round 1's rows were lost** (its `runs.csv` files were deleted with the scratchpad, as option A's were); **every number below is
from the rows of this round, kept under `data/<host>/`** (`summarize.py` there prints a table from a host's `runs.csv` files).

## Delivered

| Commit | Subject |
|:--|:--|
| 5b7c106a | `feat(rdm-engine): read what the OS reports changed under the B read setting`: `ReadPath::Notify`, the `watch` module with its three backends, `Entries::reread`, `tests/notify.rs`, the oracle by `ALL`, `store.md` section Cache, the bench's warm-read expectation and `notify` in the dictionary |
| 6ab9144f | `fix(rdm-bench): wait out the FSEvents window in the changed-file cell under notify` |
| (round 1 closing commits) | `docs(rdm): state the measured macOS delivery window in the cache section`, `docs(reports): measure option B over A`, then the fix round's `c786e2ae`, `703e0cce` (decision 5: a write under `notify` on macOS checks as A does, `Store::refresh_for_write`), `72e615d7`, `be62ca6f` (head measured here) |
| (this round) | `docs(rdm-engine): say why BURST stays at 2 048`, `docs(rdm): correct the macOS delivery window to the measured figures`, `docs(reports): measure option B on the Mac and dlb2, keep the rows` |

## 1. The shared surface of the three backends, and what was reused

One module, `crates/rdm-engine/src/watch/`, designed once before any backend was written. A backend is two functions:
`Backend::open(root)` arms the root and the three record directories, and `Backend::drain(&mut self, &mut Reported)` moves what the
OS reported since the last call into a `Reported` (the names of the record files that changed, and the gaps). Everything else is
written once in `watch/mod.rs`: which events count (`Reported::entry`: a `<something>.json` name of a record directory, or a record
directory appearing at the root), the gap rules (`Gap`: overflow, burst, error, directory), when a backend is armed again (after
an error or a directory gap), what a read is told (`Polled`: the names, or "lost"), and that a gap is cleared before its check runs.
The reread of the named files, the fallback to A's check and the git-stamp rule are written once in `cache.rs`.

| Backend | Where | How events reach the read |
|:--|:--|:--|
| macOS | `watch/macos.rs`, `notify` 8.2.2 over FSEvents | the stream's thread calls a callback that fills a mutex-guarded `Reported` and bumps a counter; the drain is one atomic load when nothing is new |
| Linux | `watch/linux.rs`, `rustix::fs::inotify` | non-blocking `read` of the inotify fd at the drain; no thread, no mutex |
| Windows | `watch/windows.rs`, `ReadDirectoryChangesW` through `windows-sys` | one overlapped read outstanding per directory, a no-wait `GetOverlappedResult` at the drain, looped until a read is still outstanding; zero bytes or `ERROR_NOTIFY_ENUM_DIR` is an overflow; `Drop` cancels each read and waits for it before its buffer is freed; every `unsafe` block carries its `SAFETY` note |

**Reused:** `Entries::reread_nodes` (generalised to `Entries::reread` over named files of the three tables through one generic
`reread_file`, with `reread_nodes` kept as the four-line wrapper the writer calls, not copied); `load_file` and `Loaded`;
`Entries::revalidate_nodes`, `walk`, `verify_all` and `verify_pending` unchanged as A's check; `GitStamp`; `ReadPath::ALL`, `name`
and the one `match` in `Store::refresh`; `RecordKind` (derives `Ord` now, for the set of names); `Dir.keep` for the id syntax;
`tests/cache.rs`'s oracle by `ALL`; `tests/common`'s `Disk`, `git`, `rewrite_in_place`, `age`, and `Hooked`, which gained one hook
point (`At::List`) and a constructor `observing`; the bench's `warm_calls`, `changed_calls` and the dictionary's `read_setting`
values (held equal to `ReadPath::ALL` by a test in `matrix.rs`). `store.rs` and `write.rs` change by a few lines each: the variant and
its arm, the arming before the first walk, and one call after a recovery that redid a write.


## 2. Gates

All runs of this round are from head `be62ca6f` (harness sha `be62ca6ffc1b`).

| Gate | Result |
|:--|:--|
| [static] Design note with the coordinator's go | done before this leaf (`00-design.md`, Eliott's four decisions, binding) |
| [run] The I10 oracle passes for B on the three OS, including a `git checkout` burst into new directories on Linux and a provoked overflow on Windows, each seen falling back to A | **Linux (`dlb2`): green.** `cargo test -p rdm-engine --locked`: 72 passed, 0 failed (unit 7, `cache` 8, `check_nodes` 4, `codec` 6, `crash_kill` 1, `crash_prefix` 1, `fs` 5, `intent` 2, `lock` 5, `notify` 4, `store` 29; `data/dlb2/tests.log`). **Windows (`bic-msi`): one test red for a missing tool, then green.** First run, `cargo test -p rdm-engine --locked`: 28 passed, 1 failed in `tests/store.rs`, `rev_tracks_value_not_formatting` (`store.rs:414`, `program not found`: it starts `jq`, which the host lacked; `data/bicmsi/tests_first_run.log`). Cargo stops after the first failing binary, so the run was repeated with `--no-fail-fast` (`data/bicmsi/tests_no_fail_fast.log`): 71 passed, 1 failed (the same test), 2 ignored (`fs`, ignores the repository already carries), unit 8, `cache` 8, `check_nodes` 4, `codec` 6, `crash_kill` 1, `crash_prefix` 1, `fs` 4 + 2 ignored, `intent` 2, `lock` 5, `notify` 4, `store` 28 + 1 failed. The provoked-overflow row of `watch/windows.rs` and the Windows dropped-handle row are in the `notify` run that passed. **After Eliott installed `jq.exe` (`C:\Users\sshuser\.cargo\bin\jq.exe`), `cargo test -p rdm-engine --locked --test store rev_tracks_value_not_formatting` from the same build: 1 passed, 0 failed** (`data/bicmsi/jq_test_rerun.log`). So the suite is 72 passed, 0 failed, 2 ignored on Windows (the other binaries were not rerun: same source, no change). **Mac:** not rerun in this round (round 1 and the fix round ran it) |
| [run] Fallback's cost measured: a read after a burst at 16 000 x 10x, per host | Mac, Linux and Windows, section 4 |
| [run] A dropped handle stops its watcher, seen red with the stop removed | Mac: seen red in round 1 (`mem::forget` of the backend). Linux and Windows rows pass in the `notify` runs above; not seen red this round |
| [run] Exploratory slopes from a 3-run matrix over the five sizes, per host, against 0.1 | Mac and Linux at three sizes; Windows at two (160 and 1 600) and the 16 000 stamp read, section 3 |
| [static] Verdict against R08 section 3 | section 6 |
| [run] `uv run crates/rdm-bench/study/hygiene.py store_b_notifications` and the study contract check | `hygiene ok`; `study_contract.py check crates/rdm-bench/study/manifest.json` `RESULT=OK` (run after the data was added) |

**The legacy-delete probe on `bic-msi`** (the residual of the fix round). With a store open under `notify`, a record directory deleted by
`cmd /c rmdir /s /q <dir>` and created again: the existing recreate row of `tests/notify.rs` (`a_new_record_directory_is_listed`, its
last block) was edited locally on the host to delete through `cmd`, run once with `--nocapture`, and restored from the saved copy
(the host source was deleted afterwards). Output (`data/bicmsi/legacy_rmdir_probe.log`): `PROBE rmdir status: exit code: 0`,
`PROBE recreate before the next read: Ok(())`, then `test a_new_record_directory_is_listed ... ok`. **The recreate does not fail before
the next read, and the read after it is as exact as a cold one.** One run, one directory; the watch on the old directory is closed only when a
gap is raised (`Watch::poll` drops the backend and arms it again on an `Error` or `Directory` gap), so what keeps the recreate from
failing is that arming again, not a close before the delete. Windows CI is the evidence for the recreate row; this probe is one run.

Two oracle rows needed their premise adapted for B, and say so in their comments: the vanishing-file row rewrites the file first
(B reads only what the OS names, so the read that races the delete has to be one it makes), and the rebalance row skips the
"the edit is hidden" assertion (B is told of the edit whatever the signature says; nothing hides it).


The rows of `tests/notify.rs` (each a gate's row, no more): a read with nothing reported lists nothing and a reported file is read
alone; each of overflow, burst, error and directory, raised on the watcher, makes the next read run A's check once and leaves the
watcher armed; a git stamp move with a healthy watcher runs A's walk and reads no history file, and with a loss gap verifies the
history and finds a rewrite the report did not carry; a record directory that appears (by `git checkout` and by a plain `mkdir`)
is listed; an open that cannot arm runs A's check on every read and stays exact.

Two oracle rows needed their premise adapted for B, and say so in their comments: the vanishing-file row rewrites the file first
(B reads only what the OS names, so the read that races the delete has to be one it makes), and the rebalance row skips the
"the edit is hidden" assertion (B is told of the edit whatever the signature says; nothing hides it).

## 3. The warm read and the slopes (Mac M3 Pro, APFS; `dlb2` Linux, ext4)

16 000 x 10x, medians of 3 runs, one session per host on 2026-12-10, release builds, as in A's report: the Mac with `--origin pilot
--ignore-builders` (load average 1.8 to 4.4, recorded in the `load_avg_1m` column, not waited for), `dlb2` with `--origin real`
(load 1.0 to 1.2). `full`, `check_nodes` (A) and `notify` (B) were run in the same session, so every ratio is a same-day pair. The
cell and its profile are those of round 1 (`warm_read_nochange` profile off; `warm_read_after_change` and `tree_rev` profile on).
All 38 calls (19 per host) kept all 3 runs, `signature_ok` 1, nothing excluded (`runs.csv`, columns `excluded`, `signature_ok`).
Every `runs.csv` is `data/<host>/matrix/<cell>_<setting>_<nodes>_<history>[_stamp]/runs.csv`; the figures below are the `median_ns`
column, from `summarize.py`.

**Mac**

| Cell, 16 000 x 10x | `full` | `check_nodes` (A) | `notify` (B) | B over A | B over `full` |
|:--|--:|--:|--:|--:|--:|
| `warm_read_nochange`, outside a git repository | 1 274.2 ms (1 276.4, 1 271.9, 1 274.2) | 207.6 ms (207.6, 207.5, 209.6) | 42 ns (42, 42, 20; the clock's tick is 41.7 ns) | 5.0 million x | 30.7 million x |
| `warm_read_nochange`, inside a git repository (the stamp is read) | not run (same as outside) | 205.7 ms (205.7, 196.5, 207.5) | **1.73 us** (1.71, 1.73, 1.79) | **119 000x** | 737 000x (full outside) |
| `warm_read_after_change` | 2 412.8 ms (2 412.8, 2 390.3, 2 440.8) | 1 329.3 ms (1 315.8, 1 329.3, 1 354.9) | 1 104.5 ms (1 099.3, 1 104.5, 1 113.8) | 1.20x | 2.18x |
| `tree_rev` | 1 296.4 ms (1 290.1, 1 296.4, 1 428.8) | 205.3 ms (205.7, 205.3, 204.7) | 2.81 ms (2.8, 2.8, 2.8) | 73x | 462x |

Files: `data/mac/matrix/warm_read_nochange_{full,check_nodes,notify}_16000_10/runs.csv`, `..._{check_nodes,notify}_16000_10_stamp/runs.csv`,
`warm_read_after_change_{full,check_nodes,notify}_16000_10/runs.csv`, `tree_rev_{full,check_nodes,notify}_16000_10/runs.csv`.

**Linux (`dlb2`)**

| Cell, 16 000 x 10x | `full` | `check_nodes` (A) | `notify` (B) | B over A | B over `full` |
|:--|--:|--:|--:|--:|--:|
| `warm_read_nochange`, outside a git repository | 635.8 ms (634.0, 635.8, 638.1) | 121.2 ms (120.9, 121.2, 121.4) | 175 ns (175, 176, 170) | 693 000x | 3.6 million x |
| `warm_read_nochange`, inside a git repository (the stamp is read) | not run (same as outside) | 120.7 ms (120.7, 120.6, 121.3) | **1.30 us** (1.30, 1.29, 1.32) | **93 000x** | 491 000x (full outside) |
| `warm_read_after_change` | 2 082.9 ms (2 067.7, 2 138.8, 2 082.9) | 1 533.7 ms (1 533.7, 1 524.9, 1 577.0) | 1 412.9 ms (1 407.5, 1 416.2, 1 412.9) | 1.09x | 1.47x |
| `tree_rev` | 665.1 ms (676.0, 663.9, 665.1) | 124.7 ms (124.7, 127.0, 124.6) | 2.77 ms (2.8, 2.8, 2.8) | 45x | 240x |

Files: as for the Mac, under `data/dlb2/matrix/`.

- **The design note's derived stamp costs were overestimates on both hosts that ran: measured 1.73 us on the Mac (derived 6 us) and
  1.30 us on Linux (derived 2.4 us).** The note's figures were what this section tests. Windows measured 340 us (derived 0.36 ms), below.
- **A inside a git repository costs what A costs outside** (205.7 against 207.6 ms on the Mac, 120.7 against 121.2 ms on dlb2): the
  two stats of the stamp are lost in A's own 120 to 200 ms.
- **`warm_read_after_change` gains little because the rebuild of the derived views is what it costs**, as A's report said: B's gain over
  A is the check A runs first (225 ms on the Mac, 121 ms on `dlb2`); what remains is the rebuild, 1 104 ms and 1 413 ms.
- **`tree_rev` is O(nodes) work on the cached state, not a check.** B removed A's check from under it; 2.8 ms is the hash of
  16 000 revisions on both hosts.

**Slopes**, `log10(median ns)` on `log10(nodes)` over 160, 1 600 and 16 000 nodes at 10x history, 3 runs each, `notify`, exploratory
(three points; the battery is the rerun's):

| Cell | Mac 160 / 1 600 / 16 000 | Mac slope | `dlb2` 160 / 1 600 / 16 000 | `dlb2` slope | Against 0.1 |
|:--|:--|--:|:--|--:|:--|
| `warm_read_nochange` | 41.0 / 41.0 / 41.5 ns | 0.00 | 172.5 / 171.0 / 175.0 ns | 0.00 | below (flat) |
| `warm_read_after_change` | 21.7 / 117.8 / 1 104.5 ms | 0.85 | 9.1 / 121.0 / 1 412.9 ms | 1.10 | above: the rebuild is linear in the campaign, and B does not touch it |
| `tree_rev` | 30.0 us / 292.4 us / 2.81 ms | 0.99 | 29.4 us / 276.9 us / 2.77 ms | 0.99 | above: linear by construction |

History 1 against 10x at 160 and 1 600 nodes (`warm_read_nochange`): Mac 41 against 41 ns at both; `dlb2` 271 against 172 ns at 160
(runs 271, 632, 240: one run of three is a warm-up outlier) and 172 against 171 ns at 1 600. Files: `data/<host>/matrix/*_notify_<nodes>_<history>/runs.csv`.

The slope that was B's to flatten, the warm read, is flat on both hosts. The two that are not are the rebuild's and the hash's, and
say what the next leaves own.

**Windows (`bic-msi`, NTFS)**, same method, `--origin real --av-state off` (nothing changed in Defender or CrowdStrike), medians of 3 runs, CPU busy 1 to 15 % (Windows has no load average; the `cpu_busy_pct` column), all 13 calls kept all 3 runs, `signature_ok` 1. `full` was not run here, as the coordinator ruled: A's report measured it on this host (`leaves/store_a_check/01-report.md`: 4 512.7 ms at 1 600 x 10x, 42 900 ms at 16 000 x 10x, the latter from `leaves/run_bicmsi/01-report.md` and not a same-session pair). Files under `data/bicmsi/matrix/`.

| Cell, Windows | `check_nodes` (A) | `notify` (B) | B over A |
|:--|--:|--:|--:|
| `warm_read_nochange`, 16 000 x 10x, inside a git repository | 528.8 ms (506.1, 584.0, 528.8) | **339.9 us** (458.1, 304.9, 339.9) | **1 556x** |
| `warm_read_nochange`, 1 600 x 10x, outside a git repository | 49.3 ms (48.0, 49.3, 49.9) | 300 ns (300, 200, 300; the clock's tick is 100 ns) | 164 000x |
| `warm_read_after_change`, 1 600 x 10x | 638.0 ms (650.0, 638.0, 622.0) | 610.6 ms (576.6, 611.0, 610.6) | 1.04x |
| `tree_rev`, 1 600 x 10x | 57.8 ms (57.8, 50.8, 57.9) | 1.1 ms (1.1, 1.1, 1.1) | 52x |

- **The Windows stamp read costs 340 us, as the note derived (0.36 ms)**: two `stat` calls at about 179 us each. It is the whole of B's warm read there, and still 1 556x under A's check at 16 000 nodes. Files: `warm_read_nochange_{check_nodes,notify}_16000_10_stamp/runs.csv`, `warm_read_nochange_{check_nodes,notify}_1600_10/runs.csv`, `warm_read_after_change_{check_nodes,notify}_1600_10/runs.csv`, `tree_rev_{check_nodes,notify}_1600_10/runs.csv`.
- **Slopes at two sizes only (160 and 1 600, `notify`; the 16 000 cells were not run, see below):** `warm_read_nochange` 100 ns then 300 ns (history 1: 50 and 50 ns), at the floor of the clock's 100 ns tick; `warm_read_after_change` 12.3 ms then 610.6 ms and `tree_rev` 23.5 us then 1.1 ms, the rebuild and the hash, linear in the campaign and above the 0.1 line, as on the other two hosts.
- **Not run on Windows:** the 16 000 x 10x `warm_read_after_change` and `tree_rev` cells (the grid has no `bicmsi` 16 000 profile-on cell, so they need `session`; my first `session` attempt failed on a read-only clone and the redo did not fit the 3 hour cap after the k probe took 80 minutes), the 16 000 warm read outside a git repository, and the three-size slope. The first attempt of the k probe also failed on the read-only master clone (`Access is denied`) and was redone with the read-only attribute cleared; the failed outputs were deleted, the Windows matrix of this section ran once.

## 4. The fallback's cost and the value of `BURST`

**Method.** The bench has no cell for a read after k changed names or after a burst, and the brief says to measure with what exists,
so this is the one scratch measurement, as A's report did for the stamp: a probe (a scratch crate, `~/.local/share/rdm-read-path/
store_b_notifications/probe/`, never in the worktree, built against a copy of the engine with `BURST` raised to 65 536 and the
`test-support` feature on) opens a handle on a fresh clone of the 16 000 x 10x master, rewrites k leaf files in place (the goal text
grows by a character), waits 150 ms on macOS, and times the next `read`, which re-reads or checks and rebuilds. Three modes: `reread`
(B, the names re-read), `burst` (B with a burst gap raised on the watcher, so A's check runs besides: the real fallback code), and
`check` (A, for the same k). Nine k from 1 to 15 199 (every leaf the campaign has), 3 reps each, one handle and one fresh clone per
mode. Medians of the 3 reps, in ms (`data/<host>/probe/k_{reread,burst,check}.csv`, the load before and after in each file):

| k changed files | Mac `reread` (B) | Mac `burst` (B, fallback to A) | Mac `check` (A) | Mac reread, less A | `dlb2` `reread` | `dlb2` `burst` | `dlb2` `check` | `dlb2` reread, less A |
|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| 1 | 1 141.7 | 1 833.3 | 1 315.2 | -173 | 1 432.7 | 1 639.4 | 1 552.4 | -120 |
| 16 | 1 159.3 | 1 484.6 | 1 350.5 | -191 | 1 427.1 | 1 553.2 | 1 552.9 | -126 |
| 128 | 1 156.5 | 1 494.4 | 1 345.5 | -189 | 1 433.3 | 1 555.8 | 1 561.8 | -129 |
| 512 | 1 159.3 | 1 476.5 | 1 374.1 | -215 | 1 434.1 | 1 573.0 | 1 569.9 | -136 |
| 1 024 | 1 200.7 | 1 443.4 | 1 394.2 | -193 | 1 453.0 | 1 594.6 | 1 597.0 | -144 |
| 2 048 | 1 257.9 | 1 512.3 | 1 452.2 | -194 | 1 494.2 | 1 648.4 | 1 648.5 | -154 |
| 4 096 | 1 372.0 | 1 707.0 | 1 569.8 | -198 | 1 613.8 | 1 742.3 | 1 737.2 | -124 |
| 8 192 | 1 626.4 | 1 903.9 | 1 829.2 | -203 | 1 812.6 | 1 926.0 | 1 926.1 | -114 |
| 15 199 | 2 111.7 | 2 423.7 | 2 314.0 | -202 | 2 104.2 | 2 250.1 | 2 246.6 | -142 |

- **A read after a burst costs A's check plus the rereads' decoding, and equals A's read**: the `burst` column follows the `check`
  column on both hosts (`dlb2`: within 7 ms of `check` from k = 16, 87 ms above at k = 1; the Mac: 49 to 149 ms above, 518 ms at k = 1, the first fallback
  of the run).
- **On both hosts B's reread never loses to A's check, at any k up to every leaf of the campaign**: it is 110 to 220 ms cheaper
  throughout, because the decode and the rebuild are the same in both and B skips A's listing and stats. There is no break-even
  below the size of the campaign.
- **Windows (`bic-msi`), 16 000 x 10x, same probe, one fresh clone per mode** (`data/bicmsi/probe/k_{reread,burst,check}.csv`, cpu busy 0 to 11 %). A read is 6 to 26 s there, the rebuild; medians of 3 reps in ms:

| k | `reread` (B) | `burst` | `check` (A) | reread less A |
|--:|--:|--:|--:|--:|
| 1 | 6 891 | 8 077 | 7 669 | -778 |
| 16 | 6 730 | 7 669 | 7 863 | -1 133 |
| 128 | 6 958 | 7 247 | 8 673 | -1 715 |
| 512 | 7 492 | 8 441 | 9 000 | -1 508 |
| 1 024 | 8 878 | 8 407 | 9 821 | -943 |
| 2 048 | 10 584 | 10 516 | 10 538 | +46 |
| 4 096 | 12 543 | 12 290 | 13 817 | -1 274 |
| 8 192 | 17 486 | 18 025 | 18 231 | -745 |
| 15 199 | 25 681 | 25 868 | 26 071 | -389 |

  B's reread is cheaper than A's check at eight of nine k, by 0.4 to 1.7 s, and level at k = 2 048 (+46 ms on a 10.5 s read, inside the spread of the reps); A's own warm check is 505 ms (`warm_ms` of `k_check.csv`), against 0.0003 ms for B. As on the other hosts, a read after a burst follows A's.
- **`BURST` stays at 2 048.** The rule is the lowest k where A's check wins on the slowest host. On none of the three hosts is there such a k: the Mac and `dlb2` by 110 to 220 ms throughout, Windows by up to 1.7 s except for a tie at 2 048. (The note's estimate that a reread of about 2 700 names costs what A's check does on Windows is not borne out.) The reason is in the comment of the constant (`watch/mod.rs`); at 2 048 names a handle holds about 200 KB. Raising it toward the size of the campaign is possible on this evidence and is the coordinator's call.
- The warm read after any of these (the second read of each pair) was warm again: `warm_ms` of the probe's first lines is 0.0000 to
  0.0002 ms, with no listing (`data/<host>/probe/k_*.csv`, second line).

**The macOS delivery window** (the probe's `window` mode: a change to one leaf of a 160-node campaign through an open handle, the
read polled until it sees it): three runs of 300 changes each, nothing missed in 900. Median (p50) 12.24, 12.24 and 12.25 ms; p90 12.28,
12.32 and 12.29 ms; maximum 12.32, 12.37 and 12.50 ms (`data/mac/probe/window.txt`; load average 3.0 to 3.4). **Beside the warm read
(1.73 us), the change is seen about 12.2 ms after it is made, and never later than 12.5 ms in these 900.** The first change after a
208 000-file working copy was made is the exception: `late` mode, three fresh clones of the 16 000 x 10x master (`data/mac/probe/late.txt`):
the first change was not seen at 100 ms and was seen within the next second, in every clone; the next seven changes were seen within 100 ms.

## 5. Findings

1. **Host gap, now closed: `bic-msi` lacked `jq`, and one engine test needs it.** `store::rev_tracks_value_not_formatting` (`store.rs:414`) starts `jq`; on `bic-msi` it failed with `program not found` and the rest of the suite passed (section 2). The coordinator ruled it a known host gap (the test passes on the CI Windows runner, which has `jq`) and had Windows measured with it red; Eliott then installed a standalone `jq.exe` in `.cargo\bin`, and the same test, run again from the existing build, passes. Nothing was changed in the test or the host settings by me. The engine suite is green on all three OS.
2. **The macOS delivery delay measured 12.2 ms this round, not the 21 ms of round 1.** Through the engine (a 160-node campaign, 3 runs
   of 300 rewrites) the delay from the write's return to the read that sees it is a median of 12.24 to 12.25 ms and a maximum of
   12.32 to 12.50 ms, nothing missed (`data/mac/probe/window.txt`); round 1's 21 ms cannot be traced (its rows were lost) and is
   not reproduced, so `store.md` now says 12.2 and 12.5 ms. What was reproduced: **the first change after a 208 000-file working
   copy was made is not delivered within 100 ms** (seen within 1 s; `data/mac/probe/late.txt`, three fresh clones), so right after a
   bulk change the bound is not 12 ms and I cannot give one. Eliott's ruling (I10 holds up to the delivery window on macOS) stands as
   written; keeping or tightening it is his.
3. **The bench's changed-file cell could not run on the Mac under B without a wait** (round 1, commit 6ab9144f; all nine rows of this round's Mac matrix and of the `dlb2` one were kept): its timed read follows the harness's own write at once, so the
   read found nothing and every row was excluded as a signature mismatch (`read: 1, 0; stat: 1, 0`), and with a 100 ms wait it still failed
   for the first change after the working copy. The untimed arm step now waits 2 s on macOS under `notify` (commit 6ab9144f); with it
   all nine rows kept (3 sizes, 3 runs). The window is measured on its own, section 4's probe and finding 2.
4. **A recovery the handle runs itself had to be told to the watcher.** On macOS a write that redoes an interrupted operation changes
   files whose events arrive 20 ms later, so the next read missed them (the `a_write_recovers_an_interrupted_operation...` row of the
   oracle failed under B with a `name_collision`). Now a recovery that redid a write makes the next read run A's check
   (`Entries::changed_unreported`), and `Entries::forget`, which a failed write calls, tells the watcher the path. Neither
   is in the design note; both are inside its rules (a gap runs A's check).
5. **A write's checks on macOS: closed by decision 5 (commit `703e0cce`).** Replay by `op_id` and `expected_tree_rev` over untouched
   nodes use the revalidation under the lock, which under B on macOS would be as late as a read, so a retry that followed the first
   write within the delivery delay could have written twice instead of replaying. Eliott ruled (design note, decision 5) mutation
   correctness over latency: under `notify` on macOS `Store::refresh_for_write` runs A's check (`revalidate_nodes`) in place of the
   drain; Linux and Windows are unchanged. `store.md` section Cache says so. Guard row: `a_replayed_op_id_is_found_after_another_process_wrote_it`
   (`tests/cache.rs`, strengthened in `72e615d7`: the retry follows the child's last write inside the FSEvents window). **Seen red** on the
   Mac with `refresh_for_write` reverted to `refresh()` (the macOS condition made false): the row fails, 3 runs of 3; restored, it passes.
6. **A failed reread leaves the next read to run A's check** (`Watch::unsettled`), because the names were taken and the entry dropped;
   without it a file that does not decode would be missing from the cache and the read would succeed. Not in the note.
7. **No bench cell exists for a read after k changed names or after a burst;** section 4 is a scratch probe, as A's stamp
   measurement was. If those reads are wanted in the battery, the cell goes through the coordinator.

## 6. Verdict against R08 section 3

B is kept when its real ceiling is 2x or more on the warm read on every OS and the Linux fix shows zero missing files (both settled
by the preconditions of this leaf), and its oracle passes on three OS.

| OS | Warm read gain, B over A (inside a git repository) | Oracle | Verdict |
|:--|:--|:--|:--|
| macOS | 119 000x (5.0 million x outside one); 737 000x over `full` | green in round 1 and the fix round; not rerun here. The macOS write exposure is closed by decision 5 (`703e0cce`), its guard row seen red | **kept** |
| Linux | 93 000x (693 000x outside one); 491 000x over `full` | `dlb2`: 72 passed, 0 failed, including the `git checkout` into a new record directory | **kept** |
| Windows | 1 556x (340 us against 528.8 ms, at 16 000 nodes); `full` not run (A's report holds it) | `bic-msi`: 72 passed, 0 failed, 2 ignored once `jq` was installed (first run 71 + 1 red for the missing `jq`); `notify` 4 passed | **kept** |

For the next leaves: the warm read is flat and tiny on all three hosts, so the rest of a read is the rebuild (option E and the
rebuild leaves), and the delivery delay on macOS is what an agent notices first. The snapshot option's readers can rely on
`Reported`'s surface (`Backend::open`, `drain`, the gap set) if they share one watcher between handles.

## 7. Commands

Per host, `RDM_BENCH_SHA` is `be62ca6ffc1b` (head `be62ca6f`), `RDM_BENCH_RUSTC` the host's `rustc --version`, `RDM_BENCH_HOME` the
bench home (on `dlb2` a scratch home with the masters copied in; the Mac's `~/rdm-bench-home`), release binaries of `-p rdm-bench`
(`--features profile` for the profile-on cells), one call per row of `data/table_<host>.tsv` in that seeded shuffled order, by
`data/run_matrix.sh` (the exact calls, the scratch `git init` for the stamp rows, the log lines with the load):

```
rdm-bench matrix --host <mac|dlb2> --cell <warm_read_nochange|warm_read_after_change|tree_rev> --nodes <160|1600|16000> --history <1|10> \
  --runs 3 --read-setting <full|check_nodes|notify> --origin <pilot --ignore-builders|real> --filesystem <apfs|ext4> --av-state na \
  --out <dir> --accept-projection
```

The probe (`window DIR REPS`, `late DIR`, `k DIR MODE K,K,K REPS`) is in `~/.local/share/rdm-read-path/store_b_notifications/probe/`,
built in a scratch copy of the source with `BURST` raised to 65 536 (`cargo build --release --offline -p b-probe`). Mac: `k` on
a `cp -cR` clone of the 16 000 x 10x master per mode, `window` 3 x 300 on a 160-node clone, `late` on three clones. Windows: `data/bicmsi/drv_builds_matrix.ps1` (builds, masters copied with `robocopy`, the matrix calls of `data/bicmsi/table_bicmsi.tsv`, the two stamp calls) and `data/bicmsi/drv_kprobe.ps1` (the k probe, one fresh clone per mode; its `session` section never produced data and was stopped by PID), launched detached through `launch_bic.sh`. Tests: `cargo test -p rdm-engine
--locked` on `dlb2` and `bic-msi` from a scratch copy of `git archive be62ca6f`, one target under the host scratch.

## What was deleted and what was left

Deleted this round: on `dlb2` the whole `~/rdm-redesign/store_b_notifications` (3.1 GB: source, target, binaries, the home with the copied masters, outputs); on `bic-msi` the whole `%USERPROFILE%\rdm-redesign\store_b_notifications` (source, target, the home with the copied masters, binaries, outputs) twice (after the test run and after the measurement), and the `sbn_del.exit` markers; on the Mac the scratchpad directories (source tarballs, probe tree, binaries, clones, outputs) and the probe's artifacts in the shared target. Left on purpose: the state notes and the probe source under `~/.local/share/rdm-read-path/store_b_notifications/`, and on the Mac `~/rdm-bench-home` as it was (masters and working copies of the matrix, shared with the other leaves). On `dlb2` and `bic-msi` the shared `~/rdm-bench-home` (and on dlb2 `~/gen16k*`) were not touched: the masters were copied from it, read only.
