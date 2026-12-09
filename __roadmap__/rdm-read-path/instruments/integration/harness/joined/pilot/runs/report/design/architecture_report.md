# Architecture report

**Goal**: `07-architecture_read_path_v0.md` chooses a mix of options A, B, D and E (the shared snapshot, Eliott 2026-12-09) from the baseline's numbers, with each recommendation citing a row id of the findings report, and Eliott approves it. His approval opens the redesign leaves, which are added by amendment.
**Pre-conditions**:
- [ ] `findings_report` is merged, with its verifier's verdict, and its P1 and P3 rows carry row ids
- [ ] The P5 and P6 answers are in the findings report (their probe code is deleted)
**Success Gates**:
- ✅ [run] Every findings row id cited in `__reports__/rdm_read_path_efficiency/07-architecture_read_path_v0.md` (content-keyed, e.g. `P3-dlb2-list_only-16000x10`, `P1-mac-cold_open-16000x10`, `SQ3-dlb2-procs_p30_w0`) exists in `__reports__/rdm_read_path_efficiency/06-findings_baseline_v0.md`: the check of Step 2 exits 0
- ✅ [static] Each recommendation cites at least one P1 or P3 row id, a stage under 10% of a path at 16k is not named as a target, and an option is recommended only where its P3 ceiling is 2× or more on the path it targets (R01 P1 and P3)
- ✅ [static] (Eliott 2026-12-09) Option E, a shared read-only memory-mapped snapshot updated page by page with lock-free readers, has no P3 ceiling: the report states what the baseline does bound for it (memory per handle, decode cost, the one-handle concurrency limit) and what it does not, and names the probe that must bound it before the redesign commits to it
- ✅ [static] (Eliott 2026-12-09) The report opens with a plain-language section: what the numbers mean for the next steps and what Eliott decides. Every row id, option letter and probe label is given its plain name wherever it is used
- ✅ [static] (Eliott 2026-12-09) The closing evidence reads the redesign through two lenses: the study's lines, and the gain per OS (baseline over redesign, per path and size), with the gain on one OS setting the range to reach on the others
- ✅ [static] The report follows the writing-reports architecture type: diagrams and schemas first, the options and their combinations compared on the numbers, the contracts the redesign changes (I10 and the stat walk for A; the notification fallback P6 found for B; typed decode and `rev` encodes for D; S1, S2, S13 and `tree_rev` from P2 and P4), a risk register, and no implementation
- ✅ [static] The closing evidence is specified: the battery rerun on the redesigned store on the same data contract, so that the redesign's datasets can be swapped for the baseline's, and the redesign leaves are listed for the amendment
- ✅ [behavioral] Eliott has read the report and approved it, recorded in its header with his name and the date; a rejected report goes back to its author — approved 2026-12-09, as it stands, recorded in the report's header
- ✅ [run] `uv run crates/rdm-bench/study/hygiene.py architecture_report` passes
- ✅ [static] Its consumers (Eliott's approval, the amendment that adds the redesign leaves) can use the output as it is: approved as direction 2026-12-09; amendment A6 builds on it
**References**: [R01 Part 1, RQ and probes P1 to P6](../../../../../../../../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — what each option removes and how each is bounded; [R01 Part 3, architecture_report row](../../../../../../../../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — the citation rule and the approval gate; the findings report `06-findings_baseline_v0.md` — the numbers this report may use

## Step 1: Draft from the numbers
**Goal**: The options are compared on the baseline, not on argument.
**Implementation Logic**:
Read `06-findings_baseline_v0.md` and write the report (writing-reports architecture type). Start from where the cost goes (P1 rows), then each option's ceiling (P3 rows): A (list only; list plus stat of node files only; I10 narrowed per P5), B (read without revalidation; the fallback P6 requires), D (typed decode against `Value`; `rev` with one encode against two; digest MB/s). Add the concurrency limit (P4) and the write-path items (P2). Compare A, B, D and their combinations, mark each where its gain on its target path is below 2×, and finish with a risk register and the redesign's closing evidence.
**Deliverables**: `__reports__/rdm_read_path_efficiency/07-architecture_read_path_v0.md`: sections "Where the cost goes", "Option ceilings", "Combinations", "Contracts changed", "Risk register", "Recommendation", "Closing evidence"
**Consistency Checks**: `test -s __reports__/rdm_read_path_efficiency/07-architecture_read_path_v0.md && grep -c 'P3-' __reports__/rdm_read_path_efficiency/07-architecture_read_path_v0.md` (expected: PASS)
**Commit**: `docs(reports): choose the read path redesign from the baseline`

## Step 2: Every citation resolves
**Goal**: No recommendation rests on a row that does not exist.
**Implementation Logic**:
Check that every findings row id (P1 to P4, SQ1 to SQ3) in the architecture report is a row id in the findings report, and that each recommendation in the "Recommendation" section cites one. Fix the report, not the findings.
**Deliverables**: `__reports__/rdm_read_path_efficiency/07-architecture_read_path_v0.md`: section "Recommendation" with its citations
**Consistency Checks**: `python3 -c "import re,sys; R=r'\b(?:P[1-4]|SQ[1-3])-[a-z0-9]+-[A-Za-z0-9_]+(?:-\d+x\d+)?\b'; a=open('__reports__/rdm_read_path_efficiency/07-architecture_read_path_v0.md').read(); f=open('__reports__/rdm_read_path_efficiency/06-findings_baseline_v0.md').read(); ids=set(re.findall(R,a)); sys.exit(1 if (not ids or not ids <= set(re.findall(R,f))) else 0)"` (expected: PASS)
**Commit**: `docs(reports): tie each recommendation to a findings row`

## Step 3: Eliott's approval
**Goal**: The gate that opens the redesign is closed with a name.
**Implementation Logic**:
Hand the report to Eliott. Record his approval, with his name and the date, in the report's header. If he asks for a change, revise and ask again; nothing is added to the roadmap before he approves. After approval the coordinator adds the redesign leaves by amendment, and the battery is rerun on the redesigned store as the closing evidence.
**Deliverables**: `__reports__/rdm_read_path_efficiency/07-architecture_read_path_v0.md`: header line "Approved by"
**Consistency Checks**: `grep -q 'Approved by' __reports__/rdm_read_path_efficiency/07-architecture_read_path_v0.md` (expected: PASS)
**Commit**: `docs(reports): record the approval of the read path architecture`
