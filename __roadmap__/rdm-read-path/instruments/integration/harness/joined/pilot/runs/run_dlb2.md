# Run: dlb2

**Goal**: The full matrix is measured on dlb2 (Linux, i9-10940X, ext4 SSD) over `ssh dlb2` at its role's n (battery 10, probes 3), P1 and P3 cells first, gate-free (load recorded, order randomized, sessions), projected at about 28 min, from the tagged release build copied to a SHA-named path, supervised by the detached session `rdm-run-dlb2`.
**Pre-conditions**:
- [ ] The pilot tag `rdm-bench-pilot` exists and `git diff --quiet rdm-bench-pilot HEAD -- crates/rdm-bench/src crates/rdm-engine crates/stichotrope-rs Cargo.lock` passes
- [ ] The pilot's n is recorded in `crates/rdm-bench/study/manifest.json`; the run starts at n = 10 without waiting for Eliott's answer on n, and the runs he then approves are added
- [ ] Eliott has answered the Phase 0 ask for dlb2 (rustup, stable and 1.88); until then nothing is installed on the host
- [ ] The masters are shipped, not generated here: `rdm-bench unpack` verified the archive's SHA-256, the file count and the master's `master_hash`, the clock-skew preflight passed (every mtime at least 60 s old), and the projected duration printed before the matrix is within the host's budget (runtime table: 28m00)
- [ ] Nothing of ours builds or generates on the host during the matrix (the matrix refuses to start while our own `cargo`, `rustc` or `rdm-bench generate` runs); background load is recorded per row and never waited for
**Success Gates**:
- ⬜ [run] `git diff --quiet rdm-bench-pilot HEAD -- crates/rdm-bench/src crates/rdm-engine crates/stichotrope-rs Cargo.lock` passes at the end of the leaf: the code that ran is the code the pilot tag froze
- ⬜ [run] `uv run crates/rdm-bench/study/check_coverage.py --host dlb2 --data crates/rdm-bench/study/data/real/dlb2` passes: every cell of `cells_expected.csv` for this host is in `runs.csv` at its role's n, each exclusion carries its reason, and every kept row has `load_avg_1m` recorded (a covariate, not a gate)
- ⬜ [run] `uv run <designing-tests>/scripts/study_contract.py check crates/rdm-bench/study/data/real/dlb2/manifest.json` prints `RESULT=OK` for the `real` datasets under `crates/rdm-bench/study/data/real/dlb2`
- ⬜ [static] Every row's `harness_sha` and `master_hash` match the tagged build and its master, the SHA-named binary path is recorded in `__reports__/rdm_read_path_efficiency/leaves/run_dlb2/01-report.md`, and the P1 and P3 cells were run first
- ⬜ [static] No other build and no simulation ran on the host during the matrix, and every excluded run (signature mismatch, `copy_dirty`) was rerun and recorded as attrition
- ⬜ [static] The host's release target directory `~/rdm-bench-target` and the masters are recorded for removal when the findings report lands and when the campaign closes
- ⬜ [run] `uv run crates/rdm-bench/study/hygiene.py run_dlb2` passes
- ⬜ [static] Its consumers (`findings_report`, `architecture_report`, the redesign's rerun) can use the output as it is
**References**: [R01 Part 1, "Protocol and cohort"](../../../../../../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — cells, load gate, order, inclusion; [R01 Part 3, run_* row and "Shared resources"](../../../../../../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — release builds, SHA-named binaries, one cell at a time; [R01 Part 2, "Which build measures what"](../../../../../../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — SQ cells on the profile-off build, P1 to P3 on the profile-on build

## Step 1: Build the tagged release and run the P1 and P3 cells
**Goal**: The tagged build exists on the host and the cells the architecture report needs first are measured.
**Implementation Logic**:
Send the tagged sources with `git archive rdm-bench-pilot | ssh dlb2 tar -x -C <scratch dir>`, build `cargo build --release -p rdm-bench --locked` and again with `--features profile` into `~/rdm-bench-target`, and copy each binary to a path named by its SHA. The host has no Python or uv, and needs none: the gate, the order and the mtime-preserving copy are in the Rust binary. Generate the masters on the host with `rdm-bench generate`.
Run the `matrix` subcommand (bench_cells' host, cell-filter and output options, used as built) on the P1 and P3 cells with the profile-on build at n = 10, the load gate on and the order randomized, one cell after another. Copy the output into `crates/rdm-bench/study/data/real/dlb2`. The session `rdm-run-dlb2` supervises over ssh with read-only polls (`uptime`, the tail of the matrix log) at long intervals, ends its wait when the process exits or fails, and copies the output back with `scp`; it runs `check_coverage.py` on the Mac against the copied data.
**Deliverables**: `crates/rdm-bench/study/data/real/dlb2/runs.csv`, `crates/rdm-bench/study/data/real/dlb2/stages.csv`, `crates/rdm-bench/study/data/real/dlb2/throughput.csv`: the P1 and P3 cells; `__reports__/rdm_read_path_efficiency/leaves/run_dlb2/01-report.md`: section "Build and binaries"
**Consistency Checks**: `uv run <designing-tests>/scripts/study_contract.py check crates/rdm-bench/study/data/real/dlb2/manifest.json` (expected: PASS)
**Commit**: `chore(rdm-bench): record the dlb2 P1 and P3 baseline`

## Step 2: The remaining cells
**Goal**: Every other cell of the matrix is measured at n = 10.
**Implementation Logic**:
Run the remaining cells: SQ1 to SQ3 on the profile-off build (the five sizes × the two histories × the paths, and the P4 concurrency shapes whose throughput feeds SQ3), then the P2 write cells on the profile-on build. The matrix runs as a detached process on the host (`tmux` if it is installed, otherwise `nohup`) so that a lost ssh connection does not end it. The load gate excludes and reruns; each exclusion is recorded with its reason. Append the output to `crates/rdm-bench/study/data/real/dlb2`.
**Deliverables**: `crates/rdm-bench/study/data/real/dlb2/runs.csv`, `crates/rdm-bench/study/data/real/dlb2/stages.csv`, `crates/rdm-bench/study/data/real/dlb2/throughput.csv`: all remaining cells
**Consistency Checks**: `uv run <designing-tests>/scripts/study_contract.py check crates/rdm-bench/study/data/real/dlb2/manifest.json` (expected: PASS)
**Commit**: `chore(rdm-bench): record the dlb2 baseline`

## Step 3: Coverage, attrition and report
**Goal**: No cell is missing, and the host's story is on record.
**Implementation Logic**:
Run `check_coverage.py` for this host; for each missing cell or unexplained exclusion, rerun it, and never edit a CSV by hand. Write `01-report.md` (writing-reports findings type): the host, OS, filesystem, CPU and load at start and end, the attrition table (runs excluded, by reason), the copy method, and anything the verifier of `findings_report` will need. A harness defect found here is a finding for the coordinator; an amendment, not a patch, fixes it, and invalidates the runs.
**Deliverables**: `__reports__/rdm_read_path_efficiency/leaves/run_dlb2/01-report.md`: sections "Host", "Attrition", "Findings"
**Consistency Checks**: `uv run crates/rdm-bench/study/check_coverage.py --host dlb2 --data crates/rdm-bench/study/data/real/dlb2` (expected: PASS)
**Commit**: `docs(reports): record the dlb2 run and its attrition`
