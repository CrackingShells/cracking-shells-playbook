# M2 Graph engine

**Goal**: `rdm-engine` validates a whole campaign, computes its order, enforces the status machine and applies every create, read, update, delete and restructuring operation, singly or as an atomic batch, with amendments recorded. Built in four slices (amendment A3), it lands on `main` here, once.
**Pre-conditions**:
- [ ] `../m2d_graph_restructuring.md` is `done`, and with it every slice above it
- [ ] Reminder `skills-rdm-M2-land` read
**Success Gates**:
- ⬜ Whole-campaign validation returns diagnostics with stable codes, and a golden test pins the ready and wave semantics (the scoped rule of `statuses.md` §Ready set; the legacy rule is in `skills/managing-roadmaps/references/graph-model.md` §Edge Semantics)
- ⬜ The read-model projections of `rdm-schema` are computed by one set of functions in `rdm-engine`, and a golden test pins each against the worked examples of M0b
- ⬜ Property tests: random trees under random operation sequences stay valid, keep ids unique and conserve leaves except on delete
- ⬜ Every content or structure edit writes exactly one amendment with a non-empty description; status and progress write none (I5)
- ⬜ A batch is atomic: a failing operation leaves the campaign untouched, and a dry-run writes nothing
- ⬜ `done` is refused while a step lacks its commit (I8); deleting or reopening done work and moving work in progress are refused without an acknowledgement (I9)
- ⬜ Integrity: across the whole M2 diff, one definition per concept and one way to do each thing; no module duplicates another slice's work; the growth of `rdm-engine` and `rdm-schema` (lines added and removed, modules) is reported in the knowledge transfer
**References**: [R01 §Graph operations, §Contracts & Invariants](../../../../../../../../../../__design__/rdm/architecture.md) — validation, order, the status machine, the operations, impact analysis and batch; [A3 gap analysis](../../../../../../../../../../__reports__/m2-graph-engine/00-gap_analysis_v0.md) — why M2 is built in four slices; [M1 knowledge transfer](../../../../../../../../../../__reports__/m1-core-foundation/04-knowledge_transfer_v0.md) — the items M1 carried to M2 (§Carried forward); [store.md §Reads, §Cache, §Snapshot](../../../../../../../../../../__design__/rdm/store.md) — the read path, the cache and the snapshot as built; `architecture.md` §Concurrency and §Data Model (`.rdm/cache/`, the hot cache) are pre-redesign; [A4 code surfaces](../../../../../../../../../../__reports__/m2-graph-engine/01-architecture_code_surfaces_v0.md) — what the code holds today, per leaf

## Step 1: Land

**Goal**: M2 is on `main`.
**Implementation Logic**:
Land `feat/m2-graph-engine` on `main` through the lane the `writing-release` skill assigns, as one merge commit. Git management follows the `writing-history` skill. The Success Gates above must pass on `main` after the merge. If a design decision changed, `__design__/rdm/architecture.md` changes in the same merge.
**Deliverables**: `crates/rdm-engine` modules for validation, order, the status machine, operations, impact analysis and batch; the property tests
**Consistency Checks**: `cargo test --workspace --locked` on `main` (expected: PASS)
**Commit**: `feat(rdm-engine): land the graph engine`

## Step 2: Close out

**Goal**: The milestone is recorded.
**Implementation Logic**:
Write a knowledge-transfer report under `__reports__/m2-graph-engine/` that draws on the four slice reports. Mark this leaf `done`. Propose the reminder reconciliation to Eliott: `skills-rdm-M2-land` complete; `skills-rdm-M3` startable once their other gates clear. Apply only on his yes, through the scheduling-work writer.
**Deliverables**: `__reports__/m2-graph-engine/` knowledge-transfer report; this leaf's status in `__roadmap__/roadmap-mcp-rework/core/engine/handle/graph/status_machine/edits/restructuring/landing/README.md`
**Consistency Checks**: `bash skills/managing-roadmaps/scripts/dirtree-rdm.sh validate __roadmap__/roadmap-mcp-rework/core/engine/handle/graph/status_machine/edits/restructuring/landing/` (expected: PASS)
**Commit**: `docs(reports): close the m2-graph-engine milestone`
