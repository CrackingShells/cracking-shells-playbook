# Knowledge transfer

**Goal**: The design documents describe what was built, the next cycle starts from what this one learned, and the campaign leaves nothing on disk.
**Pre-conditions**:
- [ ] `findings_report.md` and `review_b.md` are `done`
**Success Gates**:
- ⬜ [static] `__design__/rdm/architecture.md` and `store.md` describe the undo-logged write, the change journal, the maintained relations, LAYOUT 4, `GraphView` and the fair lock as built, with the consumer handle no longer marked proposed
- ⬜ [static] `__reports__/rdm_write_path/07-knowledge_transfer_v0.md` covers wins, pain points and changes for M2a; the reminder reconciliation is proposed to Eliott
- ⬜ [static] Every master, run copy, target dir and worktree this campaign created is deleted, listed in the report
**References**: [R01](../../../../../../../../../../../../../../../__reports__/rdm_write_path/01-design_write_path_v0.md); `writing-reports` knowledge-transfer type

## Step 1: Design documents and close-out
**Goal**: The campaign is recorded and cleaned up.
**Implementation Logic**:
Update the two design documents as built, including the drift `store.md` has on reader lock waits. Write the knowledge-transfer report. Propose the reminder reconciliation (`rdm tree revisions` and `rdm derived views` complete; `rdm M2a` startable), applied only on Eliott's yes through the scheduling-work writer. Delete what the campaign created.
**Deliverables**: `__design__/rdm/architecture.md`; `__design__/rdm/store.md`; `__reports__/rdm_write_path/07-knowledge_transfer_v0.md`
**Consistency Checks**: `bash skills/managing-roadmaps/scripts/dirtree-rdm.sh validate __roadmap__/rdm-write-path/` (expected: PASS)
**Commit**: `docs(rdm): describe the write path and the handle as built`
