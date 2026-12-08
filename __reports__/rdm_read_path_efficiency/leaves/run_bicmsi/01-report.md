# run_bicmsi: launch record (the run is in progress)

This file records the build, the masters and the launch of the bic-msi matrix. The "Host", "Attrition" and "Findings" sections are written when the run is collected.

## Build and binaries

- Tag `rdm-bench-pilot` = `a719dac9a040` (`a719dac9a0406ca492c90e97c98010a21ced309b`); `git diff --quiet rdm-bench-pilot HEAD -- crates/rdm-bench/src crates/rdm-engine crates/stichotrope-rs Cargo.lock` passes at 71562803.
- Binaries, built before this leaf from the tag and not rebuilt: `C:\Users\sshuser\rdm-bench-a719dac9a040-on.exe` (profile on) and `-off.exe` (profile off). `version` prints `harness_sha=a719dac9a040` for both (checked 2026-12-08, before launch).
- Release target directory `%USERPROFILE%\rdm-bench-target` and the masters under `%USERPROFILE%\rdm-bench-home\masters` stay on the host until the findings report lands and the campaign closes (then they are removed).

## Masters shipped

Nothing was shipped for this run: all ten masters of the grid (160, 500, 1600, 5000, 16000 nodes, history 1 and 10) were already in `%USERPROFILE%\rdm-bench-home\masters` from the pilot (the "178 MB" are their file bytes), each with its `.shipped` marker. Checks made before launch: the ten `.hash` files equal dlb2's, byte for byte (`master_hash` of 16k x 10 `bb0d5d525f93a003`, 16k x 1 `08cfa11ad8ecffdf`, 5000 x 10 `7b7e167acf76a39f`, ...); the 16k x 10 master holds 208 000 files; `rdm-bench preflight` on it passes (every mtime at least 60 s old). The `master_hash` is verified again by the matrix when it makes each working copy.

## Launch

- Detached with `Invoke-CimMethod Win32_Process Create` running a PowerShell script (`-EncodedCommand`; no scheduled task, no service). ProcessId 5044, started 2026-12-08 14:39:15 (host clock).
- Script: profile-on matrix, then, only if it exits 0, the profile-off matrix. `RDM_BENCH_HOME=%USERPROFILE%\rdm-bench-home`, `RDM_BENCH_SHA=a719dac9a040`, `RDM_BENCH_RUSTC` from `rustc --version`.
- Flags (both): `--host bicmsi --origin real --filesystem ntfs --av-state off --max-hours 13`, with `--run-id on --out out_on` and `--run-id off --out out_off`. `--av-state off` is Defender's real-time protection (the dictionary accepts only on, off, na); CrowdStrike Falcon is active, IT-managed and untouched, and is named in the manifest description. No `--window-s`, no `--accept-projection`: the binary refuses a projection above 13 h. The grid is the binary's own (n = 16 on battery and `control_overhead` rows).
- Directory `C:\Users\sshuser\rdm-run`: `matrix_on.log`, `matrix_off.log`, `run.log` (STEP lines), `all.exit` (written last; 0 when both matrices exited 0), `out_on\`, `out_off\` (`runs.csv`, `stages.csv`, `throughput.csv`; the two are merged by header and concatenation on the Mac when collected, as `Outputs::create` truncates a directory it is given).
- Projection printed by the binary: profile on **36 min** (50 cells, 163 runs, 0 cells without price). Profile off: printed in `matrix_off.log` when it starts (the pilot's re-fit for the whole matrix is 12h29, end expected about 03:30 on 2026-12-09).
- First progress, 14:46 host time: `out_on\runs.csv` holds its first 17 rows, all `excluded=0`, `harness_sha=a719dac9a040`, `origin=real`, `av_state=off`, `cpu_busy_pct` 2.0 to 7.3 (write cells at 1600 x 10, medians 4.0 to 4.9 s).
- No extra control, no WPR trace, nothing elevated, no host setting changed.

Resume: wait on `all.exit`; if the ssh wait fails, check ProcessId 5044 and the tail of the two logs.
