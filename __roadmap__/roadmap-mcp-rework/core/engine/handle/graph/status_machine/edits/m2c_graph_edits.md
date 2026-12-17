# M2c Graph edits

**Goal**: `rdm-engine` applies every create, read, update and delete operation, singly or as an atomic batch, with amendments recorded.
**Pre-conditions**:
- [ ] `../m2b_status_machine.md` is `done`
- [ ] Reminder `skills-rdm-M2c` read
**Success Gates**:
- ⬜ Property tests: random trees under random sequences of primitive operations stay valid, keep ids unique and conserve leaves except on delete
- ⬜ Every content or structure edit writes exactly one amendment with a non-empty description; status and progress write none (I5)
- ⬜ A batch is atomic: a failing operation leaves the campaign untouched, and a dry-run writes nothing
- ⬜ Deleting or reopening done work and moving work in progress are refused without an acknowledgement (I9)
- ⬜ Integrity: every new module, type or helper was searched for first and extends what exists where it can; the slice leaves no duplicated logic, one convention per concern and no code its gates do not need; lines added and removed are reported at close
**References**: [R01 §Graph operations: primitives, impact analysis, batch; §Contracts & Invariants](../../../../../../../../__design__/rdm/architecture.md) — the operations and the invariants they keep; [contracts.md](../../../../../../../../__design__/rdm/contracts.md) — the operation, result and error types and the declared links M1 froze; [statuses.md §Finished nodes](../../../../../../../../__design__/rdm/statuses.md) — the amendment and correction rules; [A3 gap analysis](../../../../../../../../__reports__/m2-graph-engine/00-gap_analysis_v0.md) — the coordinator's proposals for this slice; [M1 knowledge transfer §Carried forward to M2](../../../../../../../../__reports__/m1-core-foundation/04-knowledge_transfer_v0.md) — the items whose code this slice touches; [store.md §Reads, §Cache, §Snapshot](../../../../../../../../__design__/rdm/store.md) — the read path, the cache and the snapshot as built; `architecture.md` §Concurrency and §Data Model (`.rdm/cache/`, the hot cache) are pre-redesign; [A4 code surfaces](../../../../../../../../__reports__/m2-graph-engine/01-architecture_code_surfaces_v0.md) — what the code holds today, per leaf; [write-path design §4.1, §4.5](../../../../../../../../__reports__/rdm_write_path/01-design_write_path_v0.md) — `Campaign` mutators returning `Inverse`, `TreeRead`, `scope::scope_of` and the undo-logged `Working` that edits and batches run on

## Step 1: Plan the slice

**Goal**: The campaign `__roadmap__/m2c-graph-edits/` exists and Eliott has approved it.
**Implementation Logic**:
In plan mode, author the campaign with `managing-roadmaps` from the M2b knowledge transfer, taking as given the contracts M1 froze, deciding: the pre- and postconditions of the operations the code already has (`create`, `replace`, `move_node`, `delete_subtree`, `comment` and `batch`; the batch is already atomic with dry-run, and amendments are already written), and how updates and deletes propagate through the declared links; what impact analysis reports and which effects need an acknowledgement, with the dry-run report that carries them; batch limits, and whether aliases for nodes created earlier are needed at all, since ids are minted by the caller (`ids::mint_id`); what a dry-run does about the writer lock, which it takes today and may run recovery under; whether the trait that the `ops.rs` doc names is needed, since no such trait exists and the methods are concrete on `CachedCampaign`; how an amendment records a change and a removed subtree. Adversarial verification is required for impact analysis. The detail of the slice is derived from the design here, not added to this leaf.
**Deliverables**: `__roadmap__/m2c-graph-edits/README.md` and its leaves
**Consistency Checks**: `bash skills/managing-roadmaps/scripts/dirtree-rdm.sh validate __roadmap__/m2c-graph-edits/` (expected: PASS)
**Commit**: `chore(roadmap): plan the m2c-graph-edits campaign`

## Step 2: Build and integrate

**Goal**: The slice is built and integrated onto `feat/m2-graph-engine`.
**Implementation Logic**:
Execute the campaign on `feat/m2-graph-engine`. Operations and rules are written against the undo-logged working state: `Campaign` mutators return an `Inverse`, reads go through `TreeRead`, and a failing operation of a batch is undone by its inverses. Each new rule declares its scope in `scope::scope_of` (exhaustive match) and its dirty owner if structural. The cost of an operation is what `rdm-write-path` phase A fixed, and this slice does not add a derive per operation; nothing lands on `main` before `restructuring/landing/m2_graph_engine.md`. Git management follows the `writing-history` skill. If a design decision changed, `__design__/rdm/architecture.md` changes in the same integration.
**Deliverables**: the `rdm-engine` modules for the operations, impact analysis and batch, as the campaign names them; the property tests
**Consistency Checks**: `cargo test --workspace --locked` on `feat/m2-graph-engine` (expected: PASS)
**Commit**: `feat(rdm-engine): apply graph edits and batches with amendments`

## Step 3: Close out

**Goal**: The slice is recorded and the next one can be planned.
**Implementation Logic**:
Write a knowledge-transfer report under `__reports__/m2c-graph-edits/`. Mark this leaf `done`. Read `restructuring/m2d_graph_restructuring.md` against the report and amend it if its scope changed. Propose the reminder reconciliation to Eliott: `skills-rdm-M2c` complete; `skills-rdm-M2d` startable. Apply only on his yes, through the scheduling-work writer.
**Deliverables**: `__reports__/m2c-graph-edits/` knowledge-transfer report; this leaf's status in `__roadmap__/roadmap-mcp-rework/core/engine/handle/graph/status_machine/edits/README.md`
**Consistency Checks**: `bash skills/managing-roadmaps/scripts/dirtree-rdm.sh validate __roadmap__/roadmap-mcp-rework/core/engine/handle/graph/status_machine/edits/` (expected: PASS)
**Commit**: `docs(reports): close the m2c-graph-edits slice`
