# after_a_mac: pilot, cost probe and re-pricing on mac

Data: `crates/rdm-bench/study/data/write_path/after_a/mac/pilot/` (`runs.csv`, `stages.csv`, `throughput.csv`, `writes.csv`, `manifest.json`, `dictionary.runs.json`, `logs/`) and `pilot/cost_probe/` (exploratory, never pooled). Built from the tag `rdm-write-path-after-a` (`1d11e782953f`), release, profile off, default features. Measurement only: no engine or bench code changed.

## What it means for the next step

The Mac fits C12 easily (0.064 at n = 16) but C10 at 16k is the weak point: the four-writer hold spreads widely (sd of log 0.27 against 0.15 for one writer), which gives C10 0.22 at n = 16, 0.26 at n = 12 (over the 0.25 ceiling) and 0.34 at n = 8 (over). So C10 needs n of about 14 or more on this host, or the ceiling goes to Eliott priced. The cost is also over the cap: the battery at n = 16 is about 2 h 45 against 1 h; n = 5 is the largest that fits. The concurrency windows dominate (about 1 minute per cell run). The four-writer cell works at both sizes, 140 writes, none refused, median lock wait 20 to 23 ms against a 6.6 to 7.7 ms hold. The Mac measurement ran 10:42 to 11:10 JST, finished before sleep; load was our own 30 processes (median load 23), plus the desktop and the other hosts' ssh.


## What ran

| step | grid | projected (matrix's own) | actual |
|:--|:--|:--|:--|
| E3 pilot | `conc_procs_p27_wp1` (1 writer) and `conc_procs_p30_w4` (4 writers), 1600 and 16000 x 10, 5 runs each (20 runs) | 10m | 17m (ratio 1.64) |
| cost probe | `write_path` grid (120 write cells; `project_outline` excluded, needs GraphView) plus the concurrency cells not in the pilot (w4 at 160, 500, 5000, and `conc_procs_c11_r30`), 1 run each | 6m | 7m (ratio 1.13) |

The matrix's projected-against-actual lines are in `logs/pilot.log` and `logs/probe.log` (or the `mac_` ones). Its model prices the concurrency family low (the 1600 cells have no price row): that is the main gap between projected and actual.

## E3 margins (delta), from 5 runs per arm

s4 and s1 are the standard deviations of the log of the per-run median hold (C10) or reads/s (C12). Power is at the upper 80 % limit of both spreads, as R06 section 10 asks. Recorded in `pilot/manifest.json` evolution log; the entry carries the table and a parsed `margin:` line at n = 16 (the battery's current n), to be recomputed from the same spreads at the agreed n.

| contract | size | s4 (4 writers) | s1 (1 writer) | n | delta | ceiling | power at upper 80 % spreads |
|:--|--:|--:|--:|--:|--:|--:|--:|
| C10 | 1600 x 10 | 0.068 | 0.209 | 8 | 0.2369 | 0.25 | 0.46 |
| C10 | 1600 x 10 | 0.068 | 0.209 | 12 | 0.1824 | 0.25 | 0.47 |
| C10 | 1600 x 10 | 0.068 | 0.209 | 16 | 0.1534 | 0.25 | 0.47 |
| C12 | 1600 x 10 | 0.084 | 0.059 | 8 | 0.0915 | 0.1 | 0.47 |
| C12 | 1600 x 10 | 0.084 | 0.059 | 12 | 0.0737 | 0.1 | 0.47 |
| C12 | 1600 x 10 | 0.084 | 0.059 | 16 | 0.0635 | 0.1 | 0.48 |
| C10 | 16000 x 10 | 0.267 | 0.154 | 8 | 0.3374 **over** | 0.25 | 0.47 |
| C10 | 16000 x 10 | 0.267 | 0.154 | 12 | 0.2602 **over** | 0.25 | 0.47 |
| C10 | 16000 x 10 | 0.267 | 0.154 | 16 | 0.2188 | 0.25 | 0.48 |
| C12 | 16000 x 10 | 0.025 | 0.040 | 8 | 0.0428 | 0.1 | 0.47 |
| C12 | 16000 x 10 | 0.025 | 0.040 | 12 | 0.0343 | 0.1 | 0.47 |
| C12 | 16000 x 10 | 0.025 | 0.040 | 16 | 0.0294 | 0.1 | 0.48 |

Host delta (larger of the two sizes):

| n | C10 | C12 |
|--:|--:|--:|
| 8 | 0.3374 | 0.0915 |
| 12 | 0.2602 | 0.0737 |
| 16 | 0.2188 | 0.0635 |


## Where the four-writer cell's time goes (the coordinator's added question)

Rebuild counters (`reopens`, `builds_swapped`, `builds_dropped`, `builds_busy`) exist only in a `lock-trace` build and are zero here; `stages.csv` of a profile-off run holds only the harness stages. So reader rebuilds are not recorded. What is recorded, medians over 5 runs: lock wait and hold per accepted write, and the window.

```
cell | per-write median ask ms | wait ms | hold ms | takes | writer-seconds waiting / window
('conc_procs_p27_wp1', '1600') 19.6 | 0.0 | 5.06 | 1 | wait 0.0s hold 0.21s of 1 writers x 30 s
('conc_procs_p27_wp1', '16000') 23.4 | 0.0 | 6.91 | 1 | wait 0.0s hold 0.29s of 1 writers x 30 s
('conc_procs_p30_w4', '1600') 39.9 | 19.7 | 6.61 | 1 | wait 5.0s hold 1.08s of 4 writers x 30 s
('conc_procs_p30_w4', '16000') 48.0 | 22.9 | 7.66 | 1 | wait 5.0s hold 1.36s of 4 writers x 30 s

```

```
cell | n | wall_s med | first_open_max ms med | overrun ms | lat p50 | p99 | max ms | accepted | refused | reads_per_s | load1 | cpu_busy
('conc_procs_p27_wp1', '1600') 5 30.0 | 0.1 | 6.7 | 19.9 | 41.6 | 41.6 | 35.0 | 0.0 | 30429.1 | 28.6 | nan
('conc_procs_p27_wp1', '16000') 5 30.6 | 0.1 | 649.2 | 23.6 | 48.8 | 48.8 | 35.0 | 0.0 | 21849.0 | 22.5 | nan
('conc_procs_p30_w4', '1600') 5 30.1 | 0.1 | 105.9 | 40.5 | 298.2 | 345.5 | 140.0 | 0.0 | 31022.5 | 29.4 | nan
('conc_procs_p30_w4', '16000') 5 31.3 | 0.1 | 1277.7 | 47.3 | 298.0 | 311.8 | 140.0 | 0.0 | 21703.5 | 20.6 | nan

```

## Re-pricing from the measured costs

`budget.py --runs-dir mac=<cost_probe> --print-measured` fails on this data (`ZeroDivisionError` in `build_fraction_from`: it needs a profile-on `cold_open` run at 1600 x 10, which a write-path probe never has; and `measured_table` keeps only cells with a `median_ns`, which the concurrency cells lack). The projection below is therefore the measured families, scaled by run index: battery(n) = copies and checkpoints once + n x (write set of the probe + the pilot's four concurrency cells per run index + the probe's other concurrency cells).

```
mac: probe write actual 166s over 120 cells; probe conc actual 247s over 4 cells [('conc_procs_p30_w4', '500'), ('conc_procs_c11_r30', '16000'), ('conc_procs_p30_w4', '160'), ('conc_procs_p30_w4', '5000')]; pilot conc actual 1027s (20 runs); copies 12s ckpt 8s
  n=1: 0h10 (638s) vs cap 1h00: within (18%)
  n=8: 1h22 (4965s) vs cap 1h00: OVER (138%)
  n=12: 2h03 (7438s) vs cap 1h00: OVER (207%)
  n=16: 2h45 (9910s) vs cap 1h00: OVER (275%)
  per-run overhead write 1.15s, pilot conc 20.7s, probe conc 39.2s
   69.3 s  conc_procs_p30_w4 5000x10
   69.2 s  conc_procs_p30_w4 500x10
   69.2 s  conc_procs_p30_w4 160x10
   52.1 s  conc_procs_p30_w4 16000x10
   51.6 s  conc_procs_p27_wp1 16000x10
  load_avg_1m of 144 runs: min 3.96 med 23.20 p95 34.41 max 49.01
  top write cells: ['3.0s write_batch_100_process 160x10', '2.7s write_batch_100_process 16000x1', '2.2s write_batch_100_process 500x1']

```

## Gates

| Gate | Result |
|:--|:--|
| `study_contract.py check .../mac/pilot/manifest.json` | RESULT=OK |
| `hygiene.py after_a_mac --base feat/rdm-write-path` | see the commit step |

## Anything odd

1. `data/dictionary.concurrency.json` allows `processes` 1, 4, 16, 30 but the one-writer arm runs 27 (26 readers and one writer): the pilot ships `dictionary.runs.json`, a copy with 27 added. The shared dictionary needs the value before the confirmatory manifest.
2. The matrix refuses a 1600-node concurrency pilot without `--accept-projection` (no price rows for it), as the probe P1 grids did.

## Step 2: the confirmatory run

Scope A at n = 13 (Eliott, R01 1b52ba49; Mac cap raised to 2 h 30), 15:36 to 17:39 JST on 2026-12-22. Projected 2 h 14 (measured-actual), the matrix model said 1 h 50; actual 2 h 04 (83 % of the cap), 1696 profile-off and 72 profile-on runs, 0 failures. No Sleep or Wake in `pmset -g log` over the span (run under `caffeinate -dims`), so no window is void. Gates: `study_contract.py check` RESULT=OK, `check_coverage.py --runs 13` finds all 131 expected cells (0 problems), `seams.py --negative-control` pass, hygiene ok. Margins from the pilot (C10 0.2477, C12 0.0707 at n = 13) are in the manifest's evolution log.
