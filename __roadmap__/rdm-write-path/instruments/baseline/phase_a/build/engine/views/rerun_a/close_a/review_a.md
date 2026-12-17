# Review: phase A consolidation

**Goal**: Phase A's whole diff holds one convention per concern, no duplicated logic, no shadowing helper and no dead path, even where each leaf was correct alone.
**Pre-conditions**:
- [ ] The four after-A runs are `done`
**Success Gates**:
- ⬜ [static] `__reports__/rdm_write_path/04-review_phase_a_v0.md` lists each finding with file, line and owning leaf, or states that none was found per category
- ⬜ [static] Every loop on the write path was read for a scan of the whole state that neither allocates nor touches the disk (the op-cost guard's blind spot)
- ⬜ [static] Each finding is fixed by the implementer of its owning leaf, re-verified, and merged before phase B, or ruled by Eliott
**References**: [R01 §5, §7](../../../../../../../../../../__reports__/rdm_write_path/01-design_write_path_v0.md) — the deletion lists and the risks this review covers

## Step 1: Consolidation review
**Goal**: Phase A is reviewed as one change.
**Implementation Logic**:
A fresh Sonnet verifier, not the coordinator, reads `git diff <scaffold base>..feat/rdm-write-path` and assumes something is wrong: duplicated logic, two conventions for one concern (e.g. two ways of computing a path or a scope), helpers that shadow existing ones, deletion-list leftovers, confirms not culled, guards that could not fail, and the hot loops' op counts. Fixes go back to the owning implementer through `SendMessage`.
**Deliverables**: `__reports__/rdm_write_path/04-review_phase_a_v0.md`
**Consistency Checks**: `cargo test --workspace --features rdm-engine/test-support --locked` (expected: PASS)
**Commit**: `docs(reports): review phase A as one change`
