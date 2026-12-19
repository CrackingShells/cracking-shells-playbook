# Findings: baseline

**Goal**: The baseline says where a write's time goes on each host, whether R01's leaf order matches those costs, and the n the battery needs, which Eliott agrees.
**Pre-conditions**:
- [ ] The four baseline runs are `done`
**Success Gates**:
- ⬜ [static] `__reports__/rdm_write_path/02-findings_baseline_v0.md` gives per host the stacked stages of each write cell (the Mac's unattributed ~140 ms and the first Windows write stages included), the descriptive slopes, and the variance per cell, all labelled exploratory
- ⬜ [run] `uv run --project crates/rdm-bench/analysis python -m rdm_analysis.sizing --manifest crates/rdm-bench/study/data/write_path/baseline/<host>/manifest.json` gives n per cell by simulation at the agreed lines, with its sensitivity curve
- ⬜ [static] Eliott agreed n and its source; the agreement is recorded in `manifest.json`'s evolution log. For C10 and C12, n is chosen against the budget and their margins follow from it in each `after_a` leaf (E3), so no margin is agreed here
- ⬜ [static] The known-truth runs are rerun with the baseline's variances, and still show the false-pass rate and power of `analysis_truth`'s report or a recorded change
**References**: [R01 §9.1, §9.3](../../../../../__reports__/rdm_write_path/01-design_write_path_v0.md) — what the baseline answers and never does

## Step 1: Write the baseline findings
**Goal**: The next level starts from measured costs and an agreed n.
**Implementation Logic**:
Written by the coordinator with `writing-reports` (findings). Open with what it means for phase A: does the stage order of R01 §4 match the measured costs, and if not, which leaf a stage belongs to. Size n by simulation, give the runtime each n costs per host with `budget.py`, and ask Eliott to agree n. A cost the design did not expect is a deviation-log entry, not a quiet change of scope. This leaf uses the analysis code as at its cut; `concurrency_probe`'s additions arrive at its merge, and its first margin estimate per n is shown beside the n table once both are done.
**Deliverables**: `__reports__/rdm_write_path/02-findings_baseline_v0.md`; `crates/rdm-bench/study/manifest.json`: the evolution-log entry for n
**Consistency Checks**: `uv run <designing-tests>/scripts/study_contract.py check crates/rdm-bench/study/manifest.json` (expected: PASS)
**Commit**: `docs(reports): report where a write's time goes before phase A`
