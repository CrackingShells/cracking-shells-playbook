# Run: Mac

**Goal**: The full matrix is measured on this Mac (M3 Pro, APFS) at n = 10 or more, P1 and P3 cells first, load-gated, from the tagged release build copied to a SHA-named path.
**Pre-conditions**:
- [ ] The pilot tag `rdm-bench-pilot` exists and `git diff --quiet rdm-bench-pilot HEAD -- crates/rdm-bench/src crates/rdm-engine crates/stichotrope-rs Cargo.lock` passes
- [ ] The pilot's n is recorded in `crates/rdm-bench/study/manifest.json`; the run starts at n = 10 without waiting for Eliott's answer on n, and the runs he then approves are added
- [ ] The Mac is quiet and the coordinator has scheduled the run: no other session builds while it runs (the load gate would exclude every run), and `df -h /System/Volumes/Data` shows room for the masters and the run copies
**Success Gates**:
- ⬜ [run] `git diff --quiet rdm-bench-pilot HEAD -- crates/rdm-bench/src crates/rdm-engine crates/stichotrope-rs Cargo.lock` passes at the end of the leaf: the code that ran is the code the pilot tag froze
- ⬜ [run] `uv run crates/rdm-bench/study/check_coverage.py --host mac --data crates/rdm-bench/study/data/real/mac` passes: every cell of `cells_expected.csv` for this host is in `runs.csv` at n = 10 or more, each exclusion carries its reason, and every kept row starts below the load gate (1-minute load average below 1.5)
- ⬜ [run] `uv run <designing-tests>/scripts/study_contract.py check crates/rdm-bench/study/data/real/mac/manifest.json` prints `RESULT=OK` for the `real` datasets under `crates/rdm-bench/study/data/real/mac`
- ⬜ [static] Every row's `harness_sha` and `master_hash` match the tagged build and its master, the SHA-named binary path is recorded in `__reports__/rdm_read_path_efficiency/leaves/run_mac/01-report.md`, and the P1 and P3 cells were run first
- ⬜ [static] No other build and no simulation ran on the host during the matrix, and every excluded run (load gate, signature mismatch) was rerun and recorded as attrition
- ⬜ [run] `uv run crates/rdm-bench/study/hygiene.py run_mac` passes
- ⬜ [static] Its consumers (`findings_report`, `architecture_report`, the redesign's rerun) can use the output as it is
**References**: [R01 Part 1, "Protocol and cohort"](../../../../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — cells, load gate, order, inclusion; [R01 Part 3, run_* row and "Shared resources"](../../../../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — release builds, SHA-named binaries, one cell at a time; [R01 Part 2, "Which build measures what"](../../../../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — SQ cells on the profile-off build, P1 to P3 on the profile-on build

## Step 1: Build the tagged release and run the P1 and P3 cells
**Goal**: The tagged build exists on the host and the cells the architecture report needs first are measured.
**Implementation Logic**:
Check out the tag in a scratch worktree, build `cargo build --release -p rdm-bench --locked` and again with `--features profile` into one dedicated target directory in the scratchpad, and copy each binary to a path named by its SHA. Generate the masters once (`rdm-bench generate`), reused by key.
Run the `matrix` subcommand (bench_cells' host, cell-filter and output options, used as built) on the P1 and P3 cells with the profile-on build at n = 10, the load gate on and the order randomized, one cell after another. Copy the output into `crates/rdm-bench/study/data/real/mac`. The coordinator watches the run itself (a background process, with a wait that ends by itself), never polling in a loop.
**Deliverables**: `crates/rdm-bench/study/data/real/mac/runs.csv`, `crates/rdm-bench/study/data/real/mac/stages.csv`, `crates/rdm-bench/study/data/real/mac/throughput.csv`: the P1 and P3 cells; `__reports__/rdm_read_path_efficiency/leaves/run_mac/01-report.md`: section "Build and binaries"
**Consistency Checks**: `uv run <designing-tests>/scripts/study_contract.py check crates/rdm-bench/study/data/real/mac/manifest.json` (expected: PASS)
**Commit**: `chore(rdm-bench): record the mac P1 and P3 baseline`

## Step 2: The remaining cells
**Goal**: Every other cell of the matrix is measured at n = 10.
**Implementation Logic**:
Run the remaining cells: SQ1 to SQ3 on the profile-off build (the five sizes × the two histories × the paths, and the P4 concurrency shapes whose throughput feeds SQ3), then the P2 write cells on the profile-on build. Masters are keyed and read-only; each run copies its master to `runs/<run_id>/` with the mtimes kept. The load gate excludes and reruns; each exclusion is recorded with its reason. Append the output to `crates/rdm-bench/study/data/real/mac`.
**Deliverables**: `crates/rdm-bench/study/data/real/mac/runs.csv`, `crates/rdm-bench/study/data/real/mac/stages.csv`, `crates/rdm-bench/study/data/real/mac/throughput.csv`: all remaining cells
**Consistency Checks**: `uv run <designing-tests>/scripts/study_contract.py check crates/rdm-bench/study/data/real/mac/manifest.json` (expected: PASS)
**Commit**: `chore(rdm-bench): record the mac baseline`

## Step 3: Coverage, attrition and report
**Goal**: No cell is missing, and the host's story is on record.
**Implementation Logic**:
Run `check_coverage.py` for this host; for each missing cell or unexplained exclusion, rerun it, and never edit a CSV by hand. Write `01-report.md` (writing-reports findings type): the host, OS, filesystem, CPU and load at start and end, the attrition table (runs excluded, by reason), the copy method, and anything the verifier of `findings_report` will need. A harness defect found here is a finding for the coordinator; an amendment, not a patch, fixes it, and invalidates the runs.
**Deliverables**: `__reports__/rdm_read_path_efficiency/leaves/run_mac/01-report.md`: sections "Host", "Attrition", "Findings"
**Consistency Checks**: `uv run crates/rdm-bench/study/check_coverage.py --host mac --data crates/rdm-bench/study/data/real/mac` (expected: PASS)
**Commit**: `docs(reports): record the mac run and its attrition`
