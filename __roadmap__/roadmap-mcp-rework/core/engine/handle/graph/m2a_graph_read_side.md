# M2a Graph read side

**Goal**: `rdm-engine` validates a whole campaign and computes its order, and the read-model projections of `rdm-schema` are computed by one set of functions over `GraphView`, with a severity and a pointer on every diagnostic.
**Pre-conditions**:
- [ ] `../../../m1_core_foundation.md` is `done`
- [ ] The read-path redesign (`__reports__/rdm_read_path_efficiency/`) is merged into `main` (Eliott, 2026-12-03; reminder `skills-rdm-read-path`)
- [ ] `../../m1w_incremental_write_path.md` and `../m1h_consumer_handle.md` are `done` (the `rdm-write-path` campaign is merged into `main`: `Campaign` mutators returning `Inverse`, `TreeRead`, `scope::scope_of`, `GraphView`, `LAYOUT` 4)
- [ ] Reminder `skills-rdm-M2a` read
**Success Gates**:
- ⬜ Whole-campaign validation returns diagnostics with stable codes, a severity and a pointer, and a golden test pins the wave semantics (the ordering rule M0b fixes, `statuses.md` §Ready set)
- ⬜ The read-model projections of `rdm-schema` are computed by one set of functions over `GraphView`, valid on both backings (`Store` and `SnapshotReader`), and a golden test pins each against the worked examples of `read-model.md`
- ⬜ C6, projection cost: a projection's median cost is at or under D4 (5 ms on Linux and the Mac, 50 ms on Windows at 16k × 10) and has no history term (TOST between history 1 and 10 within ±10 %), measured with `rdm-bench` read-model cells
- ⬜ Integrity: every new module, type or helper was searched for first and extends what exists where it can; the slice leaves no duplicated logic, one convention per concern and no code its gates do not need; lines added and removed are reported at close
**References**: [R01 §Graph operations: load and validate, order](../../../../../../__design__/rdm/architecture.md) — what validation returns and the ready rule; [statuses.md §Ready set, directory derivation](../../../../../../__design__/rdm/statuses.md) — the binding ready rule and how a directory's status is derived; [read-model.md](../../../../../../__design__/rdm/read-model.md) — the projections and their worked examples; [A3 gap analysis](../../../../../../__reports__/m2-graph-engine/00-gap_analysis_v0.md) — why M2 is sliced, the design inconsistencies found, and the coordinator's proposals; [M1 knowledge transfer §Carried forward to M2](../../../../../../__reports__/m1-core-foundation/04-knowledge_transfer_v0.md) — the items whose code this slice touches; [store.md §Reads, §Cache, §Snapshot](../../../../../../__design__/rdm/store.md) — the read path, the cache and the snapshot as built; `architecture.md` §Concurrency and §Data Model (`.rdm/cache/`, the hot cache) are pre-redesign; [A4 code surfaces](../../../../../../__reports__/m2-graph-engine/01-architecture_code_surfaces_v0.md) — what the code holds today, per leaf; [write-path design §4.1, §4.5, §4.7](../../../../../../__reports__/rdm_write_path/01-design_write_path_v0.md) — `TreeRead`, `scope::scope_of`, the undo-logged `Working` and `GraphView` that this slice builds on; [consumer handle §4, §5, §8](../../../../../../__reports__/m2-graph-engine/02-architecture_consumer_handle_v1.md) — H4, the snapshot-served handle, its contracts and the approved decisions

## Step 1: Plan the slice

**Goal**: The campaign `__roadmap__/m2a-graph-read-side/` exists and Eliott has approved it.
**Implementation Logic**:
In plan mode, author the campaign with `managing-roadmaps`, taking as given the contracts M1 froze in `rdm-schema` and the design the References name, deciding: the diagnostic codes and the severity each carries; the ready-set rule; "next leaf", which is the order of `ReadyView.ready`; how a directory's status is derived. Taken as settled: sibling order is `(order, id)` (the code and `store.md` use it; `read-model.md` decision 5 and `traceability.md:145` are stale); the views are written over `GraphView` (`GraphView: TreeRead`, `rdm-engine/src/graph_view.rs`) with two backings, `Store` and `SnapshotReader`; diagnostics carry a severity and a pointer, persisted in `LAYOUT` 4 by `snapshot_layout4` of `rdm-write-path`, so this slice adds the rules, codes and projection over them and not the storage. The A3 gap analysis lists the inconsistencies found in the design while slicing. The detail of the slice is derived from the design here, not added to this leaf.
**Deliverables**: `__roadmap__/m2a-graph-read-side/README.md` and its leaves
**Consistency Checks**: `bash skills/managing-roadmaps/scripts/dirtree-rdm.sh validate __roadmap__/m2a-graph-read-side/` (expected: PASS)
**Commit**: `chore(roadmap): plan the m2a-graph-read-side campaign`

## Step 2: Build and integrate

**Goal**: The slice is built and integrated onto `feat/m2-graph-engine`.
**Implementation Logic**:
Cut `feat/m2-graph-engine` from `main` after the `rdm-write-path` merge. Execute the campaign on it. Validation extends `check_node`, `Campaign::open` and `Store::diagnostics` behind one entry, and each new rule declares its scope in `scope::scope_of` (exhaustive match) and its dirty owner if structural. The projections are functions over `GraphView`: amendments and comments are read through it, not through `Campaign`. The slice builds the stored inputs that produce the expected outputs already in `rdm-schema/tests/fixtures/{outline,node,ready,ready_scoped,amendments}.json` (the inputs do not exist yet), adds read-model cells to `rdm-bench` (none exist) to measure C6, projection cost, and joins every new view to `assert_same_as_cold`. The design docs are corrected in this integration: `read-model.md` decision 5 and `traceability.md:145` (sibling order), `architecture.md` §Concurrency and §Data Model; nothing lands on `main` before `restructuring/landing/m2_graph_engine.md`. Git management follows the `writing-history` skill. If a design decision changed, `__design__/rdm/architecture.md` changes in the same integration.
**Deliverables**: the `rdm-engine` modules for validation, order and the projections over `GraphView`, as the campaign names them; their guards; the golden-test inputs; the `rdm-bench` read-model cells; the design-doc corrections
**Consistency Checks**: `cargo test --workspace --locked` on `feat/m2-graph-engine` (expected: PASS)
**Commit**: `feat(rdm-engine): validate, order and project a campaign`

## Step 3: Close out

**Goal**: The slice is recorded and the next one can be planned.
**Implementation Logic**:
Write a knowledge-transfer report under `__reports__/m2a-graph-read-side/`. Mark this leaf `done`. Read `status_machine/m2b_status_machine.md` against the report and amend it if its scope changed. Propose the reminder reconciliation to Eliott: `skills-rdm-M2a` complete; `skills-rdm-M2b` startable. Apply only on his yes, through the scheduling-work writer.
**Deliverables**: `__reports__/m2a-graph-read-side/` knowledge-transfer report; this leaf's status in `__roadmap__/roadmap-mcp-rework/core/engine/handle/graph/README.md`
**Consistency Checks**: `bash skills/managing-roadmaps/scripts/dirtree-rdm.sh validate __roadmap__/roadmap-mcp-rework/core/engine/handle/graph/` (expected: PASS)
**Commit**: `docs(reports): close the m2a-graph-read-side slice`
