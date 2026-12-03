# M2d Graph restructuring

**Goal**: `rdm-engine` applies every restructuring operation, singly or in an atomic batch, with amendments recorded.
**Pre-conditions**:
- [ ] `../m2c_graph_edits.md` is `done`
- [ ] Reminder `skills-rdm-M2d` read (`skills-rdm-M2` if the reminder split A3 proposes was not made)
**Success Gates**:
- ⬜ Property tests: random trees under random sequences of operations, the composites included, stay valid, keep ids unique and conserve leaves except on delete
- ⬜ Integrity: every new module, type or helper was searched for first and extends what exists where it can; the slice leaves no duplicated logic, one convention per concern and no code its gates do not need; lines added and removed are reported at close
**References**: [R01 §Graph operations: composites, impact analysis](../../../../../../../__design__/rdm/architecture.md) — the composites and what their impact reports; [A3 gap analysis](../../../../../../../__reports__/m2-graph-engine/00-gap_analysis_v0.md) — the coordinator's proposals for this slice; [M1 knowledge transfer §Carried forward to M2](../../../../../../../__reports__/m1-core-foundation/04-knowledge_transfer_v0.md) — the items whose code this slice touches

## Step 1: Plan the slice

**Goal**: The campaign `__roadmap__/m2d-graph-restructuring/` exists and Eliott has approved it.
**Implementation Logic**:
In plan mode, author the campaign with `managing-roadmaps` from the M2c knowledge transfer, taking the primitives, impact analysis and batch of M2c as given, deciding: the pre- and postconditions of the composite operations; how 'run X after Y' is expressed as depth edits and how candidate plans are ranked. Adversarial verification is required for the structural operations (a wrong edit reorders work silently). The detail of the slice is derived from the design here, not added to this leaf.
**Deliverables**: `__roadmap__/m2d-graph-restructuring/README.md` and its leaves
**Consistency Checks**: `bash skills/managing-roadmaps/scripts/dirtree-rdm.sh validate __roadmap__/m2d-graph-restructuring/` (expected: PASS)
**Commit**: `chore(roadmap): plan the m2d-graph-restructuring campaign`

## Step 2: Build and integrate

**Goal**: The slice is built and integrated onto `feat/m2-graph-engine`.
**Implementation Logic**:
Execute the campaign on `feat/m2-graph-engine`; nothing lands on `main` before `landing/m2_graph_engine.md`. Git management follows the `writing-history` skill. If a design decision changed, `__design__/rdm/architecture.md` changes in the same integration.
**Deliverables**: the `rdm-engine` modules for the composites and 'run X after Y', as the campaign names them; the property tests extended to them
**Consistency Checks**: `cargo test --workspace --locked` on `feat/m2-graph-engine` (expected: PASS)
**Commit**: `feat(rdm-engine): restructure a campaign through composite operations`

## Step 3: Close out

**Goal**: The slice is recorded and M2 can land.
**Implementation Logic**:
Write a knowledge-transfer report under `__reports__/m2d-graph-restructuring/`. Mark this leaf `done`. Propose the reminder reconciliation to Eliott: `skills-rdm-M2d` complete; `skills-rdm-M2` (the landing) startable. Apply only on his yes, through the scheduling-work writer.
**Deliverables**: `__reports__/m2d-graph-restructuring/` knowledge-transfer report; this leaf's status in `__roadmap__/roadmap-mcp-rework/core/engine/status_machine/edits/restructuring/README.md`
**Consistency Checks**: `bash skills/managing-roadmaps/scripts/dirtree-rdm.sh validate __roadmap__/roadmap-mcp-rework/core/engine/status_machine/edits/restructuring/` (expected: PASS)
**Commit**: `docs(reports): close the m2d-graph-restructuring slice`
