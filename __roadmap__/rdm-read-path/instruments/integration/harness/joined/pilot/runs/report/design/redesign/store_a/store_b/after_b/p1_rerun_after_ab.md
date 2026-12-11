# Stage profile after A and B

**Goal**: The stage profile (P1) on the store with the kept mix of A and B, which decides option D and states the floors left after A and B
**Pre-conditions**:
- [ ] `store_b_notifications` is merged or blocked
**Success Gates**:
- ⬜ [run] The P1 cells at 16 000 x 10x on the profile-on build, 3 runs per host, under the kept mix's read setting; `study_contract.py check` prints RESULT=OK on the dataset
- ⬜ [static] Decode is named as 10% or more of a path, or not, which decides `store_d_typed_decode`; the reverse index and plan application shares are stated against `ceilings_redesign`'s ceilings
- ⬜ [run] `uv run crates/rdm-bench/study/hygiene.py p1_rerun_after_ab` passes
- ⬜ [static] Its consumers (`store_d_typed_decode`, `architecture_v1`) can use the output as it is (the coordinator's sanity read of the diff at merge: an existing equivalent of each new helper, leftovers, the hot path's cost)
**References**: [R08 Redesign as gated experiments](../../../../../../../../../../../../../../__reports__/rdm_read_path_efficiency/08-design_redesign_experiments_v0.md) — R07 sections 2 and 3 (D held); [R07 Architecture report v0](../../../../../../../../../../../../../../__reports__/rdm_read_path_efficiency/07-architecture_read_path_v0.md) — the direction; [Campaign README, Gotchas](../../../../../../../../../../../../../../__roadmap__/rdm-read-path/README.md) — the shared preamble (no leaf is alone), quoted in every brief; [Redesign README, Gotchas](../../../README.md) — the product-code charter

## Step 1: Profile and decide
**Goal**: D is built only if the profile names it.
**Implementation Logic**:
Run the P1 cells per host with the released bench binary, and write the shares and the verdict for D.
**Deliverables**: `__reports__/rdm_read_path_efficiency/leaves/p1_rerun_after_ab/01-report.md`; `crates/rdm-bench/study/data/p1_after_ab/`
**Consistency Checks**: `uv run /Users/hacker/.claude/plugins/cache/cracking-shells/designing-tests/1.1.0/skills/designing-tests/scripts/study_contract.py check crates/rdm-bench/study/manifest.json` (expected: PASS)
**Commit**: `docs(reports): profile the stages after A and B`
