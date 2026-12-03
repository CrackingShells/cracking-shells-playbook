# M2b Status machine

**Goal**: `rdm-engine` enforces the status machine.
**Pre-conditions**:
- [ ] `../m2a_graph_read_side.md` is `done`
- [ ] Reminder `skills-rdm-M2b` read (`skills-rdm-M2` if the reminder split A3 proposes was not made)
**Success Gates**:
- ⬜ Every status move follows the transitions of `statuses.md`, as `MOVES` encodes them
- ⬜ `done` is refused while a step lacks its commit (I8)
- ⬜ Integrity: every new module, type or helper was searched for first and extends what exists where it can; the slice leaves no duplicated logic, one convention per concern and no code its gates do not need; lines added and removed are reported at close
**References**: [R01 §Graph operations: status FSM, §Deliberately open](../../../../../__design__/rdm/architecture.md) — the machine and the open claim-hint question; [statuses.md §Transitions, §Criteria, §Subtrees and directories, §Finished nodes](../../../../../__design__/rdm/statuses.md) — the moves, marks, directory operations and corrections; [A3 gap analysis](../../../../../__reports__/m2-graph-engine/00-gap_analysis_v0.md) — the coordinator's proposals for this slice; [M1 knowledge transfer §Carried forward to M2](../../../../../__reports__/m1-core-foundation/04-knowledge_transfer_v0.md) — the items whose code this slice touches

## Step 1: Plan the slice

**Goal**: The campaign `__roadmap__/m2b-status-machine/` exists and Eliott has approved it.
**Implementation Logic**:
In plan mode, author the campaign with `managing-roadmaps` from the M2a knowledge transfer, taking as given the contracts M1 froze (`MOVES` among them) and the meanings and ordering rule M0b fixed, deciding: the semantics of the status transitions over `MOVES`; whether a cross-worktree claim hint is worth having. Adversarial verification is required for the status machine. The detail of the slice is derived from the design here, not added to this leaf.
**Deliverables**: `__roadmap__/m2b-status-machine/README.md` and its leaves
**Consistency Checks**: `bash skills/managing-roadmaps/scripts/dirtree-rdm.sh validate __roadmap__/m2b-status-machine/` (expected: PASS)
**Commit**: `chore(roadmap): plan the m2b-status-machine campaign`

## Step 2: Build and integrate

**Goal**: The slice is built and integrated onto `feat/m2-graph-engine`.
**Implementation Logic**:
Execute the campaign on `feat/m2-graph-engine`; nothing lands on `main` before `edits/restructuring/landing/m2_graph_engine.md`. Git management follows the `writing-history` skill. If a design decision changed, `__design__/rdm/architecture.md` changes in the same integration.
**Deliverables**: the `rdm-engine` modules for the status machine, as the campaign names them; their guards
**Consistency Checks**: `cargo test --workspace --locked` on `feat/m2-graph-engine` (expected: PASS)
**Commit**: `feat(rdm-engine): enforce the status machine`

## Step 3: Close out

**Goal**: The slice is recorded and the next one can be planned.
**Implementation Logic**:
Write a knowledge-transfer report under `__reports__/m2b-status-machine/`. Mark this leaf `done`. Read `edits/m2c_graph_edits.md` against the report and amend it if its scope changed. Propose the reminder reconciliation to Eliott: `skills-rdm-M2b` complete; `skills-rdm-M2c` startable. Apply only on his yes, through the scheduling-work writer.
**Deliverables**: `__reports__/m2b-status-machine/` knowledge-transfer report; this leaf's status in `__roadmap__/roadmap-mcp-rework/core/engine/status_machine/README.md`
**Consistency Checks**: `bash skills/managing-roadmaps/scripts/dirtree-rdm.sh validate __roadmap__/roadmap-mcp-rework/core/engine/status_machine/` (expected: PASS)
**Commit**: `docs(reports): close the m2b-status-machine slice`
