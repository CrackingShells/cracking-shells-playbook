# M3 Interchange

**Goal**: `rdm-engine` exports any node to markdown for a human reader and imports a legacy markdown roadmap into the JSON store.
**Pre-conditions**:
- [ ] `../m2_graph_engine.md` is `done`
- [ ] Reminder `skills-rdm-M3` read
**Success Gates**:
- ⬜ Any leaf, directory or campaign exports to markdown, with the node table and the status graph derived at export time (I6)
- ⬜ Every campaign under `__roadmap__/` that the current `dirtree-rdm validate` accepts imports, pass validation and export with no loss of content, compared as parsed models
- ⬜ `__roadmap__/create-reporting-skill/`, invalid by design, imports to a fixed list of diagnostics and writes nothing
- ⬜ An import into a non-empty target is refused, and a dry-run writes nothing
- ⬜ An import is one atomic batch (one `Store::run`, or one store-free write): a failing record leaves the target untouched, and its cost is O(batch)
**References**: [R01 §Data Model, §Key Flows, §Deliberately open](../../../../../../../../../../../__design__/rdm/architecture.md) — what is stored and what is derived, and the migrate flow; [store.md §Reads, §Cache, §Snapshot](../../../../../../../../../../../__design__/rdm/store.md) — the read path, the cache and the snapshot as built; `architecture.md` §Concurrency and §Data Model (`.rdm/cache/`, the hot cache) are pre-redesign; [A4 code surfaces](../../../../../../../../../../../__reports__/m2-graph-engine/01-architecture_code_surfaces_v0.md) — what the code holds today, per leaf

## Step 1: Plan the milestone

**Goal**: The campaign `__roadmap__/m3-interchange/` exists and Eliott has approved it.
**Implementation Logic**:
In plan mode, author the campaign with `managing-roadmaps`, deciding: the markdown layout of an exported leaf, directory and campaign (close to today's format, since humans know it); how the existing Amendment Log and Progress rows map to amendments, history and progress; how ids are minted on import; what the importer does with input the old grammar rejects; how the existing campaigns become fixtures without copying their history; the import report. The import is one batch: one `Store::run` or one store-free write, atomic, with dry-run (`batch{dry_run}` writes nothing; it still takes the writer lock). After `rdm-write-path` phase A its cost is O(batch), not a derive per record.
Adversarial verification is required for the importer (a silent loss of content during migration is found months later).
**Deliverables**: `__roadmap__/m3-interchange/README.md` and its leaves
**Consistency Checks**: `bash skills/managing-roadmaps/scripts/dirtree-rdm.sh validate __roadmap__/m3-interchange/` (expected: PASS)
**Commit**: `chore(roadmap): plan the m3-interchange milestone`

## Step 2: Build and land

**Goal**: The milestone campaign is executed and lands on `main`.
**Implementation Logic**:
Execute the campaign on `feat/m3-interchange`, then land it on `main` through the lane the `writing-release` skill assigns, as one merge commit. Git management follows the `writing-history` skill. The Success Gates above must pass on `main` after the merge. If a design decision changed, `__design__/rdm/architecture.md` changes in the same merge.
**Deliverables**: `crates/rdm-engine` modules for export and import; fixtures of the existing campaigns; golden tests
**Consistency Checks**: `cargo test -p rdm-engine` (expected: PASS)
**Commit**: `feat(rdm-engine): land export and import`

## Step 3: Close out

**Goal**: The milestone is recorded.
**Implementation Logic**:
Write a knowledge-transfer report under `__reports__/m3-interchange/`. Mark this leaf `done`. Propose the reminder reconciliation to Eliott: `skills-rdm-M3` complete; `skills-rdm-M4`, `skills-rdm-M5` startable once their other gates clear. Apply only on his yes, through the scheduling-work writer.
**Deliverables**: `__reports__/m3-interchange/` knowledge-transfer report; this leaf's status in `__roadmap__/roadmap-mcp-rework/core/engine/handle/graph/status_machine/edits/restructuring/landing/interchange/README.md`
**Consistency Checks**: `bash skills/managing-roadmaps/scripts/dirtree-rdm.sh validate __roadmap__/roadmap-mcp-rework/core/engine/handle/graph/status_machine/edits/restructuring/landing/interchange/` (expected: PASS)
**Commit**: `docs(reports): close the m3-interchange milestone`
