# pilot: leaf report (phase A, partial)

> **Superseded harness.** This is the first pilot round, on harness `3c72738754a6`, before amendment A2. Its data moved to `crates/rdm-bench/study/data/pilot/harness-3c72738/` with the dictionaries of that commit, so they validate as they were written; the Mac's gated matrices (never pooled) are under its `mac/`. They feed the cost model as measured rows under their own `harness_sha` and are never pooled with the A2 pilot or the runs. The pilot on the A2 harness reports in `01-report.md`.

Branch `task/rdm-read-path-pilot`, cut at `3c72738`. Binaries built from `3c72738754a6` (12 characters). **The Mac part is pending**: its gated cells did not get a quiet window on 2026-12-07 (load 2.5 to 5 from the desktop); the Mac script is `scratchpad/pilot/mac_window.sh`. P7 is exploratory. Nothing in `crates/` was patched.

## What exists on which host

| | dlb2 (Linux, ext4) | bic-msi (Windows, NTFS, Defender real-time off) | Mac |
|:--|:--|:--|:--|
| G3 and controls test (`cargo test --test seams`, debug) | pass (4) | **fail, 1 of 4** (below) | pass (rc 0, 4 passed; numbers not captured) |
| open + close, overhead by track | done | done | pending |
| controls matrix, 5 runs (profile-on 27 cells, profile-off 10) | done | done (17 `load_gate` rows excluded, 5 kept per cell) | pending |
| 1.6k aged spread, 10 runs | done | done | pending |
| timer resolution | done | done | pending |
| `seams.py` | **pass, 9 of 9** (+ `check_off` with `--data-off`) | **36 failures in `check_names`** (a path-separator defect, below); the other 8 pass | pending |
| sampling cross-check | **cannot run**: `perf_event_paranoid` is 4, perf needs root | **not run**: WPR needs admin | pending (`sample`) |

## Controls

| Control | dlb2 | bic-msi |
|:--|:--|:--|
| Planted 50 us per `stat`, in process, 160x1 (960 stats) | +0.27% | **+20.2%, then -50.1%, then +388.9%** on three runs (limit 5%) |
| same, 160x10 (6 240 stats) | +0.32% | not reached (the 160x1 assertion comes first) |
| Positive control through the bench cell, 10 400 stats | CountingFs +0.34%, `load_file.stat` +0.37% | -1.64% and -3.07% (CountingFs), -1.66% and -3.10% (`load_file.stat`) |
| `control_planted_stat` cell, matrix, per `stat` call minus the `warm_read_nochange` cell's | +50 186 ns (+0.37%) | +56 702 ns (+13.4%; the five planted runs run 218 to 244 us per stat, the five base runs 173 to 177 us) |
| Closure, per thread (two threads in turn) | gap 0.0000% | gap 0.0000% |
| Build overhead, whole build (`control_overhead` 1600x10, profile-on over profile-off, 5 runs each) | **+5.14%** (44.73 ms against 42.54 ms), red as already ruled | **not interpretable**: -21.3% (on 3.90 s, off 4.96 s); the two matrices ran at different times and the off one has a 10% spread |
| Span work, in process, `overhead_by_track`, all on / all off | +6.2% [+6.1, +6.3], track 0 only +3.7% | +0.2% [-1.3, +1.6]: invisible under a 260 ms read of 1 000 files |

The build overhead proper (on_none against off, the pilot's ruling) is **not measured** on any host: see Findings 1.

## Spread (probe P7, exploratory)

`warm_read_nochange`, 1.6k aged (20 800 files), profile-off build, 10 runs, per-run median_ns; sd of the log; 95% one-sided upper limit by `sizing.spread_upper_limit`.

| Host | runs | median | min to max | sd(ln) | upper limit 95% |
|:--|--:|--:|:--|--:|--:|
| dlb2 | 10 | 42.53 ms | 42.28 to 42.90 ms | 0.0048 | 0.0080 |
| bic-msi | 10 | 4 571 ms | 4 058 to 4 961 ms | 0.0784 | 0.1290 |
| Mac | pending | | | | |

bic-msi's spread is 16 times dlb2's. Its off-build 1600x10 warm read runs from 4.1 to 5.0 s within a matrix. The 16k spread and n wait for phase C.

## Timer resolution

`Instant` on a standalone one-file program, 3 repeats of 2 000 000 non-zero steps: dlb2 smallest step 16 ns (median 18 to 28; the call itself costs about 30 ns per `now` + `elapsed` pair, steps of 1 ns granularity); bic-msi 100 ns exactly (QueryPerformanceCounter at 10 MHz; 3.8 calls per step; 51 ns per pair). The Mac is pending (expected about 41.7 ns).

## Open and close cost (ns per block, release, flat)

dlb2 35.09 (nested 34.83, with bytes 34.64, track off 1.04); bic-msi 54.90 (nested 52.47, with bytes 52.86, track off 0.50); Mac 36.17 from `seams`.

## Generation time

| | 1.6k aged (20 800 files) | extrapolation to 16k aged (208 000 files) |
|:--|--:|--:|
| dlb2 | 432 s (`generate`, own home, quiet) | 12 h if quadratic |
| bic-msi | 45.9 min (the matrix's own generation, 13:37:31 to 14:23:22) | 76 h if quadratic |
| Mac | pending | |

The 8 h estimate in the level-1 hand-off is too low for dlb2 by about half and for bic-msi by a factor of 9. The generations are running (see the hand-off in the coordinator's report); their logs record the true time.

## Findings

1. **The build-overhead arm of the negative control is not computable from committed code.** `tests/seams.rs::overhead_by_track` compares track masks inside one profile-on binary (all on, track 0 only, all off); it never runs the profile-off build, so it gives on_all/on_none, not on_none/off. The ruling's "the on_none arm lives only in that test" is not met. The only on/off comparison is `control_overhead` in the matrix (whole build, +5.14% on dlb2).
2. **The Windows planted-delay miss is noise, not sleep granularity.** `CountingFs::with_stat_delay` spins on `Instant` (countingfs.rs, `stat`), and Windows `Instant` has 100 ns steps, so a 50 us delay cannot overshoot by 10 us. Three runs of the same 160x1 test gave +20.2%, -50.1% and +388.9%: a spread, not a bias. The test judges the growth of 960 stats (3 warm reads, about 170 ms) against a baseline taken in a separate run, and a stat costs 175 us on this host with large run-to-run swings; a 10 ms hiccup is 20%. The same host passes the bigger positive control (10 400 stats, -1.6% and -3.1%). A fix is a design choice for the coordinator: more reads, an ABBA pairing of base and planted, or judging against the minimum per-call time. The matrix cell shows a +13% excess per call as well (5 runs), so it is not only the small test.
3. **`seams.py check_names` fails on every Windows span row** (36 failures): `file` is `crates\rdm-engine\src\write.rs` on Windows and the check compares against a bare `write.rs`. The data are fine (`check_data`, `check_stage_sites`, `check_units`, `check_calls`, `check_analysis_runs` pass). This also affects the dictionary's `file` values across OS. `seams.py` is outside this leaf's globs.
4. **The spec's gate `seams.py --data pilot/<host>` cannot pass as written**: it uses `cells_expected.csv` as the grid, which the controls grid is not part of. Each host's directory holds `grid.csv`; use `--cells pilot/<host>/grid.csv --host <host>`.
5. **`run_battery` raises instead of returning an inconclusive row** when a path has one size at a history (`slope_ci`: "x needs one value per stratum"). The real grid never does this; the controls grid did, until the off grid was given two sizes at each history.
6. **bic-msi is slow per file and non-linear in directory size**: a warm read costs 21 us per file at 160x1 (320 files) and 23 us at 3 200 files, but 188 us per file at 1600x10 (20 800 files); a `stat` costs 175 us there against 0.9 us on dlb2. At 16k aged (208 000 files) one warm read is about 36 s. The runs matrix at 16k on bic-msi is a budget question for the coordinator.
7. **bic-msi is not quiet by its own gate**: CPU sits at 7 to 14% against a 10% gate, 17 profile-on rows were excluded as `load_gate` and retried, and one matrix took 1 h 40 min.
8. **A Windows ssh session kills `Start-Process` children but not a running script**: a canary started with `Start-Process` died when the ssh session closed; a scheduled task (S4U, no password) survived it. The long phase-A script itself survived a dropped connection, and a second matrix then ran beside the first (my cleanup, below, killed all of it and reran the off matrix and spread alone; the matrix_on data were taken before and are intact).

## harness_sha

`harness_sha` is not embedded at build time. `matrix.rs` (`Facts::probe`) reads `RDM_BENCH_SHA`, and only when that is unset runs `git rev-parse --short=12 HEAD` in the working directory at run time. The remote hosts have no `.git`, so `RDM_BENCH_SHA` must be set there; it was set to `3c72738754a6` on every run. The binary name carries the SHA by convention only, and nothing ties the two.
To keep them consistent: (a) always run through a wrapper that takes the SHA from the binary's own file name (`rdm-bench-<sha>-<profile>`), never typed twice; (b) the tag must name a commit `T` with `git diff --quiet 3c72738 T -- crates/rdm-bench/src crates/rdm-engine crates/stichotrope-rs Cargo.lock` (the pilot's commits touch none of them), and `runs.csv` then records the build commit `3c72738754a6`; (c) if `harness_sha` must be `T` itself, copy each binary to `rdm-bench-<T12>-<profile>` after the tag (same bytes; compare with sha256) and run with `RDM_BENCH_SHA=<T12>`. The generated masters do not depend on `harness_sha` (their key ends with a digest of `generator.rs`).
