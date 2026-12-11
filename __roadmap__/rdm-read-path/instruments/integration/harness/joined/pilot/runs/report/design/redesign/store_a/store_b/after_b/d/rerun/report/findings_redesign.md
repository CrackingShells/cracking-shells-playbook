# Redesign findings report

**Goal**: The redesign's findings report: every kept mix against the study's lines and through the gain per OS, generated from the datasets
**Pre-conditions**:
- [ ] Every rerun and `analysis_gain_lens` are merged
- [ ] Eliott answered steering questions 6 (Windows when the two lenses disagree) and 7 (the Windows 16k cell) of report 07
**Success Gates**:
- ⬜ [run] A script regenerates every number of the report from the datasets, each number carrying its row id, and its output equals the report's tables
- ⬜ [static] Both lenses per path, size and OS; an inconclusive cell is shown as inconclusive and never read as a pass
- ⬜ [static] Figures have error bars and fitted curves (amendment A5), and every pre-specified cell is shown, nulls included
- ⬜ [static] The report opens in plain language with what the numbers mean for the choice of mix
- ⬜ [run] `uv run crates/rdm-bench/study/hygiene.py findings_redesign` passes
- ⬜ [static] Its consumers (`architecture_v1`) can use the output as it is (attacked by a fresh verifier, who also does the sanity read: an existing equivalent of each new helper, leftovers in the diff, the hot path's measured cost at the largest cell)
**References**: [R08 Redesign as gated experiments](../../../../../../../../../../../../../../../../../__reports__/rdm_read_path_efficiency/08-design_redesign_experiments_v0.md) — R06 (the baseline's report, as the shape); A5; [R07 Architecture report v0](../../../../../../../../../../../../../../../../../__reports__/rdm_read_path_efficiency/07-architecture_read_path_v0.md) — the direction; [Campaign README, Gotchas](../../../../../../../../../../../../../../../../../__roadmap__/rdm-read-path/README.md) — the shared preamble (no leaf is alone), quoted in every brief; [Redesign README, Gotchas](../../../../../../README.md) — the product-code charter

## Step 1: Generate and write
**Goal**: The choice of mix rests on numbers anyone can regenerate.
**Implementation Logic**:
Extend `regenerate_findings.py` to take the redesign's datasets beside the baseline's, render the figures, and write the report.
**Deliverables**: `__reports__/rdm_read_path_efficiency/09-findings_redesign_v0.md`; `crates/rdm-bench/study/figures/redesign/`
**Consistency Checks**: `uv run crates/rdm-bench/study/regenerate_findings.py --check` (expected: PASS)
**Commit**: `docs(reports): report the redesign against the lines and the baseline`
