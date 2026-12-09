# store_a_check: report (option A, check fewer files, in the store)

**What this means for the next step.** Option A, the read setting `check_nodes`, is kept. A warm read with no change
is 5.3x to 5.9x faster than today's full check at 16 000 nodes with 10x history on the Mac and on Linux (154 ms against
858 ms on the Mac, 119 ms against 634 ms on dlb2), and about 85x faster on Windows at 1 600 nodes (53 ms against 4.5 s). On the Mac
and on Linux it is within 1.03x and 1.15x of the ceiling the architecture report set, after one fix found by this
measurement (section 4). Two costs remain that A cannot remove: a read after a change still rebuilds the derived views
(767 ms of 980 ms on the Mac), and every `git add`, `git commit`, `git checkout` and the first `git status` makes the
next read of every handle a full check at today's price (section 5). B and E are still needed for the flat-cost line
and for 300 reads/s; A does not meet either, as report 07 said it could not. The Windows read is correct and fast, but its
listing stage is about 7x slower inside the engine than the listing cell measures on its own, and that is not explained (section 4).

## Delivered

| Commit | Subject |
|:--|:--|
| 06b7100e | `docs(reports): design option A in the store` (accepted with rulings) |
| e8f507fb | `feat(rdm-engine): check only the node files under the A read setting`: `ReadPath::CheckNodes`, `Fs::list_dir_stat`, the git stamp, `read_verified`, the history guard, `tests/check_nodes.rs`, `store.md` section Cache |
| b7b7b0c7 | `fix(rdm-bench): count the listing with metadata and follow the read setting` |
| 0bdffa07 | `perf(rdm-engine): skip the id filter and the merge when no history name changed` (found by this measurement) |

## Method

- **Cells and sizes.** `warm_read_nochange`, `warm_read_after_change` and `tree_rev` under `--read-setting full` and `--read-setting check_nodes`, and the ceiling cells `ceiling_list_only` and `ceiling_list_stat_nodes` (also `ceiling_list_with_meta` on Windows). 16 000 x 10x on the Mac and dlb2, 1 600 x 10x on all three hosts and the only size on Windows. 3 runs per cell, `rdm-bench matrix`, one call per (cell, setting, size) in a seeded shuffled order, masters reused across calls.
- **Builds.** Two release binaries per host from the same commit (0bdffa07, harness_sha `0bdffa07477b`): profile-on (stage profile, and the ceilings, about 5% heavier and uncorrected) and profile-off (the headline warm reads). The first build of A (b7b7b0c7, harness_sha `b7b7b0c70b03`) was measured on dlb2 and bic-msi and the Mac only for `tree_rev`, and is kept below as the "before" of section 4.
- **Hosts, in order.** Mac, dlb2, bic-msi (detached, one heavy job per host). Mac: M3 Pro, APFS, `--origin pilot` with `--ignore-builders`, because the harness refused a real run while another team's `cargo test` ran on the host (it refuses any `cargo`, `rustc` or `generate`; the rule is to keep only our own builders off). dlb2: ext4, `--origin real`. bic-msi: NTFS, `--origin real`, `--av-state off` as the earlier runs on that host recorded (I changed no Defender setting; CrowdStrike untouched).
- **Load, recorded as a covariate, never waited for.** Mac `load_avg_1m` 3 to 9 in nearly all rows, 21 to 32 in the first `tree_rev` call; dlb2 1.0 to 1.4; bic-msi `cpu_busy_pct` 1 to 9. The Mac's `full` 1 600 profile-off median (180 ms, runs 180, 269 and 83) is load noise; the profile-on rows (78 ms) are the ones used.
- **Was the git stamp found in these runs? No, in every main run it was `None`.** The campaign copies live under a bench home with no `.git` in any ancestor, which I checked on all three hosts (`.git` looked for in each parent of the home). So the two stats of the stamp are not in the numbers of section 3. **One run had it:** the Mac with the home inside a scratch `git init` (one marker file committed, no campaign files added), 16 000 x 10x, `check_nodes`, 3 runs: profile-on 153.4 ms (runs 166.8, 153.1, 153.4) against 153.9 ms outside a repository; profile-off 182.0 ms at load 4 to 5 against 153.9 ms at load 3.5 to 4.3. The profile-on pair is indistinguishable, the profile-off difference follows the load, and the stamp is two `stat` calls. In dlb2's probe (section 5) the warm read was 118.8 to 119.2 ms with the stamp present, against 119.1 ms without.
- **Scratch data** (runs.csv and stages.csv of the matrices) stayed in the scratchpad and is not study data: no row went into `crates/rdm-bench/study/data`.

## 1. The warm read, with no change (headline)

Medians of 3 runs, milliseconds. "Ceiling" is `ceiling_list_only` plus `ceiling_list_stat_nodes` of the same host, same day, profile-on (their sum double counts the node listing). Gain is `full` over `check_nodes`, same build.

| Host, size | `full` | `check_nodes` | Gain | Ceiling | `check_nodes` over ceiling | Build |
|:--|--:|--:|--:|--:|--:|:--|
| Mac, 16 000 x 10x | 857.9 | 153.9 | 5.6x | 150.1 (103.7 + 46.4) | 1.03x | off |
| Mac, 16 000 x 10x | 901.9 | 153.9 | 5.9x | 150.1 | 1.03x | on |
| Mac, 1 600 x 10x | 77.8 | 14.9 | 5.2x | 22.6 (19.5 + 3.2, under load) | 0.66x | on |
| dlb2, 16 000 x 10x | 633.9 | 119.1 | 5.3x | 103.1 (84.0 + 19.0) | 1.15x | off |
| dlb2, 16 000 x 10x | 653.7 | 118.9 | 5.5x | 103.1 | 1.15x | on |
| dlb2, 1 600 x 10x | 44.1 | 8.4 | 5.3x | 8.4 (6.6 + 1.7) | 1.00x | off |
| bic-msi, 1 600 x 10x | 4 512.7 | 52.2 | 86x | 43.5 (8.8 + 34.7, stat form); 7.9 (`ceiling_list_with_meta`) | 1.20x; 6.7x | off |
| bic-msi, 1 600 x 10x | 4 410.2 | 53.6 | 82x | same | 1.23x; 6.8x | on |

The runs of each cell are within 2% of their median except where the Mac's load shows (full, profile-off, 1 600). Signature checks: every kept row has `signature_ok` 1, so each cell made exactly the calls its expectation names (the fix of commit b7b7b0c7).

**Other read paths, profile-on, medians of 3:**

| Path | Mac 16 000 | dlb2 16 000 | bic-msi 1 600 |
|:--|:--|:--|:--|
| `tree_rev`, `full` then `check_nodes` | 861 then 229 (load 21 to 32 in that row, not used for a ratio) | 659 then 121 (5.4x) | 3 724 then 50 (74x) |
| `warm_read_after_change`, `full` then `check_nodes` | 1 754 then 980 (1.8x) | 2 075 then 1 541 (1.3x) | 4 331 then 674 (6.4x) |

A read after a change is bound by the rebuild of the derived views, not by the check: on the Mac `entries.build` is 767 ms of the 980 (the reverse index alone is the largest part, 807 ms of the build on dlb2). That is the path D, B and the later redesign leaves see, not A.

## 2. Per-stage gap to A's ceiling (16 000 x 10x, milliseconds per read, profile-on)

| Stage | dlb2 first build (b7b7b0c7) | dlb2 after the fix (0bdffa07) | Mac after the fix | bic-msi after the fix, 1 600 |
|:--|--:|--:|--:|--:|
| Whole read (`entries.revalidate`) | 305 | 119.0 | 154.3 | 69.1 (mean; median of the cell 53.6) |
| Listing, 3 directories (`list_dir`) | 75.7 | 74.6 | 102.4 | 62.9 |
| Stat of the node files (`stat`, 16 000 or 1 600) | 18.5 | 18.6 | 40.7 | listing carries it |
| Id syntax filter of the 208 000 names | 78.7 | 0 on the usual read | 0 | 0 |
| Name merge loop of the 192 000 history names | 129.7 | 0 on the usual read | 0 | 0 |
| Remainder (allocation of the name vectors, the equality walk, node merge) | 2 | 25.7 | 11.2 | 6.2 |
| Ceiling (list_only + list_stat_nodes) | 103.1 | 103.1 | 150.1 | 43.5 |
| Read over ceiling | 2.96x | 1.15x | 1.03x | 1.23x (median) |

- **The name merge was the gap, and it was not in the ceilings.** The first build left A at 305 ms on dlb2, 3x its ceiling. A scratch span split (not committed, run on dlb2) put 96 ms in the file-system calls, 79 ms in the id filter and 130 ms in the merge loop. Commit 0bdffa07 makes the usual read, which finds exactly the history names it holds, compare the two sorted name lists once and return; a read that finds a new or missing name takes the old path. Result: 305 to 119 ms on dlb2, within 1.5x of the ceiling. The Mac's first build was not measured beyond `tree_rev`, so its gap before the fix is not reported.
- **Mac and Linux gap after the fix:** 3% and 15% over the ceiling, explained by the remainder row (allocating a 208 000-name vector per read, the single comparison walk, and dropping the vector).
- **Windows gap: not explained.** The engine's listing, three calls, costs 63 ms at 1 600 x 10x (mean per read; the stat is inside the node listing), against 8.8 ms for `ceiling_list_only` and 7.9 ms for `ceiling_list_with_meta`, which list the same directories through the same `Fs`. The total, 53.6 ms (median), is 1.2x the stat-form ceiling sum and 6.7x the listing-form cell. I did not establish why the listing is slower inside a read than in its cell on this host; it is the one flagged cost left, and the Windows CI runner is the second host that can show it. Per the rule, I do not argue it away: against today's 4.4 s it is 82x, and against what the listing form should cost it is a gap of about 45 ms.

## 3. A's cost after a git operation

### 3.1 The cost of one stamp move

A scratch probe, not committed, run on the real 16 000 x 10x campaign inside a scratch `git init`: open a `check_nodes` handle, read twice, then 3 times: time a warm read, `git add` a new file (writes the index), time the first read after it, time the next read. Release build. Milliseconds.

| Host | Warm read | First read after an index write (3 runs) | Next read | Extra per move | Full read, same session |
|:--|--:|:--|--:|--:|--:|
| Mac | 149.4 to 159.6 | 945.2, 826.4, 938.5 | 149.4, 151.2, 158.7 | about 790 | 960 to 1 082 |
| dlb2 | 118.8 to 119.2 | 597.7, 599.5, 600.3 | 119.1, 119.9, 119.6 | about 480 | 599 to 600 |

A stamp move costs one full verification, at today's price, in every handle that reads next, and the read after it is warm again. The probe also shows the stamp is found in a repository: without it the first read after `git add` would have been 119 ms.

### 3.2 Which everyday commands move the stamp

Real git on a small campaign with history, one `check_nodes` handle open, the signature of `.git/HEAD` and `.git/index` compared before and after each command (the same two files the stamp holds), Mac (Apple git 2.50) and dlb2 (git 2.43), identical on both. In the first version of this table I read it through history reads, which a racy history file also causes; the direct comparison replaced it.

| Command | HEAD moved | Index moved (a stamp move) |
|:--|:--|:--|
| `git log`, `git diff` (clean or after a node edit), `git branch x`, `git fetch` (nothing new, or a new upstream commit) | no | no |
| `git status` on a tree where no node was changed after the store edited it | no | no |
| `git status`, the first one on a clean tree whose files were written after the index | no | **yes** (it refreshes the index's stat data) |
| `git status` after the store edited a node | no | no |
| `git status` after `touch` of a node (mtime only), and again after it | no | **yes**, both |
| `git add -A` | no | **yes** |
| `git commit` | no | **yes** |
| `git status` after `git add` and after `git commit` | no | no |
| `git checkout -b y`, `git switch main` | **yes** | **yes** |

So the moves come from `add`, `commit`, branch changes, and any `git status` that has stat data to refresh: an agent's edit, add, commit cycle makes two moves (add and commit), plus one for a first status after a pull or checkout. `fetch`, `log` and `diff` make none.

### 3.3 What that does to A's steady state

I did not measure how often agents run these commands: no session log of git commands against reads exists here, and I will not invent one. What I measured is the cost of a move (section 3.1) and which commands cause one (section 3.2), so A's steady state is a mix, not a constant: the mean read is `A + p x extra`, where p is the share of reads that are the first after a move.

| p (reads that follow a move) | Mac mean read, gain over full 858 | dlb2 mean read, gain over full 634 |
|:--|:--|:--|
| 0 (steady, section 1) | 154 ms, 5.6x | 119 ms, 5.3x |
| 1 in 60 (one move a minute at 1 read/s) | 167 ms, 5.1x | 127 ms, 5.0x |
| 1 in 10 | 233 ms, 3.7x | 167 ms, 3.8x |
| break-even for a 2x gain | p = 0.35 | p = 0.41 |
| 1 (a move before every read) | 944 ms, 0.9x | 599 ms, 1.06x |

The rule that holds: A beats the 2x line while fewer than about one read in three follows an index write. With 30 handles, each move costs every handle its own verification: about 24 s of CPU on the Mac per move (30 x 0.79 s, derived). If the real mix has a move before more than a third of the reads, A's gain on the warm read falls below 2x and B (which does not need the stamp to be exact, but needs its own fallback) must carry the load. That mix is the open measurement.

## 4. The history guard, the listing guard, and the tests

Seen red (section "Delivered", commit e8f507fb, and repeated here): the stamp never moving (history test fails on its first row), a relative gitdir resolved wrongly (worktree test fails for the relative case), and the stat confirmation removed (stale listing test fails), on the Mac and on bic-msi. On the Linux host (dlb2, git 2.43): `--test cache` 8 passed and `--test check_nodes` 4 passed, so every real-git class made the stamp move on Linux as well; the same two files pass on bic-msi (Windows, git 2.36) after the fix of commit 0bdffa07. The stamp moved for every real-git class on all three hosts. CI on the three OS is not available until the coordinator pushes.

## 5. Gates

| Gate | Result |
|:--|:--|
| [static] Design note with the coordinator's go | done (06b7100e, accepted with rulings) |
| [run] I10 oracle passes for A over every change class P5 found, deferred rows asserted after the next git operation or `read_verified` | pass on the Mac, dlb2 and bic-msi (local runs); 13 real-git rows plus the hand edit; CI on three OS pending the push |
| [run] A same-name rewrite of a history file is detected by the next git operation or `read_verified`, seen red with the guard removed | pass, red seen on the Mac and bic-msi |
| [run] Windows: listing metadata current or caught by the one-stat confirmation, seen red with the confirmation removed, on the CI runner and bic-msi | red seen on the Mac (injected stale listing) and bic-msi; the CI Windows runner pending the push; the 100 renames on real NTFS passed on bic-msi |
| [run] Warm read and warm read with no change at 16 000 x 10x, 3 runs per host, within 1.5x of the ceiling or the gap explained by stage | Mac 1.03x, dlb2 1.15x (the gap by stage in section 2); Windows 1 600 only: 1.2x of the stat-form ceiling and 6.7x of the listing-form cell, the second not explained |
| [static] `store.md` section Cache states the narrowed promise in Eliott's words | done (e8f507fb) |
| [run] `cargo test --workspace --locked` and `cargo test -p rdm-engine --features profile --locked` | the engine suites pass with and without `profile`; the workspace has **one red test**, `matrix::tests::the_grid_has_its_cells_per_host_and_build` in `crates/rdm-bench/src/matrix.rs` ("read_setting's allowed values are ReadPath::ALL"), because `dictionary.json` does not list `check_nodes` yet; the coordinator grants the edit when the ceilings leaf merges, and no workaround is committed |
| [static] Verdict against report 08 section 3 | see below |
| [run] `hygiene.py store_a_check` | `hygiene ok` (see Notes) |
| [static] A fresh verifier attacks the output | not run; the coordinator's step |

**Verdict against report 08, section 3: A is kept.** Report 08 keeps A when the oracle passes on three OS and the same-name rewrite is caught at the next git operation or `read_verified`, and drops it when the oracle fails and the guard cannot be fixed. Both keep conditions hold on the three hosts here, and the CI runs on the three OS are pending the push. Section 3.3 is a condition on the keep, not a reason against it: A's warm gain is 5x only while index writes are rare.

## Findings

1. **A's first build left 66% of its time outside its ceiling.** The ceiling cells time the listing and the stat, not the 208 000-name filter and merge the engine did around them. The fix (0bdffa07) and the table of section 2 are the evidence. Any later leaf that quotes a ceiling for a path should also name the work around the system calls.
2. **Every stamp move costs every handle a full verification** (section 3). B's design must say how it composes with it: a notification-driven read can replace the stamp, but the history guard it replaces must be as strong.
3. **`git status` is not read-only for the stamp.** It rewrites the index when stat data is stale; a monitoring loop that runs `git status` can therefore make every read full. The first run of `git status` after a checkout does it once, a status after a mtime-only change does it each time. If agents or an IDE poll `git status`, p in section 3.3 is high.
4. **Windows listing inside the engine is about 7x its cell** (section 2); cause not established.
5. **Report 07's wording "reported as a diagnostic naming the file"** (section 5 of the architecture report) is a defect, as the coordinator ruled: a record that does not decode keeps failing the read; A does not soften it.
6. **Other teams' `cargo` or `rustc` jobs make the harness refuse real Mac runs** (`--ignore-builders` is accepted only for non-real origins): on a shared Mac with other agents the real-origin matrix cannot run unless the machine is quiet. For this leaf the Mac rows are `origin = pilot`.
7. **The cell `warm_read_after_change` changes `entries.build` as much as the check**: any leaf that wants to claim a gain on it must look at the reverse index build (800 ms at 16 000 x 10x on dlb2).

## Notes

- `uv run crates/rdm-bench/study/hygiene.py store_a_check`: `hygiene ok`. The study contract check was not run on new data because none was produced into `crates/rdm-bench/study/data`; the manifest check in the spec runs unchanged on the committed manifest.
- **Left behind: nothing.** The scratch probe (`crates/rdm-engine/examples/stamp_probe.rs`) and the frequency test (`tests/stamp_moves.rs`) were never committed and were deleted from the worktree after use.
- **Deleted:** the worktree `target` directory; the scratchpad directory (matrix outputs, masters, copies, binaries); on dlb2 the whole `~/rdm-redesign/store_a_check` (3.4 GB: source, target, binaries, masters, outputs, the probe copy); on bic-msi the whole `%USERPROFILE%\rdm-redesign\store_a_check` (source, target, binaries, masters, outputs). Nothing of dlb2's `~/gen16k*` or of other leaves' directories was touched.
