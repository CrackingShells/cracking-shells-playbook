# rdm_write_path: where a write's time goes before phase A (Findings v0)

Date: 2026-12-20

---
type: findings
topic: rdm_write_path
date: 2026-12-20
version: v0
prior-version: none
key-metric: share of a 16000-node write spent revalidating the campaign on the Mac: 63 % (prior: N/A, delta: N/A)
decision-required: confirm
---

## Headline Result

metric: share of one write (16000 nodes, history 10) spent revalidating the whole campaign (`sync_kind`), Mac lab host
value: 63 (145 ms of 230 ms); Linux lab host 0 (0.03 ms of 185 ms)
unit: percent of the write's wall time
prior: N/A (first run)
direction: new

**What this means for phase A.** Design 01's leaf order (section 4) holds on Linux and Windows and needs one amendment on macOS.

- On Linux (lab and CI) and Windows at 16000 nodes the cost is the write itself: deriving per op (`campaign_index`, 36 to 48 %), cloning and writing through (`engine_write`, 34 to 41 %), then the revision walks (`revisions`, 8 to 15 %). Design 01's dependency order (campaign_index, revisions and change_journal at level 4; engine_write at level 5) fits that ranking.
- **Windows at 1600 nodes differs** (new, from the complete Windows baseline): 58 % of a 108 ms write (62 ms) is publish, intent, lock and snapshot publication, which no level 4 to 6 leaf removes; apply (19 ms) and clone-and-write-through (18 ms) are 17 % each. At 16000 nodes the file-bound part is about a quarter of the write (`windows_profile`). This durability and snapshot cost stays after phase A's leaves, so on Windows the gain of phase A shrinks with the campaign. The design's order is silent here: whether `snapshot_backing` (phase B) or a change to the publish step owns it is for the leaf author to decide.
- On macOS the first cost is revalidation, 58 to 63 % of a write (145 ms lab, 248 ms hosted). The Mac's "unattributed ~140 ms" is now attributed: it is `sync_kind`, the `list_dir` and `stat` of the whole campaign (16 005 stats per write). It belongs to `change_journal` (replaces the revalidation) and to `engine_write` (stops calling `refresh_for_write`). `change_journal` therefore pays off most on macOS and not at all on Linux or Windows. Keep it at level 4, as designed, and read its gain on the Mac host only.
- A refused batch and a dry run cost the same as an accepted batch of the same size today (ratio 0.92 to 1.01 at 16000 nodes on Mac, dlb2 and Windows). The refusal-or-dry-run contract (C2b) starts at ratio 1.0 on its margin, so it is a guard for what `engine_write` must keep, not a gain to chase.
- **n (proposed, not agreed)**, per cell, with the cost of the profile-off battery against each host's cap:

  | Host | n | Battery | Cap | What it carries |
  |---|---|---|---|---|
  | Mac | 6 | 42 min | 1 h | cost slope, batch slope, refusal ratio from 1600 nodes up |
  | dlb2 | 17 | 55 min | 1 h | cost slope, batch slope, refusal ratio from 1600 nodes up |
  | Windows | 4 | 6 h 04 by the model (about 3 h 50 at the rate the v3 run measured) | 7 h 30 | cost slope and batch slope only |
  | CI Linux, CI macOS | 9 and 8 replicates, as run | already spent | | cost slope and batch slope, per OS |

  Windows is the exception to "sized from data". Its pooled spread is 0.468 because 13 of 120 cells have one run above 1.5 times the cell median (host load, cpu busy 8 % median), which would need 43 runs (median over cells, 144 at most) for the cost slope. Cells at 16000 nodes are quiet (0.146) and the typical cell sd of the log is 0.05 to 0.10. n=4 is what the cap allows; it is a budget choice, not a power result.
- The Windows baseline is complete (run version 3, `baseline_v3/bicmsi`, harness `7cc8a78f87bb`, 399 kept rows, all signatures OK, n = 3). Its profile-on stage grid is at 1600 nodes only; the stage split at 16000 nodes is `windows_profile`'s (v2), flagged below.

Everything below is exploratory. The descriptive slopes, variances and stacks are not verdicts of any contract: three runs per lab cell, eight or nine on CI. Versions are read apart: v1 (`baseline/<host>`, harness `e6b4f0659015`) for the Mac and dlb2 write grid, v2 (`baseline_v2/<host>`, harness `eb65fd1079a6`, Windows `678b4afc5a25`) for the concurrency cells, v3 (`baseline_v3/bicmsi`, harness `7cc8a78f87bb`, the CI pin) for the Windows write grid, CI at pin `00e50419a0af`.

Names used for the contracts of design 01: cost slope against size (C1), batch slope against op count (C2a), refusal or dry run against accepted batch (C2b), projection median against the OS line (C6a), history 1 against 10 equivalence (C6b), lock hold against size (C9), lock hold against writers (C10), lock capacity at 30 writes per second (C11), readers under writers (C12).

## Results Tables

### Per-host stacks: one `write_replace_process` write, 16000 nodes, history 10 (ms per write)

Profile-on runs, median over kept runs; stage time is the span's exclusive time divided by the write count. The Windows column is the median of `windows_profile`'s three profile-on runs (v2, 905 ms). **Flag:** two of its three runs (905 and 923 ms) sit about 40 % above the baseline v3 profile-off runs of the same cell (641, 647 and 648 ms, spread 0.5 %), likely host load. The split is the best available at 16000 nodes, not a measurement under the v3 conditions. The Windows stack measured under v3 is at 1600 nodes, in the next table.

| Stage group | leaf it belongs to | Mac lab | Linux dlb2 | Windows lab (`windows_profile`, flagged) | CI Linux | CI macOS |
|---|---|---|---|---|---|---|
| revalidation of the campaign (`sync_kind`, `entries.*`, `run.refresh`) | `change_journal`, `engine_write` | 145.1 | 0.0 | 0.4 | 0.0 | 248.0 |
| apply: derive per op (`run.apply`) | `campaign_index` | 44.6 | 75.7 | 322.0 | 74.6 | 116.5 |
| clone and write-through (`run.clone`, `run.write_through`) | `engine_write` (undo log) | 23.9 | 75.5 | 308.9 | 54.9 | 38.9 |
| revision walks (`*.tree_rev`) | `revisions` | 9.4 | 15.6 | 131.8 | 11.9 | 14.4 |
| plan and whole check (`run.plan`, `run.check_whole`) | `engine_write` | 4.5 | 15.0 | 33.2 | 11.2 | 8.6 |
| publish, intent, lock, loads, other | various | 2.1 | 3.1 | 108.9 | 2.1 | 4.1 |
| sum of stages | | 229.7 | 184.8 | 905.2 | 154.8 | 430.5 |
| wall time of the write (profile-off median) | | 230.1 | 184.5 | 904.6 (profile-on) | 150.6 | 434.6 |
| unattributed | | 0 | 0 | 0 | 0 | 0 |

Share of the write: Mac 63 / 19 / 10 / 4 / 2 / 1 %; dlb2 0 / 41 / 41 / 8 / 8 / 2 %; Windows 0 / 36 / 34 / 15 / 4 / 12 %; CI Linux 0 / 48 / 35 / 8 / 7 / 1 %; CI macOS 58 / 27 / 9 / 3 / 2 / 1 %.

### Windows stacks at 1600 nodes, history 10 (baseline v3, profile-on, median of 3 runs, ms per write)

| Cell | wall | revalidation | apply | clone and write-through | revision walks | plan and check | publish, intent, lock, other | unattributed |
|---|---|---|---|---|---|---|---|---|
| replace | 108.2 | 0.2 | 18.8 | 18.3 | 5.7 | 2.3 | 62.4 | 0.0 |
| create | 109.1 | 0.1 | 19.0 | 19.1 | 6.0 | 2.3 | 65.1 | 0.0 |
| move | 101.5 | 0.2 | 19.0 | 17.9 | 5.8 | 2.3 | 59.0 | 0.0 |
| move_dir | 105.7 | 0.2 | 19.8 | 18.9 | 6.2 | 2.5 | 65.2 | 0.0 |
| rename_dir | 106.6 | 0.2 | 19.0 | 18.2 | 5.9 | 2.3 | 59.7 | 0.0 |
| delete_subtree_10 | 130.9 | 0.4 | 19.4 | 19.5 | 5.7 | 2.6 | 81.2 | 0.0 |
| comment | 58.3 | 0.1 | 0.0 | 17.1 | 1.3 | 2.2 | 39.7 | 0.0 |
| batch of 1 / 10 / 100 | 111.5 / 408.9 / 3283.6 | 0.2 / 0.4 / 1.2 | 19.3 / 186.5 / 1867.4 | 18.9 / 23.6 / 66.8 | 5.8 / 5.7 / 5.7 | 2.4 / 2.4 / 3.1 | 69.7 / 186.1 / 1338.6 | 0.0 / 0.1 / 0.8 |
| dry run / refused batch of 10 | 231.5 / 237.6 | 0.2 / 0.2 | 190.7 / 198.0 | 11.0 / 11.2 | 1.4 / 0.0 | 2.5 / 0.0 | 25.6 / 30.7 | 0.1 / 0.1 |

The "publish, intent, lock, other" group of one replace is `apply_plan.publish` 18.4, `run.publish_snapshot` 16.3, `apply_plan.intent` 11.5 and `lock.acquire` 7.6 ms, plus the spans' own time. A dry run and a refused batch spend 191 to 198 ms in `run.apply`, so the cost the Windows run report calls the walk of the campaign is the per-op derive. Stage sums are within 5 ms of the wall in every cell.

### Other write cells: the same story at other shapes

| Cell (16000 nodes, history 10) | Mac | dlb2 | Windows |
|---|---|---|---|
| comment, ms | 173.7 | 84.6 | 252.7 |
| batch of 1 / 10 / 100, ms | 229.7 / 592 / 4276 | 180.6 / 855 / 7483 | 638 / 3442 / 36430 |
| dry run / refused batch of 10, ms | 596 / 581 | 826 / 763 | 3180 / 3187 |
| revalidation at 1600 nodes, history 10 | 13 ms of ~21 ms | 0 | 0.2 ms of 108 |
| replace, ms (profile-off) | 230.1 | 184.5 | 647.4 [641, 648] |

The Mac's 12 write cells all carry the same revalidation (142 to 145 ms at 16000 nodes), independent of what the write does. Windows at 16000 nodes (baseline v3, profile-off): a refused or dry-run batch of 10 costs 3.2 s against 3.4 s for the accepted batch, and a single write (647 ms) is 6.2 times its 1600-node self (105 ms) for 10 times the nodes. The hosted macOS runner's `write_delete_subtree_10_process` stage sum (676 ms) exceeds its wall (446 ms): a stage-accounting oddity on that runner, left unexplained here.

### Descriptive slopes (exploratory, `judge_write_path` points, 95 % bootstrap intervals not shown)

| Quantity | Mac | dlb2 | Windows | CI Linux | CI macOS |
|---|---|---|---|---|---|
| log-log cost slope against size, 8 write cells, history 1 (range of points) | 0.82 to 0.91 | 0.84 to 1.04 | 0.46 to 0.68 | 0.84 to 1.03 | 0.75 to 0.91 |
| same, history 10 | 0.91 to 0.99 | 0.97 to 1.03 | 0.39 to 0.62 | 0.94 to 1.02 | 0.89 to 0.97 |
| batch slope against op count, history 1, 160 to 16000 nodes | 0.88 to 0.76 | 1.03 to 0.81 | 0.73 to 0.87 | 1.06 to 0.90 | 0.91 to 0.80 |
| same, history 10 | 0.89 to 0.65 | 1.08 to 0.81 | 0.72 to 0.88 | 1.06 to 0.85 | 0.86 to 0.72 |

A slope of 1 is linear in size, and design 01's line for the cost slope against size (C1) is 0.1. Today every Mac, Linux and macOS cell is near 1; Windows reads 0.4 to 0.7 because about 60 ms of publish and lock per write flattens the line at small sizes, and that is still 4 to 7 times the line. So the contract is expected to fail on the baseline (outcome "evidence against" on all 16 rows of every host that has them) and pass only once phase A lands. The batch slope falls below the line of 1 from 500 nodes up on every host, and sits slightly above 1 at 160 nodes on Linux (1.03 to 1.08).

### Variance per cell, profile-off runs (CV of the per-run median, over write cells)

| Nodes | Mac (3 runs) median / max | dlb2 (3) | CI Linux (9) | CI macOS (8) |
|---|---|---|---|---|
| 160 | 8.1 / 21.6 % | 7.4 / 27.7 % | 18.8 / 27.6 % | 21.1 / 53.8 % |
| 500 | 3.2 / 15.9 | 3.9 / 20.8 | 16.8 / 21.9 | 15.3 / 33.0 |
| 1600 | 1.6 / 5.2 | 2.9 / 11.7 | 17.1 / 24.2 | 15.0 / 27.7 |
| 5000 | 2.0 / 14.7 | 4.2 / 14.8 | 18.8 / 28.0 | 17.9 / 38.1 |
| 16000 | 1.2 / 2.8 | 7.1 / 28.0 | 17.9 / 22.7 | 14.1 / 28.2 |
| machine load, 1 min (median / p95) | 1.9 / 2.6 | 0.9 / 1.0 | 3.3 / 13.5 | 1.7 / 4.3 |

Windows (baseline v3, 3 runs; CV of the per-run median, median / max): 160 nodes 10.0 / 113.5 %; 500, 6.5 / 70.2; 1600, 5.8 / 83.0; 5000, 6.6 / 34.9; 16000, 5.1 / 28.7. Load covariate: cpu busy 7.9 % median, 12.4 % p95, 18.1 % max (not the 1-minute load average above). The typical cell is as quiet as dlb2's, and the pooled spread is carried by a tail: 13 of 120 cells (5 at 1600 nodes, 3 at 5000, 3 at 16000, 2 at 160) have one run above 1.5 times the cell median. `write_replace_process` at 16000 nodes: 641, 647 and 648 ms (CV 0.5 %).

Pooled spread used for sizing (upper 95 % limit of the sd of the log per-run median, over write cells): Mac 0.0612 (0.0193 from 16000-node cells alone, 0.0951 from 500 nodes and under), dlb2 0.0979, CI Linux 0.1875, CI macOS 0.1922. Windows 0.468 (0.146 from 16000-node cells alone, 0.496 from 1600, 0.684 from 500 nodes and under), replacing the read path's placeholder 0.9457.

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

### n per cell by simulation (`rdm_analysis.sizing`, 80 % power, one-sided 5 %)

The 10 % rule (a run count whose interval half-width is under 10 % of its margin) gives hundreds of runs for the two ratio contracts and is not a usable rule here; the power rule is. Groups are (contract, expected true value, history, size set); numbers are the largest n among them.

| Contract, assumption | Mac | dlb2 | Windows | CI Linux | CI macOS |
|---|---|---|---|---|---|
| cost slope against size (C1), true slope 0 | 3 | 8 | 144 (median 43) | 5 | 8 |
| cost slope against size (C1), true slope 0.05 | 10 | 32 | 574 (171) | 19 | 29 |
| batch slope against op count (C2a), true slope 0.5 or 0.8 | 2 | 2 | 5 | 2 | 2 |
| refusal or dry run (C2b), true ratio 1.0, all sizes | 55 (median 6) | 17 (7) | 2859 (356) | 214 | 187 |
| C2b, true ratio 1.0, sizes from 1600 up | 6 | 14 | 2859 | 127 | 187 |
| C2b, true ratio 1.05, all sizes | 230 | 68 | 11998 | 899 | 784 |
| C2b, true ratio 1.05, sizes from 1600 up | 25 | 58 | 11998 | not split | not split |

Windows' numbers come from its pooled spread (0.468), which is a tail of loaded runs; they are what `sizing` says and not what a quiet Windows host would need. Under the typical cell spread the Windows cost slope would size like dlb2's (single digits), but that is a different claim and is not what the contract is judged on.

Sensitivity curve (cost slope against size, half-width of the 95 % interval at the worst spread, and the smallest true slope the contract can then separate from the line of 0.1, "minimum detectable"):

| Runs per cell | 3 | 4 | 8 | 16 | 32 |
|---|---|---|---|---|---|
| Mac (upper spread 0.178): half-width | 0.058 | 0.050 | 0.036 | 0.025 | 0.018 |
| Mac: detects a true slope below | 0.012 | 0.024 | 0.046 | 0.062 | 0.073 |
| dlb2 (0.330): half-width | 0.108 | 0.094 | 0.066 | 0.047 | 0.033 |
| dlb2: detects a true slope below | none | none | 0.000 | 0.029 | 0.050 |
| Windows (upper spread 1.398): half-width | | 0.396 | 0.280 | 0.198 | 0.140 |
| Windows: detects a true slope below | | none | none | none | none (-0.112) |

Windows cannot resolve the line of 0.1 at any n up to 32 on its worst spread: the half-width is 0.14 at 32 runs. Under a 1.5 times larger spread the Mac at n=8 detects below 0.019 and dlb2 at n=32 below 0.025.

### Runtime of the profile-off battery per n and host (`budget.py`, probe 3 runs, window 35 s)

| Runs per cell | 3 | 5 | 6 | 8 | 10 | 12 | 16 | 17 | 24 | 32 | 64 |
|---|---|---|---|---|---|---|---|---|---|---|---|
| Mac (cap 1 h) | 21 m | 35 m | 42 m | 56 m | 1 h 10 | 1 h 23 | 1 h 51 | 1 h 58 | 2 h 47 | 3 h 43 | 7 h 26 |
| dlb2 (cap 1 h) | 11 m | 17 m | 21 m | 27 m | 33 m | 40 m | 52 m | 55 m | 1 h 17 | 1 h 42 | 3 h 24 |
| Windows (cap 7.5 h), by the model | 4 h 36 | 7 h 32 | 9 h 01 | 11 h 57 | 14 h 54 | 17 h 50 | 23 h 43 | 25 h 11 | 35 h 29 | 47 h 14 | 94 h 17 |

n=4 costs 6 h 04 on Windows (Mac 28 min, dlb2 14 min), n=9 costs 13 h 25 (Mac 1 h 03, dlb2 30 min).

The probe grid (12 cells) costs 5 m 18 on the Mac, 4 m 01 on dlb2 and 13 m 05 on Windows, on top of the battery. Model against actual: the Mac model over-projects (about 0.75), dlb2 is about 1.0 to 1.4, Windows is the over-projected host in the v3 run: 4 h 46 projected against 2 h 35 actual for the profile-off matrix, 12 min against 6 min for the profile-on one (ratios 0.54 and 0.52), so at the measured rate n=8 costs about 7 h and n=4 about 3 h 50. Earlier Windows runs under-projected (writes 4.9 times dlb2's; the 4-writer window overran by 261 to 289 s), so the ratio is one measurement. Hosted CI Linux ran at 0.52 to 0.69 of its 22 m 50 model, hosted macOS at 1.08 to 2.11 of its 20 m 28 model.

### Known-truth rerun with the baseline's spreads (500 simulations, `rdm_analysis.truth --write-path`)

False-pass rate on the line (nominal at most 0.05; at most this over the contract's rows) and power when the truth is well inside the line. Wilson 95 % intervals are in the raw output.

| Spread (host), runs | False pass: cost slope against size / batch slope / refusal vs batch / history equivalence | Power: cost slope / refusal vs batch / history equivalence |
|---|---|---|
| 0.0612 (Mac), 3 | 0.038 / 0.047 / 0.049 / 0.044 | 0.999 / 0.557 / 0.282 |
| 0.0612 (Mac), 6 | 0.029 / 0.041 / 0.037 / 0.034 | 1.000 / 0.806 / 0.627 |
| 0.0612 (Mac), 8 | 0.031 / 0.041 / 0.037 / 0.042 | 1.000 / 0.919 / 0.834 |
| 0.0612 (Mac), 16 | 0.033 / 0.038 / 0.037 / 0.036 | 1.000 / 0.998 / 0.994 |
| 0.0979 (dlb2), 3 | 0.038 / 0.047 / 0.049 / 0.023 | 0.993 / 0.321 / 0.065 |
| 0.0979 (dlb2), 8 | 0.031 / 0.043 / 0.037 / 0.037 | 1.000 / 0.627 / 0.292 |
| 0.0979 (dlb2), 16 | 0.034 / 0.038 / 0.038 / 0.036 | 1.000 / 0.876 / 0.767 |
| 0.0979 (dlb2), 17 | 0.029 / 0.032 / 0.037 / 0.030 | 1.000 / 0.884 / 0.774 |
| 0.1875 (CI Linux), 3 | 0.038 / 0.047 / 0.049 / 0.004 | 0.887 / 0.158 / 0.004 |
| 0.1875 (CI Linux), 16 | 0.034 / 0.038 / 0.038 / 0.013 | 1.000 / 0.423 / 0.056 |
| 0.1459 (Windows, 16000-node cells), 3 | 0.038 / 0.047 / 0.049 / 0.010 | 0.958 / 0.207 / 0.012 |
| 0.1459 (Windows, 16000-node cells), 8 | 0.031 / 0.041 / 0.037 / 0.013 | 1.000 / 0.367 / 0.042 |
| 0.1459 (Windows, 16000-node cells), 16 | 0.034 / 0.038 / 0.038 / 0.027 | 1.000 / 0.599 / 0.254 |
| 0.468 (Windows, pooled), 3 | 0.038 / 0.047 / 0.049 / 0.000 | 0.361 / 0.086 / 0.000 |
| 0.468 (Windows, pooled), 8 | 0.031 / 0.043 / 0.036 / 0.000 | 0.700 / 0.092 / 0.000 |
| 0.468 (Windows, pooled), 16 | 0.033 / 0.038 / 0.038 / 0.000 | 0.944 / 0.131 / 0.000 |
| 0.468 (Windows, pooled), 32 | 0.035 / 0.038 / 0.038 / 0.000 | 0.998 / 0.180 / 0.000 |
| 0.1922 (CI macOS), 3 | 0.038 / 0.047 / 0.049 / 0.004 | 0.876 / 0.153 / 0.003 |
| 0.1922 (CI macOS), 16 | 0.034 / 0.038 / 0.038 / 0.013 | 1.000 / 0.408 / 0.048 |

On Windows the cost slope against size is carried at the pooled spread only from 16 runs (0.944), the refusal ratio and the history equivalence at no n tried (0.18 and 0.000 at 32): the pooled tail makes them unjudgeable on that host, as the placeholder 0.9457 did for the read path. The false-pass rate stays at or below 0.05 at every Windows spread and run count. The share of simulations in which every row of a contract supports (the verdict the contract uses) tracks the same ordering; the intersection-union false pass is 0.000 (Wilson bound 0.008) in every row above. The projection-median contract (C6a) is a power-only column in this simulation (it has no known-truth line in design 01 section 9.3) and is left out.

## Observations

| Signal | Baseline / Expected | Observed [source] | Interpretation |
|--------|--------------------|--------------------|----------------|
| Mac's unattributed time | design 01 section 1: about 140 ms per write, inferred as the revalidation of the whole campaign (`revalidate_nodes`) | 145.1 ms of 229.7, all in `sync_kind` (`list_dir` about 98 ms, `stat` about 35 ms, 16 005 stats per write); unattributed is now 0 [source: baseline/mac stages.csv] | The inference was right. The cost is in the leaf set the design already has (`change_journal`, `engine_write`), not a new leaf |
| Linux per-stage costs | design 01 section 1: `run.apply` 76 ms, `run.clone` 29 ms | apply 75.7 ms, clone and write-through 75.5 ms (clone about 33 ms) [source: baseline/dlb2] | `run.apply` agrees. The clone is about 4 ms above the design's figure and the write-through adds 42 ms the design did not list |
| Leaf order by measured cost | `campaign_index`, `revisions`, `change_journal` (level 4) before `engine_write` (level 5) | Linux and Windows: `campaign_index` first (41 and 36 %), `engine_write` second (41 and 34 %), `revisions` third (8 and 15 %). Mac: revalidation first (63 %) [source: stacks table] | Order holds for Linux and Windows. On macOS the first gain is in `change_journal`, then `campaign_index` (19 %) |
| Refusal and dry run against accepted batch | design 01: refusal and dry run should cost no more than an accepted batch | ratio 0.97 to 1.01 at 16000 nodes on the Mac, 0.34 to 0.46 at 160; 826 and 763 ms against 855 ms on dlb2 [source: `judge_write_path`, baseline/{mac,dlb2}] | Both do the whole planning and check today, so the ratio starts near 1.0 and the contract holds as a guard |
| Cost against size | contract line 0.1 | points 0.82 to 1.03 on all hosts [source: `judge_write_path`] | Writes are linear in the campaign today. Phase A's headline claim has the whole distance to travel |
| Four writers at 16000 nodes | design 02 (concurrency model): holds grow with writers | accepted 5 to 7 (Mac), 12 to 13 (dlb2), 4 to 6 (Windows) of 20 to 23 offered; overrun 19 to 23 s (Mac), 0 (dlb2), 261 to 284 s (Windows) [source: baseline_v2/*] | The lock hold is an engine cost. Every accepted write on dlb2 rebuilds the entries under the lock, 2.3 of its 3.0 s hold (76 %), which supports `derived_views` before `fair_lock` |
| Windows in-memory cost at 16000 nodes | none yet | stages 4.7 times dlb2's; 73 % in memory and 25 % file-bound; large directories (2000 entries and up) cost 5 to 10 times per operation; mimalloc cuts the write by 26 % [source: `windows_profile`, baseline_v2/bicmsi; flagged: two of its three runs sit 40 % above the v3 profile-off spread] | At 16000 nodes Windows is dominated by the in-memory work phase A removes, so the same leaves help; the allocator and directory costs sit outside them |
| Windows file-bound cost at 1600 nodes | none yet | publish, intent, lock and snapshot publication are 62 of 108 ms (58 %) of a replace; apply and clone-and-write-through 19 and 18 ms [source: baseline_v3/bicmsi stages] | The fixed part of a Windows write is not on the list of any level 4 to 6 leaf. Small campaigns gain least from phase A on Windows |
| Windows quietness | placeholder spread 0.9457 [source: `analysis_truth`] | typical cell CV 5 to 10 %, 13 of 120 cells with one run above 1.5 times the median, cpu busy 8 % median [source: baseline_v3/bicmsi runs] | The host is quiet but heavy-tailed; the pooled spread (0.468) overstates a typical cell and understates a bad run. Medians are the right summary, and n=3 cannot separate a slow run from a cause |
| Spread against the read path's placeholders | Mac 0.2301, dlb2 0.356, Windows 0.9457 [source: `analysis_truth`] | Mac 0.0612, dlb2 0.0979, Windows 0.468, CI 0.19 [source: sizing] | The write grid is much quieter than the placeholders on every host, and Windows less so than the others: n shrinks for Mac and dlb2, and CI's and Windows' spreads set the part of the contract each can carry |

## Charts & Visualizations

![Stacked stage costs of one 16000-node write per host](leaves/findings_baseline/stage_stack_by_host.png)

type: stacked horizontal bars. axes: x, ms per `write_replace_process` write (16000 nodes, history 10, profile-on, median of runs); y, host (Mac, dlb2, Windows, CI Linux, CI macOS). key data points: Mac 230 ms with 145 ms revalidation; dlb2 185 ms with none; Windows 905 ms (`windows_profile`'s median run, flagged: v3 reads 647 ms profile-off); CI Linux 155 ms; CI macOS 431 ms with 248 ms revalidation. statistical summary: three runs per lab host, nine and eight replicate runners on CI; no intervals, exploratory. trend direction: revalidation is a macOS cost on both the lab Mac and the hosted runner; everywhere else apply and clone-and-write-through share the write.

Sensitivity curve (cost slope against size): half-width of the 95 % interval against runs per cell, at the worst spread. Mac: 0.058 at 3 runs, 0.036 at 8, 0.025 at 16. dlb2: 0.108 at 3, 0.066 at 8, 0.047 at 16, 0.033 at 32. Both halve between 3 and 16 to 32 runs. It is given as a table above, with the line it must resolve (0.1) and the smallest true slope each n can separate from it.

## Contradictions & Surprises

- Windows 16000-node stage split and the Windows run are not the same measurement. `windows_profile`'s profile-on runs read 665, 905 and 923 ms for the replace; baseline v3 profile-off reads 641 to 648 ms. The stage split cited at 16000 nodes is flagged; the 1600-node split is v3.
- The leaf texts for the baseline runs give a coverage and a seams gate that cannot pass as worded: the default coverage grid is the read path's cell list (it fails on every host, 126 and 128 problems on Mac and dlb2), and the seams data mode is a read-path check. `baseline_close`'s corrected commands pass (`--cells logs/grid_baseline.csv --runs 3`, or `--grid write_path_ci`).
- The model over-projects the hosted Linux runner (0.52 to 0.69) and under-projects hosted macOS (1.08 to 2.11); on the Windows v3 run it over-projected (0.52 to 0.54). The dispatch prints no projection, so that gate is "not met as worded".
- Refusal and dry run cost the same as an accepted batch of 10 today (592, 596 and 581 ms on the Mac). The contract starts at its margin.

## Steering Questions

- [now] Agree n per cell (proposed): Mac 6 (42 min of 1 h), dlb2 17 (55 min of 1 h), Windows 4 (6 h 04 by the model of 7 h 30). Mac 6 clears the cost slope, the batch slope and the refusal ratio at sizes from 1600 nodes up, with 0.806 power on the refusal ratio and 0.627 on the history equivalence; Mac 8 (56 min) gives 0.919 and 0.834. dlb2 17 gives 1.000 on the cost slope, 0.884 per row on the refusal ratio and 0.774 per row on the history equivalence (the share of simulations where every row supports is 0.54 and 0.21). Windows 4 is a budget choice: at the pooled spread no n up to 32 gives its refusal ratio or history equivalence a verdict, and its cost slope needs 16 runs for 0.944 power. The margins stay with each contract's `after_a` leaf. The agreement goes to the evolution log (TODO below).
- [now] Windows: is the pooled tail (13 of 120 cells with one slow run) a host-load artefact to fix by a quieter protocol (cpu busy 8 % median) or a feature to keep in the Windows verdict? If fixed, the cost slope fits n=4 to 8 on the typical spread (0.05 to 0.10); if kept, only the slope contracts are claimed on Windows.
- [next run] Who owns Windows' fixed 62 ms of publish, intent and lock at 1600 nodes: the engine write leaf, `snapshot_backing`, or none? Its leaf author needs the 1600-node stack in this report.
- [next run] CI at 9 replicates carries the cost slope and the batch slope but not the refusal ratio (214 and 187 runs needed at ratio 1.0). Report CI as per-OS numbers for those two contracts only, or raise replicates?
- [next run] Does `change_journal` go ahead of `campaign_index` for the Mac's first phase A cut? On the Mac it removes 63 % of a write, on Linux nothing. A per-host reading of its gate is needed in its leaf.
- [later] Run the concurrency probe's lock-hold and readers-under-writers cells (C10 and C12) once `derived_views` exists: on dlb2, 76 % of the hold is the entries rebuild, and the n for those two contracts is chosen against the budget in their `after_a` leaves (E3).

TODO (evolution log, `crates/rdm-bench/study/manifest.json`): once the coordinator agrees n on Eliott's delegation, add one entry with the date, stage "after baseline", the n per cell and host (proposed: Mac 6, dlb2 17, Windows 4, CI 9 replicates), the source (this report, the sizing and `budget.py` tables above), `agreed_by`, and `effect_on_claim`. Not written here: n is proposed only, and no margin is changed by this report.

## Pointers

- `__reports__/rdm_write_path/01-design_write_path_v0.md` (sections 1, 4, 9, 10, 11)
- `__reports__/rdm_write_path/02-architecture_concurrency_model_v0.md`
- `__reports__/rdm_write_path/leaves/run_ci/report.md` (CI dispatches, projection against actual, gate table)
- `__reports__/rdm_write_path/leaves/{bench_fix,baseline_close,windows_profile,analysis_truth}/report.md`
- `crates/rdm-bench/study/data/write_path/baseline/{mac,dlb2,ci/ubuntu,ci/macos}/`, `crates/rdm-bench/study/data/write_path/baseline_v3/bicmsi/`, `crates/rdm-bench/study/data/write_path/baseline_v2/{mac,dlb2,bicmsi}/`, `__reports__/rdm_write_path/leaves/run_bicmsi/report_v2.md`
- `crates/rdm-bench/analysis/rdm_analysis/{sizing,truth}.py`, `crates/rdm-bench/study/budget.py`
- Roadmap leaf: `__roadmap__/rdm-write-path/instruments/baseline/phase_a/findings_baseline.md`
- Figure: `__reports__/rdm_write_path/leaves/findings_baseline/stage_stack_by_host.png`
