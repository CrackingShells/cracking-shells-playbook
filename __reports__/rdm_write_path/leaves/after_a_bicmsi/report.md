# after_a_bicmsi: pilot, cost probe and re-pricing on bicmsi

Data: `crates/rdm-bench/study/data/write_path/after_a/bicmsi/pilot/` (`runs.csv`, `stages.csv`, `throughput.csv`, `writes.csv`, `manifest.json`, `dictionary.runs.json`, `logs/`) and `pilot/cost_probe/` (exploratory, never pooled). Built from the tag `rdm-write-path-after-a` (`1d11e782953f`), release, profile off, default features. Measurement only: no engine or bench code changed.

## What it means for the next step

bic-msi's margins are the tightest of the three hosts and under both ceilings at every n (C10 0.067 and C12 0.056 at n = 8; 0.045 and 0.039 at n = 16); n = 4 already holds both ceilings, but the arms need at least 3 runs. Cost, not noise, is the constraint here: one run index of the as-designed battery costs about 1 h 21 (the four pilot cells 29 min, the 16k write cells 24 min, the remaining concurrency cells about 24 min, plus about 5 min for the 96 smaller write cells, which the restricted probe did not run and which are scaled from dlb2). The as-designed battery at n = 4 is about 5 h 29, 73 % of the 7 h 30 cap; n = 16 for the write cells alone is 7 h 43 and does not fit. The four-writer cell works at both sizes (126 to 127 writes per run, none refused) but a writer waits about 230 ms for the lock against a 100 ms hold, so writers spend 30 to 32 s of 4 x 30 s waiting. Wall time per 16k run is about 270 s against a 30 s window: the extra 240 s is the writers' first open, not lock traffic; reader rebuild counters are not recorded in a profile-off build, so no rebuild share is claimed.


## What ran

| step | grid | projected (matrix's own) | actual |
|:--|:--|:--|:--|
| E3 pilot | `conc_procs_p27_wp1` (1 writer) and `conc_procs_p30_w4` (4 writers), 1600 and 16000 x 10, 5 runs each (20 runs) | 2h05 | 2h27 (ratio 1.17) |
| cost probe | `write_path` grid (120 write cells; `project_outline` excluded, needs GraphView) plus the concurrency cells not in the pilot (w4 at 160, 500, 5000, and `conc_procs_c11_r30`), 1 run each | 42m | 49m (ratio 1.19) |

The matrix's projected-against-actual lines are in `logs/pilot.log` and `logs/probe.log` (or the `mac_` ones). Its model prices the concurrency family low (the 1600 cells have no price row): that is the main gap between projected and actual.

## E3 margins (delta), from 5 runs per arm

s4 and s1 are the standard deviations of the log of the per-run median hold (C10) or reads/s (C12). Power is at the upper 80 % limit of both spreads, as R06 section 10 asks. Recorded in `pilot/manifest.json` evolution log; the entry carries the table and a parsed `margin:` line at n = 16 (the battery's current n), to be recomputed from the same spreads at the agreed n.

| contract | size | s4 (4 writers) | s1 (1 writer) | n | delta | ceiling | power at upper 80 % spreads |
|:--|--:|--:|--:|--:|--:|--:|--:|
| C10 | 1600 x 10 | 0.061 | 0.031 | 8 | 0.0670 | 0.25 | 0.47 |
| C10 | 1600 x 10 | 0.061 | 0.031 | 12 | 0.0528 | 0.25 | 0.47 |
| C10 | 1600 x 10 | 0.061 | 0.031 | 16 | 0.0450 | 0.25 | 0.47 |
| C12 | 1600 x 10 | 0.036 | 0.022 | 8 | 0.0386 | 0.1 | 0.47 |
| C12 | 1600 x 10 | 0.036 | 0.022 | 12 | 0.0309 | 0.1 | 0.47 |
| C12 | 1600 x 10 | 0.036 | 0.022 | 16 | 0.0265 | 0.1 | 0.48 |
| C10 | 16000 x 10 | 0.049 | 0.029 | 8 | 0.0547 | 0.25 | 0.47 |
| C10 | 16000 x 10 | 0.049 | 0.029 | 12 | 0.0433 | 0.25 | 0.47 |
| C10 | 16000 x 10 | 0.049 | 0.029 | 16 | 0.0370 | 0.25 | 0.48 |
| C12 | 16000 x 10 | 0.047 | 0.040 | 8 | 0.0561 | 0.1 | 0.47 |
| C12 | 16000 x 10 | 0.047 | 0.040 | 12 | 0.0451 | 0.1 | 0.47 |
| C12 | 16000 x 10 | 0.047 | 0.040 | 16 | 0.0388 | 0.1 | 0.48 |

Host delta (larger of the two sizes):

| n | C10 | C12 |
|--:|--:|--:|
| 8 | 0.0670 | 0.0561 |
| 12 | 0.0528 | 0.0451 |
| 16 | 0.0450 | 0.0388 |


## Where the four-writer cell's time goes (the coordinator's added question)

Rebuild counters (`reopens`, `builds_swapped`, `builds_dropped`, `builds_busy`) exist only in a `lock-trace` build and are zero here; `stages.csv` of a profile-off run holds only the harness stages. So reader rebuilds are not recorded. What is recorded, medians over 5 runs: lock wait and hold per accepted write, and the window.

```
cell | per-write median ask ms | wait ms | hold ms | takes | writer-seconds waiting / window
('conc_procs_p27_wp1', '1600') 83.6 | 0.0 | 79.45 | 1 | wait 0.0s hold 3.04s of 1 writers x 30 s
('conc_procs_p27_wp1', '16000') 82.4 | 0.0 | 78.83 | 1 | wait 0.0s hold 3.20s of 1 writers x 30 s
('conc_procs_p30_w4', '1600') 338.1 | 233.7 | 104.21 | 1 | wait 31.6s hold 15.09s of 4 writers x 30 s
('conc_procs_p30_w4', '16000') 325.0 | 230.9 | 98.31 | 1 | wait 30.4s hold 14.25s of 4 writers x 30 s

```

```
cell | n | wall_s med | first_open_max ms med | overrun ms | lat p50 | p99 | max ms | accepted | refused | reads_per_s | load1 | cpu_busy
('conc_procs_p27_wp1', '1600') 5 30.0 | 0.4 | 6.6 | 82.6 | 283.0 | 283.0 | 35.0 | 0.0 | 5730.1 | nan | 9.9
('conc_procs_p27_wp1', '16000') 5 270.6 | 0.4 | 240628.8 | 80.3 | 284.9 | 284.9 | 35.0 | 0.0 | 3953.9 | nan | 12.2
('conc_procs_p30_w4', '1600') 5 54.4 | 0.4 | 24357.2 | 332.5 | 1794.0 | 1846.5 | 127.0 | 0.0 | 4841.0 | nan | 7.0
('conc_procs_p30_w4', '16000') 5 269.7 | 0.4 | 239680.2 | 318.6 | 1651.2 | 1782.1 | 126.0 | 0.0 | 2901.4 | nan | 7.7

```

## Re-pricing from the measured costs

`budget.py --runs-dir bicmsi=<cost_probe> --print-measured` fails on this data (`ZeroDivisionError` in `build_fraction_from`: it needs a profile-on `cold_open` run at 1600 x 10, which a write-path probe never has; and `measured_table` keeps only cells with a `median_ns`, which the concurrency cells lack). The projection below is therefore the measured families, scaled by run index: battery(n) = copies and checkpoints once + n x (write set of the probe + the pilot's four concurrency cells per run index + the probe's other concurrency cells).

```

```

## Gates

| Gate | Result |
|:--|:--|
| `study_contract.py check .../bicmsi/pilot/manifest.json` | RESULT=OK |
| `hygiene.py after_a_bicmsi --base feat/rdm-write-path` | see the commit step |

## Anything odd

1. `data/dictionary.concurrency.json` allows `processes` 1, 4, 16, 30 but the one-writer arm runs 27 (26 readers and one writer): the pilot ships `dictionary.runs.json`, a copy with 27 added. The shared dictionary needs the value before the confirmatory manifest.
2. The matrix refuses a 1600-node concurrency pilot without `--accept-projection` (no price rows for it), as the probe P1 grids did.

## Battery scopes priced from measured actuals

Per run index: F = copies and checkpoints (231 s), write cells (16k measured 1438 s; 96 smaller write cells about 300 s, scaled from dlb2, not measured), the four pilot cells 1733 s, the other concurrency cells about 1414 s (probe wall minus write minus copies; split equally among its 4 cells, flagged).

| scope | n | projected | cap | % of cap |
|:--|:--|--:|--:|--:|
| A as designed | 4 | 5 h 29 | 7 h 30 | 73 % |
| B per family (writes 16, C10/C12 at 4, C9 at 3) | 16/4/3 | 10 h 59 | 7 h 30 | 147 % |
| C = B with 15 s windows (delta unknown, not run) | 16/4/3 | 10 h 52 | 7 h 30 | 145 % |

First-open share: a 16k run index opens the 26-reader pool once for both arms already (about 12.6 min, plus about 4 min session open). Each cell's writers then open stores for about 4.7 min, which is the 240 s overrun on each 16k concurrency cell. Window shortening therefore saves almost nothing on this host.

## Step 2: the confirmatory run

Scope A at n = 4 (Eliott, R01 1b52ba49), 15:33 to 22:25 JST on 2026-12-22 for the matrices: profile-on 7 min (36 runs), profile-off 6 h 30 (544 runs). Projected 5 h 29 (measured-actual), the matrix model said 7 h 29; actual 6 h 30 plus a 28 min rerun, 87 % of the 7 h 30 cap (the projection was 18 % low, mostly concurrency: 13368 s against 5908 s modelled, offset by write 9312 s against 15298 s). One run of `conc_procs_c11_r30` (off-00087-01) failed with "a writer did not get ready" and is an excluded row; the matrix carried on, and that run was rerun alone (`--run-id rerun`, `logs/matrix_rerun.log`), its row kept in its place. The failure is a flaky defect of a read-only cell starting a writer; it is reported, not fixed. Gates: `study_contract.py check` RESULT=OK, `check_coverage.py --runs 4` all 131 expected cells (0 problems), `seams.py --negative-control` pass (on the host), hygiene ok. Margins from the pilot (C10 0.1082, C12 0.0848 at n = 4) are in the manifest's evolution log.
