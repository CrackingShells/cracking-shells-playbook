# Battery per mix on ci

**Goal**: The battery rerun on every kept mix on GitHub's three OS runners
**Pre-conditions**:
- [ ] As for the host reruns
- [ ] Eliott answered steering question 5 of report 07 (CI power: more replicates per OS, or per-OS ratios outside the pattern)
**Success Gates**:
- ⬜ [run] The dispatches the answer to question 5 sets, each with its job times recorded against the projection
- ⬜ [run] `check_coverage.py` and `study_contract.py check` pass per OS, and `compare` shows the datasets swappable with the baseline's CI datasets
- ⬜ [run] `uv run crates/rdm-bench/study/hygiene.py rerun_ci` passes
- ⬜ [static] Its consumers (`findings_redesign`) can use the output as it is (the coordinator's sanity read of the diff at merge: an existing equivalent of each new helper, leftovers, the hot path's cost)
**References**: [R08 Redesign as gated experiments](../../../../../../../../../../../../../../../../__reports__/rdm_read_path_efficiency/08-design_redesign_experiments_v0.md) — R07 section 10, question 5; [R07 Architecture report v0](../../../../../../../../../../../../../../../../__reports__/rdm_read_path_efficiency/07-architecture_read_path_v0.md) — the direction; [Campaign README, Gotchas](../../../../../../../../../../../../../../../../__roadmap__/rdm-read-path/README.md) — the shared preamble (no leaf is alone), quoted in every brief; [Redesign README, Gotchas](../../../../../README.md) — the product-code charter

## Step 1: Dispatch and collect
**Goal**: CI adds per-OS ratios and Defender's effect.
**Implementation Logic**:
Dispatch the bench job on `feat/rdm-read-path`, wait with `wait_for.sh` on each run, and collect the artifacts.
**Deliverables**: `crates/rdm-bench/study/data/real_redesign/ci/`; `__reports__/rdm_read_path_efficiency/leaves/rerun_ci/01-report.md`
**Consistency Checks**: `uv run /Users/hacker/.claude/plugins/cache/cracking-shells/designing-tests/1.1.0/skills/designing-tests/scripts/study_contract.py check crates/rdm-bench/study/manifest.json` (expected: PASS)
**Commit**: `docs(reports): rerun the battery on the redesign on CI`
