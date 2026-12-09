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

```
metric:    cells reading support against their line (SQ1, SQ2, SQ3), all hosts
value:     0 of 33 read; 32 evidence against, 1 inconclusive (the Mac's SQ3 cell has no kept run)
unit:      cells
prior:     N/A, first run
direction: new
```

The baseline reads as R01 expected: every cell that could be read lies wholly on the wrong side of its line, on all three OS, and nothing is read as a pass. Five lines:

1. **Single-node read, SQ1 (all OS):** evidence against on every host and history level; *b* is about 1 against the line 0.1 (rows `SQ1-*`). bic-msi is worse than linear at 1x history (rows `SQ1-bicmsi-snr-h1`).
2. **Warm read with no change, SQ2 (all OS):** evidence against on every host and history level (rows `SQ2-*-wrn-*`), the same slope as the single-node read: a read that touches one node costs what a read of the campaign costs.
3. **One-node replace, SQ2 (all OS):** evidence against everywhere (rows `SQ2-*-wrp-*`); the write pays the same walk.
4. **Reads per second with 30 readers, SQ3:** far under 300 on every cell measured: the best is dlb2's 30 reader processes without a writer, the Mac has no confirmatory cell (memory, K3) and bic-msi completed no read in its windows (rows `SQ3-*`, K5, K7).
5. **Where the time goes (P1 and P2, exploratory):** on the Mac, dlb2 and bic-msi the cache's revalidation stages, `load_file.stat` and `sync_kind`, hold most of every read path and of every write path; the write's own stages (clone, encode, intent, publish, fsync) are each under 10%, and only the batch of 10 adds one stage above it, `run.apply`.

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

*Limits:* the pattern is read on the confirmatory cells only (battery role on the lab hosts, CI role on the runners); the 3-run P4 cells and the Windows `RUNNER_TEMP` pass feed no pattern (evolution log, `probes_coverage_stated`, `ci_resize`). CI runs three sizes at 1x history and two at 10x, so a CI slope rests on 2 to 3 sizes (K12). K13 limits what "all hosts" can show for support.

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
| row | dataset | host | path | role | median reads/s | lower 95% bound (BCa) | line | outcome | clusters | G7 cover of the lower bound null/effect (nominal 0.95) |
|:--|:--|:--|:--|:--|:--|:--|:--|:--|:--|:--|
| SQ3-mac-procs_p30_w0 | real/mac:runs | mac (macOS) | conc_procs_p30_w0 | confirmatory (16 runs) | - | no kept run | 300 | inconclusive | 0 | 0.938/0.941 |
| SQ3-mac-procs_p30_w1 | real/mac:runs | mac (macOS) | conc_procs_p30_w1 | exploratory P4 (3 runs) | - | no kept run | 300 | inconclusive | 0 | 0.858/0.871 |
| SQ3-mac-threads_t30_w0 | real/mac:runs | mac (macOS) | conc_threads_t30_w0 | exploratory P4 (3 runs) | 0.69 | 0.64 | 300 | against | 3 | 0.858/0.871 |
| SQ3-mac-threads_t30_w1 | real/mac:runs | mac (macOS) | conc_threads_t30_w1 | exploratory P4 (3 runs) | 0.69 | 0.65 | 300 | against | 3 | 0.858/0.871 |
| SQ3-dlb2-procs_p30_w0 | real/dlb2:runs | dlb2 (Linux) | conc_procs_p30_w0 | confirmatory (16 runs) | 22.61 | 22.57 | 300 | against | 16 | 0.945/0.945 |
| SQ3-dlb2-procs_p30_w1 | real/dlb2:runs | dlb2 (Linux) | conc_procs_p30_w1 | exploratory P4 (3 runs) | 5.44 | 5.33 | 300 | against | 3 | 0.880/0.871 |
| SQ3-dlb2-threads_t30_w0 | real/dlb2:runs | dlb2 (Linux) | conc_threads_t30_w0 | exploratory P4 (3 runs) | 1.01 | 1.00 | 300 | against | 3 | 0.880/0.871 |
| SQ3-dlb2-threads_t30_w1 | real/dlb2:runs | dlb2 (Linux) | conc_threads_t30_w1 | exploratory P4 (3 runs) | 0.97 | 0.97 | 300 | against | 3 | 0.880/0.871 |
| SQ3-bicmsi-procs_p30_w0 | real/bicmsi:runs | bicmsi (Windows) | conc_procs_p30_w0 | confirmatory (16 runs) | 0.00 | 0.00 | 300 | against | 16 | 0.950/0.938 |
<!-- /table:sq3 -->

*Limits:* the Mac's confirmatory cell was not run: the harness's memory guard refuses 30 processes at 16k x 10x on a 36 GB machine (K3). bic-msi's one cell stands alone (P4 does not run there: campaign README, runtime table) and its 16 windows of 167 to 192 s each completed no read, so 0 reads/s is a rate below one read per window, not a measured rate of zero (K5, K7, evidence `throughput.csv`, `reads_completed`). The 3-run cells' lower bounds were measured at 0.86 to 0.88 coverage, not 0.95 (G7, `analysis_truth` Round 4).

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

**Exploratory (P1).** Exclusive share of each stage in the wall time of a path on the profile-on build, 3 runs per cell. Only stages of 10% or more are listed (R01: a stage under 10% at 16k is not a target); the unattributed share and the closure gap are shown for every row. Mac and dlb2 are read at 16k nodes x 10x history. bic-msi runs no probe at 16k (its single-node read at 16k aged takes about 43 s): its rows are at 1.6k x 10x, the largest size its grid names, so they are not comparable with the other two hosts' rows by share, only by which stage leads. The shares are of the profile-on build and carry its instrumentation cost (K1, K2, K11). They are not corrected for span cost (finding F5).

*Coverage:* three runs per cell give an interval whose measured coverage is 0.75, not 0.95 (the column; Eliott, `probes_coverage_stated`). G7 measured no bic-msi share group, so its column is empty.

### Mac

<!-- table:p1_mac -->
| row | dataset | path | nodes x history | clusters | stages at 10% or more [95% CI] | unattributed | closure gap | G7 cover null/effect (nominal 0.95) |
|:--|:--|:--|:--|:--|:--|:--|:--|:--|
| P1-mac-01 | real/mac:runs | cold_open | 16000x10 | 3 | load_file.read 86% [84%, 90%] | 0.0% | 0.00% | 0.751/0.750 |
| P1-mac-02 | real/mac:runs | diagnostics | 16000x10 | 3 | load_file.stat 57% [57%, 57%]; sync_kind 31% [31%, 31%] | 0.0% | 0.00% | 0.751/0.750 |
| P1-mac-03 | real/mac:runs | single_node_read | 16000x10 | 3 | load_file.stat 62% [62%, 63%]; sync_kind 34% [34%, 34%] | 0.0% | 0.00% | 0.751/0.750 |
| P1-mac-04 | real/mac:runs | tree_rev | 16000x10 | 3 | load_file.stat 63% [62%, 63%]; sync_kind 34% [34%, 34%] | 0.0% | 0.00% | 0.751/0.750 |
| P1-mac-05 | real/mac:runs | warm_read_after_change | 16000x10 | 3 | entries.build.reverse 35% [34%, 36%]; load_file.stat 32% [31%, 32%]; sync_kind 17% [17%, 18%] | 0.0% | 0.00% | 0.751/0.750 |
| P1-mac-06 | real/mac:runs | warm_read_nochange | 16000x10 | 3 | load_file.stat 63% [63%, 63%]; sync_kind 34% [34%, 34%] | 0.0% | 0.00% | 0.751/0.750 |
<!-- /table:p1_mac -->

### dlb2

<!-- table:p1_dlb2 -->
| row | dataset | path | nodes x history | clusters | stages at 10% or more [95% CI] | unattributed | closure gap | G7 cover null/effect (nominal 0.95) |
|:--|:--|:--|:--|:--|:--|:--|:--|:--|
| P1-dlb2-01 | real/dlb2:runs | cold_open | 16000x10 | 3 | load_file.decode 35% [35%, 35%]; entries.build.reverse 22% [22%, 22%]; load_file.read 12% [11%, 12%] | 0.0% | 0.00% | 0.748/0.749 |
| P1-dlb2-02 | real/dlb2:runs | diagnostics | 16000x10 | 3 | sync_kind 49% [48%, 49%]; load_file.stat 33% [33%, 33%]; store.diagnostics 12% [12%, 13%] | 0.0% | 0.00% | 0.748/0.749 |
| P1-dlb2-03 | real/dlb2:runs | single_node_read | 16000x10 | 3 | sync_kind 56% [55%, 56%]; load_file.stat 38% [38%, 38%] | 0.0% | 0.00% | 0.748/0.749 |
| P1-dlb2-04 | real/dlb2:runs | tree_rev | 16000x10 | 3 | sync_kind 55% [55%, 55%]; load_file.stat 37% [37%, 38%] | 0.0% | 0.00% | 0.748/0.749 |
| P1-dlb2-05 | real/dlb2:runs | warm_read_after_change | 16000x10 | 3 | entries.build.reverse 39% [38%, 39%]; sync_kind 17% [17%, 17%]; cached.read 14% [14%, 14%]; load_file.stat 12% [12%, 12%] | 0.0% | 0.00% | 0.748/0.749 |
| P1-dlb2-06 | real/dlb2:runs | warm_read_nochange | 16000x10 | 3 | sync_kind 56% [55%, 56%]; load_file.stat 38% [38%, 38%] | 0.0% | 0.00% | 0.748/0.749 |
<!-- /table:p1_dlb2 -->

### bic-msi

<!-- table:p1_bicmsi -->
| row | dataset | path | nodes x history | clusters | stages at 10% or more [95% CI] | unattributed | closure gap | G7 cover null/effect (nominal 0.95) |
|:--|:--|:--|:--|:--|:--|:--|:--|:--|
| P1-bicmsi-01 | real/bicmsi:runs | cold_open | 1600x10 | 3 | load_file.read 64% [63%, 64%]; load_file.stat 23% [22%, 25%] | 0.0% | 0.00% | - |
| P1-bicmsi-02 | real/bicmsi:runs | diagnostics | 1600x10 | 3 | load_file.stat 92% [91%, 93%] | 0.0% | 0.00% | - |
| P1-bicmsi-03 | real/bicmsi:runs | single_node_read | 1600x10 | 3 | load_file.stat 94% [94%, 94%] | 0.0% | 0.00% | - |
| P1-bicmsi-04 | real/bicmsi:runs | tree_rev | 1600x10 | 3 | load_file.stat 94% [94%, 94%] | 0.0% | 0.00% | - |
| P1-bicmsi-05 | real/bicmsi:runs | warm_read_after_change | 1600x10 | 3 | load_file.stat 82% [79%, 84%] | 0.0% | 0.00% | - |
| P1-bicmsi-06 | real/bicmsi:runs | warm_read_nochange | 1600x10 | 3 | load_file.stat 94% [94%, 94%] | 0.0% | 0.00% | - |
<!-- /table:p1_bicmsi -->

## P2 writes

**Exploratory (P2).** The same shares for each write kind, at the `Process` and `Fsync` tiers. Same limits as P1.

### Mac

<!-- table:p2_mac -->
| row | dataset | path | nodes x history | clusters | stages at 10% or more [95% CI] | unattributed | closure gap | G7 cover null/effect (nominal 0.95) |
|:--|:--|:--|:--|:--|:--|:--|:--|:--|
| P2-mac-01 | real/mac:runs | write_batch_10_fsync | 16000x10 | 3 | load_file.stat 38% [37%, 39%]; run.apply 36% [35%, 37%]; sync_kind 21% [21%, 21%] | 0.0% | 0.00% | 0.751/0.750 |
| P2-mac-02 | real/mac:runs | write_batch_10_process | 16000x10 | 3 | load_file.stat 38% [38%, 38%]; run.apply 37% [36%, 37%]; sync_kind 21% [20%, 21%] | 0.0% | 0.00% | 0.751/0.750 |
| P2-mac-03 | real/mac:runs | write_comment_fsync | 16000x10 | 3 | load_file.stat 60% [60%, 60%]; sync_kind 33% [33%, 33%] | 0.0% | 0.00% | 0.751/0.750 |
| P2-mac-04 | real/mac:runs | write_comment_process | 16000x10 | 3 | load_file.stat 60% [60%, 60%]; sync_kind 33% [32%, 33%] | 0.0% | 0.00% | 0.751/0.750 |
| P2-mac-05 | real/mac:runs | write_create_fsync | 16000x10 | 3 | load_file.stat 56% [56%, 57%]; sync_kind 31% [31%, 31%] | 0.0% | 0.00% | 0.751/0.750 |
| P2-mac-06 | real/mac:runs | write_create_process | 16000x10 | 3 | load_file.stat 57% [56%, 57%]; sync_kind 31% [31%, 31%] | 0.0% | 0.00% | 0.751/0.750 |
| P2-mac-07 | real/mac:runs | write_delete_subtree_10_fsync | 16000x10 | 3 | load_file.stat 56% [56%, 57%]; sync_kind 31% [31%, 31%] | 0.0% | 0.00% | 0.751/0.750 |
| P2-mac-08 | real/mac:runs | write_delete_subtree_10_process | 16000x10 | 3 | load_file.stat 56% [56%, 56%]; sync_kind 31% [30%, 31%] | 0.0% | 0.00% | 0.751/0.750 |
| P2-mac-09 | real/mac:runs | write_move_fsync | 16000x10 | 3 | load_file.stat 56% [56%, 57%]; sync_kind 31% [31%, 31%] | 0.0% | 0.00% | 0.751/0.750 |
| P2-mac-10 | real/mac:runs | write_move_process | 16000x10 | 3 | load_file.stat 57% [56%, 57%]; sync_kind 31% [30%, 31%] | 0.0% | 0.00% | 0.751/0.750 |
| P2-mac-11 | real/mac:runs | write_replace_fsync | 16000x10 | 3 | load_file.stat 62% [56%, 70%]; sync_kind 27% [22%, 31%] | 0.0% | 0.00% | 0.751/0.750 |
| P2-mac-12 | real/mac:runs | write_replace_process | 16000x10 | 3 | load_file.stat 57% [56%, 57%]; sync_kind 31% [31%, 31%] | 0.0% | 0.00% | 0.751/0.750 |
<!-- /table:p2_mac -->

### dlb2

<!-- table:p2_dlb2 -->
| row | dataset | path | nodes x history | clusters | stages at 10% or more [95% CI] | unattributed | closure gap | G7 cover null/effect (nominal 0.95) |
|:--|:--|:--|:--|:--|:--|:--|:--|:--|
| P2-dlb2-01 | real/dlb2:runs | write_batch_10_fsync | 16000x10 | 3 | run.apply 49% [49%, 49%]; sync_kind 25% [25%, 25%]; load_file.stat 16% [16%, 17%] | 0.0% | 0.01% | 0.749/0.750 |
| P2-dlb2-02 | real/dlb2:runs | write_batch_10_process | 16000x10 | 3 | run.apply 49% [49%, 50%]; sync_kind 25% [25%, 26%]; load_file.stat 16% [16%, 16%] | 0.0% | 0.01% | 0.749/0.750 |
| P2-dlb2-03 | real/dlb2:runs | write_comment_fsync | 16000x10 | 3 | sync_kind 51% [51%, 52%]; load_file.stat 33% [33%, 34%] | 0.0% | 0.00% | 0.749/0.750 |
| P2-dlb2-04 | real/dlb2:runs | write_comment_process | 16000x10 | 3 | sync_kind 51% [50%, 52%]; load_file.stat 33% [33%, 34%] | 0.0% | 0.00% | 0.749/0.750 |
| P2-dlb2-05 | real/dlb2:runs | write_create_fsync | 16000x10 | 3 | sync_kind 45% [45%, 45%]; load_file.stat 30% [29%, 30%] | 0.0% | 0.00% | 0.749/0.750 |
| P2-dlb2-06 | real/dlb2:runs | write_create_process | 16000x10 | 3 | sync_kind 45% [45%, 46%]; load_file.stat 30% [29%, 30%] | 0.0% | 0.00% | 0.749/0.750 |
| P2-dlb2-07 | real/dlb2:runs | write_delete_subtree_10_fsync | 16000x10 | 3 | sync_kind 45% [45%, 45%]; load_file.stat 29% [29%, 29%] | 0.0% | 0.00% | 0.749/0.750 |
| P2-dlb2-08 | real/dlb2:runs | write_delete_subtree_10_process | 16000x10 | 3 | sync_kind 45% [45%, 45%]; load_file.stat 29% [29%, 29%] | 0.0% | 0.00% | 0.749/0.750 |
| P2-dlb2-09 | real/dlb2:runs | write_move_fsync | 16000x10 | 3 | sync_kind 45% [45%, 46%]; load_file.stat 30% [29%, 30%] | 0.0% | 0.00% | 0.749/0.750 |
| P2-dlb2-10 | real/dlb2:runs | write_move_process | 16000x10 | 3 | sync_kind 45% [45%, 46%]; load_file.stat 30% [29%, 30%] | 0.0% | 0.00% | 0.749/0.750 |
| P2-dlb2-11 | real/dlb2:runs | write_replace_fsync | 16000x10 | 3 | sync_kind 46% [45%, 46%]; load_file.stat 29% [29%, 29%] | 0.0% | 0.02% | 0.749/0.750 |
| P2-dlb2-12 | real/dlb2:runs | write_replace_process | 16000x10 | 3 | sync_kind 45% [45%, 46%]; load_file.stat 29% [29%, 30%] | 0.0% | 0.02% | 0.749/0.750 |
<!-- /table:p2_dlb2 -->

### bic-msi

<!-- table:p2_bicmsi -->
| row | dataset | path | nodes x history | clusters | stages at 10% or more [95% CI] | unattributed | closure gap | G7 cover null/effect (nominal 0.95) |
|:--|:--|:--|:--|:--|:--|:--|:--|:--|
| P2-bicmsi-01 | real/bicmsi:runs | write_batch_10_fsync | 1600x10 | 3 | load_file.stat 83% [82%, 84%] | 0.0% | 0.00% | - |
| P2-bicmsi-02 | real/bicmsi:runs | write_batch_10_process | 1600x10 | 3 | load_file.stat 86% [85%, 86%] | 0.0% | 0.00% | - |
| P2-bicmsi-03 | real/bicmsi:runs | write_comment_fsync | 1600x10 | 3 | load_file.stat 93% [92%, 93%] | 0.0% | 0.00% | - |
| P2-bicmsi-04 | real/bicmsi:runs | write_comment_process | 1600x10 | 3 | load_file.stat 93% [93%, 93%] | 0.0% | 0.00% | - |
| P2-bicmsi-05 | real/bicmsi:runs | write_create_fsync | 1600x10 | 3 | load_file.stat 91% [91%, 92%] | 0.0% | 0.00% | - |
| P2-bicmsi-06 | real/bicmsi:runs | write_create_process | 1600x10 | 3 | load_file.stat 92% [91%, 92%] | 0.0% | 0.00% | - |
| P2-bicmsi-07 | real/bicmsi:runs | write_delete_subtree_10_fsync | 1600x10 | 3 | load_file.stat 91% [91%, 91%] | 0.0% | 0.00% | - |
| P2-bicmsi-08 | real/bicmsi:runs | write_delete_subtree_10_process | 1600x10 | 3 | load_file.stat 91% [91%, 92%] | 0.0% | 0.00% | - |
| P2-bicmsi-09 | real/bicmsi:runs | write_move_fsync | 1600x10 | 3 | load_file.stat 91% [91%, 91%] | 0.0% | 0.00% | - |
| P2-bicmsi-10 | real/bicmsi:runs | write_move_process | 1600x10 | 3 | load_file.stat 91% [91%, 92%] | 0.0% | 0.00% | - |
| P2-bicmsi-11 | real/bicmsi:runs | write_replace_fsync | 1600x10 | 3 | load_file.stat 91% [91%, 91%] | 0.0% | 0.00% | - |
| P2-bicmsi-12 | real/bicmsi:runs | write_replace_process | 1600x10 | 3 | load_file.stat 92% [91%, 93%] | 0.0% | 0.00% | - |
<!-- /table:p2_bicmsi -->

## P3 ceilings

**Exploratory (P3).** The most each option could gain. A and B are read beside today's cost where the ceiling is a whole-path cost (listing, stat and revalidation ceilings, against the profile-off `warm_read_nochange` of the same size and history, 16 runs); the decode, digest and `rev` ceilings, and the allocator variant, are fixed-size microbenchmarks that do not grow with the campaign, so no ratio against a path is made for them. R01's line is 2x or more. The ceilings run on the profile-on build with 3 runs; the 95% interval of 3 runs has measured coverage far under 0.95 (K11), so a ratio near 2x is not a finding.

### Mac

<!-- table:p3_mac -->
| row | dataset | ceiling | nodes x history | ceiling ms | 95% CI (3 runs) | today's path | today ms | today / ceiling | 2x or more |
|:--|:--|:--|:--|:--|:--|:--|:--|:--|:--|
| P3-mac-01 | real/mac:runs | decode_typed | 1600x10 | 3.773 | [3.746, 3.920] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-mac-02 | real/mac:runs | decode_value | 1600x10 | 17.127 | [16.847, 17.346] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-mac-03 | real/mac:runs | decode_value_mimalloc | 1600x10 | 10.518 | [10.511, 10.548] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-mac-04 | real/mac:runs | digest | 1600x10 | 0.332 | [0.317, 0.346] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-mac-05 | real/mac:runs | list_bulk_attr | 1600x10 | 14.527 | [14.354, 16.852] | warm_read_nochange, profile-off | 70.04 | 4.8x | yes |
| P3-mac-06 | real/mac:runs | list_only | 1600x10 | 8.785 | [8.629, 9.671] | warm_read_nochange, profile-off | 70.04 | 8.0x | yes |
| P3-mac-07 | real/mac:runs | list_stat_nodes | 1600x10 | 2.968 | [2.930, 3.066] | warm_read_nochange, profile-off | 70.04 | 23.6x | yes |
| P3-mac-08 | real/mac:runs | list_with_meta | 1600x10 | 47.660 | [45.948, 50.571] | warm_read_nochange, profile-off | 70.04 | 1.5x | no |
| P3-mac-09 | real/mac:runs | read_no_revalidate | 1600x10 | 0.000 | [0.000, 0.000] | warm_read_nochange, profile-off | 70.04 | unbounded: ceiling under 1 us | yes |
| P3-mac-10 | real/mac:runs | rev_one_encode | 1600x10 | 6.591 | [6.584, 7.032] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-mac-11 | real/mac:runs | rev_two_encodes | 1600x10 | 8.018 | [7.978, 8.099] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-mac-12 | real/mac:runs | decode_typed | 16000x10 | 3.798 | [3.786, 3.798] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-mac-13 | real/mac:runs | decode_value | 16000x10 | 16.990 | [16.829, 17.729] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-mac-14 | real/mac:runs | decode_value_mimalloc | 16000x10 | 10.616 | [10.537, 10.645] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-mac-15 | real/mac:runs | digest | 16000x10 | 0.334 | [0.333, 0.335] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-mac-16 | real/mac:runs | list_bulk_attr | 16000x10 | 207.724 | [204.944, 209.927] | warm_read_nochange, profile-off | 838.19 | 4.0x | yes |
| P3-mac-17 | real/mac:runs | list_only | 16000x10 | 101.776 | [100.416, 101.828] | warm_read_nochange, profile-off | 838.19 | 8.2x | yes |
| P3-mac-18 | real/mac:runs | list_stat_nodes | 16000x10 | 47.129 | [45.951, 47.580] | warm_read_nochange, profile-off | 838.19 | 17.8x | yes |
| P3-mac-19 | real/mac:runs | list_with_meta | 16000x10 | 572.400 | [555.237, 718.768] | warm_read_nochange, profile-off | 838.19 | 1.5x | no |
| P3-mac-20 | real/mac:runs | read_no_revalidate | 16000x10 | 0.000 | [0.000, 0.000] | warm_read_nochange, profile-off | 838.19 | unbounded: ceiling under 1 us | yes |
| P3-mac-21 | real/mac:runs | rev_one_encode | 16000x10 | 6.647 | [6.621, 6.946] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-mac-22 | real/mac:runs | rev_two_encodes | 16000x10 | 8.084 | [8.016, 8.126] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
<!-- /table:p3_mac -->

### dlb2

<!-- table:p3_dlb2 -->
| row | dataset | ceiling | nodes x history | ceiling ms | 95% CI (3 runs) | today's path | today ms | today / ceiling | 2x or more |
|:--|:--|:--|:--|:--|:--|:--|:--|:--|:--|
| P3-dlb2-01 | real/dlb2:runs | decode_typed | 1600x10 | 5.932 | [5.902, 6.010] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-dlb2-02 | real/dlb2:runs | decode_value | 1600x10 | 19.676 | [19.634, 19.864] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-dlb2-03 | real/dlb2:runs | decode_value_mimalloc | 1600x10 | 16.051 | [15.999, 16.058] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-dlb2-04 | real/dlb2:runs | digest | 1600x10 | 0.255 | [0.255, 0.255] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-dlb2-05 | real/dlb2:runs | list_only | 1600x10 | 6.459 | [6.458, 6.700] | warm_read_nochange, profile-off | 43.07 | 6.7x | yes |
| P3-dlb2-06 | real/dlb2:runs | list_stat_nodes | 1600x10 | 1.541 | [1.536, 1.542] | warm_read_nochange, profile-off | 43.07 | 28.0x | yes |
| P3-dlb2-07 | real/dlb2:runs | list_statx_loop | 1600x10 | 16.728 | [16.631, 16.738] | warm_read_nochange, profile-off | 43.07 | 2.6x | yes |
| P3-dlb2-08 | real/dlb2:runs | list_statx_uring | 1600x10 | 26.248 | [26.138, 26.493] | warm_read_nochange, profile-off | 43.07 | 1.6x | no |
| P3-dlb2-09 | real/dlb2:runs | list_with_meta | 1600x10 | 18.152 | [18.114, 18.525] | warm_read_nochange, profile-off | 43.07 | 2.4x | yes |
| P3-dlb2-10 | real/dlb2:runs | read_no_revalidate | 1600x10 | 0.000 | [0.000, 0.000] | warm_read_nochange, profile-off | 43.07 | unbounded: ceiling under 1 us | yes |
| P3-dlb2-11 | real/dlb2:runs | rev_one_encode | 1600x10 | 12.291 | [12.252, 12.495] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-dlb2-12 | real/dlb2:runs | rev_two_encodes | 1600x10 | 14.284 | [14.259, 14.566] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-dlb2-13 | real/dlb2:runs | decode_typed | 16000x10 | 6.171 | [6.088, 6.178] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-dlb2-14 | real/dlb2:runs | decode_value | 16000x10 | 20.191 | [19.945, 20.354] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-dlb2-15 | real/dlb2:runs | decode_value_mimalloc | 16000x10 | 16.088 | [16.000, 16.117] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-dlb2-16 | real/dlb2:runs | digest | 16000x10 | 0.256 | [0.255, 0.257] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-dlb2-17 | real/dlb2:runs | list_only | 16000x10 | 83.444 | [83.246, 84.078] | warm_read_nochange, profile-off | 617.61 | 7.4x | yes |
| P3-dlb2-18 | real/dlb2:runs | list_stat_nodes | 16000x10 | 18.589 | [18.472, 18.671] | warm_read_nochange, profile-off | 617.61 | 33.2x | yes |
| P3-dlb2-19 | real/dlb2:runs | list_statx_loop | 16000x10 | 224.899 | [224.241, 241.081] | warm_read_nochange, profile-off | 617.61 | 2.7x | yes |
| P3-dlb2-20 | real/dlb2:runs | list_statx_uring | 16000x10 | 254.145 | [251.419, 270.764] | warm_read_nochange, profile-off | 617.61 | 2.4x | yes |
| P3-dlb2-21 | real/dlb2:runs | list_with_meta | 16000x10 | 230.731 | [230.638, 230.868] | warm_read_nochange, profile-off | 617.61 | 2.7x | yes |
| P3-dlb2-22 | real/dlb2:runs | read_no_revalidate | 16000x10 | 0.000 | [0.000, 0.000] | warm_read_nochange, profile-off | 617.61 | unbounded: ceiling under 1 us | yes |
| P3-dlb2-23 | real/dlb2:runs | rev_one_encode | 16000x10 | 12.364 | [12.320, 12.455] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-dlb2-24 | real/dlb2:runs | rev_two_encodes | 16000x10 | 14.166 | [13.944, 14.177] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
<!-- /table:p3_dlb2 -->

### bic-msi

<!-- table:p3_bicmsi -->
| row | dataset | ceiling | nodes x history | ceiling ms | 95% CI (3 runs) | today's path | today ms | today / ceiling | 2x or more |
|:--|:--|:--|:--|:--|:--|:--|:--|:--|:--|
| P3-bicmsi-01 | real/bicmsi:runs | decode_typed | 1600x10 | 25.622 | [7.182, 36.977] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-bicmsi-02 | real/bicmsi:runs | decode_value | 1600x10 | 126.886 | [122.236, 152.605] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-bicmsi-03 | real/bicmsi:runs | decode_value_mimalloc | 1600x10 | 12.769 | [12.669, 13.488] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-bicmsi-04 | real/bicmsi:runs | digest | 1600x10 | 0.951 | [0.231, 1.174] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-bicmsi-05 | real/bicmsi:runs | list_only | 1600x10 | 9.016 | [8.525, 55.926] | warm_read_nochange, profile-off | 4150.94 | 460.4x | yes |
| P3-bicmsi-06 | real/bicmsi:runs | list_stat_nodes | 1600x10 | 276.589 | [33.971, 287.800] | warm_read_nochange, profile-off | 4150.94 | 15.0x | yes |
| P3-bicmsi-07 | real/bicmsi:runs | list_with_meta | 1600x10 | 45.854 | [44.967, 45.944] | warm_read_nochange, profile-off | 4150.94 | 90.5x | yes |
| P3-bicmsi-08 | real/bicmsi:runs | read_no_revalidate | 1600x10 | 0.000 | [0.000, 0.000] | warm_read_nochange, profile-off | 4150.94 | unbounded: ceiling under 1 us | yes |
| P3-bicmsi-09 | real/bicmsi:runs | rev_one_encode | 1600x10 | 45.713 | [37.958, 46.792] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-bicmsi-10 | real/bicmsi:runs | rev_two_encodes | 1600x10 | 50.618 | [9.308, 60.157] | fixed-size microbenchmark, not a whole-path cost | - | - | - |
| P3-bicmsi-11 | real/bicmsi:runs | stat_by_name | 1600x10 | 4109.810 | [3857.299, 4176.880] | warm_read_nochange, profile-off | 4150.94 | 1.0x | no |
<!-- /table:p3_bicmsi -->

*Limits:* the io_uring and mimalloc rows are separate binaries run after the main matrix (K4). On every host, `read_no_revalidate` (option B's ceiling) reads under 1 us: it is below what a run can time (the pilot's timer steps by 100 ns at worst), so its ratio is a floor, not a number (finding F6). bic-msi's rows are at 1.6k only (K8).

## P4 concurrency

**Exploratory (P4).** Reads/s against T threads on one handle and P processes with their own handles, with and without a concurrent writer, at 16k nodes and 10x history, 3 runs per cell except the `battery` row. The `SQ3` table above reads the 30-reader cells against the 300 line; this table is the curve.

### Mac

<!-- table:p4_mac -->
| row | dataset | readers | concurrent writer | role | runs | median reads/s | 95% one-sided bounds (BCa) | G7 cover of the lower bound null/effect (nominal 0.95) |
|:--|:--|:--|:--|:--|:--|:--|:--|:--|
| P4-mac-01 | real/mac:runs | P = 1 | no | P4 | 3 | 1.20 | [0.93, 1.21] | 0.858/0.871 |
| P4-mac-02 | real/mac:runs | P = 4 | no | P4 | 3 | 2.21 | [1.95, 2.30] | 0.858/0.871 |
| P4-mac-03 | real/mac:runs | P = 16 | no | P4 | 3 | 1.55 | [1.46, 1.89] | 0.858/0.871 |
| P4-mac-04 | real/mac:runs | P = 30 | no | battery | - | - | - | not measured: memory |
| P4-mac-05 | real/mac:runs | P = 1 | yes | P4 | 3 | 0.49 | [0.44, 0.49] | 0.858/0.871 |
| P4-mac-06 | real/mac:runs | P = 4 | yes | P4 | 3 | 1.57 | [1.39, 1.58] | 0.858/0.871 |
| P4-mac-07 | real/mac:runs | P = 16 | yes | P4 | 3 | 1.21 | [1.04, 1.25] | 0.858/0.871 |
| P4-mac-08 | real/mac:runs | P = 30 | yes | P4 | - | - | - | not measured: memory |
| P4-mac-09 | real/mac:runs | T = 1 | no | P4 | 3 | 1.18 | [1.12, 1.26] | 0.858/0.871 |
| P4-mac-10 | real/mac:runs | T = 4 | no | P4 | 3 | 1.12 | [1.08, 1.15] | 0.858/0.871 |
| P4-mac-11 | real/mac:runs | T = 16 | no | P4 | 3 | 0.84 | [0.70, 0.88] | 0.858/0.871 |
| P4-mac-12 | real/mac:runs | T = 30 | no | P4 | 3 | 0.69 | [0.64, 0.74] | 0.858/0.871 |
| P4-mac-13 | real/mac:runs | T = 1 | yes | P4 | 3 | 1.26 | [1.06, 1.27] | 0.858/0.871 |
| P4-mac-14 | real/mac:runs | T = 4 | yes | P4 | 3 | 1.00 | [0.97, 1.13] | 0.858/0.871 |
| P4-mac-15 | real/mac:runs | T = 16 | yes | P4 | 3 | 0.85 | [0.79, 0.85] | 0.858/0.871 |
| P4-mac-16 | real/mac:runs | T = 30 | yes | P4 | 3 | 0.69 | [0.65, 0.70] | 0.858/0.871 |
<!-- /table:p4_mac -->

### dlb2

<!-- table:p4_dlb2 -->
| row | dataset | readers | concurrent writer | role | runs | median reads/s | 95% one-sided bounds (BCa) | G7 cover of the lower bound null/effect (nominal 0.95) |
|:--|:--|:--|:--|:--|:--|:--|:--|:--|
| P4-dlb2-01 | real/dlb2:runs | P = 1 | no | P4 | 3 | 1.59 | [1.58, 1.60] | 0.880/0.871 |
| P4-dlb2-02 | real/dlb2:runs | P = 4 | no | P4 | 3 | 5.45 | [5.44, 5.59] | 0.880/0.871 |
| P4-dlb2-03 | real/dlb2:runs | P = 16 | no | P4 | 3 | 17.80 | [17.60, 17.89] | 0.880/0.871 |
| P4-dlb2-04 | real/dlb2:runs | P = 30 | no | battery | 16 | 22.61 | [22.57, 22.64] | 0.945/0.945 |
| P4-dlb2-05 | real/dlb2:runs | P = 1 | yes | P4 | 3 | 0.46 | [0.45, 0.46] | 0.880/0.871 |
| P4-dlb2-06 | real/dlb2:runs | P = 4 | yes | P4 | 3 | 1.59 | [1.58, 1.61] | 0.880/0.871 |
| P4-dlb2-07 | real/dlb2:runs | P = 16 | yes | P4 | 3 | 4.65 | [4.60, 4.79] | 0.880/0.871 |
| P4-dlb2-08 | real/dlb2:runs | P = 30 | yes | P4 | 3 | 5.44 | [5.33, 5.51] | 0.880/0.871 |
| P4-dlb2-09 | real/dlb2:runs | T = 1 | no | P4 | 3 | 1.61 | [1.57, 1.61] | 0.880/0.871 |
| P4-dlb2-10 | real/dlb2:runs | T = 4 | no | P4 | 3 | 1.51 | [1.51, 1.51] | 0.880/0.871 |
| P4-dlb2-11 | real/dlb2:runs | T = 16 | no | P4 | 3 | 1.20 | [1.20, 1.23] | 0.880/0.871 |
| P4-dlb2-12 | real/dlb2:runs | T = 30 | no | P4 | 3 | 1.01 | [1.00, 1.01] | 0.880/0.871 |
| P4-dlb2-13 | real/dlb2:runs | T = 1 | yes | P4 | 3 | 1.60 | [1.58, 1.61] | 0.880/0.871 |
| P4-dlb2-14 | real/dlb2:runs | T = 4 | yes | P4 | 3 | 1.49 | [1.48, 1.51] | 0.880/0.871 |
| P4-dlb2-15 | real/dlb2:runs | T = 16 | yes | P4 | 3 | 1.20 | [1.18, 1.20] | 0.880/0.871 |
| P4-dlb2-16 | real/dlb2:runs | T = 30 | yes | P4 | 3 | 0.97 | [0.97, 0.99] | 0.880/0.871 |
<!-- /table:p4_dlb2 -->

### bic-msi

<!-- table:p4_bicmsi -->
| row | dataset | readers | concurrent writer | role | runs | median reads/s | 95% one-sided bounds (BCa) | G7 cover of the lower bound null/effect (nominal 0.95) |
|:--|:--|:--|:--|:--|:--|:--|:--|:--|
| P4-bicmsi-01 | real/bicmsi:runs | P = 30 | no | battery | 16 | 0.00 | [0.00, 0.00] | 0.950/0.938 |
<!-- /table:p4_bicmsi -->

*Limits:* 12 runs of `conc_threads_t{1,4,16,30}_w1` on the Mac and 12 on dlb2 recorded that the writer wrote nothing, so their w1 shape was not exercised (run reports, finding 2 and 3); they are in the tables. The Mac's own load rises to 10 to 28 under 30-process cells and neighbouring cells inherit it (K6). The Mac's `P = 30` rows are not measured (K3).

## P5 to P7

**Exploratory (P5, P6, P7).** Quoted from their leaf reports, not regenerated; each states its source.

- **P5, does a real actor rewrite an existing amendment or comment file under the same name?** Source: `leaves/probe_amendment_rewrites/01-report.md`, "Answer". With git's configuration ignored, merge, rebase, cherry-pick, checkout, stash and conflict resolution leave records whose bytes are the same on both sides byte-identical. Git does rewrite an existing record's bytes under its name when a line-ending or filter setting converts it, when a committed or hand edit is carried, reverted or discarded, or when a same-name collision is resolved by taking one side. Line-ending and whitespace changes leave the decoded value unchanged; a filter or edit that changes values does not. So I10 narrowing to a name check (option A) holds for line-ending changes and does not hold for value-changing edits; that choice belongs to the architecture report. Measured on the Mac only.
- **P6, do change notifications report every change?** Source: `leaves/probe_notifications/01-report.md`, "Answer". macOS (FSEvents): yes for the cases tried, all 18 repeats complete including the 16 000-file burst. Linux (inotify): only with a fallback, and the loss is silent: files `git checkout` writes into a directory it has just created are sometimes never reported (worst repeat 31 of 250 at 1 000 and 158 of 4 000 at 16 000). Windows (ReadDirectoryChangesW): yes in every measurement, but not provably: the `notify` 8.2.2 source has no path by which an overflow could reach the consumer and the probe never provoked one. Measured at `git checkout` speed, three repeats per case.
- **P7, spread, timer and generation.** Source: `leaves/pilot/01-report.md`, "Spread, timer, generation: conclusions" and the evolution log (`pilot_spread`, `proposed_n`, `n_agreed`). Spread: bic-msi is the noisiest host at 1.6k (sd(ln) 0.057) but not at 16k, where the three hosts are within 0.0053 to 0.0347 upper limit; n = 16 per battery cell, agreed by Eliott on 2026-12-08. Timer: the step is 100 ns at worst (bic-msi), so a read under 1 us cannot be timed per iteration there. Generation: 16k x 10x is 4.8 min of wall on a 12-core Mac and 17.6 min of CPU; shipping it is 38 MB.

## Controls and attrition

The three controls, on the real data, per lab host (R01: positive within 5%, negative 3% or less, closure 5% or less). The ratio in `C2` is the ratio of the two arms' medians of the per-run medians; no interval of the ratio is made (the battery has no such estimator), the arms' own 95% intervals are shown. The pilot's tagged-harness values are in the pilot report.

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

Cells of the battery whose slowest run is 3 times their fastest. These are the cells whose median sits on one of two groups of runs.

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

| Signal | Baseline / expected | Observed [source] | Interpretation |
|:--|:--|:--|:--|
| SQ1 and SQ2 slope | *b* about 1 today (R01); line 0.1 | every cell against; *b* 0.96 to 1.58 [tables SQ1/SQ2] | Cost follows the campaign, not the touch, on all three OS and both history levels |
| SQ3 reads/s | about 66 reads/s at 1.6k (R01) | at 16k x 10x: dlb2 best, Mac and bic-msi far lower [table SQ3] | The 300 line is out of reach by orders of magnitude on every cell measured |
| P2 write stages | S1 clone, `tree_rev`, double encode may matter (R01) | `load_file.stat` and `sync_kind` lead every write path; no clone, encode, intent, publish or fsync stage reaches 10%; the batch adds `run.apply` [tables P2] | A write's cost is the revalidation it does first; the options aimed at the write's own stages gain little on this evidence |
| P4 threads against processes | T and P both scale if I/O is the limit | reads/s falls as T grows on one handle on both hosts; processes rise on dlb2 only [tables P4] | One handle is a limit (S2/S13); on the Mac more processes do not help either |
| P3 option A and B ceilings | 2x or more is worth a cost | the list-only and list-plus-node-stat ceilings are 6.7x to 33x under today's read on the Mac and dlb2 [tables P3] | The whole-campaign walk is the cost; limited by 3 runs and K11 |
| bic-msi runs | one mode per cell | fast and slow runs in the same cell [table Spread] | b on bic-msi at 10x is not a stable number |

## Contradictions and surprises

- **bic-msi reads worse than linear at 1x history** (*b* 1.4 to 1.6 for the three paths) and its 10x slopes are unstable because of a split between fast and slow runs; R01 expected *b* about 1. Table Spread.
- **The Mac's profile-on overhead is red on the real data** (above the 3% limit), where the pilot's tagged run read +1.65% and passed. Table `C2-mac`. The arms' intervals overlap.
- **`read_no_revalidate` reads under 1 us everywhere**: the cell may measure nothing the read pays for; option B's ceiling is unbounded as the table stands (finding F6).
- **bic-msi completed no read in sixteen windows of 167 to 192 s** of 30 reader processes at 16k x 10x, so SQ3 there is a bound of one read per window, not a rate.
- **Linux io_uring batching is slower than the plain `statx` loop** (rows `P3-dlb2-08` and `P3-dlb2-20` against `-07` and `-19`).

## Findings about the instruments (reported, not patched)

- **F1. The Mac's overhead control is red on real data.** `C2-mac`. The pilot's value for the Mac passed (+1.65% [0.26, 2.86], 16 + 16 runs). The `on` and `off` matrices ran one after the other on a loaded machine (run report: median load 3.55 on, 4.10 off), so the difference may be the host, not the profiler. A decision, not a defect.
- **F2. The brief's dlb2 control caveat does not match its source.** The pilot report and the dlb2 run report give dlb2's *positive* control as passing (+0.45%, +50.23 us from 50 us, pilot tag) and its *negative* control, the profile overhead, as red at +5.19% [4.60, 5.77] against 3%, accepted by Eliott on 2026-12-08. The real data say the same: `C1-dlb2` passes, `C2-dlb2` is red. K1 states it that way.
- **F3. The battery reads absent cells as inconclusive.** It makes slope rows for the Windows `RUNNER_TEMP` location over sizes that pass never ran ("no kept run at nodes ..."), 4 rows with no estimate (`windows`, `runner_temp`, SQ1 and SQ2). They are left out of the tables and of the pattern. A battery owner's decision: a location with fewer than two sizes should have no slope row.
- **F4. `figures.render_all` cannot take the six datasets.** Run ids repeat across the lab hosts (`on-00001-00` on the Mac and on dlb2), so `from_columns` refuses them together. `regenerate_findings.py` stacks the loaded datasets (`pool`) and calls the four plot functions directly; the figures show every host at once.
- **F5. The span correction promised in the evolution log is not applied by the analysis.** The 2026-12-05 entry says span overhead is subtracted from P1 shares and P3 ceilings. The battery's shares are not corrected. The only quantity on record is about 5% of the wall time at two spans per file on the Mac (that entry). P1 shares are therefore uncorrected, and P3 reads today's cost on the profile-off build to avoid it.
- **F6. `ceiling_read_no_revalidate` is under the timer floor.** Table P3, every host. If the cell is meant to bound option B it needs a cost the timer can see (for example the decoded read it replaces).
- **F7. A zero-throughput cell vanished from the reads/s figure.** bic-msi's 0 reads/s did not show on a log axis. The y axis is now symlog below 0.1 (`figures.py`, this leaf's globs).

## Caveats

Each is a limit on what a result means, with its source. Numbers are quoted, not re-estimated.

| id | Caveat | Source |
|:--|:--|:--|
| K1 | **dlb2's negative control is red and accepted.** Profile on against off, `control_overhead` 1600x10: +5.19% [4.60, 5.77] against the 3% limit (tagged harness, 16 + 16 runs). Eliott accepted it on 2026-12-08: dlb2's stage shares include about 5% instrumentation cost; the profile-off battery does not carry it. Its positive control passed (+0.45%). The real-data values are `C1-dlb2` and `C2-dlb2`. | `leaves/pilot/01-report.md`, "Controls on the tagged harness" and its decisions; `leaves/run_dlb2/01-report.md` |
| K2 | **bic-msi's stat stage carries an offset.** The planted 50 us per `stat` was recovered at +64.3 us (+28.6%), inside the host's stat noise (163 to 221 us run to run). Eliott chose a 1 ms plant: +5.16% [3.96, 6.06] against the 5% limit, every planted run above every base run, a constant overshoot of about 50 us per stat. Accepted 2026-12-09 as a recorded caveat. Real-data `C1-bicmsi` is the 50 us plant with 3 runs. | `leaves/pilot/01-report.md`, "bic-msi positive control at 1 ms" |
| K3 | **The Mac cannot run 30 processes at 16k x 10x.** The harness's memory guard refuses `conc_procs_p30_w0` (16 rows, about 29 787 MB) and `_w1` (3 rows, about 33 620 MB) of 38 654 MB: over 70% of the machine. The Mac has no confirmatory SQ3 cell. | `leaves/run_mac/01-report.md`, "Attrition" and finding 1 |
| K4 | **The io_uring and mimalloc rows are variants, not the baseline.** `ceiling_list_statx_uring` batches 128 `statx` calls per submission through io_uring; `ceiling_decode_value_mimalloc` runs `decode_value` under the mimalloc allocator. Each needs its own binary (`--features profile,uring` and `profile,mimalloc`), built from the tag and run after the main matrix, 3 runs, no harness change. On dlb2: uring costs 1 262 ns per file against 804 for the plain `statx` loop at 1.6k and is 1.13 times the loop at 16k; mimalloc decodes 18% faster (16.05 against 19.68 ms per 1 000 records). On the Mac mimalloc is about 38% less; on bic-msi about 10 times faster (12.8 against 126.9 ms), at 1.6k only. They are ceilings, not engine changes. | `leaves/run_dlb2/01-report.md`, "Follow-up"; `leaves/run_mac/01-report.md` finding 3; `leaves/run_bicmsi/01-report.md`, "Follow-up"; `leaves/cells_ceilings_wide/01-report.md` |
| K5 | **bic-msi's matrix ran 1.29 times over its projection** (off matrix 15 h 10 against 11 h 46; 15 h 53 against 12 h 22 in all, 1.28) after the 13 h budget was accepted at launch. Every family was over. The source states no effect on the data. | `leaves/run_bicmsi/01-report.md`, finding 1 |
| K6 | **Load is a covariate and cell order was randomized; nothing waited for an idle host (A2).** A run with a starved start is read, with a trimmed and a regression estimate beside it, and a verdict that differs is flagged and never dropped. The method's limit: trimming the busiest decile alone widens an interval, so on a clean null 0.56% of verdicts flag at twice the planted spread. On the Mac, 30-process cells push `load_avg_1m` to 10 to 28 and the cells that follow inherit it. The result on the real data is the `load` table. | evolution log (`load_gate_removed`); `leaves/analysis_load_sensitivity/01-report.md`, findings 1; `leaves/run_mac/01-report.md`, finding 5 |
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
- `figures/real/reads_per_s.png`: reads/s against T and P with the 300 line. bic-msi's 0 reads/s is drawn on the symlog axis at 0.
- `figures/real/stage_shares_16k.png`: stacked exclusive stage shares (P1, P2, exploratory). bic-msi's shares are at 1.6k and appear in the tables only.
- `figures/real/option_ceilings.png`: P3 ceilings beside today's cost (exploratory).

## Steering questions

- [now] The profile-on build is red on the control twice (dlb2 +5%, the Mac +6% on real data) and the span correction the evolution log promised is not applied (F1, F5). Read P1 shares and P3 ceilings uncorrected, with the 5% stated, or have a correction built before the architecture report cites them?
- [now] SQ3 has no usable confirmatory cell on two of three hosts (the Mac's is refused by memory, bic-msi's completed no read in 170 s). Should the architecture report read SQ3 from dlb2 alone, or should the Mac and bic-msi get a cell that fits (fewer processes; a window longer than one read)?
- [next run] bic-msi's per-run medians split into fast and slow groups at 160x10 and 1600x1, which makes its 10x slopes unstable. Is that CrowdStrike's scan cache (the redesign rerun should record it), and should the rerun's n at 16k aged on bic-msi stay open?
- [next run] CI reaches "support" for all hosts in about a quarter of simulations at the pilot's spread (K13). For the redesign's rerun: more replicates per OS, or read the CI cells as per-OS ratios outside the pattern?
- [later] `ceiling_read_no_revalidate` is under the timer floor everywhere (F6). Redefine it before option B is weighed on it, and decide whether a Defender-on measurement is worth a host (K9).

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
