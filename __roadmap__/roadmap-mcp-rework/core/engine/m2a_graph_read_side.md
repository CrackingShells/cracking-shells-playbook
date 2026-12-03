# M2a Graph read side

**Goal**: `rdm-engine` validates a whole campaign and computes its order, and the read-model projections of `rdm-schema` are computed by one set of functions in `rdm-engine`.
**Pre-conditions**:
- [ ] `../m1_core_foundation.md` is `done`
- [ ] The read-path redesign (`__reports__/rdm_read_path_efficiency/`) is merged into `main` (Eliott, 2026-12-03)
- [ ] Reminder `skills-rdm-M2a` read (`skills-rdm-M2` if the reminder split A3 proposes was not made)
**Success Gates**:
- ⬜ Whole-campaign validation returns diagnostics with stable codes, and a golden test pins the wave semantics (the ordering rule M0b fixes, `statuses.md` §Ready set)
- ⬜ The read-model projections of `rdm-schema` are computed by one set of functions in `rdm-engine`, and a golden test pins each against the worked examples of `read-model.md`
- ⬜ Integrity: every new module, type or helper was searched for first and extends what exists where it can; the slice leaves no duplicated logic, one convention per concern and no code its gates do not need; lines added and removed are reported at close
**References**: [R01 §Graph operations: load and validate, order](../../../../__design__/rdm/architecture.md) — what validation returns and the ready rule; [statuses.md §Ready set, directory derivation](../../../../__design__/rdm/statuses.md) — the binding ready rule and how a directory's status is derived; [read-model.md](../../../../__design__/rdm/read-model.md) — the projections and their worked examples; [A3 gap analysis](../../../../__reports__/m2-graph-engine/00-gap_analysis_v0.md) — why M2 is sliced, the design inconsistencies found, and the coordinator's proposals; [M1 knowledge transfer §Carried forward to M2](../../../../__reports__/m1-core-foundation/04-knowledge_transfer_v0.md) — the items whose code this slice touches

## Step 1: Plan the slice

**Goal**: The campaign `__roadmap__/m2a-graph-read-side/` exists and Eliott has approved it.
**Implementation Logic**:
In plan mode, author the campaign with `managing-roadmaps`, taking as given the contracts M1 froze in `rdm-schema` and the design the References name, deciding: the diagnostic codes; the ready-set and next-leaf rules; how a directory's status is derived. The A3 gap analysis lists the inconsistencies found in the design while slicing. The detail of the slice is derived from the design here, not added to this leaf.
**Deliverables**: `__roadmap__/m2a-graph-read-side/README.md` and its leaves
**Consistency Checks**: `bash skills/managing-roadmaps/scripts/dirtree-rdm.sh validate __roadmap__/m2a-graph-read-side/` (expected: PASS)
**Commit**: `chore(roadmap): plan the m2a-graph-read-side campaign`

## Step 2: Build and integrate

**Goal**: The slice is built and integrated onto `feat/m2-graph-engine`.
**Implementation Logic**:
Cut `feat/m2-graph-engine` from `main` after the read-path merge. Execute the campaign on it; nothing lands on `main` before `restructuring/landing/m2_graph_engine.md`. Git management follows the `writing-history` skill. If a design decision changed, `__design__/rdm/architecture.md` changes in the same integration.
**Deliverables**: the `rdm-engine` modules for validation, order and the projections, as the campaign names them; their guards
**Consistency Checks**: `cargo test --workspace --locked` on `feat/m2-graph-engine` (expected: PASS)
**Commit**: `feat(rdm-engine): validate, order and project a campaign`

## Step 3: Close out

**Goal**: The slice is recorded and the next one can be planned.
**Implementation Logic**:
Write a knowledge-transfer report under `__reports__/m2a-graph-read-side/`. Mark this leaf `done`. Read `status_machine/m2b_status_machine.md` against the report and amend it if its scope changed. Propose the reminder reconciliation to Eliott: `skills-rdm-M2a` complete; `skills-rdm-M2b` startable. Apply only on his yes, through the scheduling-work writer.
**Deliverables**: `__reports__/m2a-graph-read-side/` knowledge-transfer report; this leaf's status in `__roadmap__/roadmap-mcp-rework/core/engine/README.md`
**Consistency Checks**: `bash skills/managing-roadmaps/scripts/dirtree-rdm.sh validate __roadmap__/roadmap-mcp-rework/core/engine/` (expected: PASS)
**Commit**: `docs(reports): close the m2a-graph-read-side slice`
