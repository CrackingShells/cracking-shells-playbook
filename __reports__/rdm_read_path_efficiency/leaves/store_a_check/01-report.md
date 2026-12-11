# store_a_check: report (option A, check fewer files, in the store)

**What this means for the next step.** Option A, the read setting `check_nodes`, is kept on all three OS. A warm read with no change
is 5.3x to 5.9x faster than today's full check at 16 000 nodes with 10x history on the Mac and on Linux (154 ms against
858 ms on the Mac, 119 ms against 634 ms on dlb2), and about 85x faster on Windows, both at 1 600 nodes (53 ms against 4.5 s) and
at 16 000 (488 ms against a 42.9 s baseline from `leaves/run_bicmsi/01-report.md`, 88x; the two are not a same-session pair, and the consistent check is the same-day 1 600 pair, 86x). Against the ceilings of report 07 it is within 1.03x on
the Mac, 1.15x on Linux and 1.13x on Windows at 16 000, after one fix found by this measurement (section 2). Two costs
remain that A cannot remove: a read after a change still rebuilds the derived views (767 ms of 980 ms on the Mac), and every
`git add`, `git commit`, `git checkout` and the first `git status` after a change makes the next read of every handle a full check at
today's price (section 3). B and E are still needed for the flat-cost line and for 300 reads/s; A does not meet either, as
report 07 said it could not. One Windows flag stays open and is named in section 2: at 1 600 nodes the engine's listing of the history directories costs
about 6x per name what the standalone listing cell costs in the same size.

## Delivered

| Commit | Subject |
|:--|:--|
| 06b7100e | `docs(reports): design option A in the store` (accepted with rulings) |
| e8f507fb | `feat(rdm-engine): check only the node files under the A read setting`: `ReadPath::CheckNodes`, `Fs::list_dir_stat`, the git stamp, `read_verified`, the history guard, `tests/check_nodes.rs`, `store.md` section Cache |
| b7b7b0c7 | `fix(rdm-bench): count the listing with metadata and follow the read setting` |
| 0bdffa07 | `perf(rdm-engine): skip the id filter and the merge when no history name changed` (found by this measurement) |
| 1111ac5d | `fix(rdm-engine): pass over stray names in the check_nodes name check, find the git stamp through a symlink` (verifier findings 1 and 2) |

## Method

- **Cells and sizes.** `warm_read_nochange`, `warm_read_after_change` and `tree_rev` under `--read-setting full` and `--read-setting check_nodes`, and the ceiling cells `ceiling_list_only` and `ceiling_list_stat_nodes` (also `ceiling_list_with_meta` on Windows). 16 000 x 10x on all three hosts and 1 600 x 10x on all three (Windows at 16 000 is described in section 1). 3 runs per cell, `rdm-bench matrix`, one call per (cell, setting, size) in a seeded shuffled order, masters reused across calls.
- **Builds.** Two release binaries per host from the same commit (0bdffa07, harness_sha `0bdffa07477b`): profile-on (stage profile, and the ceilings, about 5% heavier and uncorrected) and profile-off (the headline warm reads). The first build of A (b7b7b0c7, harness_sha `b7b7b0c70b03`) was measured on dlb2 and bic-msi and the Mac only for `tree_rev`, and is kept below as the "before" of section 4.
- **Hosts, in order.** Mac, dlb2, bic-msi (detached, one heavy job per host). Mac: M3 Pro, APFS, `--origin pilot` with `--ignore-builders`, because the harness refused a real run while another team's `cargo test` ran on the host (it refuses any `cargo`, `rustc` or `generate`; the rule is to keep only our own builders off). dlb2: ext4, `--origin real`. bic-msi: NTFS, `--origin real`, `--av-state off` as the earlier runs on that host recorded (I changed no Defender setting; CrowdStrike untouched).
- **Load, recorded as a covariate, never waited for.** Mac `load_avg_1m` 3 to 9 in nearly all rows, 21 to 32 in the first `tree_rev` call; dlb2 1.0 to 1.4; bic-msi `cpu_busy_pct` 1 to 9. The Mac's `full` 1 600 profile-off median (180 ms, runs 180, 269 and 83) is load noise; the profile-on rows (78 ms) are the ones used.
- **Was the git stamp found in these runs? No, in every main run it was `None`.** The campaign copies live under a bench home with no `.git` in any ancestor, which I checked on all three hosts (`.git` looked for in each parent of the home). So the two stats of the stamp are not in the numbers of section 3. **One run had it:** the Mac with the home inside a scratch `git init` (one marker file committed, no campaign files added), 16 000 x 10x, `check_nodes`, 3 runs: profile-on 153.4 ms (runs 166.8, 153.1, 153.4) against 153.9 ms outside a repository; profile-off 182.0 ms at load 4 to 5 against 153.9 ms at load 3.5 to 4.3. The profile-on pair is indistinguishable, the profile-off difference follows the load, and the stamp is two `stat` calls. In dlb2's probe (section 5) the warm read was 118.8 to 119.2 ms with the stamp present, against 119.1 ms without.
- **Traceability: no raw row survives.** The runs.csv and stages.csv of the matrices, and the session outputs of Windows, stayed in the scratchpad and on the host scratch directories, and were deleted with them; none was committed, and none went into `crates/rdm-bench/study/data`. The tables above are medians copied from those files at the time. To reproduce a table (`RDM_BENCH_HOME` a scratch directory, `RDM_BENCH_SHA` the commit measured, `RDM_BENCH_RUSTC` the rustc, release binary of `-p rdm-bench`, with `--features profile` for the profile-on rows):
  - Section 1, Mac and dlb2, each size and build: `rdm-bench matrix --host <host> --cell warm_read_nochange --nodes <1600|16000> --history 10 --runs 3 --read-setting <full|check_nodes>`, and the same with `--cell tree_rev` and `--cell warm_read_after_change`; the ceilings with `--cell ceiling_list_only`, `--cell ceiling_list_stat_nodes` (profile-on binary; no `--read-setting`). The Mac adds `--origin pilot --ignore-builders`, bic-msi 1 600 `--av-state off`.
  - Section 1, bic-msi at 16 000: `rdm-bench session --campaign <copy> --master <master> --cells warm_read_nochange,ceiling_list_only,ceiling_list_stat_nodes,ceiling_list_with_meta,warm_read_after_change --read-setting check_nodes --warmup 2 --k 10`, three sessions, a fresh copy of the 16 000 x 10x master each.
  - Section 2: the profile-on matrix call above, read in `stages.csv`.
  - Section 3: not a harness table; the probe was a scratch example reading `.git/HEAD` and `.git/index` signatures around real git commands, deleted after use.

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
| bic-msi, 1 600 x 10x | 4 512.7 | 52.2 | 86x | 43.5 (`ceiling_list_only` 8.8 + `ceiling_list_stat_nodes` 34.7, the stat form); 7.9 (`ceiling_list_with_meta`, the listing form) | 1.20x of 43.5; 6.7x of 7.9 | off |
| bic-msi, 1 600 x 10x | 4 410.2 | 53.6 | 82x | same | 1.23x of 43.5; 6.8x of 7.9 | on |
| **bic-msi, 16 000 x 10x** | 42 900 (`leaves/run_bicmsi/01-report.md`: median of 16, aged 16k; not rerun, not a same-session pair) | **488.3** (runs 488.3, 661.2, 419.7) | 88x (not same-session; 86x at 1 600, same day, is the consistent check) | 455.8 (`ceiling_list_with_meta`); 502.5 (`ceiling_list_only`); 3 368 (`ceiling_list_only` + `ceiling_list_stat_nodes` 2 866.1, the stat form) | **1.07x** of 455.8; 0.97x of 502.5; 0.14x of 3 368 | off |
| **bic-msi, 16 000 x 10x** | 42 900 | **515.4** (runs 515.4, 603.1, 479.6) | 83x | same | **1.13x** of 455.8; 1.03x of 502.5; 0.15x of 3 368 | on |

**Windows at 16 000 x 10x, how it was run.** The profile-on matrix of this binary has no bic-msi 16 000 cells (the ceilings leaf's exception is not merged: `matrix` answered "no cells match the filters"), so the cells ran through the harness's own single-session entry, `rdm-bench session --campaign <copy> --master <master> --cells ... --read-setting check_nodes --warmup 2 --k 10`: 3 sessions, one handle open per session shared by its five cells (so one 199 s open per session), a fresh robocopy of the 16 000 x 10x master for each (about 8 min), the four read-only cells in a seeded random order and `warm_read_after_change` last (it writes). The profile-off `warm_read_nochange` was accepted by the matrix and ran as 3 matrix runs (`--origin real`, `--av-state off` as for the other bic-msi runs). Same binaries as the other hosts (harness_sha `151983b18dcf`, the code of 0bdffa07). `cpu_busy_pct` 1.9 to 7.2 in every run; `signature_ok` 1 on the matrix runs; the session prints no signature check, and the cells made the calls their expectation names (list_dir 30 for 10 reads, stat 0 in the warm read). Medians over the 3 sessions: `warm_read_nochange` 515.4 ms (515.4, 603.1, 479.6), `warm_read_after_change` 8 245 ms (7 521, 11 317, 8 245), `ceiling_list_only` 502.5 (502.5, 90.1, 536.8), `ceiling_list_stat_nodes` 2 866 (2 737, 2 866, 2 871), `ceiling_list_with_meta` 455.8 (455.8, 431.8, 456.9). The `ceiling_list_only` run of 90.1 ms is real data, kept: the same listing of 208 000 names took 90 ms in one session and 500 ms in the two others (section 2).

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
- **Windows: the gap is explained by stage at 16 000, and stays open at 1 600.** A scratch span around each directory's walk (not committed; the same binary with three spans added, run on bic-msi), per read, mean:

| Directory walked | Entries | 1 600 x 10x, ms | per entry | 16 000 x 10x, ms | per entry |
|:--|--:|--:|--:|--:|--:|
| `nodes` (listing with metadata, `list_dir_stat`) | 1 600 / 16 000 | 5.5 | 3.4 us | 55.1 | 3.4 us |
| `_comments` (names only) | 3 200 / 32 000 | 8.2 | 2.6 us | 77.1 | 2.4 us |
| `_amendments` (names only) | 16 000 / 160 000 | 40.1 | 2.5 us | 372.9 | 2.3 us |
| Whole read | 20 800 / 208 000 | 54.6 (median of the cell 50.0 to 51.4) | 2.6 us | 505.2 (median 507.6) | 2.4 us |

  - **The comparator is `ceiling_list_with_meta`, plus the names-only listings of the two history directories.** At 16 000 the engine's node listing with metadata (55 ms) and its two name listings (450 ms) sum to 505 ms; the listing-form cell lists all three directories with metadata and takes 455.8 ms (the cell `ceiling_list_only`, three directories by name, 502.5 ms). Per entry the cost is the same in the engine and in the cells, 2.2 to 2.4 us. The read is 1.11x the listing-form cell: **within 1.5x, the gap explained by stage** (the history listing, 89% of the read, which no option of the redesign other than B and E removes).
  - **At 1 600 it is not matched.** The same split costs 2.5 to 2.6 us per name in the engine, against 0.4 us per name in the two ceiling cells (`ceiling_list_only` 8.8 ms, `ceiling_list_with_meta` 7.9 ms for 20 800 entries; report 07's earlier figure for the latter was 45.9 ms). The cells' own spread at 16 000 shows the listing has two regimes on this host: `ceiling_list_only` took 502.5, 90.1 and 536.8 ms in three sessions, 2.4 us per name in two and 0.4 us in the third. So the 1 600 cells probably ran in the cheap regime and the engine in the dear one, but I did not establish why (a warm directory cache, the endpoint scanner and the open handles of the session are candidates), and I do not claim it. The gate is at 16 000, where it holds; the 1 600 factor of 6x per name stays a flagged cost, and the CI Windows runner is a second host that can show it.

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
| [run] Warm read and warm read with no change at 16 000 x 10x, 3 runs per host, within 1.5x of the ceiling or the gap explained by stage | Mac 1.03x, dlb2 1.15x (gap by stage in section 2). **Windows at 16 000 x 10x: the gate rests on `ceiling_list_with_meta`** (1.13x, profile-on 515.4 ms against 455.8; 1.07x profile-off 488.3 ms). If the 90 ms regime of `ceiling_list_only` (one session of three) is the real cost of the listing, A at 515 ms is about 5.7x over its ceiling (515.4 / 90.1); the three sessions do not settle which regime is typical. The stage split matches the listing form plus two name listings (section 2). At 1 600 the Windows listing of the history directories costs 6x per name what the cell costs: flagged, not argued away |
| [static] `store.md` section Cache states the narrowed promise in Eliott's words | done (e8f507fb) |
| [run] `cargo test --workspace --locked` and `cargo test -p rdm-engine --features profile --locked` | the engine suites pass with and without `profile`; the workspace has **one red test**, `matrix::tests::the_grid_has_its_cells_per_host_and_build` in `crates/rdm-bench/src/matrix.rs` ("read_setting's allowed values are ReadPath::ALL"), because `dictionary.json` does not list `check_nodes` yet; the coordinator grants the edit when the ceilings leaf merges, and no workaround is committed |
| [static] Verdict against report 08 section 3 | see below |
| [run] `hygiene.py store_a_check` | `hygiene ok` (see Notes; rerun after the fix) |
| [static] A fresh verifier attacks the output | not run; the coordinator's step |

**Verdict against report 08, section 3: A is kept on the Mac, Linux and Windows.** Report 08 keeps A when the oracle passes on three OS and the same-name rewrite is caught at the next git operation or `read_verified`, and drops it when the oracle fails and the guard cannot be fixed. Both keep conditions hold on the three hosts here, the leaf's performance gate holds on all three at 16 000 x 10x (1.03x, 1.15x and 1.13x of the ceiling), and the CI runs on the three OS are pending the push. Two caveats ride with the keep, neither a reason against it: the listing of the history directories at 1 600 nodes on Windows (section 2), and section 3.3: A's warm gain is 5x only while index writes are rare.

## Findings

0. **A stray file in a history directory was a cliff, now fixed.** The fast path of the name check required the listing to be exactly the table's names, so one non-record name (a `.DS_Store`, another writer's temp file) sent every read through the id filter and the merge. The fast path now passes over a name that is not the next one held when it is not record-shaped, by the predicate the slow path filters with (`id_of_file` and the kind's `keep`). Measured on the Mac, 16 000 x 10x, profile-off release binary, `check_nodes`, `warm_read_nochange`, 3 runs each, load 2 to 4 (`rdm-bench cell --campaign <clone> --warmup 2 --k 10`, on clones of one master): **without a `.DS_Store` in `_comments/` and `_amendments/`: median 143.7 ms (144.3, 143.4, 143.7); with: median 144.5 ms (144.5, 144.3, 144.6).** The first form of the fix, which parsed every name when the plain comparison failed, still cost 212.5 ms with the stray (212.5, 207.0, 213.1), against 143.0 plain; it was replaced. Guarded by `tests/check_nodes.rs`: `world()` now puts a `.DS_Store` in both directories, and the history test adds a comment through a second handle and deletes the last comment file; seen red with the stray-name test replaced by `true` (a new record is missed) and with the end-of-table check dropped (a deleted last record is missed).

1. **A's first build left 66% of its time outside its ceiling.** The ceiling cells time the listing and the stat, not the 208 000-name filter and merge the engine did around them. The fix (0bdffa07) and the table of section 2 are the evidence. Any later leaf that quotes a ceiling for a path should also name the work around the system calls.
2. **Every stamp move costs every handle a full verification** (section 3). B's design must say how it composes with it: a notification-driven read can replace the stamp, but the history guard it replaces must be as strong.
3. **A move of the stamp is expensive for a fleet, in plain words.** With 30 handles open on one campaign, one `git add` or one `git commit` makes each of the 30 handles verify every file on its next read: about 24 s of CPU on the Mac per index move (30 handles x 0.79 s extra each, derived from the probe of section 3.1). The threshold of section 3.3 is per handle; the fleet figure is the price of the same move paid by all handles at once.
4. **`git status` does not move the stamp on every poll.** Checked with real git on the Mac, five consecutive `git status` on an unchanged tree, 1.1 s apart: the first one rewrote the index (it refreshes stale stat data), the second to the fifth moved neither `HEAD` nor `index`. Only a status that has stat information to refresh writes the index, so a polling loop moves the stamp once per real change of the working tree (a checkout, an mtime-only change), not on every poll. The p of section 3.3 is therefore the rate of real tree changes and index writes (`add`, `commit`, branch changes), not the rate of `git status` calls.
5. **Windows: the listing of the two history directories is 89% of A's read at 16 000 (450 of 505 ms) and 2.4 us per name**, the same in the engine and in the cells at that size; at 1 600 the engine pays 2.5 us per name where the cells pay 0.4 us, and the cell's own runs at 16 000 spread from 90 to 537 ms (section 2). Cause not established. Whatever removes the history listing from the warm read (B's change set, E's snapshot) is worth most on Windows.
6. **Report 07's wording "reported as a diagnostic naming the file"** (section 5 of the architecture report) is a defect, as the coordinator ruled: a record that does not decode keeps failing the read; A does not soften it.
7. **Other teams' `cargo` or `rustc` jobs make the harness refuse real Mac runs** (`--ignore-builders` is accepted only for non-real origins): on a shared Mac with other agents the real-origin matrix cannot run unless the machine is quiet. For this leaf the Mac rows are `origin = pilot`.
8. **The cell `warm_read_after_change` changes `entries.build` as much as the check**: any leaf that wants to claim a gain on it must look at the reverse index build (800 ms at 16 000 x 10x on dlb2).

## Notes

- **Design drift: the stamp is read with `std::fs`, outside `Fs`.** The design note (section 4) said the stamp is read through `Fs`; `GitStamp` stats `.git/HEAD` and `.git/index` directly, as the writer lock does, so a counting `Fs` does not see those two calls.

- `uv run crates/rdm-bench/study/hygiene.py store_a_check`: `hygiene ok`. The study contract check was not run on new data because none was produced into `crates/rdm-bench/study/data`; the manifest check in the spec runs unchanged on the committed manifest.
- **Left behind: nothing.** The scratch probe (`crates/rdm-engine/examples/stamp_probe.rs`) and the frequency test (`tests/stamp_moves.rs`) were never committed and were deleted from the worktree after use.
- **Deleted (second round, Windows at 16 000 and the git-status check):** on bic-msi the whole `%USERPROFILE%\\rdm-redesign\\store_a_check` again (source, target, binaries including the scratch-span one, the 16 000 and 1 600 masters, the session copies, outputs); on the Mac the worktree `target` and the scratch test `stamp_status.rs` (never committed). The scratch spans (three `span!` lines around the directory walks) were never committed.
- **Deleted (first round):** the worktree `target` directory; the scratchpad directory (matrix outputs, masters, copies, binaries); on dlb2 the whole `~/rdm-redesign/store_a_check` (3.4 GB: source, target, binaries, masters, outputs, the probe copy); on bic-msi the whole `%USERPROFILE%\rdm-redesign\store_a_check` (source, target, binaries, masters, outputs). Nothing of dlb2's `~/gen16k*` or of other leaves' directories was touched.
