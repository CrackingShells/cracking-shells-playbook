# run_bicmsi: the full matrix on bic-msi

---
type: findings
topic: rdm_read_path_efficiency/leaves/run_bicmsi
date: 2026-12-09
version: v0
key-metric: bic-msi matrix, 679 rows, 675 kept, 4 excluded as attrition; wall 15h53 (on 43 min, off 15h10) against 12h22 projected (x1.28)
decision-required: none
---

Data: `crates/rdm-bench/study/data/real/bicmsi/{runs,stages,throughput}.csv` (origin `real`, `harness_sha` a719dac9a040 on every row), raw logs and scripts in `.../bicmsi/logs/`, manifest `.../bicmsi/manifest.json`.

## Build and binaries

- Tag `rdm-bench-pilot` = `a719dac9a040` (`a719dac9a0406ca492c90e97c98010a21ced309b`); `git diff --quiet rdm-bench-pilot HEAD -- crates/rdm-bench/src crates/rdm-engine crates/stichotrope-rs Cargo.lock` passes at 71562803.
- Binaries, built before this leaf from the tag and not rebuilt (the on and off ones; the mimalloc one was built later, see Follow-up): `C:\Users\sshuser\rdm-bench-a719dac9a040-on.exe` (profile on) and `-off.exe` (profile off). `version` prints `harness_sha=a719dac9a040` for both (checked 2026-12-08, before launch).
- Release target directory `%USERPROFILE%\rdm-bench-target` and the masters under `%USERPROFILE%\rdm-bench-home\masters` stay on the host until the findings report lands and the campaign closes (then they are removed).

## Masters shipped

Nothing was shipped for this run: all ten masters of the grid (160, 500, 1600, 5000, 16000 nodes, history 1 and 10) were already in `%USERPROFILE%\rdm-bench-home\masters` from the pilot (the "178 MB" are their file bytes), each with its `.shipped` marker. Checks made before launch: the ten `.hash` files equal dlb2's, byte for byte (`master_hash` of 16k x 10 `bb0d5d525f93a003`, 16k x 1 `08cfa11ad8ecffdf`, 5000 x 10 `7b7e167acf76a39f`, ...); the 16k x 10 master holds 208 000 files; `rdm-bench preflight` on it passes (every mtime at least 60 s old). The `master_hash` is verified again by the matrix when it makes each working copy.

## Launch

- Detached with `Invoke-CimMethod Win32_Process Create` running a PowerShell script (`-EncodedCommand`; no scheduled task, no service). ProcessId 5044, started 2026-12-08 14:39:15 (host clock).
- Script: profile-on matrix, then, only if it exits 0, the profile-off matrix. `RDM_BENCH_HOME=%USERPROFILE%\rdm-bench-home`, `RDM_BENCH_SHA=a719dac9a040`, `RDM_BENCH_RUSTC` from `rustc --version`.
- Flags (both): `--host bicmsi --origin real --filesystem ntfs --av-state off --max-hours 13`, with `--run-id on --out out_on` and `--run-id off --out out_off`. `--av-state off` is Defender's real-time protection (the dictionary accepts only on, off, na); CrowdStrike Falcon is active, IT-managed and untouched, and is named in the manifest description. No `--window-s`, no `--accept-projection`: the binary refuses a projection above 13 h. The grid is the binary's own (n = 16 on battery and `control_overhead` rows).
- Directory `C:\Users\sshuser\rdm-run`: `matrix_on.log`, `matrix_off.log`, `run.log` (STEP lines), `all.exit` (written last; 0 when both matrices exited 0), `out_on\`, `out_off\` (`runs.csv`, `stages.csv`, `throughput.csv`; the two are merged by header and concatenation on the Mac when collected, as `Outputs::create` truncates a directory it is given).
- Projection printed by the binary: profile on **36 min** (50 cells, 163 runs, 0 cells without price). Profile on ran 14:39:15 to 15:22:45 (43 min against 36 projected, ratio 1.20, 0 failures, 163 runs). Profile off started 15:22:45 with a projection of **11h46** (32 cells, 512 runs, 0 cells without price), within the 13 h budget; the whole matrix is 12h22 projected, so the end is expected about 03:10 on 2026-12-09 (later if the projection is missed as dlb2's concurrency cells did, 1.9x on its off matrix: bic-msi's budget has 38 min of margin on the projection, and the binary does not stop at the budget once started).
- First progress, 14:46 host time: `out_on\runs.csv` holds its first 17 rows, all `excluded=0`, `harness_sha=a719dac9a040`, `origin=real`, `av_state=off`, `cpu_busy_pct` 2.0 to 7.3 (write cells at 1600 x 10, medians 4.0 to 4.9 s).
- No extra control, no WPR trace, nothing elevated, no host setting changed.

Resume: wait on `all.exit`; if the ssh wait fails, check ProcessId 5044 and the tail of the two logs.

## Host

Windows 11, NTFS, i7-12700H, `av_state` off (Defender real-time protection off) with CrowdStrike Falcon active (7 `CSAgent` instances in `fltmc`, IT-managed, untouched): the report cannot separate Defender's effect, and CrowdStrike is a fixed condition of the use environment (`run_ci` measures the Defender effect). rustc 1.100.1 (20ddd0171 2026-11-25). `cpu_busy_pct` is recorded on all 675 kept rows: min 0.5, median 2.7, 95th percentile 8.2, max 29.6 (19 rows above 15, in the concurrent cells); first rows 6.5, 3.5, 2.0 and last rows 6.6, 6.7, 7.7. Load is a covariate; nothing waited for it.

| matrix | start | end | cells / runs | projected | actual | ratio | failures |
|:--|:--|:--|:--|:--|:--|:--|:--|
| on | 2026-12-08 14:39:15 | 15:22:45 | 50 / 163 | 36 min | 43 min | 1.20 | 0 |
| off | 2026-12-08 15:22:45 | 2026-12-09 06:37:55 | 32 / 512 | 11h46 | 15h10 | 1.29 | 1 |

By family, off matrix (projected, actual): concurrency 19 255 s, 24 583 s (x1.28); read 11 653 s, 14 150 s (x1.21); write 10 881 s, 14 650 s (x1.35); control 248 s, 359 s (x1.45). On matrix: ceiling 188 s, 193 s; control 510 s, 549 s; read 281 s, 319 s; write 1 195 s, 1 378 s. The matrix finished with exit code 1 because of the one failed run below. Warm read at 16k aged, off build, median of 16: 42.9 s (`warm_read_nochange`), 43.5 s (`single_node_read`).

## Attrition

675 kept, 4 excluded:

| cell | build | n | reason | rows |
|:--|:--|:--|:--|--:|
| `ceiling_decode_value_mimalloc` 1600x10 | on | 3 | `allocator` (no `--bin-mimalloc` in the main run) | 3 |
| `conc_procs_p30_w0` 16000x10, run `off-00002-00` | off | 1 of 16 | `child_failed: a reader did not get ready` | 1 |

No row was excluded for signature mismatch or `copy_dirty`. Both gaps were closed by reruns through the harness, never by editing a CSV, and the 4 excluded rows stay in `runs.csv`:

- **`conc_procs_p30_w0` 16000x10**: `matrix --cell conc_procs_p30_w0 --nodes 16000 --history 10 --runs 1 --run-id rerun_conc` on the off binary (the harness takes `--runs`, so one run was enough, not the 16-run cell). Started 06:50:52 and finished 07:24 on 2026-12-09 (projected 20 min, actual 28 min, x1.4; exit 0; `cpu_busy_pct` 12.4), appended as `rerun_conc-00000-00` with its 30 throughput rows. It ran alone on the host and, being a rerun after the matrix, not in the randomized order of the others. One retry, no second failure.
- **Allocator ceiling**: see Follow-up.

## Checks

| check | result |
|:--|:--|
| `check_coverage.py --host bicmsi --data .../real/bicmsi` | `host=bicmsi expected=82 rows=679 problems=0 warnings=0` |
| `study_contract.py check .../bicmsi/manifest.json` | `RESULT=OK` |
| every row's `harness_sha`, `master_hash` | a719dac9a040; the ten masters' hashes |
| P1 and P3 first | yes: the profile-on matrix ran before the off matrix |
| `git diff --quiet rdm-bench-pilot HEAD -- crates/rdm-bench/src crates/rdm-engine crates/stichotrope-rs Cargo.lock` | passes |
| `hygiene.py run_bicmsi` | `hygiene ok` (run on the Mac after its matrix had finished) |

## Findings

1. **The matrix ran 1.29x over its projection** (15h10 against 11h46 for the off matrix; 15h53 against 12h22 in all), after the 13 h budget was accepted at launch. Every family is over (x1.21 read, x1.28 concurrency, x1.35 write, x1.45 control), so it is a general under-pricing on this host, not one cell; the concurrency family, 2.35x over on dlb2, is 1.28x here. The binary does not stop at its budget once started. `cost_table.csv` for bic-msi needs the refit before the next run on this host is budgeted.
2. **One run of the P4 process cell failed to start its readers** (`conc_procs_p30_w0` at 16k aged, 30 reader processes: "a reader did not get ready", empty message). The harness exits 1 and leaves the other 511 jobs intact; the single rerun passed. Whoever uses the p30 process cell should know that its start-up can fail on this host under CrowdStrike; the cause is not established.
3. The warm read at 16k aged took 42.9 s here (median of 16), against the 36 s the run spec took from the pilot: 19% slower, which accounts for part of the overrun on the read family.

## Follow-up: the allocator ceiling

The 3 rows excluded as `allocator` stay in `runs.csv`. The tag's mimalloc build was made on bic-msi (`cargo build --release -p rdm-bench --locked --features profile,mimalloc` in `%USERPROFILE%\rdm-bench-src`, which equals the tag's `crates`, `Cargo.toml` and `Cargo.lock` by MD5 of every file, into `%USERPROFILE%\rdm-bench-target`, `RDM_BENCH_SHA=a719dac9a040`, 19.5 s; copied to `%USERPROFILE%\rdm-bench-a719dac9a040-mimalloc.exe`, `version` prints `harness_sha=a719dac9a040`). Then `matrix --cell ceiling_decode_value_mimalloc --bin-mimalloc <that> --run-id ceil_alloc` on the on binary, same flags as the main run: 3 rows, none excluded, `cpu_busy_pct` 6.6 to 7.7, projected 17 s, actual 5 s, 2026-12-09 07:25 to 07:26 (host clock). Appended by header; `check_coverage.py` problems=0, contract `RESULT=OK` (679 runs).

| cell | 1600x10, ms per 1 000 records, 3 runs | system allocator, same host |
|:--|:--|--:|
| `ceiling_decode_value_mimalloc` | 12.67, 12.77, 13.49 (median 12.77) | `ceiling_decode_value` 126.9 ms (3 runs; the pilot's 137.2) |

mimalloc decodes the same records about **10x faster** than the system allocator on this host (12.8 against 126.9 ms), against 18% on dlb2 (16.05 against 19.68 ms). The Windows heap, with CrowdStrike Falcon's filter stack in the path, is where the decode cost sits, and the library swap reaches the Mac's and dlb2's figures. Single-size cell: mimalloc is measured at 1600x10 only (the grid has no 16000 row for bic-msi).

## Left on bic-msi

Kept: `%USERPROFILE%\rdm-run` (logs, scripts and the four `out_*` directories, a few MB), masters in `%USERPROFILE%\rdm-bench-home\masters`, binaries `rdm-bench-a719dac9a040-{on,off,mimalloc}.exe`, `rdm-bench-target` and `rdm-bench-src`: all recorded for removal when the findings report lands and when the campaign closes. The mimalloc binary is kept for the redesign's reruns. Deleted after the data were on the Mac: the matrices' working copies and scratch under `rdm-bench-home`, and the 1 ms plant's control-only binary, source tree and archive.
