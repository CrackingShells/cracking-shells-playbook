# Battery per mix on bicmsi

**Goal**: The battery rerun on every kept mix on bic-msi, with the drift-control set on today's path, as the closing evidence
**Pre-conditions**:
- [ ] Every store leaf is merged or blocked, and `harness_rerun_fixes` is merged
- [ ] The release build is tagged `rdm-redesign-<sha>` (a new run version) and the binary copied to a path named by its SHA
- [ ] The baseline's masters are reused (their hashes match the baseline's rows)
**Success Gates**:
- ⬜ [run] The matrix prints its projection before it starts and stays within the host's budget (1 to 3 h per mix)
- ⬜ [run] Each kept mix's battery cells at n = 10, plus the drift-control set on today's path; `check_coverage.py` and `study_contract.py check` pass, and `compare` shows the datasets swappable with the baseline's
- ⬜ [run] Drift control: today's path in the new build lies within the baseline's interval at 1.6k, or the drift is reported per cell
- ⬜ [run] `uv run crates/rdm-bench/study/hygiene.py rerun_bicmsi` passes
- ⬜ [static] Its consumers (`findings_redesign`) can use the output as it is (the coordinator's sanity read of the diff at merge: an existing equivalent of each new helper, leftovers, the hot path's cost)
**References**: [R08 Redesign as gated experiments](../../../../../../../../../../../../../../../../__reports__/rdm_read_path_efficiency/08-design_redesign_experiments_v0.md) — R08 section 5; R07 section 8; [R07 Architecture report v0](../../../../../../../../../../../../../../../../__reports__/rdm_read_path_efficiency/07-architecture_read_path_v0.md) — the direction; [Campaign README, Gotchas](../../../../../../../../../../../../../../../../__roadmap__/rdm-read-path/README.md) — the shared preamble (no leaf is alone), quoted in every brief; [Redesign README, Gotchas](../../../../../README.md) — the product-code charter

## Step 1: Run the matrix
**Goal**: The redesign is measured as built, never as a sum of options.
**Implementation Logic**:
Run the matrix per mix on bic-msi, detached and re-armable, with nothing else heavy on the host.
**Deliverables**: `crates/rdm-bench/study/data/real_redesign/bicmsi/`; `__reports__/rdm_read_path_efficiency/leaves/rerun_bicmsi/01-report.md`
**Consistency Checks**: `uv run /Users/hacker/.claude/plugins/cache/cracking-shells/designing-tests/1.1.0/skills/designing-tests/scripts/study_contract.py check crates/rdm-bench/study/manifest.json` (expected: PASS)
**Commit**: `docs(reports): rerun the battery on the redesign on bic-msi`
