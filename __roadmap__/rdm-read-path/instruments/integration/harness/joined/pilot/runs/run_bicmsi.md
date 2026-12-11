# Run: bic-msi

**Goal**: The full matrix is measured on bic-msi (Windows 11, i7-12700H, NTFS SSD, Defender real-time protection off, CrowdStrike Falcon active) over `ssh bic-msi` at its role's n (battery 10, probes 3; the n of the 16k aged battery is agreed with Eliott after phase C), P1 and P3 cells first, gate-free (CPU share and load recorded, order randomized, sessions), from the tagged release build copied to a SHA-named path, supervised by the detached session `rdm-run-bicmsi`.
**Pre-conditions**:
- [ ] The pilot tag `rdm-bench-pilot` exists and `git diff --quiet rdm-bench-pilot HEAD -- crates/rdm-bench/src crates/rdm-engine crates/stichotrope-rs Cargo.lock` passes
- [ ] The pilot's n is recorded in `crates/rdm-bench/study/manifest.json`; the run starts at n = 10 without waiting for Eliott's answer on n, and the runs he then approves are added
- [ ] Eliott has answered the Phase 0 ask for bic-msi (`.cargo\bin` on the ssh PATH); until then nothing on the host is changed
- [ ] The masters are shipped, not generated here: `rdm-bench unpack` verified the archive's SHA-256, the file count and the master's `master_hash`, the clock-skew preflight passed (every mtime at least 60 s old), and the projected duration printed before the matrix is within the host's budget, run with `--max-hours 13` (Eliott, 2026-12-08: budgets raised to keep n = 16; the pilot's re-fit projects 12h29; the default of 7.5 h stays in the binary)
- [ ] Nothing of ours builds or generates on the host during the matrix (the matrix refuses to start while our own `cargo`, `rustc` or `rdm-bench generate` runs); background load is recorded per row and never waited for
- [ ] The projected duration (12h29 at n = 16 by the pilot's re-fit; 7 h 16 in the first runtime table) is accepted with `--max-hours 13`: it is inherent to what is measured. bic-msi's per-stat cost (about 235 µs by path, 36 s per warm read at 16k aged) is the defect under study, so its matrix time cannot be cut by the harness without changing the cells: the battery's warm read and single-node cells at 16k aged cost about 1 h each path, the SQ3 cell (30 readers, 17 min per run) 2 h 54 at n = 10 and the replace cell 1 h 53; probes run at 1.6k aged and below only
**Success Gates**:
- ⬜ [run] `git diff --quiet rdm-bench-pilot HEAD -- crates/rdm-bench/src crates/rdm-engine crates/stichotrope-rs Cargo.lock` passes at the end of the leaf: the code that ran is the code the pilot tag froze
- ⬜ [run] `uv run crates/rdm-bench/study/check_coverage.py --host bicmsi --data crates/rdm-bench/study/data/real/bicmsi` passes: every cell of `cells_expected.csv` for this host is in `runs.csv` at its role's n, each exclusion carries its reason, and every kept row has `cpu_busy_pct` recorded (a covariate, not a gate)
- ⬜ [run] `uv run <designing-tests>/scripts/study_contract.py check crates/rdm-bench/study/data/real/bicmsi/manifest.json` prints `RESULT=OK` for the `real` datasets under `crates/rdm-bench/study/data/real/bicmsi`
- ⬜ [static] Every row's `harness_sha` and `master_hash` match the tagged build and its master, the SHA-named binary path is recorded in `__reports__/rdm_read_path_efficiency/leaves/run_bicmsi/01-report.md`, and the P1 and P3 cells were run first
- ⬜ [static] No other build and no simulation ran on the host during the matrix, and every excluded run (signature mismatch, `copy_dirty`) was rerun and recorded as attrition
- ⬜ [static] bic-msi cannot separate Defender's effect (real-time protection is off) and runs CrowdStrike Falcon (7 `CSAgent` instances in `fltmc`, IT-managed, a fixed condition of the use environment): the report says so, records the `av_state` as CrowdStrike active with Defender off, and the Defender effect is measured by `run_ci`
- ⬜ [static] The host's release target directory `%USERPROFILE%\rdm-bench-target` and the masters are recorded for removal when the findings report lands and when the campaign closes
- ⬜ [run] `uv run crates/rdm-bench/study/hygiene.py run_bicmsi` passes
- ⬜ [static] Its consumers (`findings_report`, `architecture_report`, the redesign's rerun) can use the output as it is
**References**: [R01 Part 1, "Protocol and cohort"](../../../../../../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — cells, load gate, order, inclusion; [R01 Part 3, run_* row and "Shared resources"](../../../../../../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — release builds, SHA-named binaries, one cell at a time; [R01 Part 2, "Which build measures what"](../../../../../../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — SQ cells on the profile-off build, P1 to P3 on the profile-on build

## Step 1: Build the tagged release and run the P1 and P3 cells
**Goal**: The tagged build exists on the host and the cells the architecture report needs first are measured.
**Implementation Logic**:
Send the tagged sources with `git archive --format=zip rdm-bench-pilot` over `scp` and unzip on the host, build `cargo build --release -p rdm-bench --locked` and again with `--features profile` into `%USERPROFILE%\rdm-bench-target` (Visual Studio Build Tools 2022 is present), and copy each binary to a path named by its SHA. Record the Defender state from `Get-MpPreference` (real-time monitoring off) and CrowdStrike's (from `fltmc`) in the AV-state column. The copy keeps mtimes through `File::set_modified` in `matrix.rs`, not a shell command.
Run the `matrix` subcommand (bench_cells' host, cell-filter and output options, used as built) on the P1 and P3 cells with the profile-on build at n = 10, the load gate on and the order randomized, one cell after another. Copy the output into `crates/rdm-bench/study/data/real/bicmsi`. The session `rdm-run-bicmsi` supervises over ssh with read-only polls (the process list, CPU, the tail of the log) at long intervals, ends its wait when the process exits or fails, and copies the output back with `scp`; it runs `check_coverage.py` on the Mac against the copied data.
**Deliverables**: `crates/rdm-bench/study/data/real/bicmsi/runs.csv`, `crates/rdm-bench/study/data/real/bicmsi/stages.csv`, `crates/rdm-bench/study/data/real/bicmsi/throughput.csv`: the P1 and P3 cells; `__reports__/rdm_read_path_efficiency/leaves/run_bicmsi/01-report.md`: section "Build and binaries"
**Consistency Checks**: `uv run <designing-tests>/scripts/study_contract.py check crates/rdm-bench/study/data/real/bicmsi/manifest.json` (expected: PASS)
**Commit**: `chore(rdm-bench): record the bicmsi P1 and P3 baseline`

## Step 2: The remaining cells
**Goal**: Every other cell of the matrix is measured at n = 10.
**Implementation Logic**:
Run the remaining cells: SQ1 to SQ3 on the profile-off build (the five sizes × the two histories × the paths, and the P4 concurrency shapes whose throughput feeds SQ3), then the P2 write cells on the profile-on build. The matrix runs detached (`Start-Process` with its output redirected to a log) so that a lost ssh connection does not end it. The load gate excludes and reruns; each exclusion is recorded with its reason. Append the output to `crates/rdm-bench/study/data/real/bicmsi`.
**Deliverables**: `crates/rdm-bench/study/data/real/bicmsi/runs.csv`, `crates/rdm-bench/study/data/real/bicmsi/stages.csv`, `crates/rdm-bench/study/data/real/bicmsi/throughput.csv`: all remaining cells
**Consistency Checks**: `uv run <designing-tests>/scripts/study_contract.py check crates/rdm-bench/study/data/real/bicmsi/manifest.json` (expected: PASS)
**Commit**: `chore(rdm-bench): record the bicmsi baseline`

## Step 3: Coverage, attrition and report
**Goal**: No cell is missing, and the host's story is on record.
**Implementation Logic**:
Run `check_coverage.py` for this host; for each missing cell or unexplained exclusion, rerun it, and never edit a CSV by hand. Write `01-report.md` (writing-reports findings type): the host, OS, filesystem, CPU and load at start and end, the attrition table (runs excluded, by reason), the copy method, and anything the verifier of `findings_report` will need. A harness defect found here is a finding for the coordinator; an amendment, not a patch, fixes it, and invalidates the runs.
**Deliverables**: `__reports__/rdm_read_path_efficiency/leaves/run_bicmsi/01-report.md`: sections "Host", "Attrition", "Findings"
**Consistency Checks**: `uv run crates/rdm-bench/study/check_coverage.py --host bicmsi --data crates/rdm-bench/study/data/real/bicmsi` (expected: PASS)
**Commit**: `docs(reports): record the bicmsi run and its attrition`
