# Pilot on the A2 harness: findings (P7 exploratory)

---
type: findings
topic: rdm_read_path_efficiency/leaves/pilot
date: 2026-12-08
version: v0
prior-version: __reports__/rdm_read_path_efficiency/leaves/pilot/00-report_harness_3c72738.md (old harness, never pooled)
key-metric: proposed n per cell: 16 runs (prior: 10 start, delta: +6)
decision-required: none
---

Harness `d5ce18a82035` (the A2 tip `d5ce18a8`; the pilot branch adds data only). Release builds, both profiles, built with `RDM_BENCH_SHA` and `RDM_BENCH_RUSTC` set, copied to `rdm-bench-d5ce18a82035-{on,off}` on each host. Nothing in `crates/` was patched. Every number below is from `crates/rdm-bench/study/data/pilot/<host>/` (rows, logs). P7 is exploratory. The n was agreed by Eliott on 2026-12-08 (manifest entry `n_agreed`); the minimum detectable slope and the CI decision are proposals.

## Headline Result

metric: proposed runs per cell, 16k battery cells
value: 16
unit: runs per size (cluster = run)
prior: 10 (starting point of R01)
direction: up

Inputs: slope target b = 0.05 against the line 0.1 (the redesign's "support" case), spread = upper 95% limit of sd(ln) of the per-run median of the 16k aged warm read, worst host (Mac) 0.0347. The minimum detectable slope at n = 16 is 0.0926 on the Mac (0.0932 on bic-msi, 0.0989 on dlb2).

## Hosts

| | Mac | dlb2 | bic-msi |
|:--|:--|:--|:--|
| OS, FS, CPU | macOS 26.7, APFS, M3 Pro | Ubuntu, kernel 7.0.0-42, ext4, i9-10940X | Windows 11, NTFS, i7-12700H |
| Antivirus | CrowdStrike Falcon (IT-managed, untouched); `av_state` na | none; `av_state` na | CrowdStrike Falcon active (IT-managed, untouched), Defender real-time protection off; `av_state` off (the dictionary's Defender value) |
| Load covariate | `load_avg_1m` 2.4 to 4.2 (other agents) | `load_avg_1m` about 1 | `cpu_busy_pct` 1 to 7 |
| Window cells | `--window-s 2` on every host (the pilot needs a row, not a rate) | same | same |

## Results Tables

### Controls

| Control (limit) | Mac | dlb2 | bic-msi |
|:--|:--|:--|:--|
| Planted 50 us per `stat`, **matrix cell** `control_planted_stat` (within 5%) | **FAIL**: +24 ns per stat (base 2 020, planted 2 044) | **FAIL**: +9.5 ns (920 to 930) | **FAIL**: +18.9 us (190.8 to 209.6 us; noise, not a plant, see Finding 1) |
| Planted 50 us per `stat`, through `cell` (profile-on, 5 + 5 runs, `load_file.stat`) | +50.52 us at 1600x10 (+1.05%), +50.36 us at 160x10 (+0.73%): pass | +50.21 us (+0.41%), +50.17 us (+0.35%): pass | +54.6 us at 1600x10 (base 193.0 us, planted 247.6 us; 4 base + 5 planted runs): **+9.3%, outside 5%** (the stat of this host spreads 189 to 212 us run to run); at 160x10 +192.9 us (base 28 to 49 us, planted 240 to 266 us: the base stat is 4 to 7 times cheaper on a 20 800-stat read of a small tree, so the delay is not additive there) |
| In-process planted tests (`seams`, release) | 160x1 -0.16%, 160x10 +1.35%, positive control +0.30%: pass | -0.38%, +0.27%, +0.24%: pass | 160x1 **-5.62% (fail, limit 5%)**; the test stops there; positive control (10 400 stats) -1.69% / -1.70%: pass; closure 0.0000%; 3 of 4 tests pass |
| Profile on against off, `control_overhead` 1600x10, 10 + 10 runs, median of per-run medians (3%) | +1.08% [95% CI -0.86, +4.52]; wall +2.42% | **+5.10% [+4.51, +8.64]**; wall +5.37% | -2.58% [-11.58, +7.41] |
| Closure, exclusive + unattributed against wall (5%) | 0.0000% (5 runs) | 0.0000% | 0.0000% |
| `seams.py --data <host> --cells <host>/grid.csv --host <host>` | 9 of 9 pass | 9 of 9 pass | 9 of 9 pass |
| same with `--data-off` (adds `check_off`), per build directories | 10 of 10 pass | 10 of 10 pass | 10 of 10 pass |

### Profile overhead, per-run medians (ms), for telling cost from noise

| Host | on, 10 runs | off, 10 runs | load on / off (median) |
|:--|:--|:--|:--|
| Mac | 65.5 68.2 65.7 73.4 69.7 67.0 67.9 67.8 67.1 70.1 | 65.3 67.4 65.6 68.3 67.8 66.2 67.3 67.7 65.7 66.9 | 3.41 / 3.59 |
| dlb2 | 44.5 44.7 44.8 57.2 45.0 47.7 44.9 44.5 44.1 44.5 | 42.3 43.0 42.6 42.6 42.6 42.8 42.6 42.4 42.2 42.4 | 0.97 / 1.05 |
| bic-msi (s) | 4.24 4.22 3.93 4.63 4.61 4.69 4.80 4.86 4.11 4.08 | 4.79 4.74 4.52 4.72 4.54 4.55 4.30 4.05 3.98 4.88 | 3.71 / 2.88 (`cpu_busy_pct`) |

Bootstrap: 10 000 resamples of the runs of each build, the ratio of medians, percentile 95% CI, seed 20261204 (`ovh.py` in the scratchpad; the rows are in `runs.csv`).

### Spread (probe P7), `warm_read_nochange`, profile-off build, 10 runs, per-run median_ns

| Host | Size | median | min to max | sd(ln) | upper 95% limit |
|:--|:--|--:|:--|--:|--:|
| Mac | 1.6k aged | 67.46 ms | 65.29 to 68.87 | 0.0189 | 0.0311 |
| Mac | 16k aged | 772.0 ms | 745.1 to 799.4 | 0.0211 | 0.0347 |
| dlb2 | 1.6k aged | 42.52 ms | 42.35 to 43.11 | 0.0050 | 0.0083 |
| dlb2 | 16k aged | 608.8 ms | 606.4 to 613.3 | 0.0032 | 0.0053 |
| bic-msi | 1.6k aged | 4 727 ms | 4 430 to 5 198 | 0.0574 | 0.0944 |
| bic-msi | 16k aged | 44 153 ms | 43 363 to 45 718 | 0.0192 | 0.0316 |

`sizing.spread_upper_limit`, 9 degrees of freedom, level 0.95.

### Sizing from the upper limits (16k cell; slope over the five sizes; `sizing.size_runs`, `sizing.min_detectable_slope`)

| Host | upper limit | n for expected b = 0.05 (line 0.1) | n for expected b = 0 | min detectable slope at n = 16 | at n = 10 |
|:--|--:|--:|--:|--:|--:|
| Mac | 0.0347 | **16** | 4 | 0.0926 | 0.0906 |
| dlb2 | 0.0053 | 2 | 2 | 0.0989 | 0.0986 |
| bic-msi | 0.0316 | 13 | 4 | 0.0932 | 0.0915 |

Sensitivity (worst host, Mac; half-width of the 90% CI of the slope, and minimum detectable slope):

| n | 3 | 5 | 10 | 15 | 20 | 30 | 50 | 100 |
|:--|--:|--:|--:|--:|--:|--:|--:|--:|
| half-width | 0.0113 | 0.0088 | 0.0062 | 0.0051 | 0.0044 | 0.0036 | 0.0028 | 0.0020 |
| min detectable slope | 0.0829 | 0.0867 | 0.0906 | 0.0923 | 0.0934 | 0.0946 | 0.0958 | 0.0970 |

The target is a half-width of at most 10% of the distance between the expected slope and the line: 0.005 for b = 0.05. n = 15 gives 0.0051 and n = 16 gives 0.0049.

### Timer resolution (smallest non-zero step of `Instant`, 3 x 2 000 000 steps)

| Host | smallest step | median step | `now` + `elapsed` pair |
|:--|--:|--:|--:|
| Mac | 41 ns | 42 ns | 37.7 ns |
| dlb2 | 16 ns | 18 to 22 ns | 30.4 ns |
| bic-msi | 100 ns (QPC at 10 MHz) | 100 ns | 49.3 ns |

### Open and close cost (ns per block, release, `open_close_cost_ns`)

| Host | flat | nested | with bytes | track off |
|:--|--:|--:|--:|--:|
| Mac (this run; `seams` had 36.2) | 36.52 | 36.40 | 37.38 | 0.28 |
| dlb2 | 34.89 | 35.03 | 35.18 | 1.54 |
| bic-msi | 51.81 | 51.36 | 51.67 | 3.75 |

### Generation, pack, unpack (16k aged, 16 000 nodes, history 10: 208 000 files)

| Step | Where | Measured | Assumed (runtime table) |
|:--|:--|--:|--:|
| `generate`, sharded | Mac, load 11.4 at the start | wall 286.4 s (in-process 277.3 s), user 711 s + sys 342 s = 1 053 s CPU, peak RSS 1.43 GB, 813 MB on disk | none |
| `pack` | Mac, idle | 76.0 s; archive 38.2 MB | about 140 s (extrapolated) |
| `unpack` + SHA-256 + count + `hash_tree` + preflight + working copy | dlb2 | 10.33 s (`hash_tree` 5.13 us a file, working copy 2.92 s) | 249 s (4 min 9 s) |
| same | bic-msi | 2 007 s = 33.5 min (`hash_tree` 822.7 us a file, working copy 146.1 s) | 1 586 s (26 min 26 s) |

All ten masters: generation 3.3 s (160x1) to 286 s (16k x 10); the whole set on the Mac is 1.3 GB, packed 44.7 MB (`gen/`, `pack_mac2.log`). The Mac's `pack` of the same master took 141 to 146 s when the machine was loaded (an earlier, discarded pack that ran beside another job): the pack time moves with load by a factor of 2.

### Host probes (us per file) and the wide ceilings

| Probe | dlb2 | bic-msi |
|:--|--:|--:|
| create + set mtime | 23.1 | 5 671 |
| copy keeping mtimes, one thread / robocopy `/MT:8` | 43.5 / n/a | 8 066 / 350 |
| unpack, system tar | 15.6 | 2 459 |
| stat walk by path | 3.3 | 139.5 |
| read + SHA-256 | 11.5 | 661 |
| mtime kept to the ns through tar | yes | yes (tar, robocopy) |

Wide ceilings at 1.6k aged (1600x10; median of 5 runs; ns per file of the 20 800; `02-findings_windows_file_cost_v0.md` in brackets):

| Cell | Mac | dlb2 | bic-msi |
|:--|--:|--:|--:|
| `ceiling_list_only` | 404 [428] | 307 [243] | 2 343 [1 853] |
| `ceiling_list_with_meta` | 2 207 [1 388] | 852 [961] | 2 196 [1 226] |
| `ceiling_list_stat_nodes` (1 600 files; ms per iteration) | 3.01 ms | 1.54 ms | 37.1 ms |
| platform cell | `list_bulk_attr` 832 | `list_statx_loop` 800; `list_statx_uring` 1 235 | `stat_by_name` 186 173 [stat by path 234 973; probe 139 500] |
| `ceiling_decode_value` (ms for 1 000 records) | 17.06 | 19.46 | 137.2 |
| `ceiling_decode_value_mimalloc` | not run | 16.22 | not run |

Largest ratio to the Windows probe: 1.8x (`list_with_meta`), the others 1.3x or less; no gap beyond 2x. `ceiling_decode_value` goes through `Value`, so it is not the probe's `codec::decode` (Mac 17.1 us, 3.2x the probe's 5.4 us, and 2.9x on dlb2): compared by host ratio, bic-msi/Mac is 8.0x here and 7.5x in the probe. `list_statx_uring` is 1.5x slower than the plain `statx` loop on dlb2.

## Observations

| Signal | Baseline / Expected | Observed | Interpretation |
|:--|:--|:--|:--|
| Planted stat in the matrix | +50 us per stat | +24 ns Mac, +9.5 ns dlb2, +18.9 us bic-msi [source: `<host>/runs.csv`, `stages.csv`, `ctrl2.py`] | the cell does not plant (Finding 1); the bic-msi figure is its stat noise (base runs 188 to 212 us) |
| Planted stat through `cell` | +50 us | +50.2 to +50.5 us on Mac and dlb2 [source: `<host>/cellctl/`] | the instrument itself recovers the plant within 1.1% |
| Build overhead | 3% | dlb2 +5.1% with a CI wholly above 3% and load near 1; Mac and bic-msi CIs straddle 3% | a cost on dlb2, noise-dominated on the others (Finding 3) |
| Spread at 16k | the 1.6k spread of the first round: dlb2 0.0048, bic-msi 0.0784 | Mac 0.0211, dlb2 0.0032, bic-msi 0.0192 | the A2 harness (sessions, restore) cut bic-msi's 1.6k spread to 0.057 and its 16k spread is smaller than its 1.6k one |
| Unpack against the table | 249 s / 1 586 s | 10.3 s / 2 007 s | dlb2 24x faster than assumed; bic-msi 1.27x slower (tar.exe 5.7 ms a file under CrowdStrike) |
| Sampling profile of one read | `CountingFs` shares of the profile-off run | Mac: `stat` 49.7% of samples against 56.6% timed by `CountingFs`; listing (`getdirentries` + `open`) 15.4% against 16.3% [source: `mac/logs/sample.txt`, `cell.log`] | the in-process timers read about 7 points high on `stat` (38 ns of timer in a 1.4 us call is 2.6 points of it); the ranking agrees |

## Spread, timer, generation: conclusions

- **Spread.** bic-msi is the noisiest host at 1.6k (sd 0.057) but not at 16k. The sizing uses the 16k cell, where the three hosts are within 0.0053 to 0.0347 upper limit.
- **Timer.** The step is 100 ns at worst (bic-msi): a read under 1 us per run cannot be timed per iteration there; the batch (k iterations per run) is what `median_ns` records.
- **Generation.** 16k x 10x is 4.8 min of wall on a 12-core Mac and 17.6 min of CPU; shipping it is 38 MB.

## CI decision on the 16k x 10x cell (proposal, to be re-measured by `run_ci` on its first dispatch)

- Generating through the store costs 1 053 s of CPU on the Mac (an M3 Pro, 12 threads) and the job needs the three OS. A 4-vCPU runner gives at least 1 053 / 4 = 4.4 min on Linux and macOS if the shards scale.
- On Windows file creation costs 5.7 ms a file on bic-msi (4.0 ms in the earlier probe), so 208 000 files cost 20 min or more by creation alone, and unpacking took 33.5 min here. Each timed read of that master takes 44 s there, 10 to 16 runs of it and the restore walks come on top.
- Proposal: **CI keeps 16k x 10x on Linux and macOS; Windows drops it as `ci_budget`** (`matrix --skip <cell> --reason ci_budget`), and bic-msi carries that cell. `run_ci` may reverse this if its measured first dispatch fits the job's `timeout-minutes`.

## Findings (harness defects, surprises; nothing patched)

1. **The `session` path never plants the stat delay, so `control_planted_stat` in the matrix is not a control.** `main.rs` `session` builds `CountingFs::new()`; the `cell` path builds it with `.with_stat_delay(def.stat_delay_us)`. The matrix always runs sessions. Evidence: the planted cell's per-run medians equal the base cell's (Mac 66.5 to 67.6 ms against 65.9 to 68.8; dlb2 44.7 to 44.9 against 44.5 to 45.1) and its stat stage grew by 24 ns, 9.5 ns and 18.9 us (Mac, dlb2, bic-msi). Through `cell` the plant is recovered: Mac +50.52 us (1600x10) and +50.36 us (160x10), dlb2 +50.21 and +50.17 us, bic-msi +54.6 us at 1600x10 (+9.3%) and +192.9 us at 160x10, noise of the host's stat (see the controls table). A fix is one line in `session`; it needs a leaf (the coordinator proposes it). Evidence: `<host>/runs.csv`, `<host>/cellctl/*.txt`.
2. **`unpack` fails on Linux on an archive made on macOS.** `pack` on macOS (bsdtar) first wrote AppleDouble entries (`._name`; stopped with `COPYFILE_DISABLE=1`, archives repacked), and in both forms the archive lists every directory first with mode `dr-xr-xr-x`. GNU tar 1.35 then fails on the first file in the read-only directory: `tar: n160-h1-s20261204-gc6c094b823ae1805/_amendments/01M8Z5WM0GJV71SPVT9RZBE8FF.json: Cannot open: Permission denied` (hundreds of lines, `rdm-bench: tar failed`). With `--delay-directory-restore` the extraction passes, and the next step fails: `rdm-bench: .../masters/.unpack-n160-h10-...-251125/n160-h10-...: Permission denied (os error 13)`, because Linux refuses to rename a read-only directory to another parent (`unpack` assumes the extracted directory is still writable). **Shim used** (a script named `tar` first on `PATH` for the `unpack` runs only, kept out of the repo): `/usr/bin/tar --delay-directory-restore "$@"`, then, when the first argument is `-xzf`, `chmod -R u+w` on the `-C` directory. No host setting changed. Windows (tar.exe, bsdtar) needed none. Evidence: `dlb2/logs/unpack_stdout.log`, the first failing logs were discarded with the 33 MB of repeated lines.
3. **The profile-overhead control (3%) is red on dlb2.** 1600x10, 10 + 10 runs: median 44.76 ms on, 42.59 ms off, **+5.10% [95% CI +4.51, +8.64]**, wall +5.37% [+4.07, +8.67]; load 0.97 on and 1.05 off, so it is cost, not noise (the in-process `overhead_by_track` gives all-on over all-off +6.5% [+6.3, +6.5]; the first round saw +5.14%). Mac: +1.08% [-0.86, +4.52] (all-on over all-off in process +2.5%), load 3.4 and 3.6, inside the limit by its point estimate; bic-msi: -2.58% [-11.58, +7.41], runs of 3.9 to 4.9 s with 7% CV, which cannot separate 3% from zero. Per-run values are in the table above.
4. **Closure is exact (0.0000%)**, and `harness.over_coverage` is 0 in all rows: the closure control cannot fail on this input.
5. **A killed `ssh` does not stop a PowerShell script on bic-msi**: the loop that ran `unpack` for each archive survived and began the next one after I killed the child; `-EncodedCommand` is also the only way to run a multi-line script over ssh (a file is blocked by the execution policy, a multi-line `foreach` over stdin silently does nothing). Recorded in the notes of the run.
6. **`ceiling_list_stat_nodes` and `ceiling_list_only` on bic-msi have outliers** (405 ms against 36 to 37 ms; 8.6 to 52.7 ms): five runs are not enough to read a ceiling there; the 16k battery uses its own n.
7. **On bic-msi the planted-delay control does not recover 50 us even where it plants** (`cell` path, in-process test): +54.6 us (+9.3%) at 1600x10, +192.9 us at 160x10, and the in-process 160x1 test fails at -5.62% (the first round saw +20%, -50%, +389%); the larger in-process positive control passes at -1.7%. The host's `stat` costs 28 to 49 us on a small tree read back to back and 190 us on 1600x10, with run-to-run swings of 10%, so a 5% test on a 50 us delay needs more pairs than 5 + 5 there. Evidence: `bicmsi/cellctl/`, `bicmsi/logs/seamtest_controls.log`. A decision for the fix leaf: judge Windows by a larger positive control.
8. **`av_state` cannot say CrowdStrike**: the dictionary's `av_state` is Defender's real-time protection only; CrowdStrike Falcon on bic-msi and the Mac is named in the hosts table and the manifest description.

## Sampling cross-check

| Host | Tool | Result |
|:--|:--|:--|
| Mac | `sample` 6 s, 1 ms, on `warm_read_nochange` 1600x10, k = 600, profile-off build | 4 549 samples; `stat` 2 263 (49.7%), `getdirentries64` 489 (10.7%), `open` 211 (4.6%), `memchr` 381, `memcmp` 318. `CountingFs` of the same run: stat 17.0 s and list 4.9 s of a 30.0 s wall (56.6% and 16.3%). |
| dlb2 | `perf` | **cannot run**: `perf_event_paranoid` is 4 (no unprivileged event); `perf record` says `Failure to open event 'cpu/cycles/Pu'`, no sudo used. `strace -c -f` as a count cross-check only: 41 605 `statx` for 20 800 `Fs::stat` calls of the cell plus 20 800 of the run copy |
| bic-msi | WPR | **not completed.** The ssh session token on bic-msi is an administrator token (`IsInRole(Administrator)` true), so `wpr -start GeneralProfile -filemode` started without my elevating anything, which the brief did not expect. It was meant as a probe of "cannot run: why" and was left recording by my script for about 35 minutes; I cancelled it with `wpr -cancel` (`WPR is not recording`) and discarded the trace, and re-ran the 1600x10 `cell` control that overlapped it. No trace was analysed: there is no WPA on the host and a stack-sampled cross-check needs a trace viewer. Needs Eliott's word before a trace is taken on purpose. |

## Footprint: what is left on each host, and what I deleted

| Host | Left (kept for the runs) | Size | Deleted (all made by this leaf) |
|:--|:--|--:|:--|
| Mac | masters of the ten sizes in `scratchpad/pil2/home-mac/masters`; binaries `scratchpad/rdm-bench-d5ce18a82035-{on,off}` (3.7 and 3.6 MB); release target `scratchpad/rdm-bench-release` | masters 1.3 GB; target 129 MB | working copies and run dirs (916 MB), packed archives (43 MB), the source tarball, the old round's `rdm-bench-3c72738754a6-{on,off}` |
| dlb2 | masters in `~/rdm-bench-home/masters`; binaries `~/rdm-bench-d5ce18a82035-{on,off,uring,mimalloc}` (4.2 to 4.4 MB each); `~/rdm-bench-src` (build tree) and `~/rdm-bench-target` | home 1.4 GB (masters only; 2.8 GB with the working copies before cleanup); src 20 MB; target 165 MB | `~/rdm-bench-3c72738754a6-{off,on}` and the old `~/rdm-bench-home` (old round), working copies (1.4 GB), run and scratch dirs, packs (60 MB), `~/pil2` (logs, grids, probe scratch **and the tar shim, which sat at `~/pil2/shim/tar` and is gone**), `~/host_probe.py`, `~/timer_res.rs`, the source tarball and `rdm-build.sh`. Not mine and left: `~/gen16k/` (two 250-byte logs) and `~/gen16k_unix.sh` of the old round |
| bic-msi | masters in `%USERPROFILE%\rdm-bench-home\masters`; binaries `rdm-bench-d5ce18a82035-{on,off}.exe` (3.6 and 3.5 MB); `rdm-bench-src` (18.6 MB), `rdm-bench-target` (193.7 MB) | masters, file bytes: 16k x 10 100.5 MB (208 000 files), 5000 x 10 31.4 MB, 16k x 1 21.3 MB, 1600 x 10 10.0 MB, the rest under 7 MB each, 176 MB in all (clusters of 4 KB make the disk size larger) | working copies and run dirs (hundreds of thousands of files), packs, `pil2` (grids, logs, timer), the source tarball, `rdm-build.ps1`, `timer_res.rs`, the old round's `rdm-bench-3c72738754a6-{off,on}.exe` and `rdm-bench-home`. Not mine and left: `gen16k\` and `gen16k_win.ps1` of the old round |

dlb2's `~/rdm-fixes-src` and `~/rdm-fixes-target` belong to the A4 leaf and were not touched.

## Cost table re-fit (Step 2b, amendment A3)

Source of every number: the pilot's own rows (`data/pilot/{mac,dlb2,bicmsi}/runs.csv`, `stages.csv`, the `logs/matrix_{off,on}.log`, `spread.log` and `wide.log` of each host); nothing from `data/pilot/harness-3c72738/`. Reproduce with `python3 -I crates/rdm-bench/study/budget.py --pilot-check` (the table below) and `--print-measured --runs-dir HOST=data/pilot/HOST` (the rows).

### What the model lacked, and what was changed

| change in `budget.py` | why, with the evidence |
|:--|:--|
| `MEASURED` recomputed from the sessions harness's rows (16 000 x 10 warm read now measured: Mac 0.772 s, dlb2 0.609 s, bic-msi 44.2 s) | the first fit came from the old harness; bic-msi's 36 s owner datum is retired (measured 44.2 s, 23% above it) |
| a cold open per session group is paid once per run index, shared by the cells that still have that run | the model already counted the open per group (prepare = open + 2 warm reads) but divided it by the number of cells, so a group whose cells have different n (a battery cell of 16 beside probes of 3, `control_overhead` beside P1 reads) paid fewer opens than `session_plan` makes sessions |
| `COLD_OPEN_16K_AGED_S`: the open of a session at 16k aged, FITTED | the model's open at 16k was extrapolated from 1.6k (Mac 7.7 s, dlb2 4.1 s, bic-msi 78 s); the ten 16k sessions of each host's `spread` matrix cost (actual minus projected) / 10 more: Mac +26.1 s, dlb2 +0.63 s, bic-msi +142.7 s. Fitted opens: **Mac 33.8 s, dlb2 4.73 s, bic-msi 220.3 s** (the cost-model note assumed 6.0, 3.1, 159) |
| `WRITE_RUN_S`: fixed cost of one write run, FITTED | least squares of (actual minus projected) over the `on` and `off` matrices (25 and 5 write runs): **bic-msi 8.54 s; Mac 0, dlb2 0**, because the model already over-projects their write matrices (residual -14 s and -19 s on `on`) and a negative cost is not a cost |
| `--pilot-check`, `--battery-runs` default 16 | the check prints the table below; n = 16 (Eliott, 2026-12-08) |

### Projected against actual, every pilot matrix on every host

Actual is the binary's own wall clock (its printed ratio times its projection, recomputed with the table of that run), so it leaves out the preflight and the working copies. Window 2 s as the pilot ran (`--window-s 2`); the planted-stat control is priced without its delay, because the session path never planted it (Finding 1). "Then" is projected / actual of the first table, as the logs printed it.

| host | matrix | cells / runs | actual s | projected s | ratio | then |
|:--|:--|--:|--:|--:|--:|--:|
| Mac | off | 10 / 55 | 41.0 | 46.0 | 1.12 | 0.39 |
| Mac | on | 27 / 140 | 60.5 | 74.5 | 1.23 | 0.77 |
| Mac | spread (1.6k + 16k) | 2 / 20 | 411.4 | 411.1 | 1.00 (fitted) | 0.22 |
| Mac | wide | 5 / 25 | 7.0 | 7.3 | 1.04 | 0.012 |
| dlb2 | off | 10 / 55 | 29.1 | 34.3 | 1.18 | 0.41 |
| dlb2 | on | 27 / 140 | 41.0 | 59.7 | 1.46 | 0.95 |
| dlb2 | spread | 2 / 20 | 101.1 | 101.1 | 1.00 (fitted) | 0.59 |
| dlb2 | wide | 5 / 25 | 4.6 | 7.1 | **1.53** | 0.006 |
| bic-msi | off | 10 / 55 | 482.4 | 460.1 | 0.95 (write term) | 0.71 |
| bic-msi | on | 27 / 140 | 822.1 | 826.5 | 1.01 (write term) | 0.78 |
| bic-msi | spread | 2 / 20 | 4253.6 | 4253.5 | 1.00 (fitted) | 0.53 |
| bic-msi | wide | 5 / 25 | 118.7 | 162.1 | 1.37 | 0.0007 |

Eleven of twelve are within 1.5x either way. **One miss: dlb2 wide, 1.53x over** (7.1 s against 4.6 s, a few seconds on a 5-cell matrix). Nothing was tuned for it: the wide cells are priced as upper bounds (`ceiling_list_statx_loop` and `ceiling_stat_by_name` as the warm read's stat per file, `A` rows), and dlb2's stat is the cheapest of the three hosts. The model over-projects, which is the safe side.

What the table does not prove: the three `spread` rows are the anchor of the 16k open (ratio 1.00 by construction), and bic-msi `on` and `off` feed the one write parameter (two matrices, one parameter). The out-of-sample rows are Mac and dlb2 `off`, `on` and `wide`, and bic-msi `wide`.

### Findings

1. **The Mac's session open at 16k aged is 33.8 s, not the 6.0 s the cost model carried.** Cause not established. The Mac carried a load of 2 to 4 during `spread` (recorded in `runs.csv`). With the old extrapolated open the Mac's full matrix would project at 48 min instead of 1h38. The 16k open was measured only inside the spread sessions; a `cold_open` cell at 16k on the Mac would tell open from the rest of the session. **Measured by the coordinator, 2026-12-08 12:44 JST:** `matrix --host mac --cell cold_open --nodes 16000 --history 10 --runs 3` on the pilot's profile-on binary (`d5ce18a82035`) gave 30.74, 30.76 and 30.95 s (load_avg_1m 6.1, 5.0, 3.5; clonefile copies; signature ok); `time` gave 8.6 s user and 37.8 s system over the three opens. The open itself is about 31 s, so the fitted 33.8 s stands. The 6.0 s the cost model carried was the error, not the fit. The rows were not kept: they are probe rows outside the pilot's pooled datasets.
2. **bic-msi pays 8.5 s per write run that the Mac and dlb2 do not**, in the fit; the cause is not isolated (CrowdStrike on file creation is a candidate; `write_replace_process` at 160 fresh is 0.124 s in the new rows against 0.0145 s in the old harness's).
3. **bic-msi's full matrix is above its budget** (below).
4. **`matrix::tests::the_grid_has_its_cells_per_host_and_build` fails at n = 16** (`matrix.rs` line 2684 asserts `runs == 10` for the battery rows). It is a `.rs` file outside this leaf's paths; the fix is that line (`16` for `battery`, `10` for `ci`). Two tests of `tests/cells.rs` also fail (`the_planted_stat_control_and_the_cold_open_each_run_in_a_session_of_their_own`, which is Finding 1 of the controls, and `pack_unpack_keeps_nanosecond_mtimes`); neither reads `cost_table.csv` or `cells_expected.csv`, and I did not run them on the base to confirm they fail there. The other 44 + 41 + 38 + 3 tests pass.
5. `control_planted_stat` is priced with its 50 us per `stat` in the table (it is a control once the session path plants it); the pilot's rows measured it without.

### The full matrix at n = 16, per host

Battery rows (31 per host, with the SQ3 cell) and the two `control_overhead` rows run 16 times; probe and CI rows are unchanged (diff of `cells_expected.csv`: 99 rows changed, `battery` 31 and `control` 2 on each lab host, `10` to `16`; the 237 probe and other control rows of the lab hosts and the 560 CI rows are byte-identical).

| host | rows / runs | projected at n = 16 | n = 10 | budget (`default_max_hours`) | |
|:--|--:|--:|--:|--:|:--|
| Mac | 126 / 807 | **1h38** | 1h11 | 1 h | **above** |
| dlb2 | 128 / 813 | 40m09 | 32m20 | 1 h | within |
| bic-msi | 82 / 675 | **12h29** | 8h03 | 7.5 h | **above** (expected about 10 h) |

Where the hours are (family totals, both builds): Mac 46 min of `conc_procs` (the 30-reader pool opens a 16k master three times per run) and 22 min of writes; bic-msi 5h20 of `conc_procs`, 3h21 of writes and 1h37 each of warm read and single-node read (44 s a 16k iteration). On bic-msi the open fitted at 16k (220 s) is paid by every session at 16k, the largest single lever (with the model's old 78 s the total would be 8h32). On the pinned grid of `test_budget.py`, the SQ3 cell at n = 3 would bring bic-msi to 8h07 and the Mac to 1h04. Both are the coordinator's and Eliott's to decide; the leaf only reports them.

### Guards strengthened, and the mutants that turn them red

No test was added. `test_recommended_totals` now also pins the model to the second against each pilot matrix (`PILOT_PROJECTED`), and its totals, `test_sweep_rungs` and `test_grid_counts` carry the new values; `test_emit_grid_reproduces_cells_expected` passes on the regenerated file. Each mutant was applied to `budget.py`, the suite run, and the file restored.

| mutant | red tests |
|:--|:--|
| write-run term dropped from the setup | `test_recommended_totals`, `test_sweep_rungs` |
| 16k cold-open anchor dropped | `test_recommended_totals`, `test_sweep_rungs` |
| session share back to 1 / (cells of the group) | `test_recommended_totals`, `test_sweep_rungs` |
| write-run term paid by every cell, not the writers | `test_recommended_totals`, `test_sweep_rungs` |
| planted-stat delay left in the pilot check | `test_recommended_totals` |
| `--battery-runs` default back to 10 | `test_recommended_totals`, `test_sweep_rungs`, `test_grid_counts`, `test_emit_grid_reproduces_cells_expected` |

## Controls on the tagged harness

Harness `a719dac9a040` (tag `rdm-bench-pilot`, `rdm-bench-a719dac9a040-{on,off}`), release builds of both profiles on the three hosts, `RDM_BENCH_SHA` and `RDM_BENCH_RUSTC` set at build time and for every run (every row: `harness_sha` a719dac9a040, `origin` pilot, none excluded; `rustc` 1.99.0 on the Mac, 1.100 on dlb2 and bic-msi). Rows: `crates/rdm-bench/study/data/pilot/tag-a719dac9a040/{mac,dlb2,bicmsi}/` (`runs.csv`, `stages.csv`, `grid.csv`, `logs/`), pooled in `tag-a719dac9a040/{runs,stages}.csv` and declared as `tag_controls_runs` and `tag_controls_stages` in `data/pilot/manifest.json` (they are not pooled with the `d5ce18a82035` rows; `throughput.csv` has no rows and is not declared). Numbers are recomputed by Step 1's own `data/pilot/analysis/{ctrl2,ovh}.py`, run on `tag-a719dac9a040/<host>/` (output in `tag-a719dac9a040/analysis/ctrl_<host>.json`, `ovh_<host>.json`).

### Diff gate

`git diff --stat d5ce18a8 rdm-bench-pilot -- crates/rdm-bench/src crates/rdm-engine crates/stichotrope-rs Cargo.lock` (the controls' `harness_sha` `d5ce18a82035` is the stamp of commit `d5ce18a8203c`; `git` does not resolve the stamp, which ends in `5`):

```
 crates/rdm-bench/src/main.rs   | 23 +++++++++++---
 crates/rdm-bench/src/matrix.rs | 72 +++++++++++++++++++++++++++++++++---------
 2 files changed, 75 insertions(+), 20 deletions(-)
```

These are A4's two fixes (the session plants the stat delay; `unpack` with GNU tar), so the controls ran again before any run starts. `crates/rdm-engine`, `crates/stichotrope-rs` and `Cargo.lock` are unchanged.

### Build check

`rdm-bench version` prints `harness_sha=a719dac9a040` for the `on` and `off` binary on the Mac, dlb2 and bic-msi (`<host>/logs/versions.txt`, `bicmsi/logs/build_and_versions.txt`). Built from `git archive rdm-bench-pilot` (no git on the remote hosts) into each host's release target dir (`~/rdm-bench-target`, `%USERPROFILE%\rdm-bench-target`, `scratchpad/rdm-bench-release`); the binaries are copies beside it.

### Run shape

One matrix per profile per host (`--window-s 2 --accept-projection`, the same flags as Step 1; `--av-state off` on bic-msi, the dictionary's Defender value, as in Step 1, because the dictionary accepts only on, off and na: the brief's longer text would fail the contract). `on` grid: `control_planted_stat` 5 runs, `control_closure` 5, `control_overhead` 16, and `warm_read_nochange` 1600x10 5 runs (the planted control's base, as in Step 1); `off` grid: `control_overhead` 16 (the grid's n; Step 1 ran 10). The Mac's first `on` matrix lacked the base cell; it was discarded and re-run whole (`mac/logs/superseded/`, not pooled). dlb2 had one aborted start (killed 20 s in by me, restarted; nothing pooled from it).

### Controls table (Step 1 harness `d5ce18a82035` against the tag)

| Control (limit) | Mac, Step 1 | Mac, tag | dlb2, Step 1 | dlb2, tag | bic-msi, Step 1 | bic-msi, tag |
|:--|:--|:--|:--|:--|:--|:--|
| Planted 50 us per `stat`, **matrix cell** `control_planted_stat` (within 5%) | **FAIL** +24 ns (2 020 to 2 044) | **PASS** +50.64 us (**+1.28%**; base 2 090, planted 52 731 ns) | **FAIL** +9.5 ns | **PASS** +50.23 us (**+0.45%**; 930 to 51 155 ns) | **FAIL** +18.9 us (noise) | **FAIL** +64.3 us (**+28.6%**; base 189.9, planted 254.2 us) |
| Planted through `cell`, in-process `seams` tests | pass | not re-run (outside this brief) | pass | not re-run | 160x1 fail, rest pass | not re-run |
| Profile on against off, `control_overhead` 1600x10, median of per-run medians (3%) | +1.08% [-0.86, +4.52], 10 + 10 | **+1.65% [+0.26, +2.86]**, 16 + 16; wall +1.01% [-1.20, +2.95]: **PASS** | +5.10% [+4.51, +8.64] | **+5.19% [+4.60, +5.77]**, wall +5.07% [+4.59, +5.61]: **FAIL** (CI wholly above 3%) | -2.58% [-11.58, +7.41] | **-3.48% [-8.27, +3.48]**, wall -3.48% [-8.21, +3.80]: **inconclusive** (point inside 3%; the CI reaches +3.48%, its width is 11.7 points) |
| Closure, exclusive + unattributed against wall (5%) | 0.0000% | **0.0000%** (5 runs): **PASS** | 0.0000% | **0.0000%**: **PASS** | 0.0000% | **0.0000%**: **PASS** |

Bootstrap as in Step 1: 10 000 resamples of the runs of each build, ratio of medians, percentile 95% CI, seed 20261204. Closure is exact again and cannot fail on this input (Finding 4 above).

### Per-run values, for telling cost from noise

Planted control, `stat` ns per hit, per run (sorted), base (`warm_read_nochange` 1600x10, 5 runs) then planted (5 runs):

| Host | base | planted |
|:--|:--|:--|
| Mac | 2 031 2 062 2 090 2 110 2 725 | 52 667 52 721 52 731 52 736 52 761 |
| dlb2 | 923 927 930 937 946 | 51 142 51 147 51 155 51 158 51 170 |
| bic-msi | 162 851 188 806 189 864 214 531 221 261 | 228 085 242 448 254 172 267 224 269 986 |

`control_overhead` per-run median (ms), on then off, 16 runs each:

| Host | on | off |
|:--|:--|:--|
| Mac | 68.35 69.29 68.91 67.00 68.86 69.10 82.05 69.66 67.27 66.75 68.26 71.22 68.93 70.13 68.77 69.37 | 73.26 67.31 65.57 66.94 68.04 67.73 67.04 67.54 67.86 69.69 68.43 68.34 69.42 66.85 67.32 69.21 |
| dlb2 | 45.09 45.49 45.69 45.56 45.49 44.85 45.33 45.26 45.15 45.48 46.62 45.34 44.75 44.90 45.15 45.54 | 43.53 43.61 43.20 42.91 43.05 43.27 43.10 43.31 43.13 43.20 43.00 42.94 42.94 43.10 42.93 42.95 |
| bic-msi (s) | 3.88 4.85 4.08 4.74 4.53 4.58 4.43 3.84 4.57 4.37 4.37 4.43 4.77 4.31 4.03 4.52 | 3.88 3.97 4.81 4.58 4.66 4.79 4.17 4.49 4.54 4.28 4.67 5.06 4.60 5.25 4.78 4.13 |

Load covariate (`load_avg_1m`, medians on / off): Mac 2.9 / 3.1, dlb2 0.8 / 0.9; bic-msi `cpu_busy_pct` ranges 1.5 to 13.7 on and 1.0 to 15.4 off (rows in `runs.csv`).

### Verdicts

1. **Planted stat through the matrix: A4 fixes it on the Mac and dlb2, not on bic-msi.** Mac +1.28% and dlb2 +0.45%, both within 5%, the delay now shows in the session path (Finding 1 closed there). bic-msi recovers +64.3 us (+28.6%): fail. This is Finding 7, not a plant failure: the plant is there (every planted run, 228 to 270 us, is above every base run, 163 to 221 us), and the base stat swings 163 to 221 us run to run (30% of its median over five runs), so a 5% test on a 50 us delay needs more than 5 + 5 runs on this host. Not retried (the host's stat noise, not a code path, sets the result); no larger positive control added, that is Eliott's decision.
2. **Overhead:** Mac passes (+1.65%, CI inside 3%); dlb2 fails again (+5.19%, CI +4.60 to +5.77, load below 1 on both builds; Step 1 +5.10%), so it is a measured cost of the profile-on build on that host, unchanged by A4 (Finding 3 stands); bic-msi is inconclusive (-3.48%, CI -8.27 to +3.48), as in Step 1.
3. **Closure:** exact on all three hosts.

## bic-msi positive control at 1 ms

Eliott chose on 2026-12-08 to re-run the planted-stat control on bic-msi with a plant 20 times larger, because the 50 us plant (+64.3 us, +28.6%, Verdict 1 above) sat inside the host's stat noise. Run on 2026-12-09, after the full matrix, alone on the host.

**Build.** Branch `probe/rdm-bicmsi-plant-1ms`, commit `2f1fbe3357d4` (the tag `rdm-bench-pilot` with one constant changed: `PLANTED_STAT_US` = 1000 in `crates/rdm-bench/src/cells/controls.rs`; one line in the diff, never merged, never pushed). Built on bic-msi from `git archive` of that commit (zip over scp) into `%USERPROFILE%\rdm-bench-target`, `--release -p rdm-bench --locked --features profile`, `RDM_BENCH_SHA=2f1fbe3357d4`, the same `RDM_BENCH_RUSTC`; `rdm-bench version` prints `harness_sha=2f1fbe3357d4`; binary `%USERPROFILE%\rdm-bench-2f1fbe3357d4-on.exe`.

**Run.** One matrix, randomized order, detached (`Win32_Process.Create`, log and exit file), `--host bicmsi --origin pilot --filesystem ntfs --av-state off --window-s 2 --accept-projection --cells <two-row grid>`: `control_planted_stat` and `warm_read_nochange` (the base, same binary and session), both 1600x10 on, 16 runs each. 07:28 to 08:18 (projected 9 min, actual about 50 min: the 1 ms plant makes each planted run last minutes, which the cost table does not know); 32 rows, none excluded, `cpu_busy_pct` 1.2 to 11.6. Data: `crates/rdm-bench/study/data/pilot/plant-1ms-2f1fbe3357d4/bicmsi/` (declared as `plant_1ms_runs` and `plant_1ms_stages` in `data/pilot/manifest.json`, `RESULT=OK`; not pooled with the tag's rows); analysis `data/pilot/analysis/plant1ms_bicmsi.json`, from `ctrl2.py <dir> 1000000` and a bootstrap of the runs (10 000 resamples of each cell, difference of medians, percentile 95% CI, seed 20261204, script `plant_ci.py`).

| | base `warm_read_nochange` | planted `control_planted_stat` | recovered | error against 1 000 us | bootstrap 95% CI of the recovered delay |
|:--|--:|--:|--:|--:|:--|
| `stat` ns per hit, median of 16 per-run values | 201 266 | 1 252 871 | **1 051.6 us** | **+5.16%** | 1 039.6 to 1 060.6 us (error +3.96% to +6.06%) |

Per-run `stat` ns per hit, sorted. Base (16): 170 181, 179 334, 190 205, 191 613, 193 734, 194 110, 200 442, 200 713, 201 819, 206 158, 208 877, 209 492, 217 096, 220 791, 224 937, 232 427. Planted (16): 1 210 448, 1 243 236, 1 246 059, 1 246 228, 1 246 366, 1 249 075, 1 250 714, 1 252 250, 1 253 493, 1 254 126, 1 254 532, 1 254 652, 1 261 378, 1 284 287, 1 312 522, 1 636 164.

**Verdict: the plant is recovered, but just outside the 5% limit (+5.16%), and the CI does not contain the planted value.** Every planted run (1 210 to 1 636 us) is above every base run (170 to 232 us), and 15 of 16 planted runs lie within 1 210 to 1 312 us, so at 1 ms the host's stat noise (the base ranges 36% of its median) no longer decides the test: the 50 us plant could not be told from noise, the 1 ms plant can. What remains is a systematic excess of about 52 us per stat over the nominal 1 000 us (the 50 us plant showed +64 us, about the same absolute figure): the delay as executed on Windows costs about 50 us more than asked (timer granularity of the delay loop, or the filter stack's cost on the call that carries it), so the harness recovers a planted delay with a constant overshoot of about 50 us on this host, not a proportional one. Read as a positive control: the matrix path plants and measures the planted delay on bic-msi, with a constant offset of 52 us (CI 40 to 61 us) that a 5% test on 1 ms flags and that no test on the 50 us plant could separate from noise. The one outlier (1 636 us) is a single run and moves neither the median nor the CI. No harness change is proposed here; whether the offset matters belongs to whoever sets the control's limit (a limit stated in absolute us would pass this).

## Steering Questions

- `[done]` n = 16 agreed by Eliott on 2026-12-08 ("I also confirm that 16 runs per cell is okay."), entry `n_agreed`. The first 10 runs stand; runs 11 to 16 are added.
- `[done]` Findings 1 and 2 were fixed by `harness_pilot_fixes` (A4), and the controls were re-run on the tagged binary ("Controls on the tagged harness").
- `[decided]` Finding 7, bic-msi's positive control: Eliott chose on 2026-12-08 to re-run it with a 1 ms plant (5% = 50 us, above the host's stat noise), 16 base and 16 planted runs, after bic-msi's matrix. The binary is built from the tag with `PLANTED_STAT_US` = 1000 and nothing else changed (branch `probe/rdm-bicmsi-plant-1ms`, commit 2f1fbe33). It is used for this control only and never merged. The matrices run on the tagged binaries.
- `[decided]` bic-msi's 1 ms positive control (+5.16% [+3.96, +6.06] against the 5% limit, section "bic-msi positive control at 1 ms"): Eliott accepted it on 2026-12-09 as a recorded caveat. Every planted run lies above every base run; the miss is a constant overshoot of about 50 us per stat, also seen at the 50 us plant. The findings report states that bic-msi's stat stage carries this offset. No new run version.
- `[decided]` dlb2's overhead (+5.19% [+4.60, +5.77] against the 3% limit): Eliott accepted it on 2026-12-08 as a recorded caveat. The battery runs on the profile-off build and does not carry it. The findings report states that dlb2's stage shares include about 5% instrumentation cost. No new run version.
- `[next run]` CI: drop 16k x 10x on Windows as `ci_budget` (above).
- `[later]` Wire the host probe's us per file into `cost_model` (Step 2b: refit `cost_table.csv` from these rows; the matrices' projections and wall times are in each `logs/matrix_*.log`).

## Pointers

- Data: `crates/rdm-bench/study/data/pilot/{mac,dlb2,bicmsi}/` (`runs.csv`, `stages.csv`, `throughput.csv`, `grid.csv`, `logs/`, `cellctl/`, `wide/`), pooled `crates/rdm-bench/study/data/pilot/{runs,stages,throughput}.csv` and `manifest.json`.
- Old harness: `00-report_harness_3c72738.md`, `data/pilot/harness-3c72738/` (not pooled).
- Specs: `__roadmap__/rdm-read-path/instruments/integration/harness/joined/pilot/pilot.md`; `02-findings_windows_file_cost_v0.md`; `03-design_harness_budget_v0.md` Appendix D.
