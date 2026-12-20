# GraphView and its Store backing

**Goal**: Consumers and M2 read a campaign through `GraphView`, implemented first over the `Store`.
**Pre-conditions**:
- [ ] `../findings_a.md` and `../review_a.md` are `done`, and Eliott has read them
**Success Gates**:
- ⬜ [run] `cargo test --workspace --locked`, `cargo test --workspace --features rdm-engine/profile --locked` and `cargo +1.88 check --workspace --locked` pass
- ⬜ [run] `uv run crates/rdm-bench/study/hygiene.py graph_view --base feat/rdm-write-path` passes
- ⬜ [static] Every guard this leaf adds or strengthens was seen red against a named or injected bug; the leaf report's mutant table lists mutant, commit and failing test
- ⬜ [static] Deletion list (R01 §5): a `colgrep` search scoped to the worktree finds none of this leaf's deleted symbols on the named path; confirms marked `// confirm:` are culled; probe code is deleted and its answer recorded
- ⬜ [static] The leaf built only its rows of R01 §4; any other symbol is an entry of R01's deviation log, dated and agreed by the coordinator. The leaf report gives lines added and removed
- ⬜ [run] The guards of R01 §8.2 listed as unchanged pass unmodified
- ⬜ [run] `cargo test -p rdm-engine --test graph_view` passes: every `GraphView` answer of the `Store` backing equals the corresponding `Store` call on random campaigns
- ⬜ [run] The `project_outline` cell's exclusion is lifted, and the cell runs on a Mac smoke grid
- ⬜ [run] `TreeRead` carries what `Campaign::dirty_owners` reads outside it today (`children` of a missing or leaf parent as `waiting(&NodeId)`, `nodes[c]`, `refs.referrers`, `cycles.get`, `slug`), so the snapshot backing can serve the same owners; `dirty_owners` becomes generic over `TreeRead` (campaign_index verification D6, 2026-12-20)
**References**: [R01 §4.7, W4](../../../../../../../../../../../__reports__/rdm_write_path/01-design_write_path_v0.md) — `GraphView`'s methods and its two backings; [R02 §4](../../../../../../../../../../../__reports__/m2-graph-engine/02-architecture_consumer_handle_v1.md) — H4, the snapshot-served handle

## Step 1: The trait and the Store backing
**Goal**: `GraphView` exists with one backing.
**Implementation Logic**:
`trait GraphView: TreeRead` in `graph_view.rs`: `node`, `rev`, `subtree_rev`, `tree_rev`, `amendments_of`, `comments_of`, `diagnostics`, `ops(op_id)`, and the outline columns (`title`, `status`, steps done and total, `goal`). The `Store` backing reuses the `Store`'s existing methods (cold build, `read_verified`, fallback, oracle); it adds no second pipeline.
**Deliverables**: `crates/rdm-engine/src/graph_view.rs`: trait `GraphView`, `impl GraphView for Store`; `crates/rdm-engine/tests/graph_view.rs`
**Consistency Checks**: `cargo test -p rdm-engine --test graph_view --locked` (expected: PASS)
**Commit**: `feat(rdm-engine): read a campaign through GraphView`

## Step 2: The projection cell
**Goal**: C6 can be measured.
**Implementation Logic**:
Wire `project_outline` to `GraphView`, lift its exclusion in `cells_expected.csv`, and add its cost row.
**Deliverables**: `crates/rdm-bench/src/cells/read.rs`: cell `project_outline`; `crates/rdm-bench/study/cells_expected.csv`; `crates/rdm-bench/study/cost_table.csv`
**Consistency Checks**: `cargo test -p rdm-bench --locked` (expected: PASS)
**Commit**: `test(rdm-bench): measure a projection through GraphView`
