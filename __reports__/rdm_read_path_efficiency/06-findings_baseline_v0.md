# rdm read path: the baseline findings (v0)

---
type: findings
topic: rdm_read_path_efficiency
date: 2026-12-09
version: v0
prior-version: none
key-metric: cells reading support against their line: 0 of 33 (prior: N/A, delta: N/A)
decision-required: confirm
---

Every table below is generated: `uv run crates/rdm-bench/study/regenerate_findings.py` prints it from the six real datasets, and `--check` finds this file's tables equal to a fresh run. Each row carries its dataset id (`real/<host>:runs`) and a stable row id. A number that is not in a generated table is quoted from a named source. Estimates are the battery's (`rdm_analysis.battery`), B = 10 000, seed 20261209. Where a table states an interval, its header states beside it the coverage that G7 measured for that kind of interval over 1 000 simulations (`leaves/analysis_truth/ci_1000/`), written null/effect for the two planted scenarios. Caveats are gathered in "Caveats" and cited as K1 to K14 next to the result each one limits.

## Headline

<!-- table:headline -->
| row | dataset | quantity | value |
|:--|:--|:--|:--|
| H01 | real/*:runs (all six) | cells read (SQ1, SQ2, SQ3, confirmatory) | 33 = 21 lab + 12 CI |
| H02 | real/*:runs (all six) | support / evidence against / inconclusive | 0 / 32 / 1 |
| H03 | real/*:runs (all six) | inconclusive cells | SQ3-mac-procs_p30_w0 |
| H04 | real/*:runs (all six) | b of SQ1 single_node_read, lowest to highest over hosts and history levels | 1.02 (SQ1-windows-snr-h10) to 1.57 (SQ1-bicmsi-snr-h1); 12 of 12 cells against |
| H05 | real/*:runs (all six) | b of SQ2 warm_read_nochange, lowest to highest over hosts and history levels | 1.02 (SQ2-windows-wrn-h10) to 1.58 (SQ2-bicmsi-wrn-h1); 12 of 12 cells against |
| H06 | real/*:runs (all six) | b of SQ2 write_replace_process, lowest to highest over hosts and history levels | 0.96 (SQ2-mac-wrp-h1) to 1.44 (SQ2-bicmsi-wrp-h1); 6 of 6 cells against |
| H07 | real/*:runs (all six) | SQ3 median reads/s, best and lowest readable cell | 22.6 (SQ3-dlb2-procs_p30_w0), 13x short of the line; 0.69 (SQ3-mac-threads_t30_w1), 437x short |
| H08 | real/*:runs (all six) | SQ3 cells with no in-window read (no rate) | SQ3-bicmsi-procs_p30_w0 |
| H09 | real/mac:runs | exploratory stage leaders, mac, 3 runs, not span-corrected | P1: 4 of 6 paths led by a revalidation stage; P2: 12 of 12 paths led by a revalidation stage; led by another stage: cold_open (load_file.read 86%); warm_read_after_change (entries.build.reverse 35%) |
| H10 | real/dlb2:runs | exploratory stage leaders, dlb2, 3 runs, not span-corrected | P1: 4 of 6 paths led by a revalidation stage; P2: 10 of 12 paths led by a revalidation stage; led by another stage: cold_open (load_file.decode 35%); warm_read_after_change (entries.build.reverse 39%); write_batch_10_fsync (run.apply 49%); write_batch_10_process (run.apply 49%) |
| H11 | real/bicmsi:runs | exploratory stage leaders, bicmsi, 3 runs, not span-corrected | P1: 5 of 6 paths led by a revalidation stage; P2: 12 of 12 paths led by a revalidation stage; led by another stage: cold_open (load_file.read 64%) |
<!-- /table:headline -->

The baseline reads as R01 expected: every cell that could be read lies wholly on the wrong side of its line, on all three OS, and nothing is read as a pass (rows H01 to H03; the one inconclusive cell is the Mac's SQ3 cell, which could not be run, K3). Five lines, each from the rows named:

1. **Single-node read, SQ1 (all OS):** evidence against on every host and at both history levels (H04): the slope is about one where the line is a tenth. bic-msi is worse than linear at 1x history (O01, H04).
2. **Warm read with no change, SQ2 (all OS):** evidence against everywhere (H05), with the slope of the single-node read: a read that touches one node costs what a read of the campaign costs.
3. **One-node replace, SQ2 (all OS):** evidence against everywhere (H06); the write pays the same walk.
4. **Reads per second with a fleet of readers, SQ3:** far under the line in every cell that yields a rate: the best is dlb2's largest process fleet without a writer, still short by the factor in H07. The Mac has no confirmatory cell (K3). bic-msi's cell yields no rate: no read completed inside its window (H08, O08, F8).
5. **Where the time goes (exploratory P1 and P2, three runs per cell, shares not corrected for span cost and carrying the instrumentation cost of the controls, C2, K1, F5):** the revalidation stages `load_file.stat` and `sync_kind` lead most read and write paths (H09 to H11 count them per host). They do not lead `cold_open` (led by `load_file.read` on the Mac and bic-msi, `load_file.decode` on dlb2), `warm_read_after_change` (led by `entries.build.reverse` on the Mac and dlb2), nor, on dlb2, the batch-of-10 writes (led by `run.apply`).

<!-- table:pattern -->
| dataset | scope | cells read | support | against | inconclusive | of which no kept run | pattern |
|:--|:--|:--|:--|:--|:--|:--|:--|
| real/mac:runs | mac | 7 | 0 | 6 | 1 | 1 | evidence against |
| real/dlb2:runs | dlb2 | 7 | 0 | 7 | 0 | 0 | evidence against |
| real/bicmsi:runs | bicmsi | 7 | 0 | 7 | 0 | 0 | evidence against |
| real/ci/macos:runs | macos | 4 | 0 | 4 | 0 | 0 | evidence against |
| real/ci/ubuntu:runs | ubuntu | 4 | 0 | 4 | 0 | 0 | evidence against |
| real/ci/windows:runs | windows | 4 | 0 | 4 | 0 | 0 | evidence against |
| real/ci/macos:runs, real/mac:runs | macOS (lab + CI) | 11 | 0 | 10 | 1 | 1 | evidence against |
| real/ci/ubuntu:runs, real/dlb2:runs | Linux (lab + CI) | 11 | 0 | 11 | 0 | 0 | evidence against |
| real/bicmsi:runs, real/ci/windows:runs | Windows (lab + CI) | 11 | 0 | 11 | 0 | 0 | evidence against |
| real/bicmsi:runs, real/ci/macos:runs, real/ci/ubuntu:runs, real/ci/windows:runs, real/dlb2:runs, real/mac:runs | all hosts | 33 | 0 | 32 | 1 | 1 | evidence against |
<!-- /table:pattern -->

*Limits:* the pattern is read on the confirmatory cells only (battery role on the lab hosts, CI role on the runners); the three-run P4 cells and the Windows `RUNNER_TEMP` pass feed no pattern (evolution log, `probes_coverage_stated`, `ci_resize`). A CI slope rests on only two or three sizes (K12). K13 limits what "all hosts" can show for support.

## SQ1 to SQ3 against their lines

SQ1 and SQ2 are read on their 90% interval against *b* = 0.1 (support only if the interval lies wholly below it), SQ3 on its lower one-sided 95% bound against 300 reads/s. A straddling interval is inconclusive and never a pass. *a* is the intercept of the battery's own fitted line, ln(latency in ns) at ln(files) = 0, so the line of the figure is exp(*a* + *b* ln files). `!` marks fewer than 5 clusters. "load-sensitive" is the battery's flag that the verdict differs under the load-trimmed or load-adjusted estimate (K6).

### macOS (the Mac and the GitHub macOS runner)

<!-- table:sq12_macos -->
| row | dataset | host | path | history | b | 90% CI | a (ln ns) | line | outcome | clusters | G7 cover null/effect (nominal 0.90) | load-sensitive |
|:--|:--|:--|:--|:--|:--|:--|:--|:--|:--|:--|:--|:--|
| SQ1-mac-snr-h1 | real/mac:runs | mac (macOS) | single_node_read | 1x | 1.105 | [1.100, 1.108] | 7.07 | 0.1 | against | 16 | 0.938/0.932 | no |
| SQ1-mac-snr-h10 | real/mac:runs | mac (macOS) | single_node_read | 10x | 1.086 | [1.077, 1.097] | 7.25 | 0.1 | against | 16 | 0.938/0.932 | no |
| SQ2-mac-wrn-h1 | real/mac:runs | mac (macOS) | warm_read_nochange | 1x | 1.108 | [1.101, 1.111] | 7.04 | 0.1 | against | 16 | 0.934/0.935 | no |
| SQ2-mac-wrn-h10 | real/mac:runs | mac (macOS) | warm_read_nochange | 10x | 1.090 | [1.080, 1.099] | 7.20 | 0.1 | against | 16 | 0.934/0.935 | no |
| SQ2-mac-wrp-h1 | real/mac:runs | mac (macOS) | write_replace_process | 1x | 0.964 | [0.958, 0.971] | 8.96 | 0.1 | against | 16 | 0.934/0.935 | no |
| SQ2-mac-wrp-h10 | real/mac:runs | mac (macOS) | write_replace_process | 10x | 1.035 | [1.019, 1.040] | 7.93 | 0.1 | against | 16 | 0.934/0.935 | no |
| SQ1-macos-snr-h1 | real/ci/macos:runs | macos (macOS) | single_node_read | 1x | 1.107 | [1.050, 1.174] | 7.61 | 0.1 | against | 9 | 0.925/0.935 | no |
| SQ1-macos-snr-h10 | real/ci/macos:runs | macos (macOS) | single_node_read | 10x | 1.186 | [1.101, 1.238] | 6.95 | 0.1 | against | 9 | 0.925/0.935 | no |
| SQ2-macos-wrn-h1 | real/ci/macos:runs | macos (macOS) | warm_read_nochange | 1x | 1.091 | [1.028, 1.196] | 7.74 | 0.1 | against | 9 | 0.928/0.934 | no |
| SQ2-macos-wrn-h10 | real/ci/macos:runs | macos (macOS) | warm_read_nochange | 10x | 1.028 | [0.900, 1.131] | 8.43 | 0.1 | against | 9 | 0.928/0.934 | no |
<!-- /table:sq12_macos -->

### Linux (dlb2 and the GitHub Ubuntu runner)

<!-- table:sq12_linux -->
| row | dataset | host | path | history | b | 90% CI | a (ln ns) | line | outcome | clusters | G7 cover null/effect (nominal 0.90) | load-sensitive |
|:--|:--|:--|:--|:--|:--|:--|:--|:--|:--|:--|:--|:--|
| SQ1-dlb2-snr-h1 | real/dlb2:runs | dlb2 (Linux) | single_node_read | 1x | 1.075 | [1.065, 1.076] | 6.76 | 0.1 | against | 16 | 0.932/0.929 | no |
| SQ1-dlb2-snr-h10 | real/dlb2:runs | dlb2 (Linux) | single_node_read | 10x | 1.140 | [1.140, 1.141] | 6.27 | 0.1 | against | 16 | 0.932/0.929 | no |
| SQ2-dlb2-wrn-h1 | real/dlb2:runs | dlb2 (Linux) | warm_read_nochange | 1x | 1.075 | [1.073, 1.076] | 6.77 | 0.1 | against | 16 | 0.936/0.934 | no |
| SQ2-dlb2-wrn-h10 | real/dlb2:runs | dlb2 (Linux) | warm_read_nochange | 10x | 1.140 | [1.140, 1.141] | 6.27 | 0.1 | against | 16 | 0.936/0.934 | no |
| SQ2-dlb2-wrp-h1 | real/dlb2:runs | dlb2 (Linux) | write_replace_process | 1x | 1.081 | [1.079, 1.082] | 7.87 | 0.1 | against | 16 | 0.936/0.934 | no |
| SQ2-dlb2-wrp-h10 | real/dlb2:runs | dlb2 (Linux) | write_replace_process | 10x | 1.124 | [1.124, 1.125] | 6.70 | 0.1 | against | 16 | 0.936/0.934 | no |
| SQ1-ubuntu-snr-h1 | real/ci/ubuntu:runs | ubuntu (Linux) | single_node_read | 1x | 1.080 | [1.023, 1.100] | 7.35 | 0.1 | against | 9 | 0.931/0.927 | no |
| SQ1-ubuntu-snr-h10 | real/ci/ubuntu:runs | ubuntu (Linux) | single_node_read | 10x | 1.098 | [0.975, 1.148] | 7.25 | 0.1 | against | 9 | 0.931/0.927 | no |
| SQ2-ubuntu-wrn-h1 | real/ci/ubuntu:runs | ubuntu (Linux) | warm_read_nochange | 1x | 1.076 | [1.026, 1.096] | 7.36 | 0.1 | against | 9 | 0.922/0.928 | no |
| SQ2-ubuntu-wrn-h10 | real/ci/ubuntu:runs | ubuntu (Linux) | warm_read_nochange | 10x | 1.096 | [0.980, 1.145] | 7.26 | 0.1 | against | 9 | 0.922/0.928 | no |
<!-- /table:sq12_linux -->

### Windows (bic-msi and the GitHub Windows runner)

<!-- table:sq12_windows -->
| row | dataset | host | path | history | b | 90% CI | a (ln ns) | line | outcome | clusters | G7 cover null/effect (nominal 0.90) | load-sensitive |
|:--|:--|:--|:--|:--|:--|:--|:--|:--|:--|:--|:--|:--|
| SQ1-bicmsi-snr-h1 | real/bicmsi:runs | bicmsi (Windows) | single_node_read | 1x | 1.575 | [1.569, 1.584] | 6.67 | 0.1 | against | 16 | 0.929/0.931 | no |
| SQ1-bicmsi-snr-h10 | real/bicmsi:runs | bicmsi (Windows) | single_node_read | 10x | 1.031 | [1.019, 1.379] | 11.88 | 0.1 | against | 16 | 0.929/0.931 | no |
| SQ2-bicmsi-wrn-h1 | real/bicmsi:runs | bicmsi (Windows) | warm_read_nochange | 1x | 1.582 | [1.572, 1.589] | 6.22 | 0.1 | against | 16 | 0.933/0.938 | no |
| SQ2-bicmsi-wrn-h10 | real/bicmsi:runs | bicmsi (Windows) | warm_read_nochange | 10x | 1.381 | [1.031, 1.391] | 8.00 | 0.1 | against | 16 | 0.933/0.938 | no |
| SQ2-bicmsi-wrp-h1 | real/bicmsi:runs | bicmsi (Windows) | write_replace_process | 1x | 1.439 | [1.430, 1.444] | 7.69 | 0.1 | against | 16 | 0.933/0.938 | no |
| SQ2-bicmsi-wrp-h10 | real/bicmsi:runs | bicmsi (Windows) | write_replace_process | 10x | 1.348 | [1.344, 1.355] | 8.39 | 0.1 | against | 16 | 0.933/0.938 | no |
| SQ1-windows-snr-h1 | real/ci/windows:runs | windows (Windows) | single_node_read | 1x | 1.022 | [0.969, 1.081] | 9.71 | 0.1 | against | 9 | 0.926/0.945 | no |
| SQ1-windows-snr-h10 | real/ci/windows:runs | windows (Windows) | single_node_read | 10x | 1.019 | [0.923, 1.130] | 9.74 | 0.1 | against | 9 | 0.936/0.933 | no |
| SQ2-windows-wrn-h1 | real/ci/windows:runs | windows (Windows) | warm_read_nochange | 1x | 1.026 | [0.967, 1.081] | 9.68 | 0.1 | against | 9 | 0.928/0.932 | no |
| SQ2-windows-wrn-h10 | real/ci/windows:runs | windows (Windows) | warm_read_nochange | 10x | 1.024 | [0.914, 1.141] | 9.70 | 0.1 | against | 9 | 0.928/0.932 | no |
<!-- /table:sq12_windows -->

*Limits:* every CI row is a slope over 2 to 3 sizes and 9 replicates (K12); the lab rows have 16 runs per size. bic-msi's rows at 160x10 and 1600x1 carry a split between fast and slow runs (table "Spread" below), so the point *b* of `SQ1-bicmsi-snr-h10` and `SQ2-bicmsi-wrn-h10` sits at one end of a wide interval; the verdict (against) does not change. G7 measured the cover of these intervals on simulated data at the pilot's spread, not on a bimodal cell. The windows `RUNNER_TEMP` slope rows the battery also makes (sizes the Defender pass never ran) are left out of the tables: they read "no kept run" and are not pre-specified SQ cells (finding F3).

### SQ3

The confirmatory SQ3 cell of a lab host is `conc_procs_p30_w0` (16 runs). The other three 30-reader cells have 3 runs: they are P4 cells, exploratory, and "feed no confirmatory bound" (evolution log, `probes_coverage_stated`); they are shown because R01 names all four, with the coverage G7 measured for them.

<!-- table:sq3 -->
| row | dataset | host | path | role | median reads/s | lower 95% bound (BCa) | upper 95% bound (BCa) | line | outcome | clusters | G7 cover of the lower bound null/effect (nominal 0.95) |
|:--|:--|:--|:--|:--|:--|:--|:--|:--|:--|:--|:--|
| SQ3-mac-procs_p30_w0 | real/mac:runs | mac (macOS) | conc_procs_p30_w0 | confirmatory (16 runs) | - | no kept run | - | 300 | inconclusive | 0 | - |
| SQ3-mac-procs_p30_w1 | real/mac:runs | mac (macOS) | conc_procs_p30_w1 | exploratory P4 (3 runs) | - | no kept run | - | 300 | inconclusive | 0 | - |
| SQ3-mac-threads_t30_w0 | real/mac:runs | mac (macOS) | conc_threads_t30_w0 | exploratory P4 (3 runs) | 0.69 | 0.64 | 0.74 | 300 | against | 3 | 0.858/0.871 |
| SQ3-mac-threads_t30_w1 | real/mac:runs | mac (macOS) | conc_threads_t30_w1 | exploratory P4 (3 runs) | 0.69 | 0.65 | 0.70 | 300 | against | 3 | 0.858/0.871 |
| SQ3-dlb2-procs_p30_w0 | real/dlb2:runs | dlb2 (Linux) | conc_procs_p30_w0 | confirmatory (16 runs) | 22.61 | 22.57 | 22.64 | 300 | against | 16 | 0.945/0.945 |
| SQ3-dlb2-procs_p30_w1 | real/dlb2:runs | dlb2 (Linux) | conc_procs_p30_w1 | exploratory P4 (3 runs) | 5.44 | 5.33 | 5.51 | 300 | against | 3 | 0.880/0.871 |
| SQ3-dlb2-threads_t30_w0 | real/dlb2:runs | dlb2 (Linux) | conc_threads_t30_w0 | exploratory P4 (3 runs) | 1.01 | 1.00 | 1.01 | 300 | against | 3 | 0.880/0.871 |
| SQ3-dlb2-threads_t30_w1 | real/dlb2:runs | dlb2 (Linux) | conc_threads_t30_w1 | exploratory P4 (3 runs) | 0.97 | 0.97 | 0.99 | 300 | against | 3 | 0.880/0.871 |
| SQ3-bicmsi-procs_p30_w0 | real/bicmsi:runs | bicmsi (Windows) | conc_procs_p30_w0 | confirmatory (16 runs) | 0 in-window reads: not a rate | - | - | 300 | against | 16 | - |
<!-- /table:sq3 -->

*Limits:* the Mac's confirmatory cell was not run: the harness's memory guard refuses 30 processes at 16k x 10x on a 36 GB machine (K3). bic-msi's one cell stands alone (P4 does not run there: campaign README, runtime table). Its row reads "0 in-window reads: not a rate". The nominal window is 30 s (30 one-second rows per run in `throughput.csv`), and a read started inside it runs to completion, so the measured window is longer (O08). One warm read alone at 16k aged takes about 43 s there (`run_bicmsi` finding 3, `warm_read_nochange` 42.9 s), longer than the window, so no run counted a read inside it. Reads that finish after the window are late reads, which `runs.csv` does not record. The cell is therefore not a measured rate of zero, and `reads_per_s` of 0 is the in-window count over the measured window. Its verdict stays "against" for a reason that needs no count: even if each of the 30 readers had completed one read in the 192 s of the longest window, the rate would be about 0.16 reads/s, far under 300 (F8). The 3-run cells' lower bounds were measured at 0.86 to 0.88 coverage, not 0.95 (G7, `analysis_truth` Round 4).

### Exploratory slopes on the CI runners

Slopes of the exploratory paths, on the two or three sizes the CI leg runs. No line is read for them.

<!-- table:explore -->
| row | dataset | host | path | history | location | b | 90% CI | a (ln ns) | clusters | G7 cover null/effect |
|:--|:--|:--|:--|:--|:--|:--|:--|:--|:--|:--|
| X-macos-cold_open-h1-workspace | real/ci/macos:runs | macos | cold_open | 1x | workspace | 0.725 | [0.521, 0.939] | 14.83 | 9 | 0.930/0.931 |
| X-ubuntu-cold_open-h1-workspace | real/ci/ubuntu:runs | ubuntu | cold_open | 1x | workspace | 1.082 | [1.024, 1.124] | 9.48 | 9 | 0.941/0.922 |
| X-windows-cold_open-h1-runner_temp | real/ci/windows:runs | windows | cold_open | 1x | runner_temp | 1.019 | [0.884, 1.104] | 11.39 | 9 | 0.924/0.929 |
| X-windows-cold_open-h1-workspace | real/ci/windows:runs | windows | cold_open | 1x | workspace | 1.015 | [0.916, 1.118] | 11.45 | 9 | 0.924/0.929 |
| X-windows-warm_read_after_change-h1-runner_temp | real/ci/windows:runs | windows | warm_read_after_change | 1x | runner_temp | 1.029 | [0.951, 1.120] | 10.20 | 9 | 0.924/0.929 |
| X-windows-warm_read_after_change-h1-workspace | real/ci/windows:runs | windows | warm_read_after_change | 1x | workspace | 1.033 | [0.954, 1.118] | 10.18 | 9 | 0.924/0.929 |
<!-- /table:explore -->

## P1 stages

**Exploratory (P1).** Exclusive share of each stage in the wall time of a path on the profile-on build, 3 runs per cell. Only stages of 10% or more are listed (R01: a stage under 10% at 16k is not a target); the unattributed share and the closure gap are shown for every row. Mac and dlb2 are read at 16k nodes x 10x history. bic-msi runs no probe at 16k (its `warm_read_nochange` at 16k aged takes 42.9 s: `run_bicmsi` finding 3): its rows are at 1.6k x 10x, the largest size its grid names, so they are not comparable with the other two hosts' rows by share, only by which stage leads. The shares are of the profile-on build and carry its instrumentation cost (K1, K2, K11). They are not corrected for span cost (finding F5).

*Coverage:* three runs per cell give an interval whose measured coverage is 0.75, not 0.95 (the column; Eliott, `probes_coverage_stated`). G7 measured no bic-msi share group, so its column is empty.

### Mac

<!-- table:p1_mac -->
| row | dataset | path | nodes x history | clusters | stages at 10% or more [95% CI] | unattributed | closure gap | G7 cover null/effect (nominal 0.95) |
|:--|:--|:--|:--|:--|:--|:--|:--|:--|
| P1-mac-cold_open-16000x10 | real/mac:runs | cold_open | 16000x10 | 3 | load_file.read 86% [84%, 90%] | 0.0% | 0.00% | 0.751/0.750 |
| P1-mac-diagnostics-16000x10 | real/mac:runs | diagnostics | 16000x10 | 3 | load_file.stat 57% [57%, 57%]; sync_kind 31% [31%, 31%] | 0.0% | 0.00% | 0.751/0.750 |
| P1-mac-single_node_read-16000x10 | real/mac:runs | single_node_read | 16000x10 | 3 | load_file.stat 62% [62%, 63%]; sync_kind 34% [34%, 34%] | 0.0% | 0.00% | 0.751/0.750 |
| P1-mac-tree_rev-16000x10 | real/mac:runs | tree_rev | 16000x10 | 3 | load_file.stat 63% [62%, 63%]; sync_kind 34% [34%, 34%] | 0.0% | 0.00% | 0.751/0.750 |
| P1-mac-warm_read_after_change-16000x10 | real/mac:runs | warm_read_after_change | 16000x10 | 3 | entries.build.reverse 35% [34%, 36%]; load_file.stat 32% [31%, 32%]; sync_kind 17% [17%, 18%] | 0.0% | 0.00% | 0.751/0.750 |
| P1-mac-warm_read_nochange-16000x10 | real/mac:runs | warm_read_nochange | 16000x10 | 3 | load_file.stat 63% [63%, 63%]; sync_kind 34% [34%, 34%] | 0.0% | 0.00% | 0.751/0.750 |
<!-- /table:p1_mac -->

### dlb2

<!-- table:p1_dlb2 -->
| row | dataset | path | nodes x history | clusters | stages at 10% or more [95% CI] | unattributed | closure gap | G7 cover null/effect (nominal 0.95) |
|:--|:--|:--|:--|:--|:--|:--|:--|:--|
| P1-dlb2-cold_open-16000x10 | real/dlb2:runs | cold_open | 16000x10 | 3 | load_file.decode 35% [35%, 35%]; entries.build.reverse 22% [22%, 22%]; load_file.read 12% [11%, 12%] | 0.0% | 0.00% | 0.748/0.749 |
| P1-dlb2-diagnostics-16000x10 | real/dlb2:runs | diagnostics | 16000x10 | 3 | sync_kind 49% [48%, 49%]; load_file.stat 33% [33%, 33%]; store.diagnostics 12% [12%, 13%] | 0.0% | 0.00% | 0.748/0.749 |
| P1-dlb2-single_node_read-16000x10 | real/dlb2:runs | single_node_read | 16000x10 | 3 | sync_kind 56% [55%, 56%]; load_file.stat 38% [38%, 38%] | 0.0% | 0.00% | 0.748/0.749 |
| P1-dlb2-tree_rev-16000x10 | real/dlb2:runs | tree_rev | 16000x10 | 3 | sync_kind 55% [55%, 55%]; load_file.stat 37% [37%, 38%] | 0.0% | 0.00% | 0.748/0.749 |
| P1-dlb2-warm_read_after_change-16000x10 | real/dlb2:runs | warm_read_after_change | 16000x10 | 3 | entries.build.reverse 39% [38%, 39%]; sync_kind 17% [17%, 17%]; cached.read 14% [14%, 14%]; load_file.stat 12% [12%, 12%] | 0.0% | 0.00% | 0.748/0.749 |
| P1-dlb2-warm_read_nochange-16000x10 | real/dlb2:runs | warm_read_nochange | 16000x10 | 3 | sync_kind 56% [55%, 56%]; load_file.stat 38% [38%, 38%] | 0.0% | 0.00% | 0.748/0.749 |
<!-- /table:p1_dlb2 -->

### bic-msi

<!-- table:p1_bicmsi -->
| row | dataset | path | nodes x history | clusters | stages at 10% or more [95% CI] | unattributed | closure gap | G7 cover null/effect (nominal 0.95) |
|:--|:--|:--|:--|:--|:--|:--|:--|:--|
| P1-bicmsi-cold_open-1600x10 | real/bicmsi:runs | cold_open | 1600x10 | 3 | load_file.read 64% [63%, 64%]; load_file.stat 23% [22%, 25%] | 0.0% | 0.00% | - |
| P1-bicmsi-diagnostics-1600x10 | real/bicmsi:runs | diagnostics | 1600x10 | 3 | load_file.stat 92% [91%, 93%] | 0.0% | 0.00% | - |
| P1-bicmsi-single_node_read-1600x10 | real/bicmsi:runs | single_node_read | 1600x10 | 3 | load_file.stat 94% [94%, 94%] | 0.0% | 0.00% | - |
| P1-bicmsi-tree_rev-1600x10 | real/bicmsi:runs | tree_rev | 1600x10 | 3 | load_file.stat 94% [94%, 94%] | 0.0% | 0.00% | - |
| P1-bicmsi-warm_read_after_change-1600x10 | real/bicmsi:runs | warm_read_after_change | 1600x10 | 3 | load_file.stat 82% [79%, 84%] | 0.0% | 0.00% | - |
| P1-bicmsi-warm_read_nochange-1600x10 | real/bicmsi:runs | warm_read_nochange | 1600x10 | 3 | load_file.stat 94% [94%, 94%] | 0.0% | 0.00% | - |
<!-- /table:p1_bicmsi -->

## P2 writes

**Exploratory (P2).** The same shares for each write kind, at the `Process` and `Fsync` tiers. Same limits as P1.

### Mac

<!-- table:p2_mac -->
| row | dataset | path | nodes x history | clusters | stages at 10% or more [95% CI] | unattributed | closure gap | G7 cover null/effect (nominal 0.95) |
|:--|:--|:--|:--|:--|:--|:--|:--|:--|
| P2-mac-write_batch_10_fsync-16000x10 | real/mac:runs | write_batch_10_fsync | 16000x10 | 3 | load_file.stat 38% [37%, 39%]; run.apply 36% [35%, 37%]; sync_kind 21% [21%, 21%] | 0.0% | 0.00% | 0.751/0.750 |
| P2-mac-write_batch_10_process-16000x10 | real/mac:runs | write_batch_10_process | 16000x10 | 3 | load_file.stat 38% [38%, 38%]; run.apply 37% [36%, 37%]; sync_kind 21% [20%, 21%] | 0.0% | 0.00% | 0.751/0.750 |
| P2-mac-write_comment_fsync-16000x10 | real/mac:runs | write_comment_fsync | 16000x10 | 3 | load_file.stat 60% [60%, 60%]; sync_kind 33% [33%, 33%] | 0.0% | 0.00% | 0.751/0.750 |
| P2-mac-write_comment_process-16000x10 | real/mac:runs | write_comment_process | 16000x10 | 3 | load_file.stat 60% [60%, 60%]; sync_kind 33% [32%, 33%] | 0.0% | 0.00% | 0.751/0.750 |
| P2-mac-write_create_fsync-16000x10 | real/mac:runs | write_create_fsync | 16000x10 | 3 | load_file.stat 56% [56%, 57%]; sync_kind 31% [31%, 31%] | 0.0% | 0.00% | 0.751/0.750 |
| P2-mac-write_create_process-16000x10 | real/mac:runs | write_create_process | 16000x10 | 3 | load_file.stat 57% [56%, 57%]; sync_kind 31% [31%, 31%] | 0.0% | 0.00% | 0.751/0.750 |
| P2-mac-write_delete_subtree_10_fsync-16000x10 | real/mac:runs | write_delete_subtree_10_fsync | 16000x10 | 3 | load_file.stat 56% [56%, 57%]; sync_kind 31% [31%, 31%] | 0.0% | 0.00% | 0.751/0.750 |
| P2-mac-write_delete_subtree_10_process-16000x10 | real/mac:runs | write_delete_subtree_10_process | 16000x10 | 3 | load_file.stat 56% [56%, 56%]; sync_kind 31% [30%, 31%] | 0.0% | 0.00% | 0.751/0.750 |
| P2-mac-write_move_fsync-16000x10 | real/mac:runs | write_move_fsync | 16000x10 | 3 | load_file.stat 56% [56%, 57%]; sync_kind 31% [31%, 31%] | 0.0% | 0.00% | 0.751/0.750 |
| P2-mac-write_move_process-16000x10 | real/mac:runs | write_move_process | 16000x10 | 3 | load_file.stat 57% [56%, 57%]; sync_kind 31% [30%, 31%] | 0.0% | 0.00% | 0.751/0.750 |
| P2-mac-write_replace_fsync-16000x10 | real/mac:runs | write_replace_fsync | 16000x10 | 3 | load_file.stat 62% [56%, 70%]; sync_kind 27% [22%, 31%] | 0.0% | 0.00% | 0.751/0.750 |
| P2-mac-write_replace_process-16000x10 | real/mac:runs | write_replace_process | 16000x10 | 3 | load_file.stat 57% [56%, 57%]; sync_kind 31% [31%, 31%] | 0.0% | 0.00% | 0.751/0.750 |
<!-- /table:p2_mac -->

### dlb2

<!-- table:p2_dlb2 -->
| row | dataset | path | nodes x history | clusters | stages at 10% or more [95% CI] | unattributed | closure gap | G7 cover null/effect (nominal 0.95) |
|:--|:--|:--|:--|:--|:--|:--|:--|:--|
| P2-dlb2-write_batch_10_fsync-16000x10 | real/dlb2:runs | write_batch_10_fsync | 16000x10 | 3 | run.apply 49% [49%, 49%]; sync_kind 25% [25%, 25%]; load_file.stat 16% [16%, 17%] | 0.0% | 0.01% | 0.749/0.750 |
| P2-dlb2-write_batch_10_process-16000x10 | real/dlb2:runs | write_batch_10_process | 16000x10 | 3 | run.apply 49% [49%, 50%]; sync_kind 25% [25%, 26%]; load_file.stat 16% [16%, 16%] | 0.0% | 0.01% | 0.749/0.750 |
| P2-dlb2-write_comment_fsync-16000x10 | real/dlb2:runs | write_comment_fsync | 16000x10 | 3 | sync_kind 51% [51%, 52%]; load_file.stat 33% [33%, 34%] | 0.0% | 0.00% | 0.749/0.750 |
| P2-dlb2-write_comment_process-16000x10 | real/dlb2:runs | write_comment_process | 16000x10 | 3 | sync_kind 51% [50%, 52%]; load_file.stat 33% [33%, 34%] | 0.0% | 0.00% | 0.749/0.750 |
| P2-dlb2-write_create_fsync-16000x10 | real/dlb2:runs | write_create_fsync | 16000x10 | 3 | sync_kind 45% [45%, 45%]; load_file.stat 30% [29%, 30%] | 0.0% | 0.00% | 0.749/0.750 |
| P2-dlb2-write_create_process-16000x10 | real/dlb2:runs | write_create_process | 16000x10 | 3 | sync_kind 45% [45%, 46%]; load_file.stat 30% [29%, 30%] | 0.0% | 0.00% | 0.749/0.750 |
| P2-dlb2-write_delete_subtree_10_fsync-16000x10 | real/dlb2:runs | write_delete_subtree_10_fsync | 16000x10 | 3 | sync_kind 45% [45%, 45%]; load_file.stat 29% [29%, 29%] | 0.0% | 0.00% | 0.749/0.750 |
| P2-dlb2-write_delete_subtree_10_process-16000x10 | real/dlb2:runs | write_delete_subtree_10_process | 16000x10 | 3 | sync_kind 45% [45%, 45%]; load_file.stat 29% [29%, 29%] | 0.0% | 0.00% | 0.749/0.750 |
| P2-dlb2-write_move_fsync-16000x10 | real/dlb2:runs | write_move_fsync | 16000x10 | 3 | sync_kind 45% [45%, 46%]; load_file.stat 30% [29%, 30%] | 0.0% | 0.00% | 0.749/0.750 |
| P2-dlb2-write_move_process-16000x10 | real/dlb2:runs | write_move_process | 16000x10 | 3 | sync_kind 45% [45%, 46%]; load_file.stat 30% [29%, 30%] | 0.0% | 0.00% | 0.749/0.750 |
| P2-dlb2-write_replace_fsync-16000x10 | real/dlb2:runs | write_replace_fsync | 16000x10 | 3 | sync_kind 46% [45%, 46%]; load_file.stat 29% [29%, 29%] | 0.0% | 0.02% | 0.749/0.750 |
| P2-dlb2-write_replace_process-16000x10 | real/dlb2:runs | write_replace_process | 16000x10 | 3 | sync_kind 45% [45%, 46%]; load_file.stat 29% [29%, 30%] | 0.0% | 0.02% | 0.749/0.750 |
<!-- /table:p2_dlb2 -->

### bic-msi

<!-- table:p2_bicmsi -->
| row | dataset | path | nodes x history | clusters | stages at 10% or more [95% CI] | unattributed | closure gap | G7 cover null/effect (nominal 0.95) |
|:--|:--|:--|:--|:--|:--|:--|:--|:--|
| P2-bicmsi-write_batch_10_fsync-1600x10 | real/bicmsi:runs | write_batch_10_fsync | 1600x10 | 3 | load_file.stat 83% [82%, 84%] | 0.0% | 0.00% | - |
| P2-bicmsi-write_batch_10_process-1600x10 | real/bicmsi:runs | write_batch_10_process | 1600x10 | 3 | load_file.stat 86% [85%, 86%] | 0.0% | 0.00% | - |
| P2-bicmsi-write_comment_fsync-1600x10 | real/bicmsi:runs | write_comment_fsync | 1600x10 | 3 | load_file.stat 93% [92%, 93%] | 0.0% | 0.00% | - |
| P2-bicmsi-write_comment_process-1600x10 | real/bicmsi:runs | write_comment_process | 1600x10 | 3 | load_file.stat 93% [93%, 93%] | 0.0% | 0.00% | - |
| P2-bicmsi-write_create_fsync-1600x10 | real/bicmsi:runs | write_create_fsync | 1600x10 | 3 | load_file.stat 91% [91%, 92%] | 0.0% | 0.00% | - |
| P2-bicmsi-write_create_process-1600x10 | real/bicmsi:runs | write_create_process | 1600x10 | 3 | load_file.stat 92% [91%, 92%] | 0.0% | 0.00% | - |
| P2-bicmsi-write_delete_subtree_10_fsync-1600x10 | real/bicmsi:runs | write_delete_subtree_10_fsync | 1600x10 | 3 | load_file.stat 91% [91%, 91%] | 0.0% | 0.00% | - |
| P2-bicmsi-write_delete_subtree_10_process-1600x10 | real/bicmsi:runs | write_delete_subtree_10_process | 1600x10 | 3 | load_file.stat 91% [91%, 92%] | 0.0% | 0.00% | - |
| P2-bicmsi-write_move_fsync-1600x10 | real/bicmsi:runs | write_move_fsync | 1600x10 | 3 | load_file.stat 91% [91%, 91%] | 0.0% | 0.00% | - |
| P2-bicmsi-write_move_process-1600x10 | real/bicmsi:runs | write_move_process | 1600x10 | 3 | load_file.stat 91% [91%, 92%] | 0.0% | 0.00% | - |
| P2-bicmsi-write_replace_fsync-1600x10 | real/bicmsi:runs | write_replace_fsync | 1600x10 | 3 | load_file.stat 91% [91%, 91%] | 0.0% | 0.00% | - |
| P2-bicmsi-write_replace_process-1600x10 | real/bicmsi:runs | write_replace_process | 1600x10 | 3 | load_file.stat 92% [91%, 93%] | 0.0% | 0.00% | - |
<!-- /table:p2_bicmsi -->

## P3 ceilings

**Exploratory (P3).** The most each option could gain. A and B are read beside today's cost where the ceiling is a whole-path cost (listing, stat and revalidation ceilings, against the profile-off `warm_read_nochange` of the same size and history, 16 runs); the decode, digest and `rev` ceilings, and the allocator variant, are fixed-size microbenchmarks that do not grow with the campaign, so no ratio against a path is made for them. R01's line is 2x or more. The ceilings run on the profile-on build with 3 runs; the 95% interval of 3 runs has measured coverage far under 0.95 (K11), so a ratio near 2x is not a finding.

### Mac

<!-- table:p3_mac -->
| row | dataset | ceiling | nodes x history | ceiling (per iteration) | 95% CI (3 runs) | today's path | today | today / ceiling | 2x or more |
|:--|:--|:--|:--|:--|:--|:--|:--|:--|:--|
| P3-mac-decode_typed-1600x10 | real/mac:runs | decode_typed | 1600x10 | 3.77 ms | [3.75 ms, 3.92 ms] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-mac-decode_value-1600x10 | real/mac:runs | decode_value | 1600x10 | 17.1 ms | [16.8 ms, 17.3 ms] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-mac-decode_value_mimalloc-1600x10 | real/mac:runs | decode_value_mimalloc | 1600x10 | 10.5 ms | [10.5 ms, 10.5 ms] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-mac-digest-1600x10 | real/mac:runs | digest | 1600x10 | 332 us | [317 us, 346 us] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-mac-list_bulk_attr-1600x10 | real/mac:runs | list_bulk_attr | 1600x10 | 14.5 ms | [14.4 ms, 16.9 ms] | warm_read_nochange, profile-off | 70 ms | 4.8x | yes |
| P3-mac-list_only-1600x10 | real/mac:runs | list_only | 1600x10 | 8.78 ms | [8.63 ms, 9.67 ms] | warm_read_nochange, profile-off | 70 ms | 8.0x | yes |
| P3-mac-list_stat_nodes-1600x10 | real/mac:runs | list_stat_nodes | 1600x10 | 2.97 ms | [2.93 ms, 3.07 ms] | warm_read_nochange, profile-off | 70 ms | 23.6x | yes |
| P3-mac-list_with_meta-1600x10 | real/mac:runs | list_with_meta | 1600x10 | 47.7 ms | [45.9 ms, 50.6 ms] | warm_read_nochange, profile-off | 70 ms | 1.5x | no |
| P3-mac-read_no_revalidate-1600x10 | real/mac:runs | read_no_revalidate | 1600x10 | 13.3 ns | [13.2 ns, 13.8 ns] | warm_read_nochange, profile-off | 70 ms | not compared | - |
| P3-mac-rev_one_encode-1600x10 | real/mac:runs | rev_one_encode | 1600x10 | 6.59 ms | [6.58 ms, 7.03 ms] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-mac-rev_two_encodes-1600x10 | real/mac:runs | rev_two_encodes | 1600x10 | 8.02 ms | [7.98 ms, 8.1 ms] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-mac-decode_typed-16000x10 | real/mac:runs | decode_typed | 16000x10 | 3.8 ms | [3.79 ms, 3.8 ms] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-mac-decode_value-16000x10 | real/mac:runs | decode_value | 16000x10 | 17 ms | [16.8 ms, 17.7 ms] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-mac-decode_value_mimalloc-16000x10 | real/mac:runs | decode_value_mimalloc | 16000x10 | 10.6 ms | [10.5 ms, 10.6 ms] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-mac-digest-16000x10 | real/mac:runs | digest | 16000x10 | 334 us | [333 us, 335 us] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-mac-list_bulk_attr-16000x10 | real/mac:runs | list_bulk_attr | 16000x10 | 208 ms | [205 ms, 210 ms] | warm_read_nochange, profile-off | 838 ms | 4.0x | yes |
| P3-mac-list_only-16000x10 | real/mac:runs | list_only | 16000x10 | 102 ms | [100 ms, 102 ms] | warm_read_nochange, profile-off | 838 ms | 8.2x | yes |
| P3-mac-list_stat_nodes-16000x10 | real/mac:runs | list_stat_nodes | 16000x10 | 47.1 ms | [46 ms, 47.6 ms] | warm_read_nochange, profile-off | 838 ms | 17.8x | yes |
| P3-mac-list_with_meta-16000x10 | real/mac:runs | list_with_meta | 16000x10 | 572 ms | [555 ms, 719 ms] | warm_read_nochange, profile-off | 838 ms | 1.5x | no |
| P3-mac-read_no_revalidate-16000x10 | real/mac:runs | read_no_revalidate | 16000x10 | 15.9 ns | [15.9 ns, 15.9 ns] | warm_read_nochange, profile-off | 838 ms | not compared | - |
| P3-mac-rev_one_encode-16000x10 | real/mac:runs | rev_one_encode | 16000x10 | 6.65 ms | [6.62 ms, 6.95 ms] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-mac-rev_two_encodes-16000x10 | real/mac:runs | rev_two_encodes | 16000x10 | 8.08 ms | [8.02 ms, 8.13 ms] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
<!-- /table:p3_mac -->

### dlb2

<!-- table:p3_dlb2 -->
| row | dataset | ceiling | nodes x history | ceiling (per iteration) | 95% CI (3 runs) | today's path | today | today / ceiling | 2x or more |
|:--|:--|:--|:--|:--|:--|:--|:--|:--|:--|
| P3-dlb2-decode_typed-1600x10 | real/dlb2:runs | decode_typed | 1600x10 | 5.93 ms | [5.9 ms, 6.01 ms] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-dlb2-decode_value-1600x10 | real/dlb2:runs | decode_value | 1600x10 | 19.7 ms | [19.6 ms, 19.9 ms] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-dlb2-decode_value_mimalloc-1600x10 | real/dlb2:runs | decode_value_mimalloc | 1600x10 | 16.1 ms | [16 ms, 16.1 ms] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-dlb2-digest-1600x10 | real/dlb2:runs | digest | 1600x10 | 255 us | [255 us, 255 us] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-dlb2-list_only-1600x10 | real/dlb2:runs | list_only | 1600x10 | 6.46 ms | [6.46 ms, 6.7 ms] | warm_read_nochange, profile-off | 43.1 ms | 6.7x | yes |
| P3-dlb2-list_stat_nodes-1600x10 | real/dlb2:runs | list_stat_nodes | 1600x10 | 1.54 ms | [1.54 ms, 1.54 ms] | warm_read_nochange, profile-off | 43.1 ms | 28.0x | yes |
| P3-dlb2-list_statx_loop-1600x10 | real/dlb2:runs | list_statx_loop | 1600x10 | 16.7 ms | [16.6 ms, 16.7 ms] | warm_read_nochange, profile-off | 43.1 ms | 2.6x | yes |
| P3-dlb2-list_statx_uring-1600x10 | real/dlb2:runs | list_statx_uring | 1600x10 | 26.2 ms | [26.1 ms, 26.5 ms] | warm_read_nochange, profile-off | 43.1 ms | 1.6x | no |
| P3-dlb2-list_with_meta-1600x10 | real/dlb2:runs | list_with_meta | 1600x10 | 18.2 ms | [18.1 ms, 18.5 ms] | warm_read_nochange, profile-off | 43.1 ms | 2.4x | yes |
| P3-dlb2-read_no_revalidate-1600x10 | real/dlb2:runs | read_no_revalidate | 1600x10 | 13 ns | [12.7 ns, 14.8 ns] | warm_read_nochange, profile-off | 43.1 ms | not compared | - |
| P3-dlb2-rev_one_encode-1600x10 | real/dlb2:runs | rev_one_encode | 1600x10 | 12.3 ms | [12.3 ms, 12.5 ms] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-dlb2-rev_two_encodes-1600x10 | real/dlb2:runs | rev_two_encodes | 1600x10 | 14.3 ms | [14.3 ms, 14.6 ms] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-dlb2-decode_typed-16000x10 | real/dlb2:runs | decode_typed | 16000x10 | 6.17 ms | [6.09 ms, 6.18 ms] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-dlb2-decode_value-16000x10 | real/dlb2:runs | decode_value | 16000x10 | 20.2 ms | [19.9 ms, 20.4 ms] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-dlb2-decode_value_mimalloc-16000x10 | real/dlb2:runs | decode_value_mimalloc | 16000x10 | 16.1 ms | [16 ms, 16.1 ms] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-dlb2-digest-16000x10 | real/dlb2:runs | digest | 16000x10 | 256 us | [255 us, 257 us] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-dlb2-list_only-16000x10 | real/dlb2:runs | list_only | 16000x10 | 83.4 ms | [83.2 ms, 84.1 ms] | warm_read_nochange, profile-off | 618 ms | 7.4x | yes |
| P3-dlb2-list_stat_nodes-16000x10 | real/dlb2:runs | list_stat_nodes | 16000x10 | 18.6 ms | [18.5 ms, 18.7 ms] | warm_read_nochange, profile-off | 618 ms | 33.2x | yes |
| P3-dlb2-list_statx_loop-16000x10 | real/dlb2:runs | list_statx_loop | 16000x10 | 225 ms | [224 ms, 241 ms] | warm_read_nochange, profile-off | 618 ms | 2.7x | yes |
| P3-dlb2-list_statx_uring-16000x10 | real/dlb2:runs | list_statx_uring | 16000x10 | 254 ms | [251 ms, 271 ms] | warm_read_nochange, profile-off | 618 ms | 2.4x | yes |
| P3-dlb2-list_with_meta-16000x10 | real/dlb2:runs | list_with_meta | 16000x10 | 231 ms | [231 ms, 231 ms] | warm_read_nochange, profile-off | 618 ms | 2.7x | yes |
| P3-dlb2-read_no_revalidate-16000x10 | real/dlb2:runs | read_no_revalidate | 16000x10 | 16.2 ns | [15.3 ns, 18.5 ns] | warm_read_nochange, profile-off | 618 ms | not compared | - |
| P3-dlb2-rev_one_encode-16000x10 | real/dlb2:runs | rev_one_encode | 16000x10 | 12.4 ms | [12.3 ms, 12.5 ms] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-dlb2-rev_two_encodes-16000x10 | real/dlb2:runs | rev_two_encodes | 16000x10 | 14.2 ms | [13.9 ms, 14.2 ms] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
<!-- /table:p3_dlb2 -->

### bic-msi

<!-- table:p3_bicmsi -->
| row | dataset | ceiling | nodes x history | ceiling (per iteration) | 95% CI (3 runs) | today's path | today | today / ceiling | 2x or more |
|:--|:--|:--|:--|:--|:--|:--|:--|:--|:--|
| P3-bicmsi-decode_typed-1600x10 | real/bicmsi:runs | decode_typed | 1600x10 | 25.6 ms | [7.18 ms, 37 ms] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-bicmsi-decode_value-1600x10 | real/bicmsi:runs | decode_value | 1600x10 | 127 ms | [122 ms, 153 ms] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-bicmsi-decode_value_mimalloc-1600x10 | real/bicmsi:runs | decode_value_mimalloc | 1600x10 | 12.8 ms | [12.7 ms, 13.5 ms] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-bicmsi-digest-1600x10 | real/bicmsi:runs | digest | 1600x10 | 951 us | [231 us, 1.17 ms] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-bicmsi-list_only-1600x10 | real/bicmsi:runs | list_only | 1600x10 | 9.02 ms | [8.53 ms, 55.9 ms] | warm_read_nochange, profile-off | 4.15 s | 460.4x | yes |
| P3-bicmsi-list_stat_nodes-1600x10 | real/bicmsi:runs | list_stat_nodes | 1600x10 | 277 ms | [34 ms, 288 ms] | warm_read_nochange, profile-off | 4.15 s | 15.0x | yes |
| P3-bicmsi-list_with_meta-1600x10 | real/bicmsi:runs | list_with_meta | 1600x10 | 45.9 ms | [45 ms, 45.9 ms] | warm_read_nochange, profile-off | 4.15 s | 90.5x | yes |
| P3-bicmsi-read_no_revalidate-1600x10 | real/bicmsi:runs | read_no_revalidate | 1600x10 | 72.3 ns | [68.2 ns, 148 ns] | warm_read_nochange, profile-off | 4.15 s | not compared | - |
| P3-bicmsi-rev_one_encode-1600x10 | real/bicmsi:runs | rev_one_encode | 1600x10 | 45.7 ms | [38 ms, 46.8 ms] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-bicmsi-rev_two_encodes-1600x10 | real/bicmsi:runs | rev_two_encodes | 1600x10 | 50.6 ms | [9.31 ms, 60.2 ms] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-bicmsi-stat_by_name-1600x10 | real/bicmsi:runs | stat_by_name | 1600x10 | 4.11 s | [3.86 s, 4.18 s] | warm_read_nochange, profile-off | 4.15 s | 1.0x | no |
<!-- /table:p3_bicmsi -->

*Limits:* the io_uring and mimalloc rows are separate binaries run after the main matrix (K4). `read_no_revalidate` (option B's ceiling) reads tens of ns per iteration on the Mac and dlb2 and about 70 ns on bic-msi (`median_ns` is a per-iteration value over a batch of k iterations, so this is not a timer limit; O07). It is hypothesised that the cell does not exercise what a read pays for, to be checked before option B is weighed on it (F6); no ratio is made for it. bic-msi's rows are at 1.6k only (K8).

## P4 concurrency

**Exploratory (P4).** Reads/s against T threads on one handle and P processes with their own handles, with and without a concurrent writer, at 16k nodes and 10x history, 3 runs per cell except the `battery` row. The `SQ3` table above reads the 30-reader cells against the 300 line; this table is the curve.

### Mac

<!-- table:p4_mac -->
| row | dataset | readers | concurrent writer | role | runs | median reads/s | 95% one-sided bounds (BCa) | G7 cover of the lower bound null/effect (nominal 0.95) |
|:--|:--|:--|:--|:--|:--|:--|:--|:--|
| P4-mac-procs_p1_w0-16000x10 | real/mac:runs | P = 1 | no | P4 | 3 | 1.20 | [0.93, 1.21] | 0.858/0.871 |
| P4-mac-procs_p4_w0-16000x10 | real/mac:runs | P = 4 | no | P4 | 3 | 2.21 | [1.95, 2.30] | 0.858/0.871 |
| P4-mac-procs_p16_w0-16000x10 | real/mac:runs | P = 16 | no | P4 | 3 | 1.55 | [1.46, 1.89] | 0.858/0.871 |
| P4-mac-procs_p30_w0-16000x10 | real/mac:runs | P = 30 | no | battery | - | - | - | not measured: memory |
| P4-mac-procs_p1_w1-16000x10 | real/mac:runs | P = 1 | yes | P4 | 3 | 0.49 | [0.44, 0.49] | 0.858/0.871 |
| P4-mac-procs_p4_w1-16000x10 | real/mac:runs | P = 4 | yes | P4 | 3 | 1.57 | [1.39, 1.58] | 0.858/0.871 |
| P4-mac-procs_p16_w1-16000x10 | real/mac:runs | P = 16 | yes | P4 | 3 | 1.21 | [1.04, 1.25] | 0.858/0.871 |
| P4-mac-procs_p30_w1-16000x10 | real/mac:runs | P = 30 | yes | P4 | - | - | - | not measured: memory |
| P4-mac-threads_t1_w0-16000x10 | real/mac:runs | T = 1 | no | P4 | 3 | 1.18 | [1.12, 1.26] | 0.858/0.871 |
| P4-mac-threads_t4_w0-16000x10 | real/mac:runs | T = 4 | no | P4 | 3 | 1.12 | [1.08, 1.15] | 0.858/0.871 |
| P4-mac-threads_t16_w0-16000x10 | real/mac:runs | T = 16 | no | P4 | 3 | 0.84 | [0.70, 0.88] | 0.858/0.871 |
| P4-mac-threads_t30_w0-16000x10 | real/mac:runs | T = 30 | no | P4 | 3 | 0.69 | [0.64, 0.74] | 0.858/0.871 |
| P4-mac-threads_t1_w1-16000x10 | real/mac:runs | T = 1 | yes | P4 | 3 | 1.26 | [1.06, 1.27] | 0.858/0.871 |
| P4-mac-threads_t4_w1-16000x10 | real/mac:runs | T = 4 | yes | P4 | 3 | 1.00 | [0.97, 1.13] | 0.858/0.871 |
| P4-mac-threads_t16_w1-16000x10 | real/mac:runs | T = 16 | yes | P4 | 3 | 0.85 | [0.79, 0.85] | 0.858/0.871 |
| P4-mac-threads_t30_w1-16000x10 | real/mac:runs | T = 30 | yes | P4 | 3 | 0.69 | [0.65, 0.70] | 0.858/0.871 |
<!-- /table:p4_mac -->

### dlb2

<!-- table:p4_dlb2 -->
| row | dataset | readers | concurrent writer | role | runs | median reads/s | 95% one-sided bounds (BCa) | G7 cover of the lower bound null/effect (nominal 0.95) |
|:--|:--|:--|:--|:--|:--|:--|:--|:--|
| P4-dlb2-procs_p1_w0-16000x10 | real/dlb2:runs | P = 1 | no | P4 | 3 | 1.59 | [1.58, 1.60] | 0.880/0.871 |
| P4-dlb2-procs_p4_w0-16000x10 | real/dlb2:runs | P = 4 | no | P4 | 3 | 5.45 | [5.44, 5.59] | 0.880/0.871 |
| P4-dlb2-procs_p16_w0-16000x10 | real/dlb2:runs | P = 16 | no | P4 | 3 | 17.80 | [17.60, 17.89] | 0.880/0.871 |
| P4-dlb2-procs_p30_w0-16000x10 | real/dlb2:runs | P = 30 | no | battery | 16 | 22.61 | [22.57, 22.64] | 0.945/0.945 |
| P4-dlb2-procs_p1_w1-16000x10 | real/dlb2:runs | P = 1 | yes | P4 | 3 | 0.46 | [0.45, 0.46] | 0.880/0.871 |
| P4-dlb2-procs_p4_w1-16000x10 | real/dlb2:runs | P = 4 | yes | P4 | 3 | 1.59 | [1.58, 1.61] | 0.880/0.871 |
| P4-dlb2-procs_p16_w1-16000x10 | real/dlb2:runs | P = 16 | yes | P4 | 3 | 4.65 | [4.60, 4.79] | 0.880/0.871 |
| P4-dlb2-procs_p30_w1-16000x10 | real/dlb2:runs | P = 30 | yes | P4 | 3 | 5.44 | [5.33, 5.51] | 0.880/0.871 |
| P4-dlb2-threads_t1_w0-16000x10 | real/dlb2:runs | T = 1 | no | P4 | 3 | 1.61 | [1.57, 1.61] | 0.880/0.871 |
| P4-dlb2-threads_t4_w0-16000x10 | real/dlb2:runs | T = 4 | no | P4 | 3 | 1.51 | [1.51, 1.51] | 0.880/0.871 |
| P4-dlb2-threads_t16_w0-16000x10 | real/dlb2:runs | T = 16 | no | P4 | 3 | 1.20 | [1.20, 1.23] | 0.880/0.871 |
| P4-dlb2-threads_t30_w0-16000x10 | real/dlb2:runs | T = 30 | no | P4 | 3 | 1.01 | [1.00, 1.01] | 0.880/0.871 |
| P4-dlb2-threads_t1_w1-16000x10 | real/dlb2:runs | T = 1 | yes | P4 | 3 | 1.60 | [1.58, 1.61] | 0.880/0.871 |
| P4-dlb2-threads_t4_w1-16000x10 | real/dlb2:runs | T = 4 | yes | P4 | 3 | 1.49 | [1.48, 1.51] | 0.880/0.871 |
| P4-dlb2-threads_t16_w1-16000x10 | real/dlb2:runs | T = 16 | yes | P4 | 3 | 1.20 | [1.18, 1.20] | 0.880/0.871 |
| P4-dlb2-threads_t30_w1-16000x10 | real/dlb2:runs | T = 30 | yes | P4 | 3 | 0.97 | [0.97, 0.99] | 0.880/0.871 |
<!-- /table:p4_dlb2 -->

### bic-msi

<!-- table:p4_bicmsi -->
| row | dataset | readers | concurrent writer | role | runs | median reads/s | 95% one-sided bounds (BCa) | G7 cover of the lower bound null/effect (nominal 0.95) |
|:--|:--|:--|:--|:--|:--|:--|:--|:--|
| P4-bicmsi-procs_p30_w0-16000x10 | real/bicmsi:runs | P = 30 | no | battery | 16 | 0 in-window reads: not a rate | - | - |
<!-- /table:p4_bicmsi -->

*Limits:* 12 runs of `conc_threads_t{1,4,16,30}_w1` on the Mac and 12 on dlb2 recorded that the writer wrote nothing, so their w1 shape was not exercised (run reports, finding 2 and 3); they are in the tables. The Mac's `load_avg_1m` rises above 10 in its 4- and 16-process cells and the cells that follow them (K6). The Mac's `P = 30` rows are not measured (K3).

## P5 to P7

**Exploratory (P5, P6, P7).** Quoted from their leaf reports, not regenerated; each states its source.

- **P5, does a real actor rewrite an existing amendment or comment file under the same name?** Source: `leaves/probe_amendment_rewrites/01-report.md`, "Answer". With git's configuration ignored, merge, rebase, cherry-pick, checkout, stash and conflict resolution leave records whose bytes are the same on both sides byte-identical. Git does rewrite an existing record's bytes under its name when a line-ending or filter setting converts it, when a committed or hand edit is carried, reverted or discarded, or when a same-name collision is resolved by taking one side. Line-ending and whitespace changes leave the decoded value unchanged; a filter or edit that changes values does not. So I10 narrowing to a name check (option A) holds for line-ending changes and does not hold for value-changing edits; that choice belongs to the architecture report. A delete-and-recreate with identical bytes (checkout round trip, rebase, stash pop, revert twice, sparse-checkout, `jq .`) leaves the decoded value unchanged, but the inode changes, so the cache signature (identity, mtime, size, ctime) sees a change that a content digest does not. Measured on the Mac only.
- **P6, do change notifications report every change?** Source: `leaves/probe_notifications/01-report.md`, "Answer". macOS (FSEvents): yes for the cases tried, all 18 repeats complete including the 16 000-file burst. Linux (inotify): only with a fallback, and the loss is silent: files `git checkout` writes into a directory it has just created are sometimes never reported (worst repeat 31 of 250 at 1 000 and 158 of 4 000 at 16 000). Windows (ReadDirectoryChangesW): yes in every measurement, but not provably: the `notify` 8.2.2 source has no path by which an overflow could reach the consumer and the probe never provoked one. Measured at `git checkout` speed, three repeats per case.
- **P7, spread, timer and generation.** Source: `leaves/pilot/01-report.md`, "Spread, timer, generation: conclusions" and the evolution log (`pilot_spread`, `proposed_n`, `n_agreed`). Spread: bic-msi is the noisiest host at 1.6k (sd(ln) 0.057) but not at 16k, where the three hosts are within 0.0053 to 0.0347 upper limit; n = 16 per battery cell, agreed by Eliott on 2026-12-08. Timer: the step is 100 ns at worst (bic-msi), so a read under 1 us cannot be timed per iteration there. Generation: 16k x 10x is 4.8 min of wall on a 12-core Mac and 17.6 min of CPU; shipping it is 38 MB.

## Controls and attrition

The three controls, on the real data, per lab host (R01: positive within 5%, negative 3% or less, closure 5% or less). The ratio in `C2` is the ratio of the two arms' medians of the per-run medians; no interval of the ratio is made (the battery has no such estimator), the arms' own 95% intervals are shown. The pilot's tagged-harness values are in the pilot report. C2 is the whole-build comparison, the profile-on build against the profile-off build on one cell. The evolution log's 2026-12-05 entry splits the control: the 3% line applies to the build with every track disabled (`on_none`) against off, and the whole-build comparison (`on_all` against off) stays reported and red where it exceeds 3%; the `on_none` arm is run in-process by `seams` (`tests/seams.rs`), not in the matrix. The data do not say which tracks `control_overhead`'s on arm enables, so C2 is read as the whole-build comparison.

<!-- table:controls -->
| row | dataset | control | measured | result | limit | verdict | runs |
|:--|:--|:--|:--|:--|:--|:--|:--|
| C1-mac | real/mac:runs | positive: planted 50 us per stat | stat ns per hit, 1600x10: base 2.20 us [2.17, 2.67], planted 53.14 us [52.98, 53.26] | recovered 50.94 us, 1.88% from 50 us | within 5% | pass | 3 base, 3 planted |
| C2-mac | real/mac:runs | negative: profile on against off | median ms, 1600x10: on 73.51 [71.56, 76.24], off 69.45 [67.91, 72.25] | on over off 5.86% | 3% or less | FAIL | 16 on, 16 off |
| C3-mac | real/mac:runs | closure | largest per-run |exclusive / wall - 1|, 1600x10 | 0.001% | 5% or less | pass | 3 runs |
| C1-dlb2 | real/dlb2:runs | positive: planted 50 us per stat | stat ns per hit, 1600x10: base 0.98 us [0.97, 1.01], planted 51.23 us [51.20, 51.25] | recovered 50.25 us, 0.50% from 50 us | within 5% | pass | 3 base, 3 planted |
| C2-dlb2 | real/dlb2:runs | negative: profile on against off | median ms, 1600x10: on 45.25 [45.06, 45.40], off 43.07 [42.93, 43.24] | on over off 5.06% | 3% or less | FAIL | 16 on, 16 off |
| C3-dlb2 | real/dlb2:runs | closure | largest per-run |exclusive / wall - 1|, 1600x10 | 0.002% | 5% or less | pass | 3 runs |
| C1-bicmsi | real/bicmsi:runs | positive: planted 50 us per stat | stat ns per hit, 1600x10: base 180.77 us [178.24, 193.09], planted 237.14 us [236.60, 255.83] | recovered 56.37 us, 12.74% from 50 us | within 5% | FAIL | 3 base, 3 planted |
| C2-bicmsi | real/bicmsi:runs | negative: profile on against off | median ms, 1600x10: on 4304.46 [4082.75, 4388.90], off 4246.46 [4143.01, 4408.48] | on over off 1.37% | 3% or less | pass | 16 on, 16 off |
| C3-bicmsi | real/bicmsi:runs | closure | largest per-run |exclusive / wall - 1|, 1600x10 | 0.000% | 5% or less | pass | 3 runs |
<!-- /table:controls -->

*Limits:* K1 (dlb2's overhead is red and accepted), K2 (bic-msi's stat plant), finding F1 (the Mac's overhead is red on the real data, green in the pilot). The overhead control bears on the profile-on build, which P1 to P3 use; the battery runs profile-off and does not carry it.

### Attrition per host

Every excluded row stays in `runs.csv` with its reason; kept rows are those that reach the estimators.

<!-- table:attrition -->
| dataset | host | rows | kept | excluded | excluded, by reason (paths) |
|:--|:--|:--|:--|:--|:--|
| real/mac:runs | mac | 813 | 788 | 25 | allocator 6 (ceiling_decode_value_mimalloc); memory 19 (conc_procs_p30_w0, conc_procs_p30_w1) |
| real/dlb2:runs | dlb2 | 825 | 813 | 12 | allocator 6 (ceiling_decode_value_mimalloc); unsupported 6 (ceiling_list_statx_uring) |
| real/bicmsi:runs | bicmsi | 679 | 675 | 4 | allocator 3 (ceiling_decode_value_mimalloc); child_failed 1 (conc_procs_p30_w0) |
| real/ci/macos:runs | macos | 135 | 135 | 0 | none |
| real/ci/ubuntu:runs | ubuntu | 135 | 135 | 0 | none |
| real/ci/windows:runs | windows | 207 | 207 | 0 | none |
<!-- /table:attrition -->

### Load as a covariate

No run waited for an idle host (since A2) and the cell order was randomized (K6). The table gives the start load of the profile-off runs and the battery's flag for the cells whose verdict depends on it. The dlb2 and Mac loads are dominated by their own concurrent cells.

<!-- table:load -->
| dataset | host | load measure | runs | median | 90th percentile | max | cells with a verdict | load-sensitive | which |
|:--|:--|:--|:--|:--|:--|:--|:--|:--|:--|
| real/mac:runs | mac | load_avg_1m | 538 | 4.10 | 7.63 | 27.81 | 10 | 0 | none |
| real/dlb2:runs | dlb2 | load_avg_1m | 557 | 9.15 | 21.57 | 25.81 | 10 | 0 | none |
| real/bicmsi:runs | bicmsi | cpu_busy_pct | 512 | 2.58 | 7.08 | 29.65 | 7 | 0 | none |
| real/ci/macos:runs | macos | load_avg_1m | 108 | 8.23 | 9.58 | 10.98 | 5 | 0 | none |
| real/ci/ubuntu:runs | ubuntu | load_avg_1m | 108 | 1.17 | 1.72 | 1.83 | 5 | 0 | none |
| real/ci/windows:runs | windows | cpu_busy_pct | 180 | 3.12 | 8.63 | 45.31 | 6 | 0 | none |
<!-- /table:load -->

### Spread

Cells of the battery whose slowest run is 3 times their fastest: either two groups of runs (many runs under half the median) or a fast group with slow outliers; the last column tells them apart. The antivirus stack's scan cache is an unmeasured hypothesis for the bic-msi rows.

<!-- table:spread -->
| row | dataset | path | nodes x history | runs | fastest ms | median ms | slowest ms | slowest / fastest | runs under half the median |
|:--|:--|:--|:--|:--|:--|:--|:--|:--|:--|
| S-bicmsi-snr-1600x1 | real/bicmsi:runs | single_node_read | 1600x1 | 16 | 72.08 | 587.42 | 849.30 | 11.8x | 7 |
| S-bicmsi-snr-160x10 | real/bicmsi:runs | single_node_read | 160x10 | 16 | 46.26 | 383.56 | 460.17 | 9.9x | 6 |
| S-bicmsi-wrn-1600x1 | real/bicmsi:runs | warm_read_nochange | 1600x1 | 16 | 70.74 | 83.32 | 731.65 | 10.3x | 0 |
| S-bicmsi-wrn-160x10 | real/bicmsi:runs | warm_read_nochange | 160x10 | 16 | 46.08 | 49.76 | 484.11 | 10.5x | 0 |
| S-bicmsi-wrp-1600x1 | real/bicmsi:runs | write_replace_process | 1600x1 | 16 | 91.27 | 97.41 | 709.80 | 7.8x | 0 |
| S-macos-snr-160x1-workspace | real/ci/macos:runs | single_node_read | 160x1 | 9 | 0.82 | 1.11 | 2.70 | 3.3x | 0 |
| S-macos-snr-160x10-workspace | real/ci/macos:runs | single_node_read | 160x10 | 9 | 5.88 | 8.99 | 18.97 | 3.2x | 0 |
<!-- /table:spread -->

### Windows CI: workspace against RUNNER_TEMP

Descriptive only. Real-time protection was off in both passes and both drives excluded (K9): the table shows two folders on one drive, not Defender's effect, and no host or runner of the study measures Defender's real-time scanning. bic-msi runs CrowdStrike with Defender's real-time protection off.

<!-- table:defender -->
| row | dataset | path | nodes | workspace ms | 95% CI | RUNNER_TEMP ms | 95% CI | ratio rt / ws | clusters |
|:--|:--|:--|:--|:--|:--|:--|:--|:--|:--|
| D-cold_open-1600 | real/ci/windows:runs | cold_open | 1600 | 337.98 | [223.83, 349.08] | 328.73 | [222.68, 345.61] | 0.97 | 9 |
| D-cold_open-16000 | real/ci/windows:runs | cold_open | 16000 | 3497.19 | [2417.74, 3720.03] | 3434.32 | [2290.83, 3579.58] | 0.98 | 9 |
| D-single_node_read-1600 | real/ci/windows:runs | single_node_read | 1600 | 62.96 | [44.91, 67.35] | 62.32 | [44.03, 63.51] | 0.99 | 9 |
| D-single_node_read-16000 | real/ci/windows:runs | single_node_read | 16000 | 665.06 | [488.35, 682.28] | 639.62 | [468.51, 657.73] | 0.96 | 9 |
| D-warm_read_after_change-1600 | real/ci/windows:runs | warm_read_after_change | 1600 | 110.11 | [86.45, 117.57] | 108.53 | [83.96, 113.93] | 0.99 | 9 |
| D-warm_read_after_change-16000 | real/ci/windows:runs | warm_read_after_change | 16000 | 1189.30 | [951.37, 1248.57] | 1160.02 | [941.51, 1194.93] | 0.98 | 9 |
<!-- /table:defender -->

## Observations

Generated, with the numbers read from the datasets. Interpretations marked hypothesis are hypotheses for the architecture report, not findings.

<!-- table:observations -->
| row | dataset | signal | baseline / expected | observed | interpretation |
|:--|:--|:--|:--|:--|:--|
| O01 | real/*:runs (all six) | SQ1 and SQ2 slope b | about 1 today (R01); line 0.1 | 0.96 (SQ2-mac-wrp-h1) to 1.58 (SQ2-bicmsi-wrn-h1); every cell against | Cost follows the campaign's size, not what the call touches, on every OS and history level read. |
| O02 | real/*:runs (all six) | SQ3 reads/s, 30 readers | about 66 at 1.6k (R01); line 300 | best readable cell 22.6 (SQ3-dlb2-procs_p30_w0), 13x short; lowest 0.69 (SQ3-mac-threads_t30_w1), 437x short | No readable cell comes near the line. bic-msi's cell yields no rate (O08). |
| O03-mac | real/mac:runs | P2 (exploratory) write stages, mac | S1 clone, tree_rev, double encode may matter (R01) | 12 of 12 write paths led by a revalidation stage; other stages at 10% or more: run.apply | On 3-run shares a write pays the revalidation first. That options aimed at the write's own stages gain little is a hypothesis for the architecture report. |
| O03-dlb2 | real/dlb2:runs | P2 (exploratory) write stages, dlb2 | S1 clone, tree_rev, double encode may matter (R01) | 10 of 12 write paths led by a revalidation stage; other stages at 10% or more: run.apply | On 3-run shares a write pays the revalidation first. That options aimed at the write's own stages gain little is a hypothesis for the architecture report. |
| O04 | real/mac:runs, real/dlb2:runs | P4 (exploratory) reads/s, no writer | T and P both scale if I/O is the limit | threads T=1 to 30: mac 1.18 to 0.69, dlb2 1.61 to 1.01; processes: mac P=1, 4, 16: 1.20, 2.21, 1.55 (P=4 is 1.8x P=1, P=16 below P=4); dlb2 P=1 to 30: 1.59 to 22.61 | Hypothesis (3 runs each): on one handle the readers contend (S2/S13). More processes help on dlb2, and on the Mac up to P=4 only. |
| O05 | real/mac:runs, real/dlb2:runs | P3 (exploratory) list-only and list-plus-node-stat ceilings | 2x or more is worth a cost (R01) | 6.7x to 33.2x under today's warm read, mac and dlb2, 1.6k and 16k at 10x history | Option A's ceilings clear 2x on these hosts; 3-run intervals cover far under 0.95 (K11), so only a wide margin is read. |
| O06 | real/bicmsi:runs | bic-msi battery cells with slowest run 3x the fastest | one mode per cell | 5 cells, slowest/fastest up to 11.8x; two groups of runs in S-bicmsi-snr-1600x1, S-bicmsi-snr-160x10; the others a fast group with slow outliers | b at 10x history is not stable on this host. A scan cache of the antivirus stack is an unmeasured hypothesis. |
| O07 | real/*:runs (all six) | P3 (exploratory) read_no_revalidate, per-iteration median | option B's ceiling | mac 13.3 ns to 15.9 ns; dlb2 13 ns to 16.2 ns; bicmsi 72.3 ns to 72.3 ns | A value of tens of ns may mean the cell does not exercise what a read pays for. This is a hypothesis about the cell, to check before option B is weighed on it. |
| O08 | real/bicmsi:runs | bic-msi conc_procs_p30_w0: window and in-window reads | a 30 s window with reads inside it | 30 one-second rows per run; measured window 167 to 192 s; in-window reads 0 over 16 runs | Every in-window count is 0: one read outlasts the window. The overshoot is the last read running to completion; reads finishing after the window are late reads, which runs.csv does not record. Not a rate (finding F1). |
| O09 | real/*:runs (all six) | SQ1 b at 1x history, lab host against its CI runner | the same OS agrees | mac 1.105 [1.100, 1.108] against macos 1.107 [1.050, 1.174]: overlap; dlb2 1.075 [1.065, 1.076] against ubuntu 1.080 [1.023, 1.100]: overlap; bicmsi 1.575 [1.569, 1.584] against windows 1.022 [0.969, 1.081]: no overlap | Open question: the host, its hardware, the antivirus stack (unmeasured), or the 3-size CI slope. No cause is claimed. |
<!-- /table:observations -->

## Contradictions and surprises

- **bic-msi reads worse than linear at 1x history** (H04 to H06) and its slopes at 10x history are unstable, two groups of runs or slow outliers (O06); R01 expected a slope about one.
- **bic-msi against its CI runner (O09).** The SQ1 slopes at 1x history of bic-msi and of the GitHub Windows runner have non-overlapping intervals, while the Mac and its macOS runner agree, and so do dlb2 and its Ubuntu runner. Open question: the host, its hardware, the antivirus stack (unmeasured), or the 3-size CI slope. No cause is given.
- **The Mac's profile-on overhead control is red on the real data** (C2-mac), where the pilot's tagged run passed (K1, F1); the arms' intervals overlap.
- **`read_no_revalidate` (exploratory P3) costs tens of ns per iteration** (O07): a hypothesis about the cell, not about the timer (F6).
- **bic-msi's SQ3 cell yields no rate**: no read completed inside any of its windows (O08, F8).
- **Linux io_uring batching (exploratory P3) is slower than the plain `statx` loop**: rows P3-dlb2-list_statx_uring-1600x10 and P3-dlb2-list_statx_uring-16000x10 against the `list_statx_loop` rows of the same size.

## Findings about the instruments (reported, not patched)

- **F1. The Mac's overhead control is red on real data.** `C2-mac`. The pilot's value for the Mac passed (+1.65% [0.26, 2.86], 16 + 16 runs). The `on` and `off` matrices ran one after the other on a loaded machine (run report: median load 3.55 on, 4.10 off), so the difference may be the host, not the profiler. A decision, not a defect.
- **F2. The brief's dlb2 control caveat does not match its source.** The pilot report and the dlb2 run report give dlb2's *positive* control as passing (+0.45%, +50.23 us from 50 us, pilot tag) and its *negative* control, the profile overhead, as red at +5.19% [4.60, 5.77] against 3%, accepted by Eliott on 2026-12-08. The real data say the same: `C1-dlb2` passes, `C2-dlb2` is red. K1 states it that way.
- **F3. The battery reads absent cells as inconclusive.** It makes slope rows for the Windows `RUNNER_TEMP` location over sizes that pass never ran ("no kept run at nodes ..."), 4 rows with no estimate (`windows`, `runner_temp`, SQ1 and SQ2). They are left out of the tables and of the pattern. A battery owner's decision: a location with fewer than two sizes should have no slope row.
- **F4. `figures.render_all` cannot take the six datasets.** Run ids repeat across the lab hosts (`on-00001-00` on the Mac and on dlb2), so `from_columns` refuses them together. `regenerate_findings.py` stacks the loaded datasets (`pool`) and calls the four plot functions directly; the figures show every host at once.
- **F5. The span correction promised in the evolution log is not applied by the analysis.** The 2026-12-05 entry says span overhead is subtracted from P1 shares and P3 ceilings. The battery's shares are not corrected. The only quantity on record is about 5% of the wall time at two spans per file on the Mac (that entry). The exploratory P1 shares are therefore uncorrected, and P3 reads today's cost on the profile-off build to avoid it.
- **F6. `ceiling_read_no_revalidate` costs tens of ns per iteration** (exploratory P3, O07; 13 to 16 ns on the Mac and dlb2, about 72 ns on bic-msi). `median_ns` is a per-iteration value over a batch of k iterations, so this is not a timer floor (an earlier draft of this report said it was; the pilot report gives the batch). Hypothesis about the cell: it does not exercise what a read pays for (revalidation and decode), so it cannot bound option B. To check before option B is weighed on it.
- **F7. A zero-throughput cell vanished from the reads/s figure.** bic-msi's 0 reads/s did not show on a log axis. The y axis is now symlog below 0.1 (`figures.py`, this leaf's globs).
- **F8. bic-msi's SQ3 window.** The nominal window is 30 s (30 one-second rows per run); a read started in the window runs to completion, so the measured window is 167 to 192 s (O08). One warm read at 16k aged takes 42.9 s on bic-msi alone, longer than the window, so every run counts 0 reads in-window. Reads that finish later are late reads, which `runs.csv` does not record (verifier's reading of `crates/rdm-bench/src/cells/concurrency.rs` and `csv.rs`; I did not touch Rust). The cell is not a rate. The redesign's rerun should record `late_reads` in `runs.csv` and size the window to exceed one read.
- **F9. Latency figure crosses.** The log-log figure marked "no data" for the Windows `RUNNER_TEMP` location at sizes the Defender pass never ran; those are not pre-specified cells and the marks are gone (`figures.py`).

## Caveats

Each is a limit on what a result means, with its source. Numbers are quoted, not re-estimated.

| id | Caveat | Source |
|:--|:--|:--|
| K1 | **dlb2's negative control is red and accepted.** Profile on against off, `control_overhead` 1600x10: +5.19% [4.60, 5.77] against the 3% limit (tagged harness, 16 + 16 runs). Eliott accepted it on 2026-12-08: dlb2's stage shares include about 5% instrumentation cost; the profile-off battery does not carry it. Its positive control passed (+0.45%). The real-data values are `C1-dlb2` and `C2-dlb2`. | `leaves/pilot/01-report.md`, "Controls on the tagged harness" and its decisions; `leaves/run_dlb2/01-report.md` |
| K2 | **bic-msi's stat stage carries an offset.** The planted 50 us per `stat` was recovered at +64.3 us (+28.6%), inside the host's stat noise (163 to 221 us run to run). Eliott chose a 1 ms plant: +5.16% [3.96, 6.06] against the 5% limit, every planted run above every base run, a constant overshoot of about 50 us per stat. Accepted 2026-12-09 as a recorded caveat. Real-data `C1-bicmsi` is the 50 us plant with 3 runs. | `leaves/pilot/01-report.md`, "bic-msi positive control at 1 ms" |
| K3 | **The Mac cannot run 30 processes at 16k x 10x.** The harness's memory guard refuses `conc_procs_p30_w0` (16 rows, about 29 787 MB) and `_w1` (3 rows, about 33 620 MB) of 38 654 MB: over 70% of the machine. The Mac has no confirmatory SQ3 cell. | `leaves/run_mac/01-report.md`, "Attrition" and finding 1 |
| K4 | **The io_uring and mimalloc rows are variants, not the baseline.** `ceiling_list_statx_uring` batches 128 `statx` calls per submission through io_uring; `ceiling_decode_value_mimalloc` runs `decode_value` under the mimalloc allocator. Each needs its own binary (`--features profile,uring` and `profile,mimalloc`), built from the tag and run after the main matrix, 3 runs, no harness change. On dlb2: uring costs 1 262 ns per file against 804 for the plain `statx` loop at 1.6k and is 1.13 times the loop at 16k; mimalloc decodes 18% faster (16.05 against 19.68 ms per 1 000 records). On the Mac mimalloc is about 38% less; on bic-msi about 10 times faster (12.8 against 126.9 ms), at 1.6k only. They are ceilings, not engine changes. | `leaves/run_dlb2/01-report.md`, "Follow-up"; `leaves/run_mac/01-report.md` finding 3; `leaves/run_bicmsi/01-report.md`, "Follow-up"; `leaves/cells_ceilings_wide/01-report.md` |
| K5 | **bic-msi's matrix ran 1.29 times over its projection** (off matrix 15 h 10 against 11 h 46; 15 h 53 against 12 h 22 in all, 1.28) after the 13 h budget was accepted at launch. Every family was over. The source states no effect on the data. | `leaves/run_bicmsi/01-report.md`, finding 1 |
| K6 | **Load is a covariate and cell order was randomized; nothing waited for an idle host (A2).** A run with a starved start is read, with a trimmed and a regression estimate beside it, and a verdict that differs is flagged and never dropped. The method's limit: trimming the busiest decile alone widens an interval, so on a clean null 0.56% of verdicts flag at twice the planted spread. On the Mac, `load_avg_1m` rises above 10, up to 27.8, in the 4- and 16-process cells at 16k x 10x and the cells that follow them (no 30-process cell ran there, K3; run_mac's finding 5 names 30 processes, which is imprecise). The result on the real data is the `load` table. | evolution log (`load_gate_removed`); `leaves/analysis_load_sensitivity/01-report.md`, findings 1; `leaves/run_mac/01-report.md`, finding 5 |
| K7 | **A process-concurrency start-up failed once on bic-msi.** Run `off-00002-00` of `conc_procs_p30_w0` at 16k x 10x: `child_failed: a reader did not get ready`; the harness exited 1 and left the other 511 jobs intact. One rerun (`rerun_conc-00000-00`, run alone, not in the randomized order, 28 min) passed and is the cell's 16th run. The cause is not established. | `leaves/run_bicmsi/01-report.md`, "Attrition" and finding 2 |
| K8 | **P1 and P4 at 3 runs are exploratory, coverage stated.** Their intervals have measured coverage 0.75 (shares) and 0.86 to 0.88 per SQ3 bound (3-run cells), against the nominal 0.95. No extra runs (Eliott, 2026-12-09). bic-msi runs its probes at 1.6k and below and no P4 apart from its one battery cell. | evolution log (`probes_coverage_stated`, `role_based_n`); `leaves/analysis_truth/01-report.md`, Round 4 |
| K9 | **No host or runner measures Defender's real-time scanning.** `Get-MpComputerStatus` on every replicate shows real-time protection off on the GitHub Windows image, with `C:\` and `D:\` excluded, in both passes; bic-msi has Defender's real-time protection off and runs CrowdStrike Falcon (IT-managed). The CI workspace-against-RUNNER_TEMP table is two folders on one drive. | `leaves/run_ci/01-report.md`, finding 4 and "Defender"; evolution log, 2026-12-09 entry |
| K10 | **The CI runners have no load gate.** `load_avg_1m` on ubuntu 0.96 to 1.83; on macos 5.21 to 11.11 throughout (every cluster ran under load); Windows records `cpu_busy_pct`, 0.8 to 45.3. The replicate (a VM) is the cluster. | `leaves/run_ci/01-report.md`, finding 1 |
| K11 | **The known-truth run's two limits.** F7: no planted scenario puts *b* near the 0.1 line, so type I error at the boundary is untested. F10: BCa has no direct unit test beyond the cluster-jackknife guard (the verifier matched `scipy.stats.bootstrap` BCa to 16 digits). Three-run intervals (P1 shares, P3 ceilings, P4) cover far under their nominal level (K8). | `leaves/analysis_truth/01-report.md`, "Known limits" and Findings |
| K12 | **The CI leg gives per-OS ratios, not a slope over five sizes.** Per OS, `single_node_read` and `warm_read_nochange` at 160, 1 600 and 16 000 nodes x1 and 160 and 1 600 x10, nine replicates of one run each; no CI throughput, writes or 16k x 10x. CI rows run harness 1bbe4f395ce5 and are never pooled with the lab rows' a719dac9a040. | evolution log (`ci_resize`, `ci_harness_version`) |
| K13 | **CI power.** Under the effect scenario the all-hosts support pattern is reached in only 0.262 +- 0.014 of simulations, so a CI "inconclusive" is expected even when the effect is real; the lab hosts reach support in 0.999. Nothing in this baseline is inconclusive for that reason, but the redesign's rerun will meet it. | `leaves/analysis_truth/01-report.md`, Round 4 |
| K14 | **Sample sizes and minimum detectable slope.** n = 16 runs per battery cell on the lab hosts (agreed by Eliott, 2026-12-08); at n = 16 the minimum detectable slope (80% power, 90% CI, line 0.1) is 0.0926 (Mac), 0.0989 (dlb2), 0.0932 (bic-msi): slopes between about 0.09 and 0.1 cannot be told from the line. Every SQ1 and SQ2 slope in this baseline is above 0.96. | evolution log (`n_agreed`, `minimum_detectable_effect`) |

## Figures

The four planned figures over every host at once, B = 10 000, seed 20261209: `crates/rdm-bench/study/figures/real/`. In the latency figure each point is one cell, drawn at the median of its per-run medians with its 95% bootstrap interval as error bars; each series carries the battery's own fitted line (slope *b* and intercept, no second estimator); the dashed line is the reference slope *b* = 0.1 (amendment A5). Cells the study measures nowhere are marked "no data"; a host with no cell in a figure is named in its subtitle.

- `figures/real/latency_loglog.png`: latency against files, SQ1, SQ2 and the exploratory paths.
- `figures/real/reads_per_s.png`: reads/s against T and P with the 300 line. bic-msi's cell (0 in-window reads: not a rate) is drawn at 0 on the symlog axis.
- `figures/real/stage_shares_16k.png`: stacked exclusive stage shares (P1, P2, exploratory). bic-msi's shares are at 1.6k and appear in the tables only.
- `figures/real/option_ceilings.png`: P3 ceilings beside today's cost (exploratory).

## Steering questions

- [now] The profile-on build's overhead control is red on the Mac and dlb2 (C2-mac, C2-dlb2), and the span correction the evolution log promised is not applied (F1, F5). Read the exploratory P1 shares and P3 ceilings uncorrected, with the overhead stated, or build the correction before the architecture report cites them?
- [now] SQ3 yields no rate on two of three hosts: the Mac's cell is refused by memory, and bic-msi's completed no in-window read (O08, F8). Read SQ3 from dlb2 alone, or give those two hosts a cell that fits (fewer processes; a window longer than one read, with late reads recorded)?
- [next run] bic-msi has two groups of runs or slow outliers (O06) and disagrees with its CI runner (O09). Is the antivirus stack's scan cache involved (unmeasured), and should the n at 16k aged on bic-msi stay open?
- [next run] CI reaches support for all hosts in about a quarter of simulations at the pilot's spread (K13). For the redesign's rerun: more replicates per OS, or read the CI cells as per-OS ratios outside the pattern?
- [later] `read_no_revalidate` costs tens of ns per iteration (O07, F6): check whether the cell exercises a read before exploratory P3 weighs option B on it, and decide whether a Defender-on measurement is worth a host (K9).

## Provenance

Every number of the generated tables comes from the datasets below, read through `rdm_analysis.load.load_dataset` after `study_contract.py check` printed `RESULT=OK` for each manifest, and estimated by `rdm_analysis.battery` at B = 10 000, seed 20261209. The sha256 is of each `runs.csv`, 12 hex digits.

<!-- table:provenance -->
| dataset | host | OS | origin | harness commit | rows | kept | runs.csv sha256 (12) | date |
|:--|:--|:--|:--|:--|:--|:--|:--|:--|
| real/mac:runs | mac | macOS | real | a719dac9a040 | 813 | 788 | 8e8ccd0e1d76 | 2026-12-08 |
| real/dlb2:runs | dlb2 | Linux | real | a719dac9a040 | 825 | 813 | 424b611bc673 | 2026-12-08 |
| real/bicmsi:runs | bicmsi | Windows | real | a719dac9a040 | 679 | 675 | daec858a8079 | 2026-12-08 |
| real/ci/macos:runs | macos | macOS | real | 1bbe4f395ce5 | 135 | 135 | bc1094a88356 | 2026-12-09 |
| real/ci/ubuntu:runs | ubuntu | Linux | real | 1bbe4f395ce5 | 135 | 135 | 94ec5e37f6aa | 2026-12-09 |
| real/ci/windows:runs | windows | Windows | real | 1bbe4f395ce5 | 207 | 207 | 04dc2bcb637b | 2026-12-09 |
<!-- /table:provenance -->

The data were last changed by `2bd14d23` (`data(rdm-bench): declare only the runs dataset in the CI manifests`) on `feat/rdm-read-path`; the `regenerate_findings.py` of this report ran on the tree at `a8795013` plus this leaf's commits. The commit ids may change when the branch is rebased; the harness commits and the sha256 above do not. Regeneration: `uv run crates/rdm-bench/study/regenerate_findings.py --check` exits 0 when every table of this file equals a fresh run (5.5 s on the Mac, figures included when it prints; `--check` alone about 3 s).

## Pointers

- Plan: `01-measurement_plan_v0.md` (R01); roadmap leaf `__roadmap__/rdm-read-path/instruments/integration/harness/joined/pilot/runs/report/findings_report.md`
- Data: `crates/rdm-bench/study/data/real/{mac,dlb2,bicmsi,ci/ubuntu,ci/macos,ci/windows}/`
- Script and figures: `crates/rdm-bench/study/regenerate_findings.py`, `crates/rdm-bench/study/figures/real/`
- Leaf reports: `leaves/run_mac`, `run_dlb2`, `run_bicmsi`, `run_ci`, `pilot`, `analysis_truth`, `analysis_load_sensitivity`, `cells_ceilings_wide`, `probe_amendment_rewrites`, `probe_notifications`
- Evolution log: `crates/rdm-bench/study/manifest.json`
