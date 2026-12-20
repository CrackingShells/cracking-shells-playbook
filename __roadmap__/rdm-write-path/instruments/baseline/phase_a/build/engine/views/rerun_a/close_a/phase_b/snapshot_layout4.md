# Snapshot LAYOUT 4

**Goal**: The snapshot stores phase A's relations as sorted fixed-width records, so a reader answers every `GraphView` question without a scan, and the publish stops recomputing them.
**Pre-conditions**:
- [ ] `../findings_a.md` and `../review_a.md` are `done`, and Eliott has read them
**Success Gates**:
- ⬜ [run] `cargo test --workspace --locked`, `cargo test --workspace --features rdm-engine/profile --locked` and `cargo +1.88 check --workspace --locked` pass
- ⬜ [run] `uv run crates/rdm-bench/study/hygiene.py snapshot_layout4 --base feat/rdm-write-path` passes
- ⬜ [run] Snapshot publication's fixed cost on Windows is owned here (report 03: `run.publish_snapshot` is 16.3 ms of a 108 ms replace at 1.6k on bic-msi). The leaf report gives its file operations per publish and its span against `baseline_v3/bicmsi`, and holds the operation count constant in the campaign size
- ⬜ [static] Every guard this leaf adds or strengthens was seen red against a named or injected bug; the leaf report's mutant table lists mutant, commit and failing test
- ⬜ [static] Deletion list (R01 §5): a `colgrep` search scoped to the worktree finds none of this leaf's deleted symbols on the named path; confirms marked `// confirm:` are culled; probe code is deleted and its answer recorded
- ⬜ [static] The leaf built only its rows of R01 §4; any other symbol is an entry of R01's deviation log, dated and agreed by the coordinator. The leaf report gives lines added and removed
- ⬜ [run] The guards of R01 §8.2 listed as unchanged pass unmodified
- ⬜ [static] The byte offsets of every LAYOUT 4 section were the first deliverable, checked by a verifier against R01 §4.7 and recorded in the deviation log
- ⬜ [run] A round-trip guard passes for every section, including an `order` key longer than 24 bytes (the padded-field truncation, a latent defect today) and an amendment naming only deleted nodes
- ⬜ [run] `a_steady_stream_of_writes_does_not_grow_the_snapshot_without_bound` passes with alternating writer processes added (finding 12), and went red against today's per-process page pool
- ⬜ [static] The 48 B stat codec, the kind byte and the checked cursor have one home (`fs.rs` or `layout.rs`), used by both the snapshot and `journal.rs`; the journal's copies (about 45 lines, change_journal deviation 4) are deleted (added 2026-12-20)
- ⬜ [run] The persisted layout number is **5**, not 4: `revisions` took LAYOUT 4 when it changed the revision form (2026-12-20). Every "LAYOUT 4" in this leaf and in R01 means the phase B layout, numbered 5; a LAYOUT-4 snapshot is rebuilt, never read as 5
- ⬜ [run] A publish allocates independent of the campaign: `op_cost`'s `EXPECTED_ALLOC` rows (today `snapshot::format::read_diagnostics` decodes every warning, about 4 allocations each, 8000 more at 16k per write) turn `Green` and leave the table (engine_write's op_cost, 2026-12-20)
**References**: [R01 §4.7](../../../../../../../../../../../__reports__/rdm_write_path/01-design_write_path_v0.md) — the LAYOUT 4 sections and finding 12; [store.md §Snapshot](../../../../../../../../../../../__design__/rdm/store.md); `crates/rdm-engine/src/snapshot/{format,publish,txn,live}.rs`

## Step 1: Layout design note
**Goal**: The layout is fixed and verified before any byte is written.
**Implementation Logic**:
Byte offsets and record widths of every section: nodes (today's `NodeRec` plus `name`, `kind`, `status`, steps, string-area offsets for `order`, `name`, `title`, `goal`), children, names, parentless, cycles, reverse, ops, amendment log in ULID order, revision accumulators, diagnostics with counts; strings in a string area. Wait for the verifier's check and the coordinator's go.
**Deliverables**: `__reports__/rdm_write_path/leaves/snapshot_layout4/00-layout.md`
**Consistency Checks**: `test -f __reports__/rdm_write_path/leaves/snapshot_layout4/00-layout.md` (expected: PASS)
**Commit**: `docs(reports): lay out snapshot LAYOUT 4`

## Step 2: Format and publish
**Goal**: LAYOUT 4 is written from `State`'s maintained relations.
**Implementation Logic**:
`LAYOUT = 4` and the sections in `format.rs`; the publish writes them from `State` by delta. Delete `store.reverse()` in `create_node`, `store.campaign().diagnostics()` in the publish, the reader-source `tree_rev` scan, the `Live::children` and `Live::subtree_rev` scans, and the padded `order` field.
**Deliverables**: `crates/rdm-engine/src/snapshot/format.rs`: const `LAYOUT`, the section records; `crates/rdm-engine/src/snapshot/publish.rs`; `crates/rdm-engine/src/snapshot/live.rs`
**Consistency Checks**: `cargo test -p rdm-engine --test snapshot --locked` (expected: PASS)
**Commit**: `feat(rdm-engine): persist the maintained relations in snapshot LAYOUT 4`

## Step 3: Finding 12
**Goal**: Sub-grace writes from any process reuse retired pages.
**Implementation Logic**:
Persist the retired-page list with retirement times in the snapshot, replacing the per-process pool as the source of reuse.
**Deliverables**: `crates/rdm-engine/src/snapshot/txn.rs`: the persisted retired-page list
**Consistency Checks**: `cargo test -p rdm-engine --test snapshot --locked` (expected: PASS)
**Commit**: `fix(rdm-engine): reuse retired snapshot pages across processes`

## Step 4: Per-leaf probe and leaf report
**Goal**: The coordinator sees whether this leaf's stages dropped as R01 §4 says.
**Implementation Logic**:
Probe, exploratory (R01 §9.1): on the Mac, `rdm-bench matrix --grid write_leaf_probe` (profile-on write cells at 1.6k and 16k × 10, n = 3) on this leaf's head, then `python -m rdm_analysis.gain_table --per-stage` against the Mac baseline. A stage that did not drop as the design says is a finding for the coordinator, not a gate failure. The probe's CSVs stay in the scratchpad; only the table goes in the report. Write the leaf report: rows built, deletion list checked, mutant table, stage deltas, lines added and removed, flags raised.
**Deliverables**: `__reports__/rdm_write_path/leaves/snapshot_layout4/report.md`
**Consistency Checks**: `uv run crates/rdm-bench/study/hygiene.py snapshot_layout4 --base feat/rdm-write-path` (expected: PASS)
**Commit**: `docs(reports): record the snapshot_layout4 leaf and its stage deltas`
