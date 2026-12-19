# After A run: CI

**Goal**: The `after_a` dataset for CI (Linux, macOS, Windows hosted runners) is measured, conforms to the study contract and covers every expected cell.
**Pre-conditions**:
- [ ] Every leaf above this level is `done`, and the tag `rdm-write-path-after-a` is cut on `feat/rdm-write-path`
- [ ] `budget.py --emit-grid` projects this host's grid, Step 1's pilot cells included, within its cap (the hosted runners' 6 h job limit); a projection over it went to Eliott, priced, and he agreed
- [ ] The shipped masters' mtimes are at least 60 s older than the host clock (clock-skew preflight)
**Success Gates**:
- ⬜ [run] `uv run <designing-tests>/scripts/study_contract.py check crates/rdm-bench/study/data/write_path/after_a/ci/manifest.json` prints `RESULT=OK`
- ⬜ [run] `uv run crates/rdm-bench/study/check_coverage.py --host ci --data crates/rdm-bench/study/data/write_path/after_a/ci` finds every cell of `cells_expected.csv` for this host, each exclusion with its reason
- ⬜ [run] `uv run crates/rdm-bench/study/seams.py --negative-control --host <host> --data <the profile-on dir> --data-off <the profile-off dir>` passes on this dataset
- ⬜ [static] This host's δ for C10 and C12 was fixed by Step 1's pilot and recorded in the evolution log before Step 2's first run, under the ceilings or agreed by Eliott
- ⬜ [static] The run printed its projected duration before it started; projected and actual durations are recorded in the manifest
- ⬜ [static] The release target dir and run copies this leaf created on the host are deleted; the masters stay for the next version
**References**: [R01 §9](../../../../../../../../../__reports__/rdm_write_path/01-design_write_path_v0.md) — the role of this run, the battery and the protocol; [read-path campaign, Gotchas](../../../../../../../../rdm-read-path/README.md) — hosts, sessions, load as a covariate, masters shipped once

## Step 1: Pilot and margins (E3)
**Goal**: This host's margins for C10 and C12 are fixed from the phase A engine's own noise before any confirmatory run.
**Implementation Logic**:
Probe, exploratory pilot: the 1-writer and 4-writer cells at 1.6k and 16k × 10, 5 runs each, from the tag, profile-off, never pooled with Step 2's runs. `rdm_analysis.sizing` computes δ by E3's rule (R06 §10) at the agreed n from the point estimates of both arms' spreads, and the power at their upper 80 % bound. Under the ceilings (0.25 for C10, 0.10 for C12), δ and its source go into the evolution log of `pilot/manifest.json`, which the confirmatory manifest cites and Step 2 runs. Over a ceiling, stop: the coordinator takes it to Eliott, priced.
**Deliverables**: `crates/rdm-bench/study/data/write_path/after_a/ci/pilot/` (CSVs and manifest); the evolution-log entry
**Consistency Checks**: `uv run <designing-tests>/scripts/study_contract.py check crates/rdm-bench/study/data/write_path/after_a/ci/pilot/manifest.json` (expected: PASS)
**Commit**: `test(rdm-bench): fix the C10 and C12 margins on ci from a pilot`

## Step 2: Run the matrix
**Goal**: The grid runs on CI (Linux, macOS, Windows hosted runners) and its CSVs are back in the repository.
**Implementation Logic**:
Role: guard: the confirmatory battery for C1 and C2, and C9 to C12 (A1), at the n agreed at `findings_baseline`. Grid: the C1 and C2 cells and `concurrency_probe`'s lock-hold cells (at this host's margins from Step 1) profile-off at the agreed n, and the profile-on stage grid. Load is recorded as a covariate, cell order randomized inside sessions, no idle gate; only our own heavy jobs are kept off the host during its matrix. Release build, profile-off for the battery cells and profile-on for the stage grid, both from the tag. The coordinator dispatches it. CI gives per-OS numbers, not gates (no cross-OS claim; an unavailable macOS runner is not a CI failure). The dispatch pins `BENCH_HARNESS_SHA` to this version's tag; pushing the branch for the dispatch needs Eliott's word.
**Deliverables**: `crates/rdm-bench/study/data/write_path/after_a/ci/runs.csv`, `stages.csv`, `throughput.csv`, `manifest.json`
**Consistency Checks**: `uv run <designing-tests>/scripts/study_contract.py check crates/rdm-bench/study/data/write_path/after_a/ci/manifest.json` (expected: PASS)
**Commit**: `test(rdm-bench): record the after_a write-path run on ci`
