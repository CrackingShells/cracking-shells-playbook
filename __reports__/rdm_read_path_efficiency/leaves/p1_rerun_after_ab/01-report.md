# p1_rerun_after_ab: the stage profile after options A and B (report)

---
type: findings
topic: rdm_read_path_efficiency/leaves/p1_rerun_after_ab
date: 2026-12-10
version: v0
key-metric: decode share of the cold open at 16 000 x 10x, 3 runs: Linux 34.5 % (34.5 to 34.5), macOS 4.8 % (4.7 to 5.0), Windows 5.5 % (5.1 to 5.9)
decision-required: yes, one: D's 10 % rule is met on one path of one OS (Linux cold open); the coordinator weighs it (section 1)
---

Data: `crates/rdm-bench/study/data/p1_after_ab/{mac,dlb2,bicmsi}/{runs,stages}.csv` and `manifest.json` (origin `real`, harness `678516afd31f` = feat 678516af, profile-on build, read setting `notify`, 6 cells x 3 runs per host at 16 000 nodes x 10x history). Tables below are `shares_groups.tsv` and `shares.tsv` in the same directory, made by `shares.py` (the baseline's own estimator, `battery.share_row`); the baseline columns are `baseline_shares_groups.tsv` and `baseline_shares.tsv`, made by `shares.py --baseline` from `data/real/` (Mac and dlb2 at 16 000 x 10x; bic-msi at 1 600 x 10x, the only size its baseline had). Spread in brackets is the lowest and highest of the 3 per-run shares, not an interval.

## 1. What this means for the next step

**Does decode (turning the file text into the in-memory value, what option D, the typed decode, would speed up) take 10 % or more of a path? Yes on Linux, one path; no on macOS and Windows.**

| OS (host) | Path where decode shows | Decode share, 3 runs | About, on the median run | Verdict on the 10 % rule |
|:--|:--|--:|--:|:--|
| Linux (dlb2) | `cold_open` | **34.5 % [34.5, 34.5]** (baseline 35.1 %) | 1.43 s of 4.16 s | **met** |
| macOS (Mac) | `cold_open` | 4.8 % [4.7, 5.0] (baseline 3.7 %) | 1.2 s of 25.4 s | not met |
| Windows (bic-msi) | `cold_open` | 5.5 % [5.1, 5.9] (baseline 5.9 % at 1 600 x 10x) | 11 s of 207 s | not met |

On every other path of all three hosts decode is under 0.1 % (`warm_read_after_change`: 0.0 to 0.02 %) or absent (warm read with no change, single node read, diagnostics, tree revision). A and B did not touch it: the Linux share is the baseline's within its spread. So by the rule as the spec writes it ("10 % or more of a path"), `store_d_typed_decode` has its trigger, and only because of Linux `cold_open`. What bounds the gain, from the baseline's ceilings (`06-findings_baseline_v0.md`, P3, 16 000 x 10x, 3 runs): typed decode costs 6.17 ms per 1 000 records against 20.2 ms for the value decode on dlb2, so removing the typed-versus-value gap takes about 70 % of the 34.5 %, a cold open about 24 % shorter (4.16 s to about 3.2 s, 1.3x), if the ceiling is reached. On the Mac the same gap is 3.8 against 17.0 ms, but 4.8 % of the path leaves at most 3.7 % to take. On Windows decode is 5.5 % and the read of the files (65.7 %) and the stat (25 %) are what the cold open pays. Two things the coordinator should hold against building D: the cold open is paid once per process, not per read; and on Windows the allocator is the decode cost (mimalloc decodes 10x faster than the system allocator, `run_bicmsi` follow-up), which is a one-line library swap, not a typed decode. This leaf does not decide D; it states which path meets the rule on which OS.

**The rest of what the profile shows, for `architecture_v1`:** after A and B the only large share left on any read path is the **reverse index rebuild in the read after one change** (55 to 69 % of that path on all three OS, section 3), then the file read of the cold open on macOS and Windows (87 % and 66 %). A warm read with no change, a single node read, diagnostics and the tree revision no longer have a revalidation stage at all (the baseline's 82 to 98 %): they are 83 ns, 78 ms and 2.1 ms on the Mac.

## 2. The six read paths, per host: stage shares with spread, beside the baseline

Share of the wall time of the path in percent, median of the 3 runs' ratio of sums, and [lowest, highest] over the 3 runs. "Listing/stat" is `load_file.stat` + `sync_kind` + `entries.revalidate` + `list_dir`; "rest" is every other stage and the unattributed time. Stage rows: `shares.tsv`. The warm reads with no change, the single node read, diagnostics and the tree revision have no stage under 99 %: they are one stage (`cached.read`, `store.diagnostics`, `rev.tree_rev`) or, for the two nanosecond paths, mostly time no span covers; their closure gap (share of wall not in any span, column `closure_gap`) is 0.21 to 0.89 on `warm_read_nochange` and `single_node_read`, so **for those two paths a share says nothing and the absolute median is the number** (the spans cost more than the read). Medians are profile-on, 3 runs.

### macOS (Mac, load 3.3 to 5.5 from other agents and the desktop)

| Path (median now [min, max]; baseline median) | decode | read | listing/stat | reverse index | rest |
|:--|--:|--:|--:|--:|--:|
| `cold_open` (25.4 s [24.8, 25.6]; baseline 32.1 s) | 4.8 [4.7, 5.0] (base 3.7) | 87.3 [86.2, 88.0] (86.1) | 3.9 [3.4, 4.9] (7.1) | 2.3 [2.3, 2.4] (1.9) | 1.6 [1.5, 1.6] (1.2) |
| `warm_read_after_change` (883 ms [871, 894]; baseline 1 719 ms) | 0.0 | 0.0 | 0.0 (base 49.0) | **66.5 [65.8, 66.9]** (34.7) | 33.5 [33.1, 34.2] (16.3) |
| `warm_read_nochange` (83 ns [83, 83]; baseline 836 ms) | 0 | 0 | 0 (base 96.3) | 0 | 100 (closure gap 0.89) |
| `single_node_read` (83 ns [62.5, 83]; baseline 830 ms) | 0 | 0 | 0 (base 96.4) | 0 | 100 (closure gap 0.80) |
| `diagnostics` (78.2 ms [77.2, 78.4]; baseline 922 ms) | 0 | 0 | 0 (base 87.9) | 0 | 100 (stage `store.diagnostics`) |
| `tree_rev` (2.08 ms [2.06, 2.10]; baseline 848 ms) | 0 | 0 | 0 (base 96.1) | 0 | 100 (stage `rev.tree_rev`) |

### Linux (dlb2, load 1.2 to 1.3)

| Path (median now [min, max]; baseline median) | decode | read | listing/stat | reverse index | rest |
|:--|--:|--:|--:|--:|--:|
| `cold_open` (4.157 s [4.154, 4.166]; baseline 4.094 s) | **34.5 [34.5, 34.5]** (35.1) | 12.1 [11.9, 12.4] (11.7) | 13.0 [12.8, 13.2] (12.8) | 21.2 [21.2, 21.3] (21.7) | 19.1 [19.1, 19.2] (18.8) |
| `warm_read_after_change` (1.408 s [1.405, 1.411]; baseline 2.057 s) | 0.0 | 0.0 | 0.0 (base 28.7) | **55.4 [55.4, 55.4]** (38.6) | 44.6 [44.5, 44.6] (32.7) |
| `warm_read_nochange` (210 ns [206, 216]; baseline 636 ms) | 0 | 0 | 0 (base 93.2) | 0 | 100 (closure gap 0.21) |
| `single_node_read` (244 ns [233, 247]; baseline 635 ms) | 0 | 0 | 0 (base 93.2) | 0 | 100 (closure gap 0.31) |
| `diagnostics` (100 ms [97.3, 101.8]; baseline 722 ms) | 0 | 0 | 0 (base 81.8) | 0 | 100 |
| `tree_rev` (2.81 ms [2.77, 2.82]; baseline 639 ms) | 0 | 0 | 0 (base 92.8) | 0 | 100 |

### Windows (bic-msi, CPU busy 1 to 7 %). First 16 000 x 10x profile-on rows on this host; the baseline columns are 1 600 x 10x, so compare which stage leads, not the share

| Path (median now [min, max]; baseline median at 1 600) | decode | read | listing/stat | reverse index | rest |
|:--|--:|--:|--:|--:|--:|
| `cold_open` (207 s [205, 330]; baseline 9.10 s) | 5.5 [5.1, 5.9] (5.9) | 65.7 [65.5, 65.9] (63.6) | 25.4 [24.2, 26.9] (23.9) | 2.0 [1.4, 2.5] (4.6) | 1.4 [1.2, 1.6] (1.9) |
| `warm_read_after_change` (6.78 s [6.35, 7.07]; baseline 5.11 s) | 0.0 | 0.0 | 0.0 (base 85.4) | **69.2 [68.3, 70.4]** (9.2) | 30.8 [29.6, 31.7] (5.3) |
| `warm_read_nochange` (500 ns [500, 650]; baseline 4.01 s) | 0 | 0 | 0 (base 98.2) | 0 | 100 (closure gap 0.54) |
| `single_node_read` (600 ns [600, 600]; baseline 4.09 s) | 0 | 0 | 0 (base 98.2) | 0 | 100 (closure gap 0.61) |
| `diagnostics` (646 ms [641, 862]; baseline 4.48 s) | 0 | 0 | 0 (base 96.9) | 0 | 100 |
| `tree_rev` (11.7 ms [11.1, 11.9]; baseline 4.26 s) | 0 | 0 | 0 (base 98.2) | 0 | 100 |

One Windows cold open took 330 s against 205 and 207 s for the other two (the share columns hold within 1 to 3 points across the three).

## 3. The floors left after A and B, and the two stages the ceilings name

**Reverse index** (`entries.build.reverse`), in the read after one change, against `leaves/ceilings_redesign/01-report.md` (same sizes, profile-on, 3 runs: rebuild of the index, and one incremental update, the cost an incremental index would pay):

| Host | Share now [min, max] (baseline) | About, on the median run | Ceiling: rebuild / one incremental update |
|:--|--:|--:|--:|
| Mac | 66.5 % [65.8, 66.9] (34.7 %) | 587 ms of 883 ms | 517 ms / 5.95 us |
| dlb2 | 55.4 % [55.4, 55.4] (38.6 %) | 780 ms of 1 408 ms | 667 ms / 7.33 us |
| bic-msi | 69.2 % [68.3, 70.4] (9.2 % at 1 600) | 4.69 s of 6.78 s | 3.94 s / 43.5 us |

The measured stage matches the ceiling's rebuild within 14 % on the Mac, 17 % on dlb2 and 19 % on bic-msi (the stage also collects the comments and amendments the ceiling's rebuild is given), so the ceiling's ratio (87 000x to 91 000x on the stage) applies as it was measured. Its share grew because A and B removed the revalidation next to it: it is now the largest share of the one read after a change on every OS, and the read after a change is the only read left that is not nanoseconds. The rest of that path is `entries.build.{campaign, amendments, ops, comments}` and `cached.read` (Mac 33 %, dlb2 45 %, bic-msi 31 %; `shares.tsv`).

**Plan application** (`run.apply`, what the batch ceiling bounds at 8x or more): **not measurable in the P1 cells.** It is a stage of the write paths (the P2 cells), which this leaf was told not to run. The baseline's P2 rows (`baseline_shares.tsv`, 3 runs, 16 000 x 10x) are its latest measure: `run.apply` is 36 % (Mac) and 49 % (dlb2) of a batch of 10 and 5 to 9 % of a single write; options A and B change reads, so these are the figures the ceiling (rebuilt 60.5 ms against 482 ms for 10 inserts on the Mac, 88.6 against 726 ms on dlb2, 351 ms against 3.10 s on bic-msi) is read against. Whether the same holds after A and B on the write paths is not measured; the baseline write paths have no decode stage at all on the two hosts that ran them at 16 000 x 10x.

**Floors, profile-on, 3 runs (the cost left on each path):**

| Path | Mac | dlb2 | bic-msi |
|:--|--:|--:|--:|
| warm read, no change | 83 ns | 210 ns | 500 ns |
| single node read | 83 ns | 244 ns | 600 ns |
| tree revision | 2.08 ms | 2.81 ms | 11.7 ms |
| diagnostics | 78 ms | 100 ms | 646 ms |
| read after one change | 883 ms | 1.41 s | 6.78 s |
| cold open | 25.4 s | 4.16 s | 207 s |

The tree revision and diagnostics are each one stage that does the whole work (`rev.tree_rev`, `store.diagnostics`: 99.9 to 100 %), the next floor if anyone needs them below a millisecond.

## 4. Against B's report

Nothing in these rows contradicts `leaves/store_b_notifications/01-report.md`; three comparisons:

- B's 1.73 us, 1.30 us and 340 us are the warm read **inside a git repository** (the stamp case); the cells here run outside one, as B's outside-git row does (Mac 41.5 ns, dlb2 175 ns, profile-off): this leaf's 83 ns and 210 ns are the profile-on build of the same cell and carry its span cost. Windows has no outside-git row in B's report (not run there); 500 ns is the first.
- B's profile-on read after one change, Mac 1 104 ms, dlb2 1 413 ms: here 883 ms and 1 408 ms. dlb2 agrees within 0.4 %; **the Mac is 20 % faster here than in B's session**, with a higher load (3.3 to 5.5 against B's 1.0 to 1.2). The baseline's Mac figure was 1 719 ms. I have no cause for the Mac's spread across the sessions; both sessions' 3 runs agree within 2 % inside themselves, so it is between-session variation, and the share (66.5 %) is the same quantity in both.
- B's tree revision, Mac 2.81 ms, dlb2 2.77 ms: here 2.08 and 2.81 ms (same caveat for the Mac).

## 5. Rows, runs and what to know about the data

- 18 kept runs per host. The Mac matrix had 1 run excluded: `diagnostics` `p1mac-00005-04`, "the system-call signature differs (read: 0, 1; stat: 0, 1)", a harness refusal, not a failure of the path. It stays in `mac/runs.csv` as `excluded` 1 and was rerun through the harness (`--cell diagnostics --runs 1`, run id `p1macre-00000-00`, kept), so the Mac has 3 kept runs of every cell and 19 rows. dlb2 and bic-msi: 18 rows, 0 excluded, `signature_ok` 1 everywhere. Every row: `origin` real, `harness_sha` 678516afd31f, `read_setting` notify, `master_hash` the 16 000 x 10x master's (`bb0d5d525f93a003`, as in the baseline).
- The grid is a grid of one's own (`run/grid_p1.csv`, `matrix --cells`): the six P1 cells x 16 000 x 10x x 3 runs for each host. The study's grid (`cells_expected.csv`) has no bic-msi row of these six at 16 000, and the cost table has no price for them, so the bic-msi call needed `--accept-projection` (the binary projected 1 s). Neither file is mine; that is a finding for the coordinator (section 6), not an edit.
- The three `manifest.json` point the runs' dictionary at `study/dictionary.json` (42 variables, the current one), not `data/dictionary.v1.json` (39: no `read_setting`, `late_reads`, `peak_rss_bytes`, which the harness now writes). The `throughput` table has no rows for P1 cells and is not a dataset here.
- Load, the covariate (nothing waited for it): Mac `load_avg_1m` 3.3 to 5.5; dlb2 1.2 to 1.3 (host idle); bic-msi `cpu_busy_pct` 1.0 to 6.9 (host load: 12 % before, 9 % after).

## 6. Findings for the coordinator

1. **The 10 % rule is met on one path of one OS** (section 1). It is the cold open, once per process; this report does not weigh that against building D.
2. **`cells_expected.csv` and `cost_table.csv` have no bic-msi 16 000 row for the six P1 cells**, so a rerun of P1 at 16 000 on Windows needs a custom grid and `--accept-projection`. The ceilings leaf added rows for its own three cells only (`BEYOND_PROBE_MAX` in `budget.py`). Wall clock for the next rerun, measured: 28 min on bic-msi for the 18 runs (3 sessions, the cold open at 205 to 330 s).
3. **Plan application is not covered by P1** (section 3): a rerun of the write paths (P2) is needed to state its share after A and B; I did not run it (outside the brief).
4. **The first two bic-msi launches of the call were refused by the binary** (3 min each: it finds and verifies the 16 000 master before it prices the grid, then stops at "6 cells have no price"); the third, with the flag, ran. The refusal costs the master check each time.
5. `study_contract.py check` has no manifest entry I do not own to ask for: each host's `manifest.json` here is in this leaf's own directory.

## 7. Wall clock, against the estimate written before launch

| Host | Estimate (written in the state note before launch) | Actual | Note |
|:--|--:|--:|:--|
| Mac | 5 min (stop at 7.5) | 3 min matrix (19:17 to 19:20), +31 s for the one rerun | binary built in 16 s |
| dlb2 | 15 min (stop at 23) | 1 min (build 13 s, matrix 51 s) | the host was idle |
| bic-msi | 55 min (stop at 83) | 28 min matrix (19:27 to 19:55), 35 min from first launch with the two refused calls | build 39 s |

The estimates came from the earlier full matrices' per-run costs and were 2 to 15 times too high for these 18-run sets; none came near its stop line.

## 8. Commands, reuse, what was deleted

Commands, scripts and logs: `crates/rdm-bench/study/data/p1_after_ab/run/` (`README.txt` has the three calls). Reused: `rdm-bench matrix` with its `--cells` grid of one's own, the profile-on build, the hosts' masters in their shared bench homes (read only, `~/rdm-bench-home` on dlb2, `%USERPROFILE%\rdm-bench-home` on bic-msi, `~/rdm-bench-home` on the Mac), `launch_bic.sh`, `rdm_analysis.load.load_dataset`, `battery.share_row` and `battery._span_matrix` (the baseline's estimator; `shares.py` adds no estimator), `study_contract.py`. Deleted: on dlb2 `~/rdm-redesign/p1_rerun_after_ab` (source, target, binary, outputs); on bic-msi `%USERPROFILE%\rdm-redesign\p1_rerun_after_ab` (the same); on the Mac the scratchpad `p1rerun` directory and this worktree's `target/`. Left on purpose: the three hosts' shared bench homes with the masters and the working copies that earlier leaves left in `work/` (the matrix reuses the 16 000 x 10x copy on each host and restores it after each session; I created no other), the state note `~/.local/share/rdm-read-path/p1_rerun_after_ab/state.md`. Another agent's `~/rdm-redesign/store_e_snapshot` on dlb2 and bic-msi was not touched.
