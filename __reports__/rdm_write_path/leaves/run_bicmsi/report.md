# run_bicmsi: the baseline write-path run on bic-msi (Windows) did NOT produce a baseline

Data: `crates/rdm-bench/study/data/write_path/baseline/bicmsi/{runs,stages,throughput}.csv`, `manifest.json`, `logs/`. Built on the host from the tag `rdm-write-path-baseline` (`e6b4f0659015`), release, rustc 1.100.1.

## What it means for the next step

**No Windows baseline exists yet, and none can be taken from this build.** 10 of the 12 write cells fail their own system-call signature check on Windows, so the harness excludes every one of their runs (30 of 36 profile-on runs). The cause is in the instrument, not in the engine: the model of what a write must do (`CREATE_EFFECT` in `crates/rdm-bench/src/cells/write.rs`) has a Windows branch (hard link, then unlink) but counts no `rename` for the exclusive-rename attempt, while `CountingFs::rename_new` (`crates/rdm-engine/src/fs/counting.rs`) counts every call of `rename_new` as a `rename`, including the one that returns `Unsupported` on Windows before the engine falls back to the hard link. Result: observed `rename` is exactly one above the model for every write, whatever the batch size (replace 2 vs 3, batch of 10 11 vs 12, batch of 100 101 vs 102, comment 0 vs 1). This is a hypothesis that fits every row and the one-cell diagnostic (160 x 1: `rename=3, hard_link=1, remove_file=2`), not a proven cause. It needs a fix in `write.rs` or `counting.rs` (a bench-code change, which this leaf does not make), then a new run version of the Windows dataset, as a post-tag fix does.

I did not run the profile-off matrix: the same cells fail the same check in the profile-off binary (checked on one cell), so the 4 h 35 projection would have bought 6 usable rows (the two cells that write nothing) and 3 skipped ones. Priced, not run, because the rerun after the fix repeats it.

## Projection against actual

| matrix | projected | actual | ratio |
|:--|:--|:--|:--|
| profile-on (12 cells, 36 runs, 1600 x 10) | 12 min (coordinator 13m05) | 5 min (the failed runs end early) | 0.42 |
| profile-off (123 cells, 369 runs, the `conc_procs_p30_w4` skip) | about 4 h 35, within the 7 h 30 cap | not run | |

## Load

`cpu_busy_pct` (the Windows covariate; `load_avg_1m` is empty on Windows): min 5.7, median 7.7, max 13.6 over the 36 runs. Host: Windows 11 Pro, i7-12700H, NTFS, CrowdStrike Falcon active (IT-managed, a fixed condition, left as found), Defender real-time protection off (`av_state off`, as the read-path campaign).

## Masters

The host held none. Shipped from the Mac (10 packs, 43 MB, sha256, file count and `master_hash` verified by `unpack`, all `.shipped`). Unpack plus the working copies took about 1 hour here (NTFS with CrowdStrike; 1 minute on dlb2). The 10 masters stay in `C:\Users\sshuser\wp-home\masters`.

## Gates

| Gate | Result |
|:--|:--|
| `study_contract.py check .../bicmsi/manifest.json` | `RESULT=OK` (36 runs, 105 stages; throughput header-only, so not declared) |
| `check_coverage.py --host bicmsi --cells logs/grid_baseline.csv` | **FAIL, `expected=135 rows=36 problems=133`**: 10 cells x 3 runs "never measured" (signature_mismatch) and the whole profile-off grid absent |
| `seams.py --negative-control` on the two mandated cells (`write_replace_process`, `write_batch_10_process`) | **cannot run**: both fail the signature check, so the cell prints no `median_ns` (`KeyError: 'median_ns'`, log `logs/seams_negative_control.log` is the second attempt; the first, with the two plus the two that run, died the same way) |
| `seams.py --negative-control` on the cells that run (`write_refused_batch_10_process`, `write_dryrun_batch_10_process`) | RESULT pass: refused +0.51 % [-0.59, +1.90], dryrun +1.77 % [-1.97, +2.92], line +3 %, at 500 x 1, calibration 43.7 ns per span |
| projected and actual durations | in the manifest and above |

The seams run exits 1 after `RESULT pass`: `seams.py` line 695 calls `chmod -R u+w` for its scratch clean-up, and Windows has no `chmod` (`FileNotFoundError`). A second defect in the tool on Windows (the scratch was left to be removed by hand; it was).

## Per-cell spread and stage split

Only the two cells that write nothing have data: `write_refused_batch_10_process` CV 1.7 % (n = 3, median 223.7 ms) and `write_dryrun_batch_10_process` CV 0.0 % (n = 3, median 225.5 ms) at 1600 x 10. A check that reads 1600 nodes costs 225 ms on this host (the walk, not a write). The stage split of `write_replace_process` at 16k x 10 does not exist here (the probe grid for this host is 1600 x 10 only, and the cell is excluded).

## Anything odd

1. **The build needed an override.** The machine-level variable `VCToolsVersion=14.42.34433` points at a toolset the 12/16 Visual Studio update removed (now 14.44.35207), so `link.exe` was not found. I set `VCToolsVersion=14.44.35207` for the build process only and called `vcvars64.bat`; no host setting changed. Every future cargo build on this host fails the same way until IT fixes the variable.
2. `conc_procs_p30_w4` fails on dlb2 and the Mac (see `run_mac/report.md`); it was to be skipped here from the start.
3. `project_outline` is excluded in the grid (`needs GraphView`), as on the other hosts.
4. The `.exit` marker of the detached run says 1 because the matrix reports failed runs through its exit code, which the launcher treats as a stop: it gated the profile-off matrix on the profile-on exit 0. It would have stopped the run even without my decision.

## Left behind

Deleted on bic-msi: the release target dir, the source clone, the bundle, the packs, the working copies, the run directory, the diagnostic home, the two binaries and every `wp-*` script and log. Kept for the next dataset version: `C:\Users\sshuser\wp-home\masters` (10 masters). `gen16k*` were not ours and were left.
