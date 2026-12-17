# M1h Consumer handle

**Goal**: Consumer processes read and write a campaign through `GraphView` over the snapshot, with no `Store` in memory: phase B of the `rdm-write-path` campaign is built, measured on three hosts and landed on `main`.
**Pre-conditions**:
- [ ] `../m1w_incremental_write_path.md` is `done`
**Success Gates**:
- ⬜ `__roadmap__/rdm-write-path/` is `done`, and its PR from `feat/rdm-write-path` is merged into `main`
- ⬜ C5, memory per process: the upper bound of peak RSS per process, 30 processes at 16k × 10, is at or under 32 MB
- ⬜ C7, equivalence of the backings: `GraphView` over the snapshot answers as over the `Store`, and a store-free write produces the same files and snapshot as a store write
- ⬜ C8, 30 agents with writers: the lower bound of reads/s is at or above 300, with zero torn reads
**References**: [R01 rdm_write_path design §4.7](../../../../../__reports__/rdm_write_path/01-design_write_path_v0.md) — `GraphView`, `Overlay`, LAYOUT 4, the fair lock and the finding 12 fix; [R02 consumer handle §4, §5](../../../../../__reports__/m2-graph-engine/02-architecture_consumer_handle_v1.md) — H4, the snapshot-served handle, and contracts C5, C7, C8; [rdm-write-path campaign](../../../../../__roadmap__/rdm-write-path/README.md) — the leaves

## Step 1: Execute phase B

**Goal**: The phase B leaves of `rdm-write-path` and its final reports are merged on `feat/rdm-write-path`.
**Implementation Logic**:
Execute `__roadmap__/rdm-write-path/` from `phase_b/` to `final/`, as its README's execution model says. `__design__/rdm/architecture.md` and `store.md` are updated as built in `final/knowledge_transfer.md`.
**Deliverables**: the `rdm-write-path` leaves from `phase_b/` to `final/` marked `done`; `rdm-engine/src/graph_view.rs` with `GraphView` and its two backings
**Consistency Checks**: `cargo test --workspace --locked` on `feat/rdm-write-path` (expected: PASS)
**Commit**: `feat(rdm-engine): serve consumers from the snapshot with no store`

## Step 2: Land and close out

**Goal**: The campaign is on `main` and M2a can start.
**Implementation Logic**:
Open one PR from `feat/rdm-write-path` to `main` on Eliott's word, following the `writing-release` skill, and merge it once reviewed. Mark this leaf `done`. Read `graph/m2a_graph_read_side.md` against the knowledge-transfer report and amend it if its scope changed. Propose the reminder reconciliation to Eliott (`rdm tree revisions`, `rdm derived views` complete; `rdm M2a` startable); apply only on his yes, through the scheduling-work writer.
**Deliverables**: the merged PR; this leaf's status in `__roadmap__/roadmap-mcp-rework/core/engine/handle/README.md`
**Consistency Checks**: `bash skills/managing-roadmaps/scripts/dirtree-rdm.sh validate __roadmap__/roadmap-mcp-rework/core/engine/handle/` (expected: PASS)
**Commit**: `docs(roadmap): close the consumer handle milestone`
