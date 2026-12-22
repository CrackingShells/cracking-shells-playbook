# GraphView over the snapshot

**Goal**: `GraphView` is served by a `SnapshotReader`, answering exactly what the `Store` answers.
**Pre-conditions**:
- [ ] `../graph_view.md`, `../snapshot_layout4.md` and `../fair_lock.md` are `done`
**Success Gates**:
- ⬜ [run] `cargo test --workspace --locked`, `cargo test --workspace --features rdm-engine/profile --locked` and `cargo +1.88 check --workspace --locked` pass
- ⬜ [run] `uv run crates/rdm-bench/study/hygiene.py snapshot_backing --base feat/rdm-write-path` passes
- ⬜ [static] Every guard this leaf adds or strengthens was seen red against a named or injected bug; the leaf report's mutant table lists mutant, commit and failing test
- ⬜ [static] Deletion list (R01 §5): a `colgrep` search scoped to the worktree finds none of this leaf's deleted symbols on the named path; confirms marked `// confirm:` are culled; probe code is deleted and its answer recorded
- ⬜ [static] The leaf built only its rows of R01 §4; any other symbol is an entry of R01's deviation log, dated and agreed by the coordinator. The leaf report gives lines added and removed
- ⬜ [run] The guards of R01 §8.2 listed as unchanged pass unmodified
- ⬜ [run] A change of shape is patched, not rebuilt: a reader brings a node created, deleted or moved by an outside edit into the snapshot by delta from layout 4's sections (children, names, parentless, cycles, reverse), holding no store. The cross-file rules (`DuplicateId`, `RootCount`, `RootNameMismatch`, `ParentMissing`, `ParentNotDirectory`, `Cycle`, `NameCollision`, `DanglingReference`) are recomputed only for the changed nodes, their parents, siblings and referrers (the snapshot is a self-maintainable view, Quass, Gupta, Mumick and Widom, PDIS 1996). A full build is left only for no usable snapshot or a layout change. The leaf report gives the cost per changed file at 16k against phase A's full rebuild (37 to 46 s on the Mac, 256 to 287 s on bic-msi) and the count of full builds over the battery's crowded cells
- ⬜ [run] Fleet memory (R10 §5, first row): at 16k × 10 with 30 processes, no reader holds a `Store` between calls and at most one transient store exists at a time; the leaf report gives peak and resident memory per process and summed over the 30, beside the derived_views figure (856 MB kept per rebuilding reader, up to ≈25.7 GB fleet-wide)
- ⬜ [run] C7, read half: on random campaigns, every `GraphView` answer of the snapshot backing equals the `Store` backing's; it went red against a mutant that misorders the children section
**References**: [R01 §4.7](../../../../../../../../../../../../__reports__/rdm_write_path/01-design_write_path_v0.md); `crates/rdm-engine/src/snapshot/reader.rs`, `crates/rdm-engine/src/graph_view.rs`

## Step 1: The snapshot backing
**Goal**: A consumer reads the graph with no `Store`.
**Implementation Logic**:
`impl GraphView for SnapshotReader` (and `TreeRead`), by binary search on LAYOUT 4's sorted sections. Write the C7 read guard first.
**Deliverables**: `crates/rdm-engine/src/snapshot/reader.rs`: `impl TreeRead`, `impl GraphView for SnapshotReader`; `crates/rdm-engine/tests/graph_view.rs`: test `snapshot_answers_equal_store_answers`
**Consistency Checks**: `cargo test -p rdm-engine --test graph_view --locked` (expected: PASS)
**Commit**: `feat(rdm-engine): serve GraphView from the snapshot`

## Step 1b: Patch a change of shape, and drop the kept store
**Goal**: A reader never rebuilds the snapshot for a change a delta can carry, and never keeps a store between calls.
**Design**: `__reports__/rdm_write_path/11-architecture_self_maintainable_snapshot_v0.md` (rules, neighbourhoods, alternatives, risks); the defects it fixes are reports 09 and 10.
**Implementation Logic**:
1. Phase A left two stopgaps here (R01 deviation log, 2026-12-22). derived_views made each rebuilding reader keep its `CachedCampaign` between rebuilds (`snapshot/rebuild.rs::Kept`, `Supply::Keep`, the reader's `catch_up_from_journal` and its macOS marker barrier). That holds 856 MB per reader at 16k × 10, kept until the process exits, so up to ≈25.7 GB over 30 agents: a fleet-scale leak against R10 §5's first rule. Without it, a reader that finds a change of shape reopens every file: 37 to 46 s on the Mac, 256 to 287 s on bic-msi.
2. The full rebuild exists only because a reader cannot recompute the cross-file rules without a campaign (`publish.rs::commit_outcome`, `refresh_node`'s `reshaped && !writer`, the reader's created-node `NeedFull`). With layout 4's sections each rule is local to the changed nodes: `DuplicateId`, `ParentMissing` and `ParentNotDirectory` by id lookup plus the children of a deleted node; `NameCollision` from the parent's names; `Cycle` by a walk up the parent chain; `RootCount` and `RootNameMismatch` from the parentless count; `DanglingReference` from the reverse section. Apply them by delta under the patch lock. That makes the snapshot a self-maintainable view in Quass, Gupta, Mumick and Widom's sense (PDIS 1996).
3. Then delete `Kept`, `Supply::Keep` and the reader's journal catch-up and barrier. Writers keep theirs. A rebuild, when one is still needed, opens a transient store and drops it, and the builder lock keeps it to one at a time.
4. A reader checks a change of shape before it takes any lock (`reader.rs::republish` → `shape_changed`), so it can see a writer's new node file before that writer's snapshot patch lands, and start a needless rebuild. Check again under the patch lock before acting.
5. A full build is left only for no usable snapshot (a fresh clone, `.rdm` deleted) and a layout change. Compaction and running out of node slack copy the snapshot into a new file instead of reopening the campaign.
**Deliverables**: `crates/rdm-engine/src/snapshot/{reader.rs,rebuild.rs,publish.rs}`. Tests in `crates/rdm-engine/tests/snapshot.rs`: an outside create, delete and move are each patched with no store opened and equal a cold publish, red against a mutant that returns `NeedFull`. A reader that sees a writer's new file before its patch builds nothing. No reader holds a store after a call.
**Consistency Checks**: `cargo test -p rdm-engine --features test-support --test snapshot --locked` (expected: PASS)
**Commit**: `perf(rdm-engine): patch a change of shape into the snapshot instead of rebuilding`

## Step 2: Per-leaf probe and leaf report
**Goal**: The coordinator sees whether this leaf's stages dropped as R01 §4 says.
**Implementation Logic**:
Probe, exploratory (R01 §9.1): on the Mac, `rdm-bench matrix --grid write_leaf_probe` (profile-on write cells at 1.6k and 16k × 10, n = 3) on this leaf's head, then `python -m rdm_analysis.gain_table --per-stage` against the Mac baseline. A stage that did not drop as the design says is a finding for the coordinator, not a gate failure. The probe's CSVs stay in the scratchpad; only the table goes in the report. Write the leaf report: rows built, deletion list checked, mutant table, stage deltas, lines added and removed, flags raised.
**Deliverables**: `__reports__/rdm_write_path/leaves/snapshot_backing/report.md`
**Consistency Checks**: `uv run crates/rdm-bench/study/hygiene.py snapshot_backing --base feat/rdm-write-path` (expected: PASS)
**Commit**: `docs(reports): record the snapshot_backing leaf and its stage deltas`
