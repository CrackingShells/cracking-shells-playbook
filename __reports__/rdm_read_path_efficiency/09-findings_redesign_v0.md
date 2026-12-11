# rdm read path: the redesign's findings (v0)

---
type: findings
topic: rdm_read_path_efficiency
date: 2026-12-11
version: v0
prior-version: none
key-metric: cells reading support against their line, settings A, B and E: 23 of 85 (prior: N/A, delta: N/A)
decision-required: confirm
---

Every table below is generated: `uv run crates/rdm-bench/study/regenerate_findings.py` prints it from the datasets in `crates/rdm-bench/study/data/real_redesign/` and `crates/rdm-bench/study/data/real/`, and `--check` finds this file's tables equal to a fresh run. Each row carries its dataset id (`real_redesign/<host>:runs` for the redesign, `real/<host>:runs` for the baseline) and a stable row id; a dataset that has not arrived is a row marked missing. Estimates are the battery's and the gain lens's (`rdm_analysis.battery`, `rdm_analysis.gain_table`), B = 10 000, seed 20261209. Settings: `full` is today's path in the new build (a drift control), `check_nodes` is option A, `notify` is B over A, `snapshot` is the shared snapshot E.

## What this means for the choice of mix

**What this means for the next step.** Option A on its own is a constant factor, not a flat cost. A warm read gets several times faster on Mac and Linux (H05, G-A-wrn-16000x10) and far faster on the hosted Windows runner, read against `full` of the same run (G-A-wrn-16000x1), but it still grows with the campaign, so the single-node read and the warm read (SQ1, SQ2) stay against their flat-cost line under A on every host (L-A-mac, L-A-dlb2, L-A-macos, L-A-ubuntu, L-A-windows). B over A and the snapshot E remove the walk. With nothing pending, a warm read under them is a pending-events check plus a lookup, by design, and the cell does exercise that read. Its time is a few hundred nanoseconds on the lab hosts (T-B-dlb2-wrn-16000x10, T-E-dlb2-wrn-16000x10) and a few microseconds on the Mac and Linux runners, about ten times more on the Windows runner (T-B-windows-wrn-16000x1, T-E-windows-wrn-16000x1). Against a baseline that took tens to hundreds of milliseconds the ratio is bounded by the clock and the lookup, so the ratios of millions in H06 and H07 are not to be quoted as gains: the times in the latency table are the result. Where the read slopes can be fitted under B and E they are flat (L-E-macos, B-SQ1-dlb2-snr-h10); they are inconclusive where a median is zero on the Mac (B-SQ1-mac-snr-h1) and where the Linux runner's spread is wide (B-SQ1-ubuntu-snr-h1), and never read as a pass.

**The open line is the read after a change and the write.** The one-node replace keeps a slope near one on Mac and Linux under every setting (A-SQ2-mac-wrp-h10, B-SQ2-dlb2-wrp-h10, E-SQ2-dlb2-wrp-h10) and gains only a few times at the reference size (G-A-wrp-16000x10, G-B-wrp-16000x10, G-E-wrp-16000x10). The read after a change, measured on Windows under E at the reference size, is dominated by rebuilding the derived views, the reverse index first (P1-bicmsi-warm_read_after_change-16000x10); it and the write both grow with the campaign under every setting. The two notices `09-notice_derived_views_after_change_v0.md` and `09-notice_tree_rev_per_write_v0.md` name the remedies, and none of A, B or E is one. Whichever mix is chosen, the flat-cost line stays unmet on these two paths until those notices are acted on.

**The fleet line is reached by E on all three OS and is not a result for B.** E clears the 30-reader line on the Mac, Linux and Windows (E-SQ3-mac-procs_p30_w0, E-SQ3-dlb2-procs_p30_w0, E-SQ3-bicmsi-procs_p30_w0), with the writer running too (E-SQ3-mac-procs_p30_w1, E-SQ3-dlb2-procs_p30_w1). A is short of the line on Linux (A-SQ3-dlb2-procs_p30_w0) and gave no rate on the Mac (A-SQ3-mac-procs_p30_w0). B's Linux fleet value is a lookup per reader (B-SQ3-dlb2-procs_p30_w0), not a fleet result, and B has no fleet rate on the Mac (B-SQ3-mac-procs_p30_w0).

**Windows.** A, B and E are all measured on the hosted Windows runner, each against `full` of the same run and never across dispatches. A's gain there is the largest of the three runners and reads `best` in the same-range lens (G-A-wrn-16000x1, G-A-snr-16000x1), so the Windows ruling (ship A where its gain is in the Mac and Linux range) is applicable and met. The flat-cost line stays unmet on Windows under A (L-A-windows) and for the write; B and E read flat on the runner in the cells that are not inconclusive (L-B-windows, L-E-windows). On bic-msi only E ran (AR-A-bicmsi, AR-B-bicmsi), plus the probes at the reference size: the measured ceilings sit close to what R07 derived (WR-list_stat_nodes, WR-list_with_meta), with spread inside single runs (WR-list_only, WR-list_stat_nodes).

**Concurrency.** No run failed with a writer present, no rebuild was installed, dropped or found busy, and the writer's longest lock wait is microseconds in every cell but one Mac cell (H08, H09, K-mac-procs_p30_w1). The open findings that remain are listed under Concurrency below.

**What the numbers do not settle.** B over A and E are indistinguishable on warm reads (the same floor on every host, T-B-ubuntu-wrn-16000x1 against T-E-ubuntu-wrn-16000x1). E alone has the fleet result on all three OS. Nothing here removes the read after a change or the write. The choice between B over A and E therefore rests on the fleet result and on those two paths, not on the read ratios; architecture_v1 should read `lo` of the gain table against its gates and treat any cell at the clock's floor as a time, not a gain.

## Headline

<!-- table:headline -->
| row | dataset | quantity | value |
|:--|:--|:--|:--|
| H01 | real_redesign/*:runs vs real/*:runs | redesign datasets present / missing | 6 / 0 |
| H02 | real_redesign/*:runs vs real/*:runs | check_nodes (A): cells read, support / against / inconclusive | 26: 0 / 25 / 1 |
| H03 | real_redesign/*:runs vs real/*:runs | notify (B): cells read, support / against / inconclusive | 26: 10 / 4 / 12 |
| H04 | real_redesign/*:runs vs real/*:runs | snapshot (E): cells read, support / against / inconclusive | 33: 13 / 6 / 14 |
| H05 | real_redesign/*:runs vs real/*:runs | gain on warm_read_nochange at 16000x10 (16000x1 on the runners), check_nodes (A) | mac 5.9x (lower 5.6x); dlb2 5.1x (lower 5.1x); macos 1.7x (lower 1.3x); ubuntu 2.1x (lower 1.3x); windows 26.5x (lower 20.3x) |
| H06 | real_redesign/*:runs vs real/*:runs | gain on warm_read_nochange at 16000x10 (16000x1 on the runners), notify (B) | mac 20443637.7x (lower 19507165.7x); dlb2 3632984.9x (lower 3582845.6x); macos 73582.8x (lower 34805.8x); ubuntu 35204.2x (lower 22295.2x); windows 23325.5x (lower 15619.4x) |
| H07 | real_redesign/*:runs vs real/*:runs | gain on warm_read_nochange at 16000x10 (16000x1 on the runners), snapshot (E) | mac 27258183.6x (lower 19545924.2x); dlb2 3622331.0x (lower 3555081.5x); bicmsi 190699679.8x (lower 143024759.8x); macos 82821.4x (lower 36437.5x); ubuntu 36308.3x (lower 21407.8x); windows 24076.0x (lower 15719.7x) |
| H08 | real_redesign/*:runs vs real/*:runs | lock-trace: failed runs of runs with a writer | 0 of 36 |
| H09 | real_redesign/*:runs vs real/*:runs | lock-trace: longest writer lock wait, host and cell | K-mac-procs_p30_w1 59 ms |
<!-- /table:headline -->

The rows say which settings were measured where (H01, AR rows below) and how many cells read against their lines (H02 to H04); the three gains of H05 to H07 are quoted from the generated gain tables, where the times they divide are in the latency table, and read with the warning above. The lock-trace rows are H08 and H09.

## How the report reads the data

- **Run versions.** Each row's `harness_sha` is its run version. A later run version replaces an earlier one in the same host, cell and setting; the script keeps the newest and prints how many it replaced (arms table, last column). The redesign's datasets are pooled from several reruns, and no cell holds two versions, so nothing was replaced.
- **Baseline columns.** `study_contract.py compare` reports five additive differences against the baseline: three new columns (`late_reads`, `read_setting`, `peak_rss_bytes`) and two widened lists of allowed values. The baseline's missing columns are read as absent: its runs are `read_setting` full, with no late reads and no peak memory recorded.
- **Runs per cell.** The redesign cells have 10 runs each (10 clusters) where the baseline's lab cells have 16: the intervals are wider, and the known-truth coverage of the baseline's G7 run is not claimed for them.
- **Two lenses.** The study's lines (slopes below 0.1 for SQ1 and SQ2, 300 reads/s for SQ3) and the gain per OS (baseline time over redesign time, `rdm_analysis.gain_table`, the estimator of `analysis_gain_lens`). The same-range reading is `best`, `within`, `below` or `above` the best OS's interval, always beside the lines; a hosted CI runner never enters it with a lab host (hosted CI gives per-OS numbers only, no cross-OS claim, and a missing hosted runner is not a failure).
- **Runners are read against `full` of the same dispatch.** The CI rerun (run 48733018802, harness `af514617ec3a`, nine replicates, each with a pass for `full`, `check_nodes`, `notify` and `snapshot`) runs on shared hosted runners that differ between dispatches, so a runner's gain divides by its own `full` pass and never by the baseline's CI runs (the control table shows that comparison: it drifts). The runners' grid has no 10x history at 16 000 nodes and no write cell, so their gains are at 16000x1 and their write cells read `no cell`. bic-msi's probes at the reference size are a separate dataset (`real_redesign/bicmsi16k`): profile on, three runs, under `snapshot`, with the four listing ceilings and the snapshot's two read cells.

## Datasets and settings

### Datasets: the baseline and the redesign, each present or missing

<!-- table:provenance -->
| dataset | host | OS | status | harness commit | run versions (sha:kept rows) | kept of rows | runs.csv sha256 (12) | date |
|:--|:--|:--|:--|:--|:--|:--|:--|:--|
| real/mac:runs | mac | macOS | present | a719dac9a040 | a719dac9:788 | 788 of 813 | 8e8ccd0e1d76 | 2026-12-08 |
| real/dlb2:runs | dlb2 | Linux | present | a719dac9a040 | a719dac9:813 | 813 of 825 | 424b611bc673 | 2026-12-08 |
| real/bicmsi:runs | bicmsi | Windows | present | a719dac9a040 | a719dac9:675 | 675 of 679 | daec858a8079 | 2026-12-08 |
| real/ci/macos:runs | macos | macOS | present | 1bbe4f395ce5 | 1bbe4f39:135 | 135 of 135 | bc1094a88356 | 2026-12-09 |
| real/ci/ubuntu:runs | ubuntu | Linux | present | 1bbe4f395ce5 | 1bbe4f39:135 | 135 of 135 | 94ec5e37f6aa | 2026-12-09 |
| real/ci/windows:runs | windows | Windows | present | 1bbe4f395ce5 | 1bbe4f39:207 | 207 of 207 | 04dc2bcb637b | 2026-12-09 |
| real_redesign/mac:runs | mac | macOS | present | 52e82a5c72b6 | 52e82a5c:12, b51157e4:200, d1e4009f:843 | 1055 of 1061 | a4d8e72001db | 2026-12-11 |
| real_redesign/dlb2:runs | dlb2 | Linux | present | 52e82a5c72b6 | 52e82a5c:12, d1e4009f:1049 | 1061 of 1061 | dd7942a61480 | 2026-12-11 |
| real_redesign/bicmsi:runs | bicmsi | Windows | present | 52e82a5c72b6 | 52e82a5c:12, d1e4009f:390 | 402 of 402 | 82360777f389 | 2026-12-11 |
| real_redesign/ci/macos:runs | macos | macOS | present | af514617ec3a | af514617:459 | 459 of 459 | 2c8aa32240e4 | 2026-12-11 |
| real_redesign/ci/ubuntu:runs | ubuntu | Linux | present | af514617ec3a | af514617:459 | 459 of 459 | 750d7b5df056 | 2026-12-11 |
| real_redesign/ci/windows:runs | windows | Windows | present | af514617ec3a | af514617:585 | 585 of 585 | f02bd01d35d4 | 2026-12-11 |
<!-- /table:provenance -->

### Runs per read setting and host (newest run version only)

<!-- table:arms -->
| row | dataset | read setting | kept runs | cells | older runs replaced |
|:--|:--|:--|:--|:--|:--|
| AR-A-mac | real_redesign/mac:runs | check_nodes | 310 | 31 | 0 |
| AR-A-dlb2 | real_redesign/dlb2:runs | check_nodes | 313 | 32 | 0 |
| AR-A-bicmsi | real_redesign/bicmsi:runs | check_nodes | no run under this setting | - | - |
| AR-A-macos | real_redesign/ci/macos:runs | check_nodes | 108 | 12 | 0 |
| AR-A-ubuntu | real_redesign/ci/ubuntu:runs | check_nodes | 108 | 12 | 0 |
| AR-A-windows | real_redesign/ci/windows:runs | check_nodes | 126 | 14 | 0 |
| AR-B-mac | real_redesign/mac:runs | notify | 310 | 31 | 0 |
| AR-B-dlb2 | real_redesign/dlb2:runs | notify | 313 | 32 | 0 |
| AR-B-bicmsi | real_redesign/bicmsi:runs | notify | no run under this setting | - | - |
| AR-B-macos | real_redesign/ci/macos:runs | notify | 108 | 12 | 0 |
| AR-B-ubuntu | real_redesign/ci/ubuntu:runs | notify | 108 | 12 | 0 |
| AR-B-windows | real_redesign/ci/windows:runs | notify | 126 | 14 | 0 |
| AR-E-mac | real_redesign/mac:runs | snapshot | 365 | 47 | 0 |
| AR-E-dlb2 | real_redesign/dlb2:runs | snapshot | 365 | 47 | 0 |
| AR-E-bicmsi | real_redesign/bicmsi:runs | snapshot | 332 | 36 | 0 |
| AR-E-macos | real_redesign/ci/macos:runs | snapshot | 108 | 12 | 0 |
| AR-E-ubuntu | real_redesign/ci/ubuntu:runs | snapshot | 108 | 12 | 0 |
| AR-E-windows | real_redesign/ci/windows:runs | snapshot | 126 | 14 | 0 |
| AR-control-mac | real_redesign/mac:runs | full | 70 | 7 | 0 |
| AR-control-dlb2 | real_redesign/dlb2:runs | full | 70 | 7 | 0 |
| AR-control-bicmsi | real_redesign/bicmsi:runs | full | 70 | 7 | 0 |
| AR-control-macos | real_redesign/ci/macos:runs | full | 135 | 12 | 0 |
| AR-control-ubuntu | real_redesign/ci/ubuntu:runs | full | 135 | 12 | 0 |
| AR-control-windows | real_redesign/ci/windows:runs | full | 207 | 20 | 0 |
<!-- /table:arms -->

## SQ1 to SQ3 against their lines

### SQ1, SQ2 and SQ3 against their lines, per read setting and host

<!-- table:lines -->
| row | dataset | read setting | cells read | support | against | inconclusive | of which no kept run | pattern |
|:--|:--|:--|:--|:--|:--|:--|:--|:--|
| L-A-mac | real_redesign/mac:runs | check_nodes | 7 | 0 | 6 | 1 | 1 | evidence against |
| L-A-dlb2 | real_redesign/dlb2:runs | check_nodes | 7 | 0 | 7 | 0 | 0 | evidence against |
| L-A-bicmsi | real_redesign/bicmsi:runs | check_nodes | - | - | - | - | - | no run under this setting |
| L-A-macos | real_redesign/ci/macos:runs | check_nodes | 4 | 0 | 4 | 0 | 0 | evidence against |
| L-A-ubuntu | real_redesign/ci/ubuntu:runs | check_nodes | 4 | 0 | 4 | 0 | 0 | evidence against |
| L-A-windows | real_redesign/ci/windows:runs | check_nodes | 4 | 0 | 4 | 0 | 0 | evidence against |
| L-B-mac | real_redesign/mac:runs | notify | 7 | 0 | 2 | 5 | 1 | evidence against |
| L-B-dlb2 | real_redesign/dlb2:runs | notify | 7 | 5 | 2 | 0 | 0 | evidence against |
| L-B-bicmsi | real_redesign/bicmsi:runs | notify | - | - | - | - | - | no run under this setting |
| L-B-macos | real_redesign/ci/macos:runs | notify | 4 | 3 | 0 | 1 | 0 | inconclusive |
| L-B-ubuntu | real_redesign/ci/ubuntu:runs | notify | 4 | 0 | 0 | 4 | 0 | inconclusive |
| L-B-windows | real_redesign/ci/windows:runs | notify | 4 | 2 | 0 | 2 | 0 | inconclusive |
| L-E-mac | real_redesign/mac:runs | snapshot | 7 | 1 | 2 | 4 | 0 | evidence against |
| L-E-dlb2 | real_redesign/dlb2:runs | snapshot | 7 | 5 | 2 | 0 | 0 | evidence against |
| L-E-bicmsi | real_redesign/bicmsi:runs | snapshot | 7 | 1 | 2 | 4 | 0 | evidence against |
| L-E-macos | real_redesign/ci/macos:runs | snapshot | 4 | 4 | 0 | 0 | 0 | support |
| L-E-ubuntu | real_redesign/ci/ubuntu:runs | snapshot | 4 | 0 | 0 | 4 | 0 | inconclusive |
| L-E-windows | real_redesign/ci/windows:runs | snapshot | 4 | 2 | 0 | 2 | 0 | inconclusive |
<!-- /table:lines -->

### SQ1 and SQ2: the slope b of log latency against log files (line 0.1; ! = fewer than 5 clusters)

<!-- table:slopes -->
| row | dataset | read setting | path | history | b | 90% CI | a (ln ns) | line | outcome | clusters |
|:--|:--|:--|:--|:--|:--|:--|:--|:--|:--|:--|
| A-SQ1-mac-snr-h1 | real_redesign/mac:runs | check_nodes | single_node_read | 1x | 1.086 | [1.079, 1.096] | 6.50 | 0.1 | against | 10 |
| A-SQ1-mac-snr-h10 | real_redesign/mac:runs | check_nodes | single_node_read | 10x | 1.064 | [1.061, 1.068] | 5.76 | 0.1 | against | 10 |
| A-SQ2-mac-wrn-h1 | real_redesign/mac:runs | check_nodes | warm_read_nochange | 1x | 1.078 | [1.072, 1.087] | 6.55 | 0.1 | against | 10 |
| A-SQ2-mac-wrn-h10 | real_redesign/mac:runs | check_nodes | warm_read_nochange | 10x | 1.063 | [1.059, 1.067] | 5.75 | 0.1 | against | 10 |
| A-SQ2-mac-wrp-h1 | real_redesign/mac:runs | check_nodes | write_replace_process | 1x | 0.939 | [0.937, 0.943] | 8.76 | 0.1 | against | 10 |
| A-SQ2-mac-wrp-h10 | real_redesign/mac:runs | check_nodes | write_replace_process | 10x | 0.975 | [0.967, 0.979] | 7.22 | 0.1 | against | 10 |
| A-SQ1-dlb2-snr-h1 | real_redesign/dlb2:runs | check_nodes | single_node_read | 1x | 1.021 | [0.985, 1.063] | 6.62 | 0.1 | against | 10 |
| A-SQ1-dlb2-snr-h10 | real_redesign/dlb2:runs | check_nodes | single_node_read | 10x | 1.092 | [1.091, 1.093] | 5.17 | 0.1 | against | 10 |
| A-SQ2-dlb2-wrn-h1 | real_redesign/dlb2:runs | check_nodes | warm_read_nochange | 1x | 1.024 | [0.985, 1.064] | 6.59 | 0.1 | against | 10 |
| A-SQ2-dlb2-wrn-h10 | real_redesign/dlb2:runs | check_nodes | warm_read_nochange | 10x | 1.092 | [1.091, 1.093] | 5.17 | 0.1 | against | 10 |
| A-SQ2-dlb2-wrp-h1 | real_redesign/dlb2:runs | check_nodes | write_replace_process | 1x | 1.075 | [1.072, 1.081] | 7.71 | 0.1 | against | 10 |
| A-SQ2-dlb2-wrp-h10 | real_redesign/dlb2:runs | check_nodes | write_replace_process | 10x | 1.095 | [1.092, 1.096] | 5.98 | 0.1 | against | 10 |
| A-SQ1-macos-snr-h1 | real_redesign/ci/macos:runs | check_nodes | single_node_read | 1x | 1.130 | [1.079, 1.195] | 6.84 | 0.1 | against | 9 |
| A-SQ1-macos-snr-h10 | real_redesign/ci/macos:runs | check_nodes | single_node_read | 10x | 1.121 | [1.039, 1.248] | 5.83 | 0.1 | against | 9 |
| A-SQ2-macos-wrn-h1 | real_redesign/ci/macos:runs | check_nodes | warm_read_nochange | 1x | 1.106 | [1.077, 1.201] | 7.03 | 0.1 | against | 9 |
| A-SQ2-macos-wrn-h10 | real_redesign/ci/macos:runs | check_nodes | warm_read_nochange | 10x | 1.137 | [1.046, 1.264] | 5.71 | 0.1 | against | 9 |
| A-SQ1-ubuntu-snr-h1 | real_redesign/ci/ubuntu:runs | check_nodes | single_node_read | 1x | 1.075 | [0.975, 1.167] | 6.65 | 0.1 | against | 9 |
| A-SQ1-ubuntu-snr-h10 | real_redesign/ci/ubuntu:runs | check_nodes | single_node_read | 10x | 1.036 | [0.909, 1.194] | 5.91 | 0.1 | against | 9 |
| A-SQ2-ubuntu-wrn-h1 | real_redesign/ci/ubuntu:runs | check_nodes | warm_read_nochange | 1x | 1.077 | [0.978, 1.178] | 6.64 | 0.1 | against | 9 |
| A-SQ2-ubuntu-wrn-h10 | real_redesign/ci/ubuntu:runs | check_nodes | warm_read_nochange | 10x | 1.044 | [0.903, 1.193] | 5.85 | 0.1 | against | 9 |
| A-SQ1-windows-snr-h1-runner_temp | real_redesign/ci/windows:runs | check_nodes | single_node_read | 1x | - | no kept run | - | 0.1 | inconclusive | 0! |
| A-SQ1-windows-snr-h1 | real_redesign/ci/windows:runs | check_nodes | single_node_read | 1x | 0.997 | [0.969, 1.056] | 6.38 | 0.1 | against | 9 |
| A-SQ1-windows-snr-h10-runner_temp | real_redesign/ci/windows:runs | check_nodes | single_node_read | 10x | - | no kept run | - | 0.1 | inconclusive | 0! |
| A-SQ1-windows-snr-h10 | real_redesign/ci/windows:runs | check_nodes | single_node_read | 10x | 0.976 | [0.887, 1.070] | 6.32 | 0.1 | against | 9 |
| A-SQ2-windows-wrn-h1-runner_temp | real_redesign/ci/windows:runs | check_nodes | warm_read_nochange | 1x | - | no kept run | - | 0.1 | inconclusive | 0! |
| A-SQ2-windows-wrn-h1 | real_redesign/ci/windows:runs | check_nodes | warm_read_nochange | 1x | 0.985 | [0.951, 1.032] | 6.46 | 0.1 | against | 9 |
| A-SQ2-windows-wrn-h10-runner_temp | real_redesign/ci/windows:runs | check_nodes | warm_read_nochange | 10x | - | no kept run | - | 0.1 | inconclusive | 0! |
| A-SQ2-windows-wrn-h10 | real_redesign/ci/windows:runs | check_nodes | warm_read_nochange | 10x | 1.004 | [0.883, 1.062] | 6.04 | 0.1 | against | 9 |
| B-SQ1-mac-snr-h1 | real_redesign/mac:runs | notify | single_node_read | 1x | - | not estimable (a median is 0) | - | 0.1 | inconclusive | 10! |
| B-SQ1-mac-snr-h10 | real_redesign/mac:runs | notify | single_node_read | 10x | - | not estimable (a median is 0) | - | 0.1 | inconclusive | 10! |
| B-SQ2-mac-wrn-h1 | real_redesign/mac:runs | notify | warm_read_nochange | 1x | - | not estimable (a median is 0) | - | 0.1 | inconclusive | 10! |
| B-SQ2-mac-wrn-h10 | real_redesign/mac:runs | notify | warm_read_nochange | 10x | - | not estimable (a median is 0) | - | 0.1 | inconclusive | 10! |
| B-SQ2-mac-wrp-h1 | real_redesign/mac:runs | notify | write_replace_process | 1x | 0.946 | [0.939, 0.949] | 8.70 | 0.1 | against | 10 |
| B-SQ2-mac-wrp-h10 | real_redesign/mac:runs | notify | write_replace_process | 10x | 0.979 | [0.977, 0.981] | 7.17 | 0.1 | against | 10 |
| B-SQ1-dlb2-snr-h1 | real_redesign/dlb2:runs | notify | single_node_read | 1x | -0.076 | [-0.140, 0.007] | 5.96 | 0.1 | support | 10 |
| B-SQ1-dlb2-snr-h10 | real_redesign/dlb2:runs | notify | single_node_read | 10x | 0.012 | [0.006, 0.016] | 5.14 | 0.1 | support | 10 |
| B-SQ2-dlb2-wrn-h1 | real_redesign/dlb2:runs | notify | warm_read_nochange | 1x | -0.077 | [-0.153, -0.004] | 5.85 | 0.1 | support | 10 |
| B-SQ2-dlb2-wrn-h10 | real_redesign/dlb2:runs | notify | warm_read_nochange | 10x | -0.003 | [-0.006, -0.001] | 5.18 | 0.1 | support | 10 |
| B-SQ2-dlb2-wrp-h1 | real_redesign/dlb2:runs | notify | write_replace_process | 1x | 1.029 | [1.006, 1.071] | 7.84 | 0.1 | against | 10 |
| B-SQ2-dlb2-wrp-h10 | real_redesign/dlb2:runs | notify | write_replace_process | 10x | 1.099 | [1.087, 1.100] | 5.30 | 0.1 | against | 10 |
| B-SQ1-macos-snr-h1 | real_redesign/ci/macos:runs | notify | single_node_read | 1x | 0.049 | [0.017, 0.061] | 7.32 | 0.1 | support | 9 |
| B-SQ1-macos-snr-h10 | real_redesign/ci/macos:runs | notify | single_node_read | 10x | -0.038 | [-0.063, 0.039] | 8.01 | 0.1 | support | 9 |
| B-SQ2-macos-wrn-h1 | real_redesign/ci/macos:runs | notify | warm_read_nochange | 1x | 0.039 | [-0.004, 0.054] | 7.37 | 0.1 | support | 9 |
| B-SQ2-macos-wrn-h10 | real_redesign/ci/macos:runs | notify | warm_read_nochange | 10x | 0.055 | [-0.038, 0.111] | 7.18 | 0.1 | inconclusive | 9 |
| B-SQ1-ubuntu-snr-h1 | real_redesign/ci/ubuntu:runs | notify | single_node_read | 1x | 0.009 | [-0.182, 0.182] | 8.01 | 0.1 | inconclusive | 9 |
| B-SQ1-ubuntu-snr-h10 | real_redesign/ci/ubuntu:runs | notify | single_node_read | 10x | -0.003 | [-0.370, 0.358] | 8.10 | 0.1 | inconclusive | 9 |
| B-SQ2-ubuntu-wrn-h1 | real_redesign/ci/ubuntu:runs | notify | warm_read_nochange | 1x | 0.011 | [-0.179, 0.184] | 7.99 | 0.1 | inconclusive | 9 |
| B-SQ2-ubuntu-wrn-h10 | real_redesign/ci/ubuntu:runs | notify | warm_read_nochange | 10x | -0.006 | [-0.365, 0.355] | 8.12 | 0.1 | inconclusive | 9 |
| B-SQ1-windows-snr-h1-runner_temp | real_redesign/ci/windows:runs | notify | single_node_read | 1x | - | no kept run | - | 0.1 | inconclusive | 0! |
| B-SQ1-windows-snr-h1 | real_redesign/ci/windows:runs | notify | single_node_read | 1x | 0.007 | [-0.035, 0.055] | 9.90 | 0.1 | support | 9 |
| B-SQ1-windows-snr-h10-runner_temp | real_redesign/ci/windows:runs | notify | single_node_read | 10x | - | no kept run | - | 0.1 | inconclusive | 0! |
| B-SQ1-windows-snr-h10 | real_redesign/ci/windows:runs | notify | single_node_read | 10x | 0.001 | [-0.091, 0.123] | 9.92 | 0.1 | inconclusive | 9 |
| B-SQ2-windows-wrn-h1-runner_temp | real_redesign/ci/windows:runs | notify | warm_read_nochange | 1x | - | no kept run | - | 0.1 | inconclusive | 0! |
| B-SQ2-windows-wrn-h1 | real_redesign/ci/windows:runs | notify | warm_read_nochange | 1x | 0.004 | [-0.043, 0.071] | 9.90 | 0.1 | support | 9 |
| B-SQ2-windows-wrn-h10-runner_temp | real_redesign/ci/windows:runs | notify | warm_read_nochange | 10x | - | no kept run | - | 0.1 | inconclusive | 0! |
| B-SQ2-windows-wrn-h10 | real_redesign/ci/windows:runs | notify | warm_read_nochange | 10x | 0.083 | [-0.078, 0.154] | 9.32 | 0.1 | inconclusive | 9 |
| E-SQ1-mac-snr-h1 | real_redesign/mac:runs | snapshot | single_node_read | 1x | - | not estimable (a median is 0) | - | 0.1 | inconclusive | 10! |
| E-SQ1-mac-snr-h10 | real_redesign/mac:runs | snapshot | single_node_read | 10x | - | not estimable (a median is 0) | - | 0.1 | inconclusive | 10! |
| E-SQ2-mac-wrn-h1 | real_redesign/mac:runs | snapshot | warm_read_nochange | 1x | - | not estimable (a median is 0) | - | 0.1 | inconclusive | 10! |
| E-SQ2-mac-wrn-h10 | real_redesign/mac:runs | snapshot | warm_read_nochange | 10x | - | not estimable (a median is 0) | - | 0.1 | inconclusive | 10! |
| E-SQ2-mac-wrp-h1 | real_redesign/mac:runs | snapshot | write_replace_process | 1x | 0.915 | [0.900, 0.922] | 9.11 | 0.1 | against | 10 |
| E-SQ2-mac-wrp-h10 | real_redesign/mac:runs | snapshot | write_replace_process | 10x | 0.941 | [0.927, 0.951] | 7.65 | 0.1 | against | 10 |
| E-SQ1-dlb2-snr-h1 | real_redesign/dlb2:runs | snapshot | single_node_read | 1x | -0.111 | [-0.148, 0.007] | 6.30 | 0.1 | support | 10 |
| E-SQ1-dlb2-snr-h10 | real_redesign/dlb2:runs | snapshot | single_node_read | 10x | 0.009 | [0.006, 0.012] | 5.16 | 0.1 | support | 10 |
| E-SQ2-dlb2-wrn-h1 | real_redesign/dlb2:runs | snapshot | warm_read_nochange | 1x | -0.123 | [-0.158, -0.005] | 6.27 | 0.1 | support | 10 |
| E-SQ2-dlb2-wrn-h10 | real_redesign/dlb2:runs | snapshot | warm_read_nochange | 10x | 0.000 | [-0.003, 0.003] | 5.13 | 0.1 | support | 10 |
| E-SQ2-dlb2-wrp-h1 | real_redesign/dlb2:runs | snapshot | write_replace_process | 1x | 0.995 | [0.991, 0.998] | 8.26 | 0.1 | against | 10 |
| E-SQ2-dlb2-wrp-h10 | real_redesign/dlb2:runs | snapshot | write_replace_process | 10x | 1.019 | [1.018, 1.021] | 6.30 | 0.1 | against | 10 |
| E-SQ1-bicmsi-snr-h1 | real_redesign/bicmsi:runs | snapshot | single_node_read | 1x | - | not estimable (a median is 0) | - | 0.1 | inconclusive | 10! |
| E-SQ1-bicmsi-snr-h10 | real_redesign/bicmsi:runs | snapshot | single_node_read | 10x | - | not estimable (a median is 0) | - | 0.1 | inconclusive | 10! |
| E-SQ2-bicmsi-wrn-h1 | real_redesign/bicmsi:runs | snapshot | warm_read_nochange | 1x | - | not estimable (a median is 0) | - | 0.1 | inconclusive | 10! |
| E-SQ2-bicmsi-wrn-h10 | real_redesign/bicmsi:runs | snapshot | warm_read_nochange | 10x | - | not estimable (a median is 0) | - | 0.1 | inconclusive | 10! |
| E-SQ2-bicmsi-wrp-h1 | real_redesign/bicmsi:runs | snapshot | write_replace_process | 1x | 0.858 | [0.849, 0.879] | 10.43 | 0.1 | against | 10 |
| E-SQ2-bicmsi-wrp-h10 | real_redesign/bicmsi:runs | snapshot | write_replace_process | 10x | 1.013 | [0.996, 1.034] | 8.07 | 0.1 | against | 10 |
| E-SQ1-macos-snr-h1 | real_redesign/ci/macos:runs | snapshot | single_node_read | 1x | 0.015 | [-0.039, 0.047] | 7.50 | 0.1 | support | 9 |
| E-SQ1-macos-snr-h10 | real_redesign/ci/macos:runs | snapshot | single_node_read | 10x | 0.054 | [-0.073, 0.099] | 7.22 | 0.1 | support | 9 |
| E-SQ2-macos-wrn-h1 | real_redesign/ci/macos:runs | snapshot | warm_read_nochange | 1x | 0.015 | [-0.027, 0.061] | 7.50 | 0.1 | support | 9 |
| E-SQ2-macos-wrn-h10 | real_redesign/ci/macos:runs | snapshot | warm_read_nochange | 10x | -0.059 | [-0.098, 0.031] | 8.19 | 0.1 | support | 9 |
| E-SQ1-ubuntu-snr-h1 | real_redesign/ci/ubuntu:runs | snapshot | single_node_read | 1x | 0.010 | [-0.188, 0.192] | 7.99 | 0.1 | inconclusive | 9 |
| E-SQ1-ubuntu-snr-h10 | real_redesign/ci/ubuntu:runs | snapshot | single_node_read | 10x | 0.005 | [-0.375, 0.373] | 8.02 | 0.1 | inconclusive | 9 |
| E-SQ2-ubuntu-wrn-h1 | real_redesign/ci/ubuntu:runs | snapshot | warm_read_nochange | 1x | 0.005 | [-0.189, 0.198] | 8.02 | 0.1 | inconclusive | 9 |
| E-SQ2-ubuntu-wrn-h10 | real_redesign/ci/ubuntu:runs | snapshot | warm_read_nochange | 10x | 0.007 | [-0.380, 0.377] | 8.00 | 0.1 | inconclusive | 9 |
| E-SQ1-windows-snr-h1-runner_temp | real_redesign/ci/windows:runs | snapshot | single_node_read | 1x | - | no kept run | - | 0.1 | inconclusive | 0! |
| E-SQ1-windows-snr-h1 | real_redesign/ci/windows:runs | snapshot | single_node_read | 1x | 0.003 | [-0.052, 0.053] | 9.92 | 0.1 | support | 9 |
| E-SQ1-windows-snr-h10-runner_temp | real_redesign/ci/windows:runs | snapshot | single_node_read | 10x | - | no kept run | - | 0.1 | inconclusive | 0! |
| E-SQ1-windows-snr-h10 | real_redesign/ci/windows:runs | snapshot | single_node_read | 10x | -0.010 | [-0.096, 0.116] | 10.00 | 0.1 | inconclusive | 9 |
| E-SQ2-windows-wrn-h1-runner_temp | real_redesign/ci/windows:runs | snapshot | warm_read_nochange | 1x | - | no kept run | - | 0.1 | inconclusive | 0! |
| E-SQ2-windows-wrn-h1 | real_redesign/ci/windows:runs | snapshot | warm_read_nochange | 1x | -0.001 | [-0.045, 0.059] | 9.93 | 0.1 | support | 9 |
| E-SQ2-windows-wrn-h10-runner_temp | real_redesign/ci/windows:runs | snapshot | warm_read_nochange | 10x | - | no kept run | - | 0.1 | inconclusive | 0! |
| E-SQ2-windows-wrn-h10 | real_redesign/ci/windows:runs | snapshot | warm_read_nochange | 10x | 0.011 | [-0.096, 0.119] | 9.81 | 0.1 | inconclusive | 9 |
<!-- /table:slopes -->

### SQ3 and the other concurrent cells at 16k nodes, 10x history: reads/s (line 300 for the 30-reader cell)

<!-- table:sq3 -->
| row | dataset | read setting | path | median reads/s | lower 95% bound (BCa) | upper 95% bound (BCa) | time per read per reader | line | outcome | clusters | gain vs baseline (95% CI) |
|:--|:--|:--|:--|:--|:--|:--|:--|:--|:--|:--|:--|
| A-SQ3-mac-procs_p30_w0 | real_redesign/mac:runs | check_nodes | conc_procs_p30_w0 | no finite rate in any run | - | - | - | 300 | inconclusive | 0 | - |
| A-SQ3-dlb2-procs_p30_w0 | real_redesign/dlb2:runs | check_nodes | conc_procs_p30_w0 | 87.16 | 87.05 | 87.89 | 344 ms | 300 | against | 3 | 3.86 [3.85, 3.89] |
| B-SQ3-mac-procs_p30_w0 | real_redesign/mac:runs | notify | conc_procs_p30_w0 | no finite rate in any run | - | - | - | 300 | inconclusive | 0 | - |
| B-SQ3-dlb2-procs_p30_w0 | real_redesign/dlb2:runs | notify | conc_procs_p30_w0 | 65226734.97 | 65077508.43 | 65378067.56 | 460 ns | 300 | support | 3 | 2885168.49 [2875040.02, 2896248.24] |
| E-SQ3-mac-procs_p30_w0 | real_redesign/mac:runs | snapshot | conc_procs_p30_w0 | 23186.69 | 22426.49 | 23800.84 | 1.29 ms | 300 | support | 10 | - |
| E-SQ3-mac-procs_p30_w1 | real_redesign/mac:runs | snapshot | conc_procs_p30_w1 | 21449.68 | 21054.19 | 23048.83 | 1.4 ms | 300 | support | 3 | - |
| E-SQ3-mac-threads_t30_w0 | real_redesign/mac:runs | snapshot | conc_threads_t30_w0 | 9070351.46 | 9043459.52 | 9518462.28 | 3.31 us | 300 | support | 3 | 13117395.34 [12242929.49, 14902804.95] |
| E-SQ3-mac-threads_t30_w1 | real_redesign/mac:runs | snapshot | conc_threads_t30_w1 | 7512991.97 | 7224527.61 | 8002489.28 | 3.99 us | 300 | support | 3 | 10946612.26 [10377850.04, 12399170.70] |
| E-SQ3-dlb2-procs_p30_w0 | real_redesign/dlb2:runs | snapshot | conc_procs_p30_w0 | 386791.54 | 385875.60 | 387128.28 | 77.6 us | 300 | support | 10 | 17108.92 [17046.21, 17147.66] |
| E-SQ3-dlb2-procs_p30_w1 | real_redesign/dlb2:runs | snapshot | conc_procs_p30_w1 | 359325.95 | 358391.18 | 360213.63 | 83.5 us | 300 | support | 3 | 66019.86 [65056.80, 67560.72] |
| E-SQ3-dlb2-threads_t30_w0 | real_redesign/dlb2:runs | snapshot | conc_threads_t30_w0 | 413480.05 | 411197.53 | 417725.07 | 72.6 us | 300 | support | 3 | 411295.10 [406924.31, 418424.30] |
| E-SQ3-dlb2-threads_t30_w1 | real_redesign/dlb2:runs | snapshot | conc_threads_t30_w1 | 382922.73 | 380844.85 | 383318.79 | 78.3 us | 300 | support | 3 | 394563.28 [385099.97, 394994.02] |
| E-SQ3-bicmsi-procs_p30_w0 | real_redesign/bicmsi:runs | snapshot | conc_procs_p30_w0 | 4988.77 | 4939.95 | 5064.01 | 6.01 ms | 300 | support | 10 | - |
<!-- /table:sq3 -->

## Gain per OS

The gain at a cell is the reference median over the redesign's, with a 95% bootstrap interval (the reference is the baseline on the lab hosts and `full` of the same run on the runners); the third lens, the times, follows the gain tables. A cell without a ratio says why. An interval whose upper limit is `-` is unbounded: a resample's redesign median was 0.

### Gain of check_nodes over the baseline per OS: ratio, 95% interval, same-range reading (! = fewer than 5 clusters)

<!-- table:gain_a -->
| row | dataset | read setting | path | nodes x history | mac | dlb2 | bicmsi | macos | ubuntu | windows |
|:--|:--|:--|:--|:--|:--|:--|:--|:--|:--|:--|
| G-A-snr-160x1 | real_redesign/*:runs vs real/*:runs | check_nodes | single_node_read | 160x1 | 1.88 [1.85, 1.92] best | 1.45 [1.17, 1.94] below | - | 1.74 [1.54, 2.20] below | 1.89 [1.09, 3.44] below | 21.31 [14.71, 30.67] best |
| G-A-snr-160x10 | real_redesign/*:runs vs real/*:runs | check_nodes | single_node_read | 160x10 | 4.81 [4.52, 5.17] best | 4.29 [4.28, 4.31] below | - | 5.77 [5.01, 7.56] below | 5.53 [3.54, 8.21] below | 32.18 [24.20, 39.44] best |
| G-A-snr-500x1 | real_redesign/*:runs vs real/*:runs | check_nodes | single_node_read | 500x1 | 1.95 [1.93, 2.06] best | 1.87 [1.86, 1.88] below | - | no cell | no cell | no cell |
| G-A-snr-500x10 | real_redesign/*:runs vs real/*:runs | check_nodes | single_node_read | 500x10 | 6.06 [5.70, 6.20] best | 4.35 [4.33, 4.37] below | - | no cell | no cell | no cell |
| G-A-snr-1600x1 | real_redesign/*:runs vs real/*:runs | check_nodes | single_node_read | 1600x1 | 2.39 [2.06, 2.61] best | 1.85 [1.84, 1.86] below | - | 2.02 [1.48, 2.87] below | 1.92 [1.18, 3.53] below | 26.25 [20.73, 34.50] best |
| G-A-snr-1600x10 | real_redesign/*:runs vs real/*:runs | check_nodes | single_node_read | 1600x10 | 5.68 [4.73, 6.10] best | 5.12 [5.10, 5.15] within | - | 4.70 [3.79, 7.32] below | 6.67 [3.94, 9.32] below | 34.87 [28.37, 50.76] best |
| G-A-snr-5000x1 | real_redesign/*:runs vs real/*:runs | check_nodes | single_node_read | 5000x1 | 2.12 [1.95, 2.29] best | 1.90 [1.88, 1.92] below | - | no cell | no cell | no cell |
| G-A-snr-5000x10 | real_redesign/*:runs vs real/*:runs | check_nodes | single_node_read | 5000x10 | 5.41 [5.22, 5.60] best | 5.32 [5.27, 5.35] within | - | no cell | no cell | no cell |
| G-A-snr-16000x1 | real_redesign/*:runs vs real/*:runs | check_nodes | single_node_read | 16000x1 | 2.02 [1.91, 2.07] best | 1.97 [1.95, 1.98] within | - | 1.49 [1.06, 2.05] below | 2.05 [1.33, 3.21] below | 25.89 [20.72, 33.43] best |
| G-A-snr-16000x10 | real_redesign/*:runs vs real/*:runs | check_nodes | single_node_read | 16000x10 | 5.77 [5.55, 6.00] best | 5.11 [5.10, 5.14] below | - | no cell | no cell | no cell |
| G-A-wrn-160x1 | real_redesign/*:runs vs real/*:runs | check_nodes | warm_read_nochange | 160x1 | 1.81 [1.79, 1.88] best | 1.47 [1.17, 1.87] below | - | 1.79 [1.48, 2.27] below | 1.88 [1.07, 3.44] below | 20.85 [15.76, 28.71] best |
| G-A-wrn-160x10 | real_redesign/*:runs vs real/*:runs | check_nodes | warm_read_nochange | 160x10 | 4.70 [4.53, 4.98] best | 4.30 [4.28, 4.31] below | - | 6.00 [4.63, 8.59] below | 5.54 [3.54, 8.32] below | 33.19 [23.56, 40.77] best |
| G-A-wrn-500x1 | real_redesign/*:runs vs real/*:runs | check_nodes | warm_read_nochange | 500x1 | 1.96 [1.93, 2.07] best | 1.87 [1.86, 1.88] below | - | no cell | no cell | no cell |
| G-A-wrn-500x10 | real_redesign/*:runs vs real/*:runs | check_nodes | warm_read_nochange | 500x10 | 6.09 [5.73, 6.33] best | 4.35 [4.33, 4.38] below | - | no cell | no cell | no cell |
| G-A-wrn-1600x1 | real_redesign/*:runs vs real/*:runs | check_nodes | warm_read_nochange | 1600x1 | 2.37 [2.17, 2.68] best | 1.85 [1.84, 1.86] below | - | 2.05 [1.58, 2.83] below | 1.94 [1.23, 3.42] below | 27.19 [21.41, 35.10] best |
| G-A-wrn-1600x10 | real_redesign/*:runs vs real/*:runs | check_nodes | warm_read_nochange | 1600x10 | 5.92 [5.18, 6.12] best | 5.14 [5.10, 5.16] below | - | 4.57 [3.71, 6.51] below | 6.61 [3.93, 9.36] below | 33.56 [27.98, 45.91] best |
| G-A-wrn-5000x1 | real_redesign/*:runs vs real/*:runs | check_nodes | warm_read_nochange | 5000x1 | 2.21 [1.98, 2.35] best | 1.89 [1.88, 1.90] below | - | no cell | no cell | no cell |
| G-A-wrn-5000x10 | real_redesign/*:runs vs real/*:runs | check_nodes | warm_read_nochange | 5000x10 | 5.32 [5.17, 5.68] within | 5.32 [5.30, 5.34] best | - | no cell | no cell | no cell |
| G-A-wrn-16000x1 | real_redesign/*:runs vs real/*:runs | check_nodes | warm_read_nochange | 16000x1 | 2.03 [1.97, 2.09] best | 1.96 [1.95, 1.98] below | - | 1.70 [1.27, 2.19] below | 2.05 [1.35, 3.27] below | 26.51 [20.32, 33.63] best |
| G-A-wrn-16000x10 | real_redesign/*:runs vs real/*:runs | check_nodes | warm_read_nochange | 16000x10 | 5.87 [5.58, 6.12] best | 5.12 [5.10, 5.15] below | - | no cell | no cell | no cell |
| G-A-wrp-160x1 | real_redesign/*:runs vs real/*:runs | check_nodes | write_replace_process | 160x1 | 1.36 [1.09, 1.39] best | 1.20 [1.10, 1.24] within | - | no cell | no cell | no cell |
| G-A-wrp-160x10 | real_redesign/*:runs vs real/*:runs | check_nodes | write_replace_process | 160x10 | 2.91 [2.77, 3.23] best | 2.42 [2.39, 2.44] below | - | no cell | no cell | no cell |
| G-A-wrp-500x1 | real_redesign/*:runs vs real/*:runs | check_nodes | write_replace_process | 500x1 | 1.43 [1.39, 1.55] best | 1.22 [1.21, 1.24] below | - | no cell | no cell | no cell |
| G-A-wrp-500x10 | real_redesign/*:runs vs real/*:runs | check_nodes | write_replace_process | 500x10 | 3.75 [3.37, 4.02] best | 2.74 [2.65, 2.76] below | - | no cell | no cell | no cell |
| G-A-wrp-1600x1 | real_redesign/*:runs vs real/*:runs | check_nodes | write_replace_process | 1600x1 | 1.60 [1.41, 1.62] best | 1.25 [1.24, 1.26] below | - | no cell | no cell | no cell |
| G-A-wrp-1600x10 | real_redesign/*:runs vs real/*:runs | check_nodes | write_replace_process | 1600x10 | 3.78 [3.71, 3.89] best | 3.06 [3.04, 3.07] below | - | no cell | no cell | no cell |
| G-A-wrp-5000x1 | real_redesign/*:runs vs real/*:runs | check_nodes | write_replace_process | 5000x1 | 1.46 [1.43, 1.49] best | 1.25 [1.25, 1.26] below | - | no cell | no cell | no cell |
| G-A-wrp-5000x10 | real_redesign/*:runs vs real/*:runs | check_nodes | write_replace_process | 5000x10 | 3.94 [3.77, 3.99] best | 2.86 [2.85, 2.87] below | - | no cell | no cell | no cell |
| G-A-wrp-16000x1 | real_redesign/*:runs vs real/*:runs | check_nodes | write_replace_process | 16000x1 | 1.55 [1.50, 1.60] best | 1.22 [1.22, 1.23] below | - | no cell | no cell | no cell |
| G-A-wrp-16000x10 | real_redesign/*:runs vs real/*:runs | check_nodes | write_replace_process | 16000x10 | 4.01 [3.82, 4.11] best | 2.81 [2.81, 2.83] below | - | no cell | no cell | no cell |
<!-- /table:gain_a -->

### Gain of notify over the baseline per OS: ratio, 95% interval, same-range reading (! = fewer than 5 clusters)

<!-- table:gain_b -->
| row | dataset | read setting | path | nodes x history | mac | dlb2 | bicmsi | macos | ubuntu | windows |
|:--|:--|:--|:--|:--|:--|:--|:--|:--|:--|:--|
| G-B-snr-160x1 | real_redesign/*:runs vs real/*:runs | notify | single_node_read | 160x1 | 17281.07 [17012.88, 17477.65] best | 1462.06 [1018.01, 2413.99] below | - | 541.40 [478.90, 678.97] best | 238.29 [139.47, 604.16] below | 200.81 [131.89, 295.46] below |
| G-B-snr-160x10 | real_redesign/*:runs vs real/*:runs | notify | single_node_read | 160x10 | 129975.35 [123144.32, 259826.34] best | 17994.75 [17553.11, 18206.46] below | - | 4584.16 [4224.78, 5613.75] best | 1738.53 [1112.73, 4325.63] below | 1514.53 [1009.89, 1734.37] below |
| G-B-snr-500x1 | real_redesign/*:runs vs real/*:runs | notify | single_node_read | 500x1 | 72572.50 [53987.80, 112698.17] best | 7759.14 [7528.52, 7831.98] below | - | no cell | no cell | no cell |
| G-B-snr-500x10 | real_redesign/*:runs vs real/*:runs | notify | single_node_read | 500x10 | 504085.10 [478801.82, 991167.67] best | 59025.49 [58319.46, 59833.07] below | - | no cell | no cell | no cell |
| G-B-snr-1600x1 | real_redesign/*:runs vs real/*:runs | notify | single_node_read | 1600x1 | 219842.73 [204006.02, 462286.59] best | 25198.25 [24743.64, 25304.10] below | - | 7857.57 [5904.13, 10284.55] best | 2461.21 [1561.72, 7047.26] below | 2018.42 [1429.17, 2561.34] below |
| G-B-snr-1600x10 | real_redesign/*:runs vs real/*:runs | notify | single_node_read | 1600x10 | 1700909.59 [1650954.10, 2261474.24] best | 224563.94 [223443.87, 226525.32] below | - | 53849.27 [47989.66, 75864.91] best | 22932.80 [14565.46, 56755.99] below | 15477.20 [11011.23, 22027.30] below |
| G-B-snr-5000x1 | real_redesign/*:runs vs real/*:runs | notify | single_node_read | 5000x1 | 790996.73 [767732.43, 1058334.09] best | 82346.27 [80917.28, 83511.01] below | - | no cell | no cell | no cell |
| G-B-snr-5000x10 | real_redesign/*:runs vs real/*:runs | notify | single_node_read | 5000x10 | 5569474.55 [5388594.49, 5795281.50] best | 845601.83 [837103.32, 857328.61] below | - | no cell | no cell | no cell |
| G-B-snr-16000x1 | real_redesign/*:runs vs real/*:runs | notify | single_node_read | 16000x1 | 2593391.06 [2537508.93, 3466810.80] best | 339023.04 [334827.19, 346141.64] below | - | 67265.29 [30493.48, 93575.75] best | 34971.01 [21695.98, 87177.96] within | 23303.90 [16539.18, 31434.76] below |
| G-B-snr-16000x10 | real_redesign/*:runs vs real/*:runs | notify | single_node_read | 16000x10 | 20151341.96 [19467523.10, 77397260.80] best | 3145476.16 [3077900.78, 3225053.65] below | - | no cell | no cell | no cell |
| G-B-wrn-160x1 | real_redesign/*:runs vs real/*:runs | notify | warm_read_nochange | 160x1 | 68332.32 [17053.35, -] best | 1717.23 [1114.00, 2635.31] below | - | 568.76 [473.48, 589.43] best | 238.14 [138.86, 602.20] below | 200.39 [146.63, 295.61] below |
| G-B-wrn-160x10 | real_redesign/*:runs vs real/*:runs | notify | warm_read_nochange | 160x10 | 127111.79 [122160.21, -] best | 19636.74 [19321.81, 19786.39] below | - | 5363.18 [4196.54, 7547.54] best | 1755.28 [1121.44, 4492.16] below | 1423.91 [959.15, 1727.68] below |
| G-B-wrn-500x1 | real_redesign/*:runs vs real/*:runs | notify | warm_read_nochange | 500x1 | 218178.85 [74222.89, -] best | 8409.33 [8092.30, 8545.94] below | - | no cell | no cell | no cell |
| G-B-wrn-500x10 | real_redesign/*:runs vs real/*:runs | notify | warm_read_nochange | 500x10 | 2050774.41 [688613.82, -] best | 64080.77 [62892.40, 64872.87] below | - | no cell | no cell | no cell |
| G-B-wrn-1600x1 | real_redesign/*:runs vs real/*:runs | notify | warm_read_nochange | 1600x1 | 214669.97 [199992.38, -] best | 28335.87 [27653.14, 28589.62] below | - | 8972.85 [7054.67, 10530.97] best | 2489.32 [1589.23, 7182.67] below | 2160.52 [1481.72, 2845.88] below |
| G-B-wrn-1600x10 | real_redesign/*:runs vs real/*:runs | notify | warm_read_nochange | 1600x10 | 2277587.41 [1652272.87, -] best | 253007.97 [251040.89, 254248.91] below | - | 49296.00 [23130.02, 74563.93] best | 23506.54 [14815.67, 59238.21] within | 12011.44 [10270.88, 16984.14] below |
| G-B-wrn-5000x1 | real_redesign/*:runs vs real/*:runs | notify | warm_read_nochange | 5000x1 | 3173569.07 [1074315.71, -] best | 94419.75 [93193.52, 95537.53] below | - | no cell | no cell | no cell |
| G-B-wrn-5000x10 | real_redesign/*:runs vs real/*:runs | notify | warm_read_nochange | 5000x10 | 7457355.70 [5472468.69, 22139653.46] best | 976645.52 [963451.22, 995718.17] below | - | no cell | no cell | no cell |
| G-B-wrn-16000x1 | real_redesign/*:runs vs real/*:runs | notify | warm_read_nochange | 16000x1 | 2635779.48 [2573022.82, 10339717.51] best | 388833.15 [386252.37, 390561.30] below | - | 73582.84 [34805.85, 97747.12] best | 35204.21 [22295.19, 85855.22] within | 23325.48 [15619.41, 31911.96] below |
| G-B-wrn-16000x10 | real_redesign/*:runs vs real/*:runs | notify | warm_read_nochange | 16000x10 | 20443637.71 [19507165.66, 41724547.76] best | 3632984.93 [3582845.63, 3671497.05] below | - | no cell | no cell | no cell |
| G-B-wrp-160x1 | real_redesign/*:runs vs real/*:runs | notify | write_replace_process | 160x1 | 1.40 [1.32, 1.43] best | 1.21 [1.02, 1.63] below | - | no cell | no cell | no cell |
| G-B-wrp-160x10 | real_redesign/*:runs vs real/*:runs | notify | write_replace_process | 160x10 | 2.92 [2.78, 3.24] below | 4.34 [3.67, 4.40] best | - | no cell | no cell | no cell |
| G-B-wrp-500x1 | real_redesign/*:runs vs real/*:runs | notify | write_replace_process | 500x1 | 1.45 [1.40, 1.58] below | 1.64 [1.62, 1.66] best | - | no cell | no cell | no cell |
| G-B-wrp-500x10 | real_redesign/*:runs vs real/*:runs | notify | write_replace_process | 500x10 | 3.89 [3.80, 4.10] below | 5.47 [5.42, 5.51] best | - | no cell | no cell | no cell |
| G-B-wrp-1600x1 | real_redesign/*:runs vs real/*:runs | notify | write_replace_process | 1600x1 | 1.58 [1.50, 1.61] below | 1.75 [1.75, 1.76] best | - | no cell | no cell | no cell |
| G-B-wrp-1600x10 | real_redesign/*:runs vs real/*:runs | notify | write_replace_process | 1600x10 | 3.85 [3.76, 3.95] below | 6.28 [6.24, 6.35] best | - | no cell | no cell | no cell |
| G-B-wrp-5000x1 | real_redesign/*:runs vs real/*:runs | notify | write_replace_process | 5000x1 | 1.47 [1.43, 1.49] below | 1.70 [1.70, 1.71] best | - | no cell | no cell | no cell |
| G-B-wrp-5000x10 | real_redesign/*:runs vs real/*:runs | notify | write_replace_process | 5000x10 | 3.92 [3.77, 3.97] below | 5.31 [5.28, 5.32] best | - | no cell | no cell | no cell |
| G-B-wrp-16000x1 | real_redesign/*:runs vs real/*:runs | notify | write_replace_process | 16000x1 | 1.54 [1.49, 1.58] below | 1.60 [1.59, 1.61] best | - | no cell | no cell | no cell |
| G-B-wrp-16000x10 | real_redesign/*:runs vs real/*:runs | notify | write_replace_process | 16000x10 | 4.02 [3.83, 4.12] below | 5.10 [5.09, 5.13] best | - | no cell | no cell | no cell |
<!-- /table:gain_b -->

### Gain of snapshot over the baseline per OS: ratio, 95% interval, same-range reading (! = fewer than 5 clusters)

<!-- table:gain_e -->
| row | dataset | read setting | path | nodes x history | mac | dlb2 | bicmsi | macos | ubuntu | windows |
|:--|:--|:--|:--|:--|:--|:--|:--|:--|:--|:--|
| G-E-snr-160x1 | real_redesign/*:runs vs real/*:runs | snapshot | single_node_read | 160x1 | 17176.96 [16928.08, 23012.78] below | 1219.21 [1014.06, 2409.45] below | 69721.00 [23424.83, 92223.33] best | 535.85 [412.53, 597.95] best | 239.05 [140.49, 599.04] below | 197.42 [134.69, 248.58] below |
| G-E-snr-160x10 | real_redesign/*:runs vs real/*:runs | snapshot | single_node_read | 160x10 | 129975.35 [122236.43, 261109.88] below | 17970.92 [17518.48, 18187.72] below | 3835607.00 [503556.50, 4047571.00] best | 5002.11 [1898.37, 5956.54] best | 1774.29 [1118.44, 4682.28] below | 1518.25 [1009.96, 1786.64] below |
| G-E-snr-500x1 | real_redesign/*:runs vs real/*:runs | snapshot | single_node_read | 500x1 | 54429.38 [53289.19, 111672.26] within | 7345.58 [3294.71, 7808.51] below | 888134.00 [43877.06, -] best | no cell | no cell | no cell |
| G-E-snr-500x10 | real_redesign/*:runs vs real/*:runs | snapshot | single_node_read | 500x10 | 507158.79 [484175.29, 671319.79] below | 59343.68 [58923.18, 60154.39] below | 11961472.00 [2814464.00, 25105754.00] best | no cell | no cell | no cell |
| G-E-snr-1600x1 | real_redesign/*:runs vs real/*:runs | snapshot | single_node_read | 1600x1 | 439685.46 [222779.22, -] within | 25198.25 [24854.84, 25612.09] below | 5874196.50 [241820.00, 12498781.00] best | 9004.77 [6613.50, 10284.55] best | 2587.63 [1542.32, 7002.70] below | 2114.76 [1312.61, 2846.57] below |
| G-E-snr-1600x10 | real_redesign/*:runs vs real/*:runs | snapshot | single_node_read | 1600x10 | 1680539.41 [1638218.99, 1742564.15] below | 223687.88 [211321.84, 229033.72] below | 10850251.25 [9709971.56, 14696578.83] best | 47605.71 [41982.28, 74307.07] best | 23000.99 [14355.99, 56277.47] below | 15904.96 [10907.52, 22534.32] below |
| G-E-snr-5000x1 | real_redesign/*:runs vs real/*:runs | snapshot | single_node_read | 5000x1 | 800643.04 [781412.60, 1582087.80] below | 82241.23 [80735.28, 83740.17] below | 7993311.00 [4837525.38, 39966555.00] best | no cell | no cell | no cell |
| G-E-snr-5000x10 | real_redesign/*:runs vs real/*:runs | snapshot | single_node_read | 5000x10 | 5671355.18 [5454560.21, 11342710.37] below | 855371.30 [845358.53, 860649.31] below | 33335402.00 [32408741.25, 44447202.67] best | no cell | no cell | no cell |
| G-E-snr-16000x1 | real_redesign/*:runs vs real/*:runs | snapshot | single_node_read | 16000x1 | 2609108.58 [2560675.71, 2657560.73] below | 336858.14 [334421.14, 342038.73] below | 15837053.75 [14227960.78, 17056263.50] best | 77703.00 [63795.94, 103722.82] best | 34971.01 [21506.41, 88277.20] below | 23303.90 [16536.69, 30778.35] below |
| G-E-snr-16000x10 | real_redesign/*:runs vs real/*:runs | snapshot | single_node_read | 16000x10 | 20151341.96 [19324632.52, 20821761.17] below | 3181957.20 [3132949.10, 3218171.18] below | 108716323.50 [54358161.75, 115654150.93] best | no cell | no cell | no cell |
| G-E-wrn-160x1 | real_redesign/*:runs vs real/*:runs | snapshot | warm_read_nochange | 160x1 | 22777.44 [16996.96, -] best | 1337.03 [1111.95, 2626.75] below | 17391.00 [15339.56, 139128.00] within | 574.59 [475.46, 589.43] best | 238.48 [138.18, 600.99] below | 202.36 [145.81, 289.27] below |
| G-E-wrn-160x10 | real_redesign/*:runs vs real/*:runs | snapshot | warm_read_nochange | 160x10 | 254223.59 [124739.07, -] below | 19895.87 [19517.76, 20024.13] below | 995207.00 [501544.75, -] best | 4680.93 [3808.88, 6479.36] best | 1794.26 [1143.99, 4761.18] below | 1517.64 [974.64, 1746.11] below |
| G-E-wrn-500x1 | real_redesign/*:runs vs real/*:runs | snapshot | warm_read_nochange | 500x1 | 54214.14 [53368.98, 108656.50] within | 8137.68 [3598.87, 8520.80] below | 431545.00 [39258.00, -] best | no cell | no cell | no cell |
| G-E-wrn-500x10 | real_redesign/*:runs vs real/*:runs | snapshot | warm_read_nochange | 500x10 | 1025387.21 [511212.91, -] below | 65121.96 [64613.35, 65700.93] below | 8261886.67 [2538275.90, 24905342.00] best | no cell | no cell | no cell |
| G-E-wrn-1600x1 | real_redesign/*:runs vs real/*:runs | snapshot | warm_read_nochange | 1600x1 | 429339.94 [290636.85, -] within | 28086.58 [27901.10, 28462.18] below | 3332920.00 [277949.33, -] best | 9535.90 [7569.66, 10562.61] best | 2601.98 [1575.39, 7126.86] below | 2139.69 [1519.96, 2919.71] below |
| G-E-wrn-1600x10 | real_redesign/*:runs vs real/*:runs | snapshot | warm_read_nochange | 1600x10 | 3416381.11 [1703478.42, -] below | 253380.04 [249152.34, 255513.90] below | 18448604.00 [15200411.64, 20995642.50] best | 55987.94 [43832.65, 75796.77] best | 23321.74 [14492.85, 59424.37] below | 15125.51 [10222.02, 19346.45] below |
| G-E-wrn-5000x1 | real_redesign/*:runs vs real/*:runs | snapshot | warm_read_nochange | 5000x1 | 1049325.26 [775098.90, -] below | 94975.16 [94341.29, 95359.19] below | 13469279.33 [9923450.00, 79463760.00] best | no cell | no cell | no cell |
| G-E-wrn-5000x10 | real_redesign/*:runs vs real/*:runs | snapshot | warm_read_nochange | 5000x10 | 11186033.55 [5509538.39, -] below | 982398.95 [976737.01, 987532.89] below | 53915343.60 [44929453.00, 67864739.00] best | no cell | no cell | no cell |
| G-E-wrn-16000x1 | real_redesign/*:runs vs real/*:runs | snapshot | warm_read_nochange | 16000x1 | 5271558.95 [2580812.12, -] below | 385986.64 [381844.39, 390253.46] below | 25907621.20 [20480494.54, 32221982.25] best | 82821.41 [36437.47, 97747.12] best | 36308.29 [21407.78, 83711.18] below | 24076.05 [15719.70, 31837.05] below |
| G-E-wrn-16000x10 | real_redesign/*:runs vs real/*:runs | snapshot | warm_read_nochange | 16000x10 | 27258183.61 [19545924.19, -] below | 3622331.01 [3555081.51, 3658280.44] below | 190699679.78 [143024759.83, 216214875.62] best | no cell | no cell | no cell |
| G-E-wrp-160x1 | real_redesign/*:runs vs real/*:runs | snapshot | write_replace_process | 160x1 | 1.08 [1.02, 1.11] below | 0.99 [0.93, 1.02] below | 1.64 [1.59, 1.67] best | no cell | no cell | no cell |
| G-E-wrp-160x10 | real_redesign/*:runs vs real/*:runs | snapshot | write_replace_process | 160x10 | 2.39 [2.16, 2.66] below | 2.81 [2.79, 2.85] below | 6.22 [5.98, 6.43] best | no cell | no cell | no cell |
| G-E-wrp-500x1 | real_redesign/*:runs vs real/*:runs | snapshot | write_replace_process | 500x1 | 1.23 [1.16, 1.34] below | 1.30 [1.29, 1.31] below | 3.06 [2.97, 3.15] best | no cell | no cell | no cell |
| G-E-wrp-500x10 | real_redesign/*:runs vs real/*:runs | snapshot | write_replace_process | 500x10 | 3.40 [3.19, 3.62] below | 4.15 [4.11, 4.20] below | 119.18 [110.11, 125.60] best | no cell | no cell | no cell |
| G-E-wrp-1600x1 | real_redesign/*:runs vs real/*:runs | snapshot | write_replace_process | 1600x1 | 1.37 [1.27, 1.45] below | 1.48 [1.47, 1.50] below | 5.50 [5.33, 36.50] best | no cell | no cell | no cell |
| G-E-wrp-1600x10 | real_redesign/*:runs vs real/*:runs | snapshot | write_replace_process | 1600x10 | 3.53 [3.42, 3.65] below | 5.41 [5.37, 5.43] below | 31.23 [27.47, 34.48] best | no cell | no cell | no cell |
| G-E-wrp-5000x1 | real_redesign/*:runs vs real/*:runs | snapshot | write_replace_process | 5000x1 | 1.34 [1.29, 1.39] below | 1.55 [1.54, 1.55] below | 50.80 [37.23, 52.59] best | no cell | no cell | no cell |
| G-E-wrp-5000x10 | real_redesign/*:runs vs real/*:runs | snapshot | write_replace_process | 5000x10 | 3.76 [3.58, 3.81] below | 4.86 [4.84, 4.88] below | 54.53 [49.56, 60.65] best | no cell | no cell | no cell |
| G-E-wrp-16000x1 | real_redesign/*:runs vs real/*:runs | snapshot | write_replace_process | 16000x1 | 1.38 [1.30, 1.51] below | 1.49 [1.49, 1.49] below | 11.45 [10.47, 12.18] best | no cell | no cell | no cell |
| G-E-wrp-16000x10 | real_redesign/*:runs vs real/*:runs | snapshot | write_replace_process | 16000x10 | 3.91 [3.71, 4.01] below | 4.78 [4.77, 4.79] below | 63.73 [57.24, 69.94] best | no cell | no cell | no cell |
<!-- /table:gain_e -->

### Median latency at 16k nodes, 10x history: the baseline and the redesign (the medians the gains divide)

<!-- table:latency -->
| row | datasets | read setting | path | reference (baseline; `full` of the same run on a runner) | redesign |
|:--|:--|:--|:--|:--|:--|
| T-A-mac-snr-16000x10 | real_redesign/mac:runs vs real/mac:runs | check_nodes | single_node_read | 826 ms | 143 ms |
| T-A-mac-wrn-16000x10 | real_redesign/mac:runs vs real/mac:runs | check_nodes | warm_read_nochange | 838 ms | 143 ms |
| T-A-mac-wrp-16000x10 | real_redesign/mac:runs vs real/mac:runs | check_nodes | write_replace_process | 894 ms | 223 ms |
| T-A-dlb2-snr-16000x10 | real_redesign/dlb2:runs vs real/dlb2:runs | check_nodes | single_node_read | 617 ms | 121 ms |
| T-A-dlb2-wrn-16000x10 | real_redesign/dlb2:runs vs real/dlb2:runs | check_nodes | warm_read_nochange | 618 ms | 121 ms |
| T-A-dlb2-wrp-16000x10 | real_redesign/dlb2:runs vs real/dlb2:runs | check_nodes | write_replace_process | 772 ms | 275 ms |
| T-A-macos-snr-16000x1 | real_redesign/ci/macos:runs vs real_redesign/ci/macos:runs (full) | check_nodes | single_node_read | 167 ms | 112 ms |
| T-A-macos-wrn-16000x1 | real_redesign/ci/macos:runs vs real_redesign/ci/macos:runs (full) | check_nodes | warm_read_nochange | 178 ms | 104 ms |
| T-A-macos-wrp-16000x1 | real_redesign/ci/macos:runs vs real_redesign/ci/macos:runs (full) | check_nodes | write_replace_process | - | - |
| T-A-ubuntu-snr-16000x1 | real_redesign/ci/ubuntu:runs vs real_redesign/ci/ubuntu:runs (full) | check_nodes | single_node_read | 116 ms | 56.4 ms |
| T-A-ubuntu-wrn-16000x1 | real_redesign/ci/ubuntu:runs vs real_redesign/ci/ubuntu:runs (full) | check_nodes | warm_read_nochange | 116 ms | 56.6 ms |
| T-A-ubuntu-wrp-16000x1 | real_redesign/ci/ubuntu:runs vs real_redesign/ci/ubuntu:runs (full) | check_nodes | write_replace_process | - | - |
| T-A-windows-snr-16000x1 | real_redesign/ci/windows:runs vs real_redesign/ci/windows:runs (full) | check_nodes | single_node_read | 491 ms | 18.9 ms |
| T-A-windows-wrn-16000x1 | real_redesign/ci/windows:runs vs real_redesign/ci/windows:runs (full) | check_nodes | warm_read_nochange | 486 ms | 18.3 ms |
| T-A-windows-wrp-16000x1 | real_redesign/ci/windows:runs vs real_redesign/ci/windows:runs (full) | check_nodes | write_replace_process | - | - |
| T-B-mac-snr-16000x10 | real_redesign/mac:runs vs real/mac:runs | notify | single_node_read | 826 ms | 41 ns |
| T-B-mac-wrn-16000x10 | real_redesign/mac:runs vs real/mac:runs | notify | warm_read_nochange | 838 ms | 41 ns |
| T-B-mac-wrp-16000x10 | real_redesign/mac:runs vs real/mac:runs | notify | write_replace_process | 894 ms | 222 ms |
| T-B-dlb2-snr-16000x10 | real_redesign/dlb2:runs vs real/dlb2:runs | notify | single_node_read | 617 ms | 196 ns |
| T-B-dlb2-wrn-16000x10 | real_redesign/dlb2:runs vs real/dlb2:runs | notify | warm_read_nochange | 618 ms | 170 ns |
| T-B-dlb2-wrp-16000x10 | real_redesign/dlb2:runs vs real/dlb2:runs | notify | write_replace_process | 772 ms | 151 ms |
| T-B-macos-snr-16000x1 | real_redesign/ci/macos:runs vs real_redesign/ci/macos:runs (full) | notify | single_node_read | 167 ms | 2.48 us |
| T-B-macos-wrn-16000x1 | real_redesign/ci/macos:runs vs real_redesign/ci/macos:runs (full) | notify | warm_read_nochange | 178 ms | 2.42 us |
| T-B-macos-wrp-16000x1 | real_redesign/ci/macos:runs vs real_redesign/ci/macos:runs (full) | notify | write_replace_process | - | - |
| T-B-ubuntu-snr-16000x1 | real_redesign/ci/ubuntu:runs vs real_redesign/ci/ubuntu:runs (full) | notify | single_node_read | 116 ms | 3.31 us |
| T-B-ubuntu-wrn-16000x1 | real_redesign/ci/ubuntu:runs vs real_redesign/ci/ubuntu:runs (full) | notify | warm_read_nochange | 116 ms | 3.31 us |
| T-B-ubuntu-wrp-16000x1 | real_redesign/ci/ubuntu:runs vs real_redesign/ci/ubuntu:runs (full) | notify | write_replace_process | - | - |
| T-B-windows-snr-16000x1 | real_redesign/ci/windows:runs vs real_redesign/ci/windows:runs (full) | notify | single_node_read | 491 ms | 21.1 us |
| T-B-windows-wrn-16000x1 | real_redesign/ci/windows:runs vs real_redesign/ci/windows:runs (full) | notify | warm_read_nochange | 486 ms | 20.9 us |
| T-B-windows-wrp-16000x1 | real_redesign/ci/windows:runs vs real_redesign/ci/windows:runs (full) | notify | write_replace_process | - | - |
| T-E-mac-snr-16000x10 | real_redesign/mac:runs vs real/mac:runs | snapshot | single_node_read | 826 ms | 41 ns |
| T-E-mac-wrn-16000x10 | real_redesign/mac:runs vs real/mac:runs | snapshot | warm_read_nochange | 838 ms | 30.8 ns |
| T-E-mac-wrp-16000x10 | real_redesign/mac:runs vs real/mac:runs | snapshot | write_replace_process | 894 ms | 228 ms |
| T-E-dlb2-snr-16000x10 | real_redesign/dlb2:runs vs real/dlb2:runs | snapshot | single_node_read | 617 ms | 194 ns |
| T-E-dlb2-wrn-16000x10 | real_redesign/dlb2:runs vs real/dlb2:runs | snapshot | warm_read_nochange | 618 ms | 170 ns |
| T-E-dlb2-wrp-16000x10 | real_redesign/dlb2:runs vs real/dlb2:runs | snapshot | write_replace_process | 772 ms | 162 ms |
| T-E-bicmsi-snr-16000x10 | real_redesign/bicmsi:runs vs real/bicmsi:runs | snapshot | single_node_read | 43.5 s | 400 ns |
| T-E-bicmsi-wrn-16000x10 | real_redesign/bicmsi:runs vs real/bicmsi:runs | snapshot | warm_read_nochange | 42.9 s | 225 ns |
| T-E-bicmsi-wrp-16000x10 | real_redesign/bicmsi:runs vs real/bicmsi:runs | snapshot | write_replace_process | 43.9 s | 689 ms |
| T-E-macos-snr-16000x1 | real_redesign/ci/macos:runs vs real_redesign/ci/macos:runs (full) | snapshot | single_node_read | 167 ms | 2.15 us |
| T-E-macos-wrn-16000x1 | real_redesign/ci/macos:runs vs real_redesign/ci/macos:runs (full) | snapshot | warm_read_nochange | 178 ms | 2.15 us |
| T-E-macos-wrp-16000x1 | real_redesign/ci/macos:runs vs real_redesign/ci/macos:runs (full) | snapshot | write_replace_process | - | - |
| T-E-ubuntu-snr-16000x1 | real_redesign/ci/ubuntu:runs vs real_redesign/ci/ubuntu:runs (full) | snapshot | single_node_read | 116 ms | 3.31 us |
| T-E-ubuntu-wrn-16000x1 | real_redesign/ci/ubuntu:runs vs real_redesign/ci/ubuntu:runs (full) | snapshot | warm_read_nochange | 116 ms | 3.2 us |
| T-E-ubuntu-wrp-16000x1 | real_redesign/ci/ubuntu:runs vs real_redesign/ci/ubuntu:runs (full) | snapshot | write_replace_process | - | - |
| T-E-windows-snr-16000x1 | real_redesign/ci/windows:runs vs real_redesign/ci/windows:runs (full) | snapshot | single_node_read | 491 ms | 21.1 us |
| T-E-windows-wrn-16000x1 | real_redesign/ci/windows:runs vs real_redesign/ci/windows:runs (full) | snapshot | warm_read_nochange | 486 ms | 20.2 us |
| T-E-windows-wrp-16000x1 | real_redesign/ci/windows:runs vs real_redesign/ci/windows:runs (full) | snapshot | write_replace_process | - | - |
<!-- /table:latency -->

### Drift control

Today's path in the new build, against the baseline, at the 1.6k cells: the build should not have drifted. On the runners this is the one place the baseline's CI runs are used, and only as this check.

### Drift control: today's path in the new build against the baseline (1.0 = no drift)

<!-- table:control -->
| row | datasets | path | nodes x history | ratio | 95% CI | 1.0 is | baseline clusters | redesign clusters |
|:--|:--|:--|:--|:--|:--|:--|:--|:--|
| C-mac-snr-1600x1 | real_redesign/mac:runs vs real/mac:runs | single_node_read | 1600x1 | 1.30 | [1.19, 1.42] | outside | 16 | 10 |
| C-mac-snr-1600x10 | real_redesign/mac:runs vs real/mac:runs | single_node_read | 1600x10 | 1.09 | [1.06, 1.12] | outside | 16 | 10 |
| C-mac-wrn-1600x1 | real_redesign/mac:runs vs real/mac:runs | warm_read_nochange | 1600x1 | 1.27 | [1.18, 1.43] | outside | 16 | 10 |
| C-mac-wrn-1600x10 | real_redesign/mac:runs vs real/mac:runs | warm_read_nochange | 1600x10 | 1.10 | [1.06, 1.13] | outside | 16 | 10 |
| C-mac-wrp-1600x1 | real_redesign/mac:runs vs real/mac:runs | write_replace_process | 1600x1 | 1.10 | [1.09, 1.13] | outside | 16 | 10 |
| C-mac-wrp-1600x10 | real_redesign/mac:runs vs real/mac:runs | write_replace_process | 1600x10 | 1.11 | [1.09, 1.15] | outside | 16 | 10 |
| C-dlb2-snr-1600x1 | real_redesign/dlb2:runs vs real/dlb2:runs | single_node_read | 1600x1 | 0.98 | [0.98, 0.99] | outside | 16 | 10 |
| C-dlb2-snr-1600x10 | real_redesign/dlb2:runs vs real/dlb2:runs | single_node_read | 1600x10 | 0.99 | [0.98, 0.99] | outside | 16 | 10 |
| C-dlb2-wrn-1600x1 | real_redesign/dlb2:runs vs real/dlb2:runs | warm_read_nochange | 1600x1 | 0.98 | [0.98, 0.98] | outside | 16 | 10 |
| C-dlb2-wrn-1600x10 | real_redesign/dlb2:runs vs real/dlb2:runs | warm_read_nochange | 1600x10 | 0.99 | [0.98, 0.99] | outside | 16 | 10 |
| C-dlb2-wrp-1600x1 | real_redesign/dlb2:runs vs real/dlb2:runs | write_replace_process | 1600x1 | 1.00 | [0.99, 1.00] | outside | 16 | 10 |
| C-dlb2-wrp-1600x10 | real_redesign/dlb2:runs vs real/dlb2:runs | write_replace_process | 1600x10 | 0.99 | [0.99, 0.99] | outside | 16 | 10 |
| C-bicmsi-snr-1600x1 | real_redesign/bicmsi:runs vs real/bicmsi:runs | single_node_read | 1600x1 | 0.86 | [0.11, 7.47] | within | 16 | 10 |
| C-bicmsi-snr-1600x10 | real_redesign/bicmsi:runs vs real/bicmsi:runs | single_node_read | 1600x10 | 1.04 | [0.96, 1.10] | within | 16 | 10 |
| C-bicmsi-wrn-1600x1 | real_redesign/bicmsi:runs vs real/bicmsi:runs | warm_read_nochange | 1600x1 | 1.08 | [0.15, 8.14] | within | 16 | 10 |
| C-bicmsi-wrn-1600x10 | real_redesign/bicmsi:runs vs real/bicmsi:runs | warm_read_nochange | 1600x10 | 0.94 | [0.90, 1.02] | within | 16 | 10 |
| C-bicmsi-wrp-1600x1 | real_redesign/bicmsi:runs vs real/bicmsi:runs | write_replace_process | 1600x1 | 1.01 | [0.98, 6.69] | within | 16 | 10 |
| C-bicmsi-wrp-1600x10 | real_redesign/bicmsi:runs vs real/bicmsi:runs | write_replace_process | 1600x10 | 0.94 | [0.87, 1.01] | within | 16 | 10 |
| C-macos-snr-1600x1 | real_redesign/ci/macos:runs vs real/ci/macos:runs | single_node_read | 1600x1 | 1.01 | [0.51, 1.37] | within | 9 | 9 |
| C-macos-snr-1600x10 | real_redesign/ci/macos:runs vs real/ci/macos:runs | single_node_read | 1600x10 | 1.24 | [0.86, 1.39] | within | 9 | 9 |
| C-macos-wrn-1600x1 | real_redesign/ci/macos:runs vs real/ci/macos:runs | warm_read_nochange | 1600x1 | 0.99 | [0.63, 1.21] | within | 9 | 9 |
| C-macos-wrn-1600x10 | real_redesign/ci/macos:runs vs real/ci/macos:runs | warm_read_nochange | 1600x10 | 1.13 | [0.81, 1.35] | within | 9 | 9 |
| C-ubuntu-snr-1600x1 | real_redesign/ci/ubuntu:runs vs real/ci/ubuntu:runs | single_node_read | 1600x1 | 1.14 | [0.75, 1.72] | within | 9 | 9 |
| C-ubuntu-snr-1600x10 | real_redesign/ci/ubuntu:runs vs real/ci/ubuntu:runs | single_node_read | 1600x10 | 1.06 | [0.71, 1.41] | within | 9 | 9 |
| C-ubuntu-wrn-1600x1 | real_redesign/ci/ubuntu:runs vs real/ci/ubuntu:runs | warm_read_nochange | 1600x1 | 1.09 | [0.75, 1.70] | within | 9 | 9 |
| C-ubuntu-wrn-1600x10 | real_redesign/ci/ubuntu:runs vs real/ci/ubuntu:runs | warm_read_nochange | 1600x10 | 1.03 | [0.73, 1.44] | within | 9 | 9 |
| C-windows-snr-1600x1 | real_redesign/ci/windows:runs vs real/ci/windows:runs | single_node_read | 1600x1 | 1.42 | [0.99, 1.65] | within | 9 | 9 |
| C-windows-snr-1600x10 | real_redesign/ci/windows:runs vs real/ci/windows:runs | single_node_read | 1600x10 | 1.36 | [0.90, 1.59] | within | 9 | 9 |
| C-windows-wrn-1600x1 | real_redesign/ci/windows:runs vs real/ci/windows:runs | warm_read_nochange | 1600x1 | 1.41 | [0.96, 1.69] | within | 9 | 9 |
| C-windows-wrn-1600x10 | real_redesign/ci/windows:runs vs real/ci/windows:runs | warm_read_nochange | 1600x10 | 1.40 | [1.00, 1.49] | within | 9 | 9 |
<!-- /table:control -->

## Concurrency

The redesign changed who holds the writer's lock. The lock-trace rerun (`engine.*` rows of `stages.csv`) covers the cells with a writer at 16 000 x 10x, three runs per cell and four cells per host.

### Writer's lock, from the lock-trace rerun (cells with a writer at 16k nodes, 10x history)

<!-- table:conc -->
| row | dataset | path | runs | failed runs | longest writer lock wait | runs with a wait over 1 ms | writer locks taken | builds installed | builds dropped | builds busy | reopens |
|:--|:--|:--|:--|:--|:--|:--|:--|:--|:--|:--|:--|
| K-mac-procs_p16_w1 | real_redesign/mac:runs | conc_procs_p16_w1 | 3 | 0 | 3.58 us | 0 | 108 | 0 | 0 | 0 | 48 |
| K-mac-procs_p1_w1 | real_redesign/mac:runs | conc_procs_p1_w1 | 3 | 0 | 7.12 us | 0 | 108 | 0 | 0 | 0 | 2 |
| K-mac-procs_p30_w1 | real_redesign/mac:runs | conc_procs_p30_w1 | 3 | 0 | 59 ms | 1 | 108 | 0 | 0 | 0 | 4 |
| K-mac-procs_p4_w1 | real_redesign/mac:runs | conc_procs_p4_w1 | 3 | 0 | 6.71 us | 0 | 108 | 0 | 0 | 0 | 9 |
| K-dlb2-procs_p16_w1 | real_redesign/dlb2:runs | conc_procs_p16_w1 | 3 | 0 | 4.93 us | 0 | 108 | 0 | 0 | 0 | 20 |
| K-dlb2-procs_p1_w1 | real_redesign/dlb2:runs | conc_procs_p1_w1 | 3 | 0 | 5.88 us | 0 | 108 | 0 | 0 | 0 | 1 |
| K-dlb2-procs_p30_w1 | real_redesign/dlb2:runs | conc_procs_p30_w1 | 3 | 0 | 4.71 us | 0 | 108 | 0 | 0 | 0 | 33 |
| K-dlb2-procs_p4_w1 | real_redesign/dlb2:runs | conc_procs_p4_w1 | 3 | 0 | 5.92 us | 0 | 108 | 0 | 0 | 0 | 9 |
| K-bicmsi-procs_p16_w1 | real_redesign/bicmsi:runs | conc_procs_p16_w1 | 3 | 0 | 56.3 us | 0 | 108 | 0 | 0 | 0 | 33 |
| K-bicmsi-procs_p1_w1 | real_redesign/bicmsi:runs | conc_procs_p1_w1 | 3 | 0 | 57.7 us | 0 | 108 | 0 | 0 | 0 | 1 |
| K-bicmsi-procs_p30_w1 | real_redesign/bicmsi:runs | conc_procs_p30_w1 | 3 | 0 | 52.9 us | 0 | 108 | 0 | 0 | 0 | 20 |
| K-bicmsi-procs_p4_w1 | real_redesign/bicmsi:runs | conc_procs_p4_w1 | 3 | 0 | 47.1 us | 0 | 108 | 0 | 0 | 0 | 9 |
<!-- /table:conc -->

Reopens are the sum over the cell's runs. The open findings, one line each (reports 10 and 11, "Residuals"):

- the polled lock is unfair;
- the builder's own call blocks for the whole build;
- a writer's own full publish holds the lock;
- the opener waits on a live but stuck builder with no bound;
- a build during a half-applied multi-file write (diagnostics unverified);
- the lock holder's host is "unknown" when HOSTNAME or COMPUTERNAME is unset;
- a patch that edits records reads them under the patch lock (since `af514617`, creates and deletes are seen first, from stats);
- one Mac run with 30 readers had a long writer wait (the `runs with a wait over 1 ms` column of K-mac-procs_p30_w1);
- reopens with no rebuild (cause unverified; likely the bench's restore between cells);
- late FSEvents at the macOS bench's preparation (`settle_copy`).

## Windows at 16 000 x 10x

bic-msi's probes at the reference size (ruling Q7: 16 000 x 10x is the reference on Windows too), under `snapshot`, three runs, profile on, shown with the existing stage-share and P3 tables beside the baseline's 1.6k values. R07 derived these costs from the 1.6k baseline (a node stat of about 2.8 s and `list_with_meta` of about 0.46 s); the table below is measured, so measured replaces derived: the two agree closely for both. The spread inside single runs is part of the result. `list_stat_nodes` has one run near 0.4 s against two near 2.8 s, and `list_only` has one run where the harness chose k=10 (about 95 ms) against two near 0.46 s with k=3. No full-path stage-share cell ran at this size, so the shares are those of the snapshot's two read cells; the read after a change spends most of its time rebuilding the reverse index.

### P1 exploratory: exclusive stage shares at 16k nodes, bicmsi

<!-- table:red_p1_bicmsi -->
| row | dataset | path | nodes x history | clusters | stages at 10% or more [95% CI] | unattributed | closure gap | G7 cover null/effect (nominal 0.95) |
|:--|:--|:--|:--|:--|:--|:--|:--|:--|
| P1-bicmsi-single_node_read-16000x10 | real_redesign/bicmsi:runs | single_node_read | 16000x10 | 3 | cached.read 41% [39%, 43%] | 59.2% | 60.87% | - |
| P1-bicmsi-warm_read_after_change-16000x10 | real_redesign/bicmsi:runs | warm_read_after_change | 16000x10 | 3 | entries.build.reverse 66% [65%, 67%]; entries.build.amendments 11% [10%, 12%] | 0.0% | 0.00% | - |
<!-- /table:red_p1_bicmsi -->

### P3 exploratory: the ceilings beside today's cost, bicmsi

<!-- table:red_p3_bicmsi -->
| row | dataset | ceiling | nodes x history | ceiling (per iteration) | 95% CI (3 runs) | today's path | today | today / ceiling | 2x or more |
|:--|:--|:--|:--|:--|:--|:--|:--|:--|:--|
| P3-bicmsi-list_only-16000x10 | real_redesign/bicmsi:runs | list_only | 16000x10 | 459 ms | [94.9 ms, 481 ms] | warm_read_nochange: no kept run | - | - | - |
| P3-bicmsi-list_stat_nodes-16000x10 | real_redesign/bicmsi:runs | list_stat_nodes | 16000x10 | 2.77 s | [393 ms, 2.95 s] | warm_read_nochange: no kept run | - | - | - |
| P3-bicmsi-list_with_meta-16000x10 | real_redesign/bicmsi:runs | list_with_meta | 16000x10 | 440 ms | [439 ms, 448 ms] | warm_read_nochange: no kept run | - | - | - |
| P3-bicmsi-plan_batch-16000x10 | real_redesign/bicmsi:runs | plan_batch | 16000x10 | no kept run | - | - | - | - | - |
| P3-bicmsi-read_unchecked-16000x10 | real_redesign/bicmsi:runs | read_unchecked | 16000x10 | no kept run | - | - | - | - | - |
| P3-bicmsi-reverse_index_incremental-16000x10 | real_redesign/bicmsi:runs | reverse_index_incremental | 16000x10 | no kept run | - | - | - | - | - |
| P3-bicmsi-stat_by_name-16000x10 | real_redesign/bicmsi:runs | stat_by_name | 16000x10 | 38.1 s | [37.2 s, 59.1 s] | warm_read_nochange: no kept run | - | - | - |
<!-- /table:red_p3_bicmsi -->

### P3 exploratory: the ceilings beside today's cost, bicmsi

<!-- table:base_p3_bicmsi -->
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
<!-- /table:base_p3_bicmsi -->

### Windows reference: the ceilings measured at 16k x 10x beside 1.6k x 10x (3 runs; the last column is each run, sorted)

<!-- table:windows_ref -->
| row | datasets | ceiling | 1600x10 (baseline) | 16000x10 (measured) | ratio | each run (median, k) |
|:--|:--|:--|:--|:--|:--|:--|
| WR-list_only | real/bicmsi:runs vs real_redesign/bicmsi:runs (bicmsi16k) | list_only | 9.02 ms | 459 ms | 51.0x | 94.9 ms (k=10), 459 ms (k=3), 481 ms (k=3) |
| WR-list_stat_nodes | real/bicmsi:runs vs real_redesign/bicmsi:runs (bicmsi16k) | list_stat_nodes | 277 ms | 2.77 s | 10.0x | 393 ms (k=3), 2.77 s (k=3), 2.95 s (k=3) |
| WR-stat_by_name | real/bicmsi:runs vs real_redesign/bicmsi:runs (bicmsi16k) | stat_by_name | 4.11 s | 38.1 s | 9.3x | 37.2 s (k=1), 38.1 s (k=1), 59.1 s (k=1) |
| WR-list_with_meta | real/bicmsi:runs vs real_redesign/bicmsi:runs (bicmsi16k) | list_with_meta | 45.9 ms | 440 ms | 9.6x | 439 ms (k=3), 440 ms (k=3), 448 ms (k=3) |
<!-- /table:windows_ref -->


## What is inconclusive

- Every read-slope cell whose median is 0 at a size (Mac under B and E): no slope, shown as not estimable (slopes table).
- Every ratio whose redesign time is at the clock's floor: the number is a bound set by the clock and the lookup, not a gain (latency table).
- The Linux runner's read slopes under B and E: the interval is wide (nine replicates on a shared runner), so no verdict (L-B-ubuntu, L-E-ubuntu).
- A and B over A on bic-msi itself (the Windows lab host); the hosted Windows runner stands in, per-OS only.
- Fewer than five clusters: the concurrent cells (three runs) are marked `!` and are not read as results; so are bic-msi's probes (three runs, one with a different k).
- Drift: the Mac's control is outside 1.0 (control table), so its gains carry that bias; Linux and Windows hold, and the runners' controls are within.

## Steering questions

- [now] The open line is the read after a change and the write (the two notices). Do they enter the mix now, or is the mix chosen on the warm read and the fleet result alone?
- [next run] The Mac's control cells are faster than the baseline's (control table). Is the new build's cost the cause, or the host's state on 2026-12-11?
- [next run] bic-msi's probes are three runs with a run at another k. Repeat `list_only` and `list_stat_nodes` at the reference size before they are quoted as more than the derived values they confirm?

## Figures

Per kept setting (A, B, E) the study's latency figure (fitted lines on the log-log points, error bars, the b = 0.1 reference) and reads/s figure, and one figure of the gain against size with a line fitted on the log-log points and the 2x rule dashed (amendment A5): `crates/rdm-bench/study/figures/redesign/`.

- `figures/redesign/latency_loglog_{A,B,E}.png`: latency against files per setting.
- `figures/redesign/reads_per_s_{A,B,E}.png`: reads/s against T and P with the 300 line.
- `figures/redesign/gain_vs_size.png`: the gain of each setting over the baseline against size, per path and history.

## Pointers

- Notices: `09-notice_derived_views_after_change_v0.md`, `09-notice_tree_rev_per_write_v0.md`; CI rerun: `leaves/rerun_ci/01-report.md`
- Direction: `07-architecture_read_path_v0.md` (R07); gates: `08-design_redesign_experiments_v0.md` (R08); concurrency: `10-architecture_concurrency_model_v0.md`, `11-design_offlock_rebuild_v0.md`; baseline: `06-findings_baseline_v0.md` (R06)
- Data: `crates/rdm-bench/study/data/real_redesign/` (including `ci/` and `bicmsi16k/`), `crates/rdm-bench/study/data/real/`
- Script: `crates/rdm-bench/study/regenerate_findings.py`; the gain lens: `leaves/analysis_gain_lens/`; this leaf's plan: `leaves/findings_redesign/00-plan.md`
