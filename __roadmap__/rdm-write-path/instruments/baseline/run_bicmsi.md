# Baseline run: bic-msi

**Goal**: The `baseline` dataset for bic-msi is measured, conforms to the study contract and covers every expected cell.
**Pre-conditions**:
- [ ] Every leaf above this level is `done`, and the tag `rdm-write-path-baseline` is cut on `feat/rdm-write-path`
- [ ] `budget.py --emit-grid` projects this host's grid within its cap (bic-msi 7 h 30); a projection over it went to Eliott, priced, and he agreed
- [ ] The shipped masters' mtimes are at least 60 s older than the host clock (clock-skew preflight)
**Success Gates**:
- ⬜ [run] `uv run <designing-tests>/scripts/study_contract.py check crates/rdm-bench/study/data/write_path/baseline/bicmsi/manifest.json` prints `RESULT=OK`
- ⬜ [run] `uv run crates/rdm-bench/study/check_coverage.py --host bicmsi --data <the run version's dir> --cells <the run version's dir>/logs/grid_baseline.csv --runs 3` finds every cell of the write grid the matrix ran for this host (corrected 2026-12-20: the default grid is the read path's), each exclusion with its reason
- ⬜ [run] `uv run crates/rdm-bench/study/seams.py --negative-control --host <host> --data <the profile-on dir> --data-off <the profile-off dir>` passes on this dataset: the negative control on the write cells, not seams' read-path data mode
- ⬜ [static] The run printed its projected duration before it started; projected and actual durations are recorded in the manifest
- ⬜ [static] The release target dir and run copies this leaf created on the host are deleted; the masters stay for the next version
**References**: [R01 §9](../../../../__reports__/rdm_write_path/01-design_write_path_v0.md) — the role of this run, the battery and the protocol; [read-path campaign, Gotchas](../../../rdm-read-path/README.md) — hosts, sessions, load as a covariate, masters shipped once

## Step 1: Run the matrix
**Goal**: The grid runs on bic-msi and its CSVs are back in the repository.
**Implementation Logic**:
Role: probe: exploratory pilot. Its slopes are descriptive "before" values; it sizes n. Grid: the write cells profile-off at 160, 500, 1.6k, 5k and 16k nodes × history 1 and 10 (n = 3), and the profile-on stage grid at 1.6k and 16k × 10 (n = 3). Load is recorded as a covariate, cell order randomized inside sessions, no idle gate; only our own heavy jobs are kept off the host during its matrix. Release build, profile-off for the battery cells and profile-on for the stage grid, both from the tag. A Sonnet subagent runs it over ssh, in a detached session. The matrix runs as a detached scheduled task that writes `run.exit`, so it survives the Mac sleeping; the wait re-arms on that file. The ssh shell is PowerShell: chain with `;`, never `&`. CrowdStrike Falcon is a fixed condition of this host, recorded in the manifest.
**Deliverables**: `crates/rdm-bench/study/data/write_path/baseline/bicmsi/runs.csv`, `stages.csv`, `throughput.csv`, `manifest.json`
**Consistency Checks**: `uv run <designing-tests>/scripts/study_contract.py check crates/rdm-bench/study/data/write_path/baseline/bicmsi/manifest.json` (expected: PASS)
**Commit**: `test(rdm-bench): record the baseline write-path run on bicmsi`
