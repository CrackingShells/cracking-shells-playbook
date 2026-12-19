# Findings: after A

**Goal**: Eliott knows whether phase A met C1 to C4 and C9 to C12 on every host before phase B starts.
**Pre-conditions**:
- [ ] The four after-A runs are `done`
**Success Gates**:
- ⬜ [static] `__reports__/rdm_write_path/03-findings_after_a_v0.md` judges C1 (slope < 0.1) and C2 (slope ≤ 1; non-inferiority at δ = 0.10) per host and cell, C9 (slope < 0.1), C10 and C12 (non-inferiority at each host's agreed margin), C11 (no refusal; hold p99 ≤ 17 ms on Linux and the Mac, 170 ms on Windows, the 1 write in 10 that presents `expected_tree_rev` counted toward refusals, left out of the hold line and reported as its own class, with the share at which the lock saturates), and C3 and C4 by their guards, every outcome shown, nulls included
- ⬜ [static] The stacked stages per host for baseline and after A, and the per-leaf progress column, are rendered from the pre-specified figure code
- ⬜ [run] `study_contract.py check` prints `RESULT=OK` on every after-A manifest, and `compare` proves them swappable with the baseline's
- ⬜ [static] Eliott has read this report and `review_a`'s
**References**: [R01 §9](../../../../../../../../../../__reports__/rdm_write_path/01-design_write_path_v0.md) — the battery and its lines

## Step 1: Write the after-A findings
**Goal**: The phase A verdict is on record.
**Implementation Logic**:
Written by the coordinator with `writing-reports` (findings); verified by a fresh Sonnet verifier, which reruns `judge_write_path` and checks each number against the CSVs. Open with what it means for phase B. A contract that fails on a host is a finding with its stage profile, never argued away.
**Deliverables**: `__reports__/rdm_write_path/03-findings_after_a_v0.md`; `crates/rdm-bench/study/figures/write_path/after_a/`
**Consistency Checks**: `uv run --project crates/rdm-bench/analysis python -m rdm_analysis.battery --judge crates/rdm-bench/study/data/write_path/after_a` (expected: PASS)
**Commit**: `docs(reports): judge phase A against its contracts`
