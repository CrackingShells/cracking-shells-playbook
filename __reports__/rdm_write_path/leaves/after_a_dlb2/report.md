# after_a_dlb2: pilot, cost probe and re-pricing on dlb2

Data: `crates/rdm-bench/study/data/write_path/after_a/dlb2/pilot/` (`runs.csv`, `stages.csv`, `throughput.csv`, `writes.csv`, `manifest.json`, `dictionary.runs.json`, `logs/`) and `pilot/cost_probe/` (exploratory, never pooled). Built from the tag `rdm-write-path-after-a` (`1d11e782953f`), release, profile off, default features. Measurement only: no engine or bench code changed.

## What it means for the next step

dlb2's margins are tight and under both ceilings at every n tried (C10 0.17 and C12 0.016 at n = 16; C10 0.27 at n = 8 is over 0.25 at 16k, 0.20 at n = 12). The cost is the problem: the battery at n = 16 is about 1 h 40 against the 1 h cap, and n = 9 is the largest that fits. The concurrency windows (30 s each, plus the readers' pool) are almost all of it: the 120 write cells cost about 1 minute per run index, the concurrency cells about 5 minutes. The four-writer cell works on this engine at both sizes (it failed on the baseline): 140 writes per run, none refused, median lock wait 15 ms against a 4.5 ms hold; a writer spends about 5.5 s of 30 s waiting at 16k. Reader rebuilds are not recorded in a profile-off build.


## What ran

| step | grid | projected (matrix's own) | actual |
|:--|:--|:--|:--|
| E3 pilot | `conc_procs_p27_wp1` (1 writer) and `conc_procs_p30_w4` (4 writers), 1600 and 16000 x 10, 5 runs each (20 runs) | 3m | 13m (ratio 3.60) |
| cost probe | `write_path` grid (120 write cells; `project_outline` excluded, needs GraphView) plus the concurrency cells not in the pilot (w4 at 160, 500, 5000, and `conc_procs_c11_r30`), 1 run each | 3m | 3m (ratio 1.23) |

The matrix's projected-against-actual lines are in `logs/pilot.log` and `logs/probe.log` (or the `mac_` ones). Its model prices the concurrency family low (the 1600 cells have no price row): that is the main gap between projected and actual.

## E3 margins (delta), from 5 runs per arm

s4 and s1 are the standard deviations of the log of the per-run median hold (C10) or reads/s (C12). Power is at the upper 80 % limit of both spreads, as R06 section 10 asks. Recorded in `pilot/manifest.json` evolution log; the entry carries the table and a parsed `margin:` line at n = 16 (the battery's current n), to be recomputed from the same spreads at the agreed n.

| contract | size | s4 (4 writers) | s1 (1 writer) | n | delta | ceiling | power at upper 80 % spreads |
|:--|--:|--:|--:|--:|--:|--:|--:|
| C10 | 1600 x 10 | 0.021 | 0.225 | 8 | 0.2490 | 0.25 | 0.46 |
| C10 | 1600 x 10 | 0.021 | 0.225 | 12 | 0.1899 | 0.25 | 0.47 |
| C10 | 1600 x 10 | 0.021 | 0.225 | 16 | 0.1592 | 0.25 | 0.47 |
| C12 | 1600 x 10 | 0.002 | 0.006 | 8 | 0.0061 | 0.1 | 0.47 |
| C12 | 1600 x 10 | 0.002 | 0.006 | 12 | 0.0048 | 0.1 | 0.47 |
| C12 | 1600 x 10 | 0.002 | 0.006 | 16 | 0.0041 | 0.1 | 0.47 |
| C10 | 16000 x 10 | 0.014 | 0.239 | 8 | 0.2657 **over** | 0.25 | 0.46 |
| C10 | 16000 x 10 | 0.014 | 0.239 | 12 | 0.2023 | 0.25 | 0.47 |
| C10 | 16000 x 10 | 0.014 | 0.239 | 16 | 0.1694 | 0.25 | 0.47 |
| C12 | 16000 x 10 | 0.023 | 0.009 | 8 | 0.0232 | 0.1 | 0.47 |
| C12 | 16000 x 10 | 0.023 | 0.009 | 12 | 0.0184 | 0.1 | 0.47 |
| C12 | 16000 x 10 | 0.023 | 0.009 | 16 | 0.0157 | 0.1 | 0.47 |

Host delta (larger of the two sizes):

| n | C10 | C12 |
|--:|--:|--:|
| 8 | 0.2657 | 0.0232 |
| 12 | 0.2023 | 0.0184 |
| 16 | 0.1694 | 0.0157 |


## Where the four-writer cell's time goes (the coordinator's added question)

Rebuild counters (`reopens`, `builds_swapped`, `builds_dropped`, `builds_busy`) exist only in a `lock-trace` build and are zero here; `stages.csv` of a profile-off run holds only the harness stages. So reader rebuilds are not recorded. What is recorded, medians over 5 runs: lock wait and hold per accepted write, and the window.

```
cell | per-write median ask ms | wait ms | hold ms | takes | writer-seconds waiting / window
('conc_procs_p27_wp1', '1600') 4.1 | 0.0 | 4.06 | 1 | wait 0.0s hold 0.28s of 1 writers x 30 s
('conc_procs_p27_wp1', '16000') 5.2 | 0.0 | 4.86 | 1 | wait 0.0s hold 0.23s of 1 writers x 30 s
('conc_procs_p30_w4', '1600') 18.8 | 15.1 | 3.94 | 1 | wait 2.6s hold 0.78s of 4 writers x 30 s
('conc_procs_p30_w4', '16000') 20.3 | 15.1 | 4.53 | 1 | wait 5.5s hold 0.90s of 4 writers x 30 s

```

```
cell | n | wall_s med | first_open_max ms med | overrun ms | lat p50 | p99 | max ms | accepted | refused | reads_per_s | load1 | cpu_busy
('conc_procs_p27_wp1', '1600') 5 30.0 | 0.4 | 0.4 | 4.8 | 27.3 | 27.3 | 35.0 | 0.0 | 406134.0 | 25.3 | nan
('conc_procs_p27_wp1', '16000') 5 30.0 | 0.6 | 0.4 | 4.9 | 39.1 | 39.1 | 35.0 | 0.0 | 329209.8 | 22.2 | nan
('conc_procs_p30_w4', '1600') 5 30.0 | 0.4 | 0.5 | 18.8 | 130.2 | 154.8 | 140.0 | 0.0 | 395942.4 | 24.4 | nan
('conc_procs_p30_w4', '16000') 5 30.0 | 0.6 | 0.5 | 20.3 | 435.6 | 484.2 | 140.0 | 0.0 | 317242.7 | 23.0 | nan

```

## Re-pricing from the measured costs

`budget.py --runs-dir dlb2=<cost_probe> --print-measured` fails on this data (`ZeroDivisionError` in `build_fraction_from`: it needs a profile-on `cold_open` run at 1600 x 10, which a write-path probe never has; and `measured_table` keeps only cells with a `median_ns`, which the concurrency cells lack). The projection below is therefore the measured families, scaled by run index: battery(n) = copies and checkpoints once + n x (write set of the probe + the pilot's four concurrency cells per run index + the probe's other concurrency cells).

```
dlb2: probe write actual 62s over 120 cells; probe conc actual 156s over 4 cells [('conc_procs_c11_r30', '16000'), ('conc_procs_p30_w4', '5000'), ('conc_procs_p30_w4', '160'), ('conc_procs_p30_w4', '500')]; pilot conc actual 784s (20 runs); copies 2s ckpt 1s
  n=1: 0h06 (377s) vs cap 1h00: within (10%)
  n=8: 0h50 (3004s) vs cap 1h00: within (83%)
  n=12: 1h15 (4505s) vs cap 1h00: OVER (125%)
  n=16: 1h40 (6006s) vs cap 1h00: OVER (167%)
  per-run overhead write 0.44s, pilot conc 9.1s, probe conc 16.6s
   46.6 s  conc_procs_p30_w4 5000x10
   46.6 s  conc_procs_p30_w4 500x10
   46.6 s  conc_procs_p30_w4 160x10
   39.5 s  conc_procs_p30_w4 16000x10
   39.2 s  conc_procs_p27_wp1 16000x10
  load_avg_1m of 144 runs: min 1.29 med 18.90 p95 24.10 max 25.73
  top write cells: ['1.5s write_batch_100_process 16000x10', '1.2s write_batch_100_process 1600x10', '1.2s write_batch_100_process 500x10']

```

## Gates

| Gate | Result |
|:--|:--|
| `study_contract.py check .../dlb2/pilot/manifest.json` | RESULT=OK |
| `hygiene.py after_a_dlb2 --base feat/rdm-write-path` | see the commit step |

## Anything odd

1. `data/dictionary.concurrency.json` allows `processes` 1, 4, 16, 30 but the one-writer arm runs 27 (26 readers and one writer): the pilot ships `dictionary.runs.json`, a copy with 27 added. The shared dictionary needs the value before the confirmatory manifest.
2. The matrix refuses a 1600-node concurrency pilot without `--accept-projection` (no price rows for it), as the probe P1 grids did.

## Step 2: the confirmatory run

Scope A at n = 9 (Eliott, R01 1b52ba49), 15:32 to 16:30 JST on 2026-12-22. Projected 56 min (measured-actual), the matrix model said 32 min; actual 58 min wall clock, 1184 profile-off runs and 72 profile-on runs, 0 failures. Gates: `study_contract.py check` RESULT=OK, `check_coverage.py --runs 9` finds all 131 expected cells (0 problems), `seams.py --negative-control` pass (on the host), hygiene ok. The margins fixed by the pilot are in the manifest's evolution log (C10 0.2446, C12 0.0217 at n = 9).
