# rdm_write_path: where a write's time goes before phase A (Findings v1)

Date: 2026-12-20

---
type: findings
topic: rdm_write_path
date: 2026-12-20
version: v1
prior-version: __reports__/rdm_write_path/03-findings_baseline_v0.md
key-metric: share of a 16000-node write spent revalidating the campaign on the Mac: 63 % (prior: v0 63 %, delta: 0)
decision-required: confirm
---

## Headline Result

metric: share of one write (16000 nodes, history 10) spent revalidating the whole campaign (`sync_kind`), Mac lab host, profile-on stage median
value: 63 (145.1 ms of a 229.7 ms stage sum); Linux lab host 0 (0.0 ms of 184.8 ms)
unit: percent of the stage sum
prior: v0 63 (unchanged)
direction: stable

Names of the contracts of design 01, used below: cost slope against size (C1, line 0.1), batch slope against op count (C2a, line 1), refusal or dry run against an accepted batch (C2b, non-inferiority, margin 1.10), projection median against the OS line (C6a), history 1 against history 10 equivalence (C6b, margin 10 %), lock hold against size (C9), lock hold against writers (C10), lock capacity at 30 writes per second (C11), readers under writers (C12). Probe P1 is the lock-hold probe of `concurrency_probe` (where the Windows overrun and the readers' loss come from). E3 is the margin rule for the lock contracts (C10 and C12), set from a pilot's noise on the phase A engine. A contract's verdict needs every one of its rows to support, so "every-row power" below is the share of simulated datasets in which every row supports; it is the number n is sized on.

**What this means for phase A.** Design 01's leaf order (section 4) holds at 16000 nodes on Linux and Windows and needs one amendment on macOS. The battery's n is not fixed by this report: it is set at each phase A pilot from every-row power on the phase A engine's runtime, within the host's cap. This report gives the method and today's floor.

- **Stage order per host (16000 nodes, history 10, replace; per-stage medians over runs, profile-on).** Mac: revalidation 63 %, apply 19 %, clone and write-through 10 %. dlb2, CI Linux and Windows (16000 nodes, from `windows_profile`, flagged): apply 41 to 48 % (`campaign_index`), clone and write-through 34 to 41 % (`engine_write`), revision walks 8 to 10 % (`revisions`). The order holds in all three of `windows_profile`'s runs, including the 665 ms run that agrees with v3's 647 ms. That Windows split is a flagged source: two of its three runs (905 and 923 ms) sit about 40 % above v3's profile-off spread.
- **Windows at 1600 nodes (v3, measured under the same conditions as the baseline) differs:** publish, intent, lock and snapshot publication are 63.5 of 108.8 ms (58 %: `apply_plan.publish` 18.4, `run.publish_snapshot` 17.8, `apply_plan.intent` 11.5, `lock.acquire` 8.5 ms); apply and clone-and-write-through are 17 % each. No level 4 to 6 leaf removes this fixed cost, so on Windows phase A's gain shrinks with the campaign.
- **macOS:** revalidation is 58 to 63 % of a write (145 ms lab, 248 ms hosted). The Mac's "unattributed ~140 ms" is `sync_kind`, the `list_dir` and `stat` of the whole campaign (16 005 stats per write): design 01's inference was right. **63 % is an upper bound on what `change_journal` plus `engine_write` (no more `refresh_for_write`) can remove from one write on the Mac.** The per-write stack says nothing about the journal's concurrency role, which probe P1 measures.
- **Refusal and dry run today (16000 nodes, profile-off):** the ratio against an accepted batch of 10 is 0.84 to 1.01 at history 10 (0.84 to 1.14 over both histories). A refused batch is already 10 to 16 % cheaper on dlb2 (0.898), CI Linux (0.839) and CI macOS (0.876), 7 % on Windows (0.926) and 3 % on the Mac (0.971). C2b starts near its margin and is a guard for what `engine_write` must keep.
- **n: today's floor, every-row power at least 0.8, each row at its own size's spread (upper 95 % limit, UCL).** The earlier per-row sizing (Mac 6, dlb2 17, Windows 4) is withdrawn, and so is the first every-row table of this report: it used one pooled spread per host, but the noise falls steeply with size (Mac 0.126 at 160 nodes, 0.019 at 16000; Windows 0.71 and 0.146), and the small sizes decide every-row power. Floors in runs per cell, at true cost slope 0 or 0.05, batch slope 0.8, refusal and history ratios 1.0 (point-sd floor in brackets):

  | Host | rows from 1.6k up | all sizes (160 to 16000) | what sets the all-sizes floor | battery on today's engine (cap) |
  |---|---|---|---|---|
  | Mac | 6 (6) | about 34 (0.78 at 32, 0.95 at 48) (24) | refusal ratio (C2b) at 160 and 500 nodes | 6: 42 m; 48: 5 h 35 (1 h) |
  | dlb2 | 32 (24) | about 55 (0.70 at 48, 0.87 at 64) (above 32) | refusal ratio at 160 to 1600 nodes; history ratio (C6b) 32 (24) | 32: 1 h 42; 64: 3 h 23 (1 h) |
  | Windows | batch slope (C2a) 12 (12); cost slope (C1) 32 for slope 0, above 64 for slope 0.05 | batch slope 24 (12); ratios not reached at 64 | spread 0.5 to 0.74 at 160 to 1600 nodes | model 17 h 50 at n=12, 47 h 14 at 32 (7 h 30) |

  Reading: the rows from 1.6k up are cheap on the Mac (6) and reachable on dlb2 (32, over its 1 h cap on today's engine); every Windows ratio contract is out of reach at 64 runs (0.00 to 0.01) on today's noise, and its slopes need 32 or more. At a true ratio of 1.05 instead of 1.0 only the Mac's rows from 1.6k are judgeable (C2b 24 at the UCL, 12 at the point sd) and its C6b (history equivalence) at 6; on dlb2 C2b stays at 0.03 (all rows) and 0.28 (rows from 1.6k) at n=64 and C6b reaches 0.71, so C2b and C6b on dlb2 are judgeable only if phase A leaves the ratios at 1.0 or below. The battery cost is `budget.py`'s price (probe 3 runs, `--window-s 35`) of today's engine; phase A makes a write far cheaper, so today's price is not the binding one, and each `after_a` pilot re-prices it. n=48 and n=64 are extrapolated linearly from `budget.py`'s n=3 and 4 prices (6 m 59 per run on the Mac, 3 m 10 on dlb2).
- **Verdicts today ("before" column):** cost slope against size: evidence against on all 16 rows of every host. Batch slope: support on all rows except 2 of 10 on dlb2 and 1 of 10 on CI Linux (against) and 1 on CI Linux (inconclusive). Refusal ratio: support on all 20 rows on Mac and dlb2, inconclusive on 5 (Windows), 5 (CI Linux) and 6 (CI macOS) of 20. The history equivalence has no rows yet (needs `project_outline`, which needs GraphView).
- The Windows baseline is complete (run version 3, `baseline_v3/bicmsi`, harness `7cc8a78f87bb`, 399 kept rows, all signatures OK, n = 3). Its profile-on stage grid is at 1600 nodes; the 16000-node split is `windows_profile`'s.

Everything below is exploratory unless it says "verdict". The descriptive slopes, variances and stacks are not verdicts of any contract: three runs per lab cell, eight or nine on CI. Versions are read apart: v1 (`baseline/<host>`, harness `e6b4f0659015`) for the Mac and dlb2 write grid, v2 (`baseline_v2/<host>`, harness `eb65fd1079a6`, Windows `678b4afc5a25`) for the concurrency cells and `windows_profile`, v3 (`baseline_v3/bicmsi`, harness `7cc8a78f87bb`, the CI pin) for the Windows write grid, CI at pin `00e50419a0af`. **Builds are never mixed in a row:** every "wall" or "line" number is profile-off; every stack is profile-on.

## Results Tables

### Stage stack of one `write_replace_process` write, 16000 nodes, history 10 (ms per write, profile-on)

Method, one for every column: per write, a stage's time is its span's exclusive time divided by the number of `store.run` hits of the run; the column takes the median of each stage over the kept runs (3 on lab hosts, 8 or 9 on CI), then sums the stages of a group. The sum of per-stage medians can differ from a run's wall: for Windows 16000 nodes it is 774 ms against 905 ms because two of the three runs are heavy and the medians come from the lighter one. Every cell of every host at 1600 and 16000 nodes is in `leaves/findings_baseline/stage_stacks.csv`.

| Stage group | leaf it belongs to | Mac | dlb2 | Windows 16000 (`windows_profile` v2, flagged) | CI Linux | CI macOS |
|---|---|---|---|---|---|---|
| revalidation of the campaign (`sync_kind`, `entries.*`, `run.refresh`) | `change_journal`, `engine_write` | 145.1 | 0.0 | 0.3 | 0.0 | 248.0 |
| apply: derive per op (`run.apply`) | `campaign_index` | 44.6 | 75.7 | 322.0 | 74.6 | 116.5 |
| clone and write-through (`run.clone`, `run.write_through`) | `engine_write` (undo log) | 23.9 | 75.5 | 263.1 | 54.9 | 38.9 |
| revision walks (`*.tree_rev`) | `revisions` | 9.4 | 15.6 | 75.1 | 11.9 | 14.4 |
| plan and whole check (`run.plan`, `run.check_whole`) | `engine_write` | 4.5 | 15.0 | 33.2 | 11.2 | 8.6 |
| publish, intent, lock, loads, other | various | 2.1 | 3.1 | 80.5 | 2.1 | 4.1 |
| **sum of stages** | | 229.7 | 184.8 | 774.2 | 154.8 | 430.5 |
| profile-on wall, median of runs | | 230.1 | 184.5 | 904.6 | 150.6 | 434.6 |
| profile-off wall (the line's build) | | 223.7 | 185.0 | 647.5 (v3) | 163.5 | 334.3 |
| unattributed | | 0.0 | 0.0 | 0.1 | 0.0 | 0.0 |

Share of the stage sum: Mac 63 / 19 / 10 / 4 / 2 / 1 %; dlb2 0 / 41 / 41 / 8 / 8 / 2 %; Windows 0 / 42 / 34 / 10 / 4 / 10 %; CI Linux 0 / 48 / 35 / 8 / 7 / 1 %; CI macOS 58 / 27 / 9 / 3 / 2 / 1 %. The profile-on wall exceeds the profile-off wall by 3 % on the Mac, 0 % on dlb2, 8 % in CI Linux (150.6 profile-on, 163.5 profile-off: the order reverses within noise) and 30 % on CI macOS (434.6 against 334.3), which is why no profile-off wall is read off a stack.

Per-cell stacks at 16000 nodes: the other 11 write cells of every lab and CI host are in the CSV. On the Mac every write cell carries the same revalidation (142 to 145 ms), whatever it writes; on dlb2 and CI Linux revalidation is 0.0 in every cell. Stage sums are within 10 ms of the profile-on wall for every Mac and dlb2 cell (largest: Mac batch of 100 at 1600 nodes, 9.7 ms), within 20 ms for CI Linux (dry run), and CI macOS' `write_delete_subtree_10_process` at 16000 nodes sums to 230 ms above its wall (a stage-accounting oddity on that runner, left unexplained here). Windows has one profile-on cell at 16000 nodes (the replace).

### Windows stacks at 1600 nodes, history 10 (baseline v3, profile-on, per-stage medians over 3 runs, ms per write)

| Cell | profile-on wall | revalidation | apply | clone and write-through | revision walks | plan and check | publish, intent, lock, other | unattributed |
|---|---|---|---|---|---|---|---|---|
| replace | 108.2 | 0.2 | 18.8 | 18.3 | 5.7 | 2.3 | 63.5 | 0.0 |
| create | 109.1 | 0.1 | 19.0 | 19.1 | 6.0 | 2.3 | 65.1 | 0.0 |
| move | 101.5 | 0.2 | 19.0 | 17.9 | 5.8 | 2.3 | 59.0 | 0.0 |
| move_dir | 105.7 | 0.2 | 19.8 | 19.1 | 6.2 | 2.5 | 65.4 | 0.0 |
| rename_dir | 106.6 | 0.2 | 19.0 | 18.2 | 5.9 | 2.3 | 59.7 | 0.0 |
| delete_subtree_10 | 130.9 | 0.4 | 19.4 | 19.5 | 5.7 | 2.6 | 81.2 | 0.0 |
| comment | 58.3 | 0.1 | 0.0 | 17.1 | 1.3 | 2.2 | 39.7 | 0.0 |
| batch of 1 / 10 / 100 | 111.5 / 408.9 / 3283.6 | 0.2 / 0.4 / 1.2 | 19.3 / 186.5 / 1867.4 | 18.9 / 23.6 / 66.8 | 5.8 / 5.7 / 5.7 | 2.4 / 2.4 / 3.1 | 69.7 / 186.1 / 1338.6 | 0.0 / 0.1 / 0.8 |
| dry run / refused batch of 10 | 231.5 / 237.6 | 0.2 / 0.2 | 190.7 / 198.0 | 11.0 / 11.2 | 1.4 / 0.0 | 2.5 / 0.0 | 25.6 / 30.7 | 0.1 / 0.1 |

Components of the publish group in one replace, per-stage medians: `apply_plan.publish` 18.4, `run.publish_snapshot` 17.8, `apply_plan.intent` 11.5, `lock.acquire` 8.5 ms (they sum to 56.2 of the group's 63.5; the rest is the spans' own time). A dry run and a refused batch spend 191 to 198 ms in `run.apply`: the cost the Windows run report calls the walk of the campaign is the per-op derive. The stage sum is within 7.5 ms of the profile-on wall in every cell (largest: move_dir, 7.5 ms over).

### Other write cells, 16000 nodes, history 10 (ms, profile-off medians of the per-run medians; the build of the lines)

| Cell | Mac | dlb2 | Windows (v3) | CI Linux | CI macOS |
|---|---|---|---|---|---|
| replace | 223.7 | 185.0 | 647.5 | 163.5 | 334.3 |
| create | 226.0 | 170.4 | 638.3 | 139.1 | 333.4 |
| move | 225.6 | 184.5 | 645.0 | 155.1 | 337.5 |
| move_dir | 229.7 | 195.1 | 629.1 | 169.8 | 314.6 |
| rename_dir | 227.9 | 166.9 | 650.9 | 174.0 | 352.6 |
| delete_subtree_10 | 235.1 | 185.2 | 714.9 | 155.1 | 343.8 |
| comment | 176.1 | 84.0 | 252.8 | 68.7 | 243.3 |
| batch of 1 | 223.6 | 181.3 | 638.3 | 150.1 | 324.6 |
| batch of 10 | 589.3 | 851.2 | 3441.6 | 877.9 | 1053.6 |
| batch of 100 | 4419.8 | 7543.2 | 36430.0 | 7411.2 | 9001.3 |
| dry run of 10 | 593.1 | 833.1 | 3180.0 | 880.0 | 1032.8 |
| refused batch of 10 | 572.1 | 764.6 | 3187.2 | 736.8 | 922.8 |
| dry run / batch of 10 | 1.007 | 0.979 | 0.924 | 1.002 | 0.980 |
| refused / batch of 10 | 0.971 | 0.898 | 0.926 | 0.839 | 0.876 |

The same ratios at history 1: dry run 0.997, 0.907, 0.951, 1.141, 0.999 and refused 0.972, 0.947, 0.956, 1.059, 0.869 (Mac, dlb2, Windows, CI Linux, CI macOS). A single Windows write at 16000 nodes (647 ms) is 6.2 times its 1600-node self (105 ms) for 10 times the nodes. The 1600-node medians of every cell and host are in `profile_off_medians.csv`.

### Today's verdicts per row (`judge_write_path`, 90 % intervals, bootstrap 2000, seed 1; every row in `todays_verdicts.csv`)

| Contract (rows per host) | Mac | dlb2 | Windows (v3) | CI Linux | CI macOS |
|---|---|---|---|---|---|
| C1 cost slope against size (16) | 16 against | 16 against | 16 against | 16 against | 16 against |
| C2a batch slope against op count (10) | 10 support | 8 support, 2 against | 10 support | 8 support, 1 against, 1 inconclusive | 10 support |
| C2b refusal or dry run against accepted batch (20) | 20 support | 20 support | 15 support, 5 inconclusive | 15 support, 5 inconclusive | 14 support, 6 inconclusive |
| C6b history 1 against 10 | no rows (`project_outline` excluded: needs GraphView) | | | | |

The two dlb2 and one CI Linux "against" rows of the batch slope are at 160 nodes (points 1.03 to 1.08, above the line of 1). These are the "before" column the phase A battery is read against; they are exploratory at three runs, not contract verdicts.

![Today's estimates against the lines](leaves/findings_baseline/slopes_against_lines.png)

Caption: point and 90 % interval of every row against its line (dashed), per host; Windows is baseline v3 profile-off, 3 runs per cell, and its wide intervals are the tail described below.

### Descriptive slopes (exploratory; the points of the rows above, ranges over rows)

| Quantity | Mac | dlb2 | Windows | CI Linux | CI macOS |
|---|---|---|---|---|---|
| log-log cost slope against size, 8 write cells, history 1 | 0.82 to 0.91 | 0.84 to 1.04 | 0.46 to 0.68 | 0.84 to 1.03 | 0.75 to 0.91 |
| same, history 10 | 0.91 to 0.99 | 0.97 to 1.03 | 0.39 to 0.62 | 0.94 to 1.02 | 0.89 to 0.97 |
| batch slope against op count, history 1, 160 to 16000 nodes | 0.88 to 0.76 | 1.03 to 0.81 | 0.73 to 0.87 | 1.06 to 0.90 | 0.91 to 0.80 |
| same, history 10 | 0.89 to 0.65 | 1.08 to 0.81 | 0.72 to 0.88 | 1.06 to 0.85 | 0.86 to 0.72 |

The line of the cost slope is 0.1; every Mac, Linux and macOS cell is near 1. Windows reads 0.4 to 0.7 because about 60 ms of publish and lock per write flattens the line at small sizes; that is still 4 to 7 times the line.

### Variance per cell, profile-off runs (CV of the per-run median over write cells)

| Nodes | Mac (3 runs) median / max | dlb2 (3) | Windows v3 (3) | CI Linux (9) | CI macOS (8) |
|---|---|---|---|---|---|
| 160 | 8.1 / 21.6 % | 7.4 / 27.7 % | 10.0 / 113.5 % | 18.8 / 27.6 % | 21.1 / 53.8 % |
| 500 | 3.2 / 15.9 | 3.9 / 20.8 | 6.5 / 70.2 | 16.8 / 21.9 | 15.3 / 33.0 |
| 1600 | 1.6 / 5.2 | 2.9 / 11.7 | 5.8 / 83.0 | 17.1 / 24.2 | 15.0 / 27.7 |
| 5000 | 2.0 / 14.7 | 4.2 / 14.8 | 6.6 / 34.9 | 18.8 / 28.0 | 17.9 / 38.1 |
| 16000 | 1.2 / 2.8 | 7.1 / 28.0 | 5.1 / 28.7 | 17.9 / 22.7 | 14.1 / 28.2 |
| load (lab: 1-min load average median / p95; Windows: cpu busy %) | 1.9 / 2.6 | 0.9 / 1.0 | 7.9 / 12.4 | 3.3 / 13.5 | 1.7 / 4.3 |

**The Windows tail is unexplained.** 13 of 120 cells have one run above 1.5 times the cell median (5 at 1600 nodes, 3 at 5000, 3 at 16000, 2 at 160); 3 of the 24 cells at 16000 nodes contain one. The cpu busy percentage is the same in the 13 tail runs and the 347 other runs (median 7.8 against 7.9 %, mean 8.3 against 8.2 %), so host load as recorded does not explain it; 5 of the 13 tail runs fall in the first 40 runs of the session, which is an observation and not a tested cause. `write_replace_process` at 16000 nodes: 641, 647, 648 ms (CV 0.5 %).

Spread used for sizing, per size (upper 95 % limit of the pooled sd of the log per-run median over the host's 12 write cells at two histories, 24 cells and 48 df per size; the point sd is in `truth_every_row.csv`):

| Host | 160 | 500 | 1600 | 5000 | 16000 | pooled over sizes |
|---|---|---|---|---|---|---|
| Mac | 0.126 | 0.067 | 0.026 | 0.043 | 0.019 | 0.0612 |
| dlb2 | 0.161 | 0.086 | 0.059 | 0.080 | 0.127 | 0.0979 |
| Windows | 0.708 | 0.741 | 0.496 | 0.198 | 0.146 | 0.468 |

CI Linux 0.1875 and CI macOS 0.1922 are pooled only (hosted runners, run as they are). These replace the read path's placeholders (0.2301, 0.356, 0.9457). The pooled number hides the spread's fall with size, which sets n for every contract that carries rows at 160 and 500 nodes.

### Concurrency v2, `conc_procs_p30_w4` (4 writers, 26 readers, 30 writes/s offered, profile-off, 3 runs)

| Host, nodes | reads per s (median) | writes accepted | writes refused (lock timeout) | window overrun (s) | peak RSS (MB) |
|---|---|---|---|---|---|
| Mac, 1600 | 30 539 | 24, 16, 21 | 7, 10, 9 | 0 | 188 to 212 |
| Mac, 16000 | 15 221 | 7, 5, 6 | 16, 16, 15 | 19 to 23 | 1 735 to 1 750 |
| dlb2, 1600 | 318 131 | 108, 110, 105 | 0 | 0 to 0.2 | 188 |
| dlb2, 16000 | 243 297 | 12, 13, 13 | 13, 13, 14 | 0 | 1 676 |
| Windows, 1600 | 5 629 | 37, 35, 37 | 4, 2, 5 | 0, 0.1, 25.7 | 178 |
| Windows, 16000 | 269 | 4, 6, 4 | 16, 16, 17 | 261 to 284 | 1 633 |
| CI Linux, 16000 (9 runs) | 7 448 to 84 885 | not tabulated | not tabulated | not tabulated | 1 676 |

Hosted macOS cannot run `conc_procs_p30_w4` at 16000 nodes: four handles of about 1.2 GB against 3.0 to 3.5 GB available. The 8 rows are excluded, with the reason in the manifest.

### n per cell, per-row sizing (`rdm_analysis.sizing`, 80 % power per row, one-sided 5 %)

This is the per-row view the tool gives, at one pooled spread per host (it reads one spread per group, so it also hides the fall with size; a per-size spread is a function to lift into `sizing` after `concurrency_probe` merges). It understates n for a contract with several rows, and the floor of the headline is the every-row view below. The 10 % rule (a half-width under 10 % of the margin) gives hundreds of runs for the ratio contracts and is not usable. Groups are (contract, expected true value, history, size set); numbers are the largest n among them (median in brackets).

| Contract, assumption | Mac | dlb2 | Windows | CI Linux | CI macOS |
|---|---|---|---|---|---|
| C1 cost slope, true slope 0 | 3 | 8 | 144 (43) | 5 | 8 |
| C1, true slope 0.05 | 10 | 32 | 574 (171) | 19 | 29 |
| C2a batch slope, true slope 0.5 or 0.8 | 2 | 2 | 5 | 2 | 5 (at 0.8) |
| C2b refusal ratio, true 1.0, all sizes | 55 (6) | 17 (7) | 2859 (356) | 214 | 187 |
| C2b, true 1.0, sizes from 1600 up | 6 | 14 | 2859 | 127 | 187 |
| C2b, true 1.05, all sizes | 230 | 68 | 11998 | 899 | 784 |

Windows' numbers come from its pooled spread (0.468), which carries the tail; under the typical cell spread (0.05 to 0.10) its cost slope would size like dlb2's.

Sensitivity curve, cost slope against size: half-width of the 90 % slope interval at the worst upper spread, and the largest true slope the interval still separates from the line of 0.1 at 80 % power (minimum detectable; negative means none).

| Runs per cell | 4 | 8 | 16 | 32 |
|---|---|---|---|---|
| Mac (upper spread 0.178): half-width | 0.050 | 0.036 | 0.025 | 0.018 |
| Mac: minimum detectable slope | 0.024 | 0.046 | 0.062 | 0.073 |
| dlb2 (0.330): half-width | 0.094 | 0.066 | 0.047 | 0.033 |
| dlb2: minimum detectable slope | -0.041 | 0.000 | 0.029 | 0.050 |
| Windows (1.398): half-width | 0.396 | 0.280 | 0.198 | 0.140 |
| Windows: minimum detectable slope | -0.498 | -0.323 | -0.199 | -0.112 |

Under a 1.5 times larger spread the Mac at n=8 detects 0.019 and dlb2 at n=32 detects 0.025. Windows cannot resolve the line of 0.1 at any n to 32 on its worst spread.

### Every-row power by simulation: the verdict's power (`truth_every_row.csv`, generator `every_row_power.py`)

Method: the known-truth simulation, with each size at its own spread. `every_row_power.py` calls `simulate._simulate` once per size with that size's spread (the UCL of the 24 cells at that size, or the point sd), concatenates the sizes into one dataset, loads it and runs `battery.judge_write_path` (bootstrap 2000 draws). The noise is Student-t (4 degrees of freedom) at that spread. The grid is the real one: 5 sizes, 2 histories, 3 cost-slope paths, the batch of 1 / 100, refusal and dry-run cells at every size, `project_outline` at 1600 and 16000 for the history equivalence. 300 simulations per cell, each with three host copies at the same spreads, so 900 verdicts per cell. Planted truths: cost slope 0 or 0.05; batch slope 0.8; refusal and history ratios 1.0 or 1.05. "all" is every row of the contract (C2a 10 rows, C2b 20, C6b 2); "from 1.6k" keeps the rows at 1600 nodes and up (C2a 6, C2b 12; C6b has only those two rows). Entries are the share of simulated verdicts in which every row supports. The simulated grid has 6 cost-slope rows per host and the real one 16, so the C1 columns (marked *) are the per-row rate raised to the 16th power (independent rows); the direct 6-row value is in the CSV.

Monte Carlo error: for 900 verdicts the standard error is at most 0.017 (at 0.5; 0.010 at 0.8 and 0.2, smaller near 0 and 1), so a floor read off the 0.8 line is good to one step of the n grid; the C1 columns amplify the per-row error and are good to about 0.03. Values are shown to two decimals; do not read the second as signal where the standard error is above 0.01. Wilson bounds of every cell are in the CSV.

Mac, upper-limit spread (UCL) per size:

| n | C1 slope 0* | C1 slope 0.05* | C2a all | C2a from 1.6k | C2b 1.0 all | C2b 1.0 from 1.6k | C2b 1.05 all | C2b 1.05 from 1.6k | C6b 1.0 | C6b 1.05 |
|---|---|---|---|---|---|---|---|---|---|---|
| 6 | 0.99 | 0.85 | 1.00 | 1.00 | 0.01 | 0.84 | 0.00 | 0.09 | 0.99 | 0.88 |
| 8 | 1.00 | 0.99 | 1.00 | 1.00 | 0.05 | 0.97 | 0.00 | 0.27 | 1.00 | 0.96 |
| 12 | 1.00 | 1.00 | 1.00 | 1.00 | 0.16 | 1.00 | 0.00 | 0.62 | 1.00 | 1.00 |
| 17 | 1.00 | 1.00 | 1.00 | 1.00 | 0.31 | 1.00 | 0.01 | 0.78 | 1.00 | 1.00 |
| 24 | 1.00 | 1.00 | 1.00 | 1.00 | 0.60 | 1.00 | 0.03 | 0.96 | 1.00 | 1.00 |
| 32 | 1.00 | 1.00 | 1.00 | 1.00 | 0.78 | 1.00 | 0.06 | 1.00 | 1.00 | 1.00 |
| 48 | 1.00 | 1.00 | 1.00 | 1.00 | 0.95 | 1.00 | 0.17 | 1.00 | 1.00 | 1.00 |

dlb2, upper-limit spread (UCL) per size:

| n | C1 slope 0* | C1 slope 0.05* | C2a all | C2a from 1.6k | C2b 1.0 all | C2b 1.0 from 1.6k | C2b 1.05 all | C2b 1.05 from 1.6k | C6b 1.0 | C6b 1.05 |
|---|---|---|---|---|---|---|---|---|---|---|
| 8 | 1.00 | 0.68 | 1.00 | 1.00 | 0.00 | 0.03 | 0.00 | 0.00 | 0.11 | 0.03 |
| 12 | 1.00 | 0.98 | 1.00 | 1.00 | 0.00 | 0.13 | 0.00 | 0.00 | 0.26 | 0.10 |
| 17 | 1.00 | 1.00 | 1.00 | 1.00 | 0.02 | 0.29 | 0.00 | 0.00 | 0.43 | 0.16 |
| 24 | 1.00 | 1.00 | 1.00 | 1.00 | 0.16 | 0.61 | 0.00 | 0.00 | 0.72 | 0.31 |
| 32 | 1.00 | 1.00 | 1.00 | 1.00 | 0.39 | 0.82 | 0.00 | 0.03 | 0.87 | 0.42 |
| 48 | 1.00 | 1.00 | 1.00 | 1.00 | 0.70 | 0.95 | 0.00 | 0.13 | 0.97 | 0.61 |
| 64 | 1.00 | 1.00 | 1.00 | 1.00 | 0.87 | 0.99 | 0.03 | 0.28 | 1.00 | 0.71 |

Windows, upper-limit spread (UCL) per size:

| n | C1 slope 0* | C1 slope 0.05* | C2a all | C2a from 1.6k | C2b 1.0 all | C2b 1.0 from 1.6k | C2b 1.05 all | C2b 1.05 from 1.6k | C6b 1.0 | C6b 1.05 |
|---|---|---|---|---|---|---|---|---|---|---|
| 12 | 0.03 | 0.00 | 0.76 | 0.99 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 |
| 24 | 0.63 | 0.00 | 0.99 | 1.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 |
| 32 | 0.90 | 0.00 | 1.00 | 1.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 |
| 48 | 1.00 | 0.04 | 1.00 | 1.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 |
| 64 | 0.99 | 0.20 | 1.00 | 1.00 | 0.00 | 0.01 | 0.00 | 0.00 | 0.00 | 0.00 |

Floors for every host, at the UCL spread and at the point sd (the range a reader should hold; ">N" means not reached at the largest n tried: Mac 48, dlb2 64, Windows 64 at the UCL, 24 / 32 / 48 at the point sd):

| Floor n (first tested n with power 0.8 or more) | C1 slope 0* | C1 slope 0.05* | C2a all | C2a from 1.6k | C2b 1.0 all | C2b 1.0 from 1.6k | C2b 1.05 all | C2b 1.05 from 1.6k | C6b 1.0 | C6b 1.05 |
|---|---|---|---|---|---|---|---|---|---|---|
| Mac, UCL | 6 | 6 | 6 | 6 | 48 | 6 | >48 | 24 | 6 | 6 |
| Mac, point sd | 6 | 6 | 6 | 6 | 24 | 6 | >24 | 12 | 6 | 6 |
| dlb2, UCL | 8 | 12 | 8 | 8 | 64 | 32 | >64 | >64 | 32 | >64 |
| dlb2, point sd | 8 | 8 | 8 | 8 | >32 | 24 | >32 | >32 | 24 | >32 |
| Windows, UCL | 32 | >64 | 24 | 12 | >64 | >64 | >64 | >64 | >64 | >64 |
| Windows, point sd | 24 | >48 | 12 | 12 | >48 | >48 | >48 | >48 | >48 | >48 |

Reading:
- **The small sizes decide.** On the Mac the refusal ratio over all rows needs about 34 runs (0.78 at 32, 0.95 at 48); over the rows from 1.6k up it needs 6, because the spread at 160 and 500 nodes (0.126, 0.067) is five to seven times the spread at 16000 (0.019). On dlb2 the same contrast is about 55 against 32, on Windows 0.00 against 0.01 at 64.
- **Every contract except the refusal ratio is cheap on the quiet hosts:** the Mac clears cost slope, batch slope and history equivalence at 6 runs, and dlb2 clears them at 8 (cost slope 0.05: 12; history equivalence: 32).
- **Windows carries only the slopes**, and only at 32 or more (cost slope at true 0), 12 to 24 (batch slope). Its ratio contracts and its cost slope at true 0.05 (0.20 at n=64) are out of reach on today's noise.
- The previous per-row figures and the first every-row table understated the floors: Mac C2b over all rows is about 34 and not 17 (that table used one pooled spread of 0.0612), dlb2 about 55 and not 32, and Windows' "slopes at 12" was unsupported (cost slope every-row power 0.03 at n=12).

False pass (same runs, planted on the lines: cost slope 0.1, batch slope 1.0, ratios 1.10; UCL spreads, 36 cells at n of 6 or more): the per-row false-pass rate is at most 0.046 (Windows cost slope, n=64), with Wilson 95 % upper bounds up to 0.053. The per-row bound is the informative one: it must stay near 0.05, and it does. The every-row false pass (every row of a contract supports while the truth is on the line) is at most 0.002, Wilson upper bound 0.008, because it needs every row to pass at once. The earlier 5 % runs at n=4 (not repeated here) read 0.051 to 0.057 per row, so n=4 is no floor.

What this means for the `after_a` pilots: today the small sizes dominate every-row cost, on Windows overwhelmingly. A row set from 1.6k up is the cheap option (Mac 6 against about 34, dlb2 32 against about 55), but it is a change to the contracts' scope: the coordinator decides it at the pilot, with the numbers, and this report does not adopt it. Windows' spread at 160 to 1600 nodes (0.5 to 0.74) is the obstacle to any Windows all-row verdict on the ratio contracts. The pilot on the phase A engine remeasures each size's spread, since phase A changes the cost and perhaps the noise of the small sizes most.

To lift into `sizing` after `concurrency_probe` merges (kept in `every_row_power.py` for now): `size_spreads` (a pooled sd and UCL per host and size) and `simulate_per_size` (one dataset whose sizes carry different spreads).

### Runtime of the profile-off battery per n and host (`budget.py --emit-grid /dev/null --grid write_path --battery-runs N --probe-runs 3 --window-s 35`)

| Runs per cell | 4 | 6 | 8 | 12 | 17 | 24 | 32 |
|---|---|---|---|---|---|---|---|
| Mac (cap 1 h) | 28 m | 42 m | 56 m | 1 h 23 | 1 h 58 | 2 h 47 | 3 h 43 |
| dlb2 (cap 1 h) | 14 m | 21 m | 27 m | 40 m | 55 m | 1 h 17 | 1 h 42 |
| Windows (cap 7.5 h), by the model | 6 h 04 | 9 h 01 | 11 h 57 | 17 h 50 | 25 h 11 | 35 h 29 | 47 h 14 |

(n=3: 21 m, 11 m, 4 h 36; n=16: 1 h 51, 52 m, 23 h 43.) The probe grid (12 cells) costs 5 m 18 on the Mac, 4 m 01 on dlb2 and 13 m 05 on Windows, on top of the battery. Model against actual: the Mac model over-projects (about 0.75), dlb2 is about 1.0 to 1.4, and on the Windows v3 run it over-projected: 4 h 46 projected against 2 h 35 actual for the profile-off matrix, 12 min against 6 min for the profile-on one (ratios 0.54 and 0.52). Earlier Windows runs under-projected (writes 4.9 times dlb2's; the 4-writer window overran by 261 to 289 s), so the Windows ratio is one measurement. Hosted CI Linux ran at 0.52 to 0.69 of its 22 m 50 model, hosted macOS at 1.08 to 2.11 of its 20 m 28 model.

### Known-truth rerun with the baseline's spreads, per row (500 simulations, bootstrap 10 000, `rdm_analysis.truth --write-path`)

The earlier per-row table at one pooled spread per host, kept for continuity with `analysis_truth` (per-row power overstates a verdict's power: see above). False-pass rate on the line (nominal at most 0.05) and per-row power when the truth is well inside the line (cost slope 0, batch slope 0.5, ratios 1.0).

| Spread (host), runs | False pass: C1 / C2a / C2b / C6b | Power per row: C1 / C2b / C6b |
|---|---|---|
| 0.0612 (Mac), 3 | 0.038 / 0.047 / 0.049 / 0.044 | 0.999 / 0.557 / 0.282 |
| 0.0612 (Mac), 6 | 0.029 / 0.041 / 0.037 / 0.034 | 1.000 / 0.806 / 0.627 |
| 0.0612 (Mac), 8 | 0.031 / 0.041 / 0.037 / 0.042 | 1.000 / 0.919 / 0.834 |
| 0.0612 (Mac), 16 | 0.033 / 0.038 / 0.037 / 0.036 | 1.000 / 0.998 / 0.994 |
| 0.0979 (dlb2), 8 | 0.031 / 0.043 / 0.037 / 0.037 | 1.000 / 0.627 / 0.292 |
| 0.0979 (dlb2), 17 | 0.029 / 0.032 / 0.037 / 0.030 | 1.000 / 0.884 / 0.774 |
| 0.1459 (Windows, 16000-node cells), 8 | 0.031 / 0.041 / 0.037 / 0.013 | 1.000 / 0.367 / 0.042 |
| 0.468 (Windows, pooled), 16 | 0.033 / 0.038 / 0.038 / 0.000 | 0.944 / 0.131 / 0.000 |
| 0.1875 (CI Linux), 16 | 0.034 / 0.038 / 0.038 / 0.013 | 1.000 / 0.423 / 0.056 |
| 0.1922 (CI macOS), 16 | 0.034 / 0.038 / 0.038 / 0.013 | 1.000 / 0.408 / 0.048 |

## Observations

| Signal | Baseline / Expected | Observed [source] | Interpretation |
|--------|--------------------|--------------------|----------------|
| Mac's unattributed time | design 01 section 1: about 140 ms per write, inferred as the revalidation of the whole campaign (`revalidate_nodes`) | 145.1 ms of 229.7, all in `sync_kind` (`list_dir` about 98 ms, `stat` about 35 ms, 16 005 stats per write); unattributed 0.0 [source: baseline/mac stages.csv] | The inference was right. The cost is in leaves the design already has (`change_journal`, `engine_write`); 63 % is an upper bound on what they remove from one write, and says nothing about the journal's concurrency role (probe P1) |
| Linux per-stage costs | design 01 section 1: `run.apply` 76 ms, `run.clone` 29 ms | apply 75.7 ms, clone and write-through 75.5 ms (clone about 33 ms) [source: baseline/dlb2] | `run.apply` agrees; the clone is about 4 ms above the design's figure and the write-through adds 42 ms the design did not list |
| Leaf order by measured cost, 16000 nodes | `campaign_index`, `revisions`, `change_journal` (level 4) before `engine_write` (level 5) | dlb2, CI Linux: `campaign_index` first (41, 48 %), `engine_write` second (41, 35 %), `revisions` third (8 %). Mac: revalidation first (63 %). Windows 16000 nodes (`windows_profile` v2, flagged: two of three runs 40 % above v3): 42, 34, 10 %, the same order in all three of its runs [source: stage_stacks.csv] | Order holds on Linux and Windows; on macOS the first gain is in `change_journal`, then `campaign_index` (19 %) |
| Windows file-bound cost at 1600 nodes | none yet | publish, intent, lock and snapshot publication are 63.5 of 108.8 ms (58 %) of a replace; apply and clone-and-write-through 18.8 and 18.3 [source: baseline_v3/bicmsi stages] | A fixed part of a Windows write is on no level 4 to 6 leaf's list. Small campaigns gain least from phase A on Windows |
| Refusal and dry run against accepted batch | design 01: no more than an accepted batch | ratio 0.84 to 1.01 at 16000 nodes, history 10, all five hosts; refused already 10 to 16 % cheaper on dlb2, CI Linux, CI macOS [source: profile_off_medians.csv] | Both do the whole planning today, so C2b starts near 1 and holds as a guard; a refusal early-out in the engine is a gain, not yet measured |
| Cost against size | contract line 0.1 | points 0.39 to 1.04; 16 rows against on every host [source: todays_verdicts.csv] | Writes are linear (flatter on Windows) in the campaign today; phase A's headline claim has the whole distance to travel |
| Four writers at 16000 nodes | design 02 (concurrency model): holds grow with writers | accepted 5 to 7 (Mac), 12 to 13 (dlb2), 4 to 6 (Windows) of 20 to 23 offered; overrun 19 to 23 s (Mac), 0 (dlb2), 261 to 284 s (Windows) [source: baseline_v2/*] | The lock hold is an engine cost. Every accepted write on dlb2 rebuilds the entries under the lock, 2.3 of its 3.0 s hold (76 %), which supports `derived_views` before `fair_lock` |
| Windows in-memory cost at 16000 nodes | none yet | stages 4.7 times dlb2's; 73 % in memory and 25 % file-bound; directories of 2000 entries and up cost 5 to 10 times per operation; mimalloc cuts the write by 26 % [source: `windows_profile`, baseline_v2/bicmsi; flagged] | At 16000 nodes Windows is dominated by in-memory work phase A removes; allocator and directory costs sit outside it |
| Windows tail | placeholder spread 0.9457 [source: `analysis_truth`] | typical cell CV 5 to 10 %; 13 of 120 cells with one run above 1.5 times the median (3 of 24 at 16000 nodes); cpu busy 7.8 % in tail runs, 7.9 % in the others [source: baseline_v3/bicmsi runs] | Quiet but heavy-tailed, cause unknown: the pooled spread (0.468) overstates a typical cell and understates a bad run, and sets what Windows can carry |
| Spread against the read path's placeholders | Mac 0.2301, dlb2 0.356, Windows 0.9457 [source: `analysis_truth`] | Mac 0.0612, dlb2 0.0979, Windows 0.468, CI 0.19 [source: sizing] | The write grid is much quieter than the placeholders on every host |

## Charts & Visualizations

![Stacked stage costs of one write per host](leaves/findings_baseline/stage_stack_by_host.png)

type: stacked horizontal bars. axes: x, ms per `write_replace_process` write (history 10, profile-on, per-stage medians over runs); y, host and size. key data points: Mac 230 ms with 145 ms revalidation; dlb2 185 ms with none; Windows 16000 nodes 774 ms (`windows_profile` v2, flagged: its two heavy runs sit 40 % above v3's profile-off 647 ms); Windows 1600 nodes (v3) 109 ms with 63.5 ms publish group; CI Linux 155 ms; CI macOS 431 ms with 248 ms revalidation. statistical summary: three runs per lab host, nine and eight replicate runners on CI; no intervals, exploratory. trend direction: revalidation is a macOS cost on the lab Mac and the hosted runner; elsewhere apply and clone-and-write-through share the write; Windows adds a fixed publish cost that dominates at 1600 nodes.

![Today's estimates against the lines](leaves/findings_baseline/slopes_against_lines.png)

type: three dot-and-interval panels (cost slope, batch slope, refusal ratio) per row and host, each against its line. key data points: cost slope 0.82 to 1.04 (Windows 0.39 to 0.68) against the line 0.1; batch slope 0.62 to 1.08 against 1.0; refusal ratio 0.03 to 1.14 against 1.10. statistical summary: 90 % bootstrap intervals, 3 runs per lab cell, 8 to 9 on CI. trend direction: every cost-slope row is far above its line today; the ratio rows sit below theirs, with wide Windows and CI intervals.

## Contradictions & Surprises

- The Windows 16000-node stage split and the Windows run are not the same measurement: `windows_profile`'s profile-on runs read 665, 905 and 923 ms for the replace; baseline v3 profile-off reads 641 to 648 ms. The 16000-node split is flagged; the 1600-node split is v3.
- Two earlier versions of n here were too low: the per-row sizing (Mac 6, dlb2 17) understated the ratio contracts by 2 to 3 times, and the first every-row table, which used one pooled spread per host, understated the all-row floors again (Mac 17 against about 34, dlb2 32 against about 55) and called Windows' slopes reachable at 12.
- The leaf texts for the baseline runs give a coverage and a seams gate that cannot pass as worded: the default coverage grid is the read path's cell list, and the seams data mode is a read-path check; `baseline_close`'s corrected commands pass.
- The model over-projects the hosted Linux runner (0.52 to 0.69) and the Windows v3 run (0.52 to 0.54), and under-projects hosted macOS (1.08 to 2.11). The dispatch prints no projection, so that gate is "not met as worded".

## Steering Questions

- [now] The method for n (for the coordinator to agree on Eliott's delegation): size n at each `after_a` pilot on the phase A engine so that the every-row power of every contract the host carries is at least 0.8, each row at its own size's spread (UCL), at the stated true values (cost slope 0 and 0.05, batch slope 0.8, refusal and history ratios 1.0), within the host's cap; carry only the contracts that clear 0.8 within the cap and report the rest as inconclusive by design. Today's floors, rows from 1.6k up and all sizes: Mac 6 and about 34, dlb2 32 and about 55, Windows slopes only (batch slope 12 to 24, cost slope 32 or more).
- [now] Row-set scope: do the ratio contracts (C2b, C6b) carry the rows below 1.6k? It halves n on the Mac and dlb2 and is the only way a Windows ratio verdict could exist, but it is a change to the contracts' scope: the coordinator decides at the pilot with the pilot's per-size spreads, not here.
- [next run] Which true value does phase A plant for the refusal and history ratios? At 1.05 only the Mac's rows from 1.6k are judgeable (24); at 1.0 the Mac needs 6 and dlb2 32 on those rows. A refusal early-out (refused 10 to 16 % cheaper already on three hosts) moves the truth below 1.0 and cuts n.
- [next run] The Windows tail (13 of 120 cells, one slow run, cpu busy the same): find its cause (the first 40 runs hold 5 of the 13) before n is sized, because it sets Windows' spread at 160 to 1600 nodes (0.5 to 0.74 against 0.146 at 16000), and with it whether Windows carries any contract beyond the batch slope.
- [next run] Who owns Windows' fixed 63.5 ms of publish, intent and lock at 1600 nodes (58 % of a write)? Report 03's 1600-node stack is the leaf author's input.
- [later] Run the lock-hold and readers-under-writers cells (C10, C12) once `derived_views` exists: on dlb2, 76 % of the hold is the entries rebuild; their n and margins follow E3's rule at each `after_a` pilot.

TODO (evolution log, `crates/rdm-bench/study/manifest.json`): once the coordinator agrees, add one entry with the date, stage "after baseline", the method above (every-row power at least 0.8, each row at its size's UCL spread, at the stated truths, n set at each `after_a` pilot within the cap), today's floors (Mac 6 from 1.6k, about 34 all sizes; dlb2 32 and about 55; Windows slopes only; CI as run), the source (this report's every-row tables, `truth_every_row.csv` and `every_row_power.py`), `agreed_by`, `effect_on_claim`. Not written here: no n or margin is agreed by this report.

## Pointers

- `__reports__/rdm_write_path/01-design_write_path_v0.md` (sections 1, 4, 9, 10, 11)
- `__reports__/rdm_write_path/02-architecture_concurrency_model_v0.md`
- `__reports__/rdm_write_path/leaves/run_ci/report.md`; `__reports__/rdm_write_path/leaves/run_bicmsi/report_v2.md`
- `__reports__/rdm_write_path/leaves/{bench_fix,baseline_close,windows_profile,analysis_truth}/report.md`
- Data of this report: `__reports__/rdm_write_path/leaves/findings_baseline/{stage_stacks.csv,profile_off_medians.csv,todays_verdicts.csv,truth_every_row.csv,every_row_power.py,stage_stack_by_host.png,slopes_against_lines.png}`
- `crates/rdm-bench/study/data/write_path/baseline/{mac,dlb2,ci/ubuntu,ci/macos}/`, `baseline_v3/bicmsi/`, `baseline_v2/{mac,dlb2,bicmsi}/`
- `crates/rdm-bench/analysis/rdm_analysis/{sizing,truth}.py`, `crates/rdm-bench/study/budget.py`
- Roadmap leaf: `__roadmap__/rdm-write-path/instruments/baseline/phase_a/findings_baseline.md`
