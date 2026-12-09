# Run: CI

**Goal**: The bench job body in `.github/workflows/rust.yml` runs the matrix on the three GitHub runner OS in nine dispatches of one run each (Eliott, 2026-12-04; the session is the prefix of `run_id`, the dispatch stays the `cluster_id`), records Windows Defender's effect, and carries the step that runs the known-truth run G7 in CI.
**Pre-conditions**:
- [ ] The redesigned harness is merged and the pilot tag freezes it, so a dispatch runs the sessions matrix
- [ ] The pilot tag `rdm-bench-pilot` exists and `git diff --quiet rdm-bench-pilot HEAD -- crates/rdm-bench/src crates/rdm-engine crates/stichotrope-rs Cargo.lock` passes
- [x] Eliott approved (2026-12-04) the pushes to `feat/rdm-read-path` that the three `bench` dispatches need; the dispatches run on the branch at the pilot tag's commit, and the tag itself stays local unless he says otherwise
- [ ] The scaffold's skeleton `bench` job and the `bench` dispatch input are in `rust.yml`
**Success Gates**:
- ⬜ [run] The workflow parses and the `bench` job has a three-OS matrix, runs only on the `bench` input, uploads its data as an artifact; a `truth` job runs `uv run --project crates/rdm-bench/analysis python -m rdm_analysis.truth` and an `analysis` job runs the study's pytest: the check of Step 1 exits 0
- ⬜ [run] `git diff --quiet rdm-bench-pilot HEAD -- crates/rdm-bench/src crates/rdm-engine crates/stichotrope-rs Cargo.lock` passes at the end of the leaf
- ⬜ [static] Windows cells run twice, in `RUNNER_TEMP` and in the workspace, each row recording Defender's state (from `Get-MpComputerStatus`), so that its effect is a difference between the two
- ⬜ [static] The bench job's runtime is measured on the first dispatch and recorded in `__reports__/rdm_read_path_efficiency/leaves/run_ci/01-report.md`; if generating 16k × 10× through the store would exceed the job's `timeout-minutes` (R01 gives no number, so the leaf proposes one from the measurement and reports it), that cell is dropped before the other two, written as an excluded row by `matrix --skip <cell> --reason ci_budget`, and the evolution-log entry R01 asks for is requested from the coordinator (the manifest is not this leaf's; a finding)
- ⬜ [run] After nine dispatches, `uv run crates/rdm-bench/study/check_coverage.py --host <os> --data crates/rdm-bench/study/data/real/ci/<os>` passes for each of the three CI OS (the host names `cells_expected.csv` uses), each exclusion with its reason, and `cluster_id` is the dispatch
- ⬜ [static] The G7 step is the last step of one leg, after that leg's timed cells, so G7 never shares a runner with timing; it stays inert until `analysis_truth` merges `truth.py`, and its first green run is `analysis_truth`'s evidence
- ⬜ [static] CI has no load gate, and neither has any host since A2; the load average is recorded per row and the dispatch is the cluster, reported as such
- ⬜ [static] Role-based n on CI is decided here and recorded as `role` and `runs` in the CI rows of `crates/rdm-bench/study/cells_expected.csv`: proposed, battery in 9 dispatches of 1 run (as agreed 2026-12-04) and probes in 3 dispatches, for Eliott to confirm. The 16k × 10× cell is reconsidered with the sharded generator: 1 274 s CPU on the Mac, about 6.6 min of wall time on a 4-vCPU runner at efficiency 0.8 (an assumption, measured on the first dispatch), against the job's `timeout-minutes`
- ⬜ [run] `uv run crates/rdm-bench/study/hygiene.py run_ci` passes
- ⬜ [static] Its consumers (`findings_report`, `architecture_report`, `analysis_truth` (its G7 step)) can use the output as it is
**References**: [R01 Part 1, "Windows Defender" and "Sample size and budget"](../../../../../../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — the twice-run Windows cells, 3 dispatches × 3 runs, the 16k × 10× budget rule; [R01 Part 2, "Build variants in CI"](../../../../../../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — profile on and off on three OS; `.github/workflows/rust.yml` — the file this leaf edits

## Step 1: The bench job body and the G7 step
**Goal**: A dispatch with `bench` runs the whole matrix on each OS and uploads its data.
**Implementation Logic**:
Fill the skeleton `bench` job: a matrix of `ubuntu-latest`, `macos-latest` and `windows-latest`; checkout; Rust stable with a cache scoped to the bench; `cargo build --release -p rdm-bench --locked` with and without `--features profile`; the harness's `matrix` with host set to the OS, the P1 and P3 cells first, three runs per dispatch, the dispatch's `github.run_id` as `cluster_id`, `--skip` for any dropped cell; on Windows, a second pass with the run copies under `RUNNER_TEMP`, the first in the workspace, each recording `Get-MpComputerStatus`; `actions/upload-artifact` of the CSVs; and, last on the Linux leg after its timed cells, a step setting up `uv` and running `uv run --project crates/rdm-bench/analysis python -m rdm_analysis.truth` (G7). Set `timeout-minutes` from the budget in the gate.
**Deliverables**: `.github/workflows/rust.yml`: job `bench` (matrix, build steps, `matrix` step, Defender pass, `upload-artifact`, the G7 step)
**Consistency Checks**: `uv run --with pyyaml python -c "import yaml; w=yaml.safe_load(open('.github/workflows/rust.yml')); b=str(w['jobs']['bench']); t=str(w['jobs']['truth']); a=str(w['jobs']['analysis']); assert 'windows' in b and 'upload-artifact' in b and 'rdm_analysis.truth' in t and 'pytest' in a"` (expected: PASS)
**Commit**: `ci(rust): run the bench matrix on three OS and the known-truth run`

## Step 2: First dispatch and the budget decision
**Goal**: The runtime is measured and the 16k × 10× cell is kept or dropped on evidence.
**Implementation Logic**:
With Eliott's word, push and dispatch once (`gh workflow run rust.yml -f bench=true`), watch it to completion (a wait that ends by itself), and record each OS leg's runtime and the generation time of the largest cell. If the largest cell would exceed the budget, drop it first (Step 1's `--skip`), record the decision, and ask the coordinator for the evolution-log entry. Download the artifact with `gh run download` into `crates/rdm-bench/study/data/real/ci/<os>/`.
**Deliverables**: `.github/workflows/rust.yml`: the `timeout-minutes` and any `--skip` set from the measurement; `crates/rdm-bench/study/data/real/ci/<os>/`: the first dispatch's `runs.csv`, `stages.csv`, `throughput.csv`; `__reports__/rdm_read_path_efficiency/leaves/run_ci/01-report.md`: section "First dispatch and budget"
**Consistency Checks**: `uv run <designing-tests>/scripts/study_contract.py check crates/rdm-bench/study/data/real/ci/manifest.json` (expected: PASS)
**Commit**: `chore(rdm-bench): record the first CI dispatch and set the job budget`

## Step 3: Two more dispatches, coverage and report
**Goal**: Three dispatches per OS, covered and explained.
**Implementation Logic**:
Dispatch eight more times, download each artifact into the same per-OS directory (distinct `cluster_id`s), run `check_coverage.py` for each OS, rerun what is missing, and write the report: the runtime per OS, the Defender difference as a table (workspace against `RUNNER_TEMP`), the attrition, and the finding on the missing CI load gate.
**Deliverables**: `crates/rdm-bench/study/data/real/ci/<os>/`: nine dispatches' rows; `__reports__/rdm_read_path_efficiency/leaves/run_ci/01-report.md`: sections "Runtime per OS", "Defender", "Attrition", "Findings"
**Consistency Checks**: `uv run crates/rdm-bench/study/check_coverage.py --host <os> --data crates/rdm-bench/study/data/real/ci/<os>` (expected: PASS)
**Commit**: `chore(rdm-bench): record the CI baseline on three OS`
