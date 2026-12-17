# Review: phase B and the whole campaign

**Goal**: Phase B, and the campaign as a whole, hold one convention per concern and leave nothing behind.
**Pre-conditions**:
- [ ] The four after-B runs are `done`
**Success Gates**:
- ⬜ [static] `__reports__/rdm_write_path/06-review_campaign_v0.md` lists each finding with file, line and owning leaf, or states none per category
- ⬜ [static] Phase B's algorithm is phase A's: no second implementation of a rule's maintenance or of a check exists for the snapshot backing
- ⬜ [static] Each finding is fixed by its owning implementer, re-verified and merged before the PR, or ruled by Eliott
**References**: [R01 §5, §7](../../../../../../../../../../../../../../../__reports__/rdm_write_path/01-design_write_path_v0.md)

## Step 1: Consolidation review
**Goal**: The campaign is reviewed as one change.
**Implementation Logic**:
A fresh Sonnet verifier reads phase B's diff and then the campaign's whole diff, with `review_a`'s categories plus: a second pipeline beside `GraphView`, a format field not covered by C7, and a consumer path that still opens a `Store`.
**Deliverables**: `__reports__/rdm_write_path/06-review_campaign_v0.md`
**Consistency Checks**: `cargo test --workspace --features rdm-engine/test-support --locked` (expected: PASS)
**Commit**: `docs(reports): review the write-path campaign as one change`
