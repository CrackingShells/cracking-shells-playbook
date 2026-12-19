# Findings: the write path and the handle

**Goal**: Eliott knows whether the campaign met C1 to C12 on every host, and what a write and a consumer cost before and after.
**Pre-conditions**:
- [ ] The four after-B runs are `done`
**Success Gates**:
- ⬜ [static] `__reports__/rdm_write_path/05-findings_write_path_v0.md` judges C1, C2, C5 (32 MB), C6 (D4; TOST ±10 %), C8 (300 reads/s; zero torn reads) and C9 to C12 (as in `findings_a`) per host, and C3, C4, C7 by their guards, every outcome shown
- ⬜ [static] Stacked stages baseline → after A → after B per host, and memory per process before and after
- ⬜ [run] `study_contract.py check` prints `RESULT=OK` on every after-B manifest, and `compare` proves them swappable
**References**: [R01 §9](../../../../../../../../../../../../../../../__reports__/rdm_write_path/01-design_write_path_v0.md); [R02 §5](../../../../../../../../../../../../../../../__reports__/m2-graph-engine/02-architecture_consumer_handle_v1.md) — contracts C1 to C8

## Step 1: Write the final findings
**Goal**: The campaign's verdict is on record.
**Implementation Logic**:
Written by the coordinator with `writing-reports` (findings); verified by a fresh Sonnet verifier that reruns the battery and checks each number against the CSVs. Open with what it means for M2a.
**Deliverables**: `__reports__/rdm_write_path/05-findings_write_path_v0.md`; `crates/rdm-bench/study/figures/write_path/after_b/`
**Consistency Checks**: `uv run --project crates/rdm-bench/analysis python -m rdm_analysis.battery --judge crates/rdm-bench/study/data/write_path/after_b` (expected: PASS)
**Commit**: `docs(reports): judge the write path and the handle against their contracts`
