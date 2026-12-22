# Store-free write

**Goal**: A consumer writes through the snapshot plus an overlay, running phase A's maintenance and checks unchanged, with no `Store` in memory.
**Pre-conditions**:
- [ ] `../snapshot_backing.md` is `done`
**Success Gates**:
- ⬜ [run] `cargo test --workspace --locked`, `cargo test --workspace --features rdm-engine/profile --locked` and `cargo +1.88 check --workspace --locked` pass
- ⬜ [run] `uv run crates/rdm-bench/study/hygiene.py storefree_write --base feat/rdm-write-path` passes
- ⬜ [static] Every guard this leaf adds or strengthens was seen red against a named or injected bug; the leaf report's mutant table lists mutant, commit and failing test
- ⬜ [static] Deletion list (R01 §5): a `colgrep` search scoped to the worktree finds none of this leaf's deleted symbols on the named path; confirms marked `// confirm:` are culled; probe code is deleted and its answer recorded
- ⬜ [static] The leaf built only its rows of R01 §4; any other symbol is an entry of R01's deviation log, dated and agreed by the coordinator. The leaf report gives lines added and removed
- ⬜ [run] The guards of R01 §8.2 listed as unchanged pass unmodified
- ⬜ [run] Fleet memory (R10 §5, first row): at 16k × 10 with 30 processes of which 4 write, no process holds a `Store` between calls; the leaf report gives peak and resident memory per writer and summed over the 30, beside phase A's ≈856 MB per writer (≈26 GB for 30 writing agents)
- ⬜ [run] Capacity on Windows (report 13): `conc_procs_c11_r30` at 16k × 10 on bic-msi completes every run with no lost writer, and committed memory stays under the commit limit, logged per run. Phase A lost a writer in 1 run of 4 to commit exhaustion
- ⬜ [run] C7, write half: on random batches, a store-free write produces the same files and snapshot bytes as a store write; it went red against a mutant that skips one dirty owner in the overlay
- ⬜ [run] O2 and the read-set guard pass through the store-free path
- ⬜ [static] The fallback to a `Store` (`Mode::Fallback`) is counted, and its count is zero on the op-cost ops
**References**: [R01 §4.7, W4](../../../../../../../../../../../../../__reports__/rdm_write_path/01-design_write_path_v0.md) — `Overlay<B>`; [R02 §4](../../../../../../../../../../../../../__reports__/m2-graph-engine/02-architecture_consumer_handle_v1.md) — H4

## Step 1: The overlay
**Goal**: Phase A's algorithm runs over the snapshot.
**Implementation Logic**:
`Overlay<B: TreeRead>`: a write's pending node changes over a base view; `TreeRead` answers from the overlay first. Phase A's maintenance and `check_scoped` run on it unchanged.
**Deliverables**: `crates/rdm-engine/src/graph_view.rs`: type `Overlay`, `impl TreeRead for Overlay<B>`
**Consistency Checks**: `cargo test -p rdm-engine --test graph_view --locked` (expected: PASS)
**Commit**: `feat(rdm-engine): overlay a write on a read view`

## Step 2: The store-free write
**Goal**: A consumer process writes with no `Store`.
**Implementation Logic**:
Lock, journal catch-up, validate reads, apply the batch over the overlay, write the effects, append the journal, publish the snapshot delta. Write the C7 write guard first. Delete the `Store` a consumer process opens to write; keep `Mode::Fallback`, counted.
**Deliverables**: `crates/rdm-engine/src/snapshot/write.rs`: fn `write_storefree`; `crates/rdm-engine/tests/graph_view.rs`: test `a_storefree_write_equals_a_store_write`
**Consistency Checks**: `cargo test --workspace --features rdm-engine/test-support --locked` (expected: PASS)
**Commit**: `feat(rdm-engine): write through the snapshot with no store`

## Step 3: Per-leaf probe and leaf report
**Goal**: The coordinator sees whether this leaf's stages dropped as R01 §4 says.
**Implementation Logic**:
Probe, exploratory (R01 §9.1): on the Mac, `rdm-bench matrix --grid write_leaf_probe` (profile-on write cells at 1.6k and 16k × 10, n = 3) on this leaf's head, then `python -m rdm_analysis.gain_table --per-stage` against the Mac baseline. A stage that did not drop as the design says is a finding for the coordinator, not a gate failure. The probe's CSVs stay in the scratchpad; only the table goes in the report. Write the leaf report: rows built, deletion list checked, mutant table, stage deltas, lines added and removed, flags raised.
**Deliverables**: `__reports__/rdm_write_path/leaves/storefree_write/report.md`
**Consistency Checks**: `uv run crates/rdm-bench/study/hygiene.py storefree_write --base feat/rdm-write-path` (expected: PASS)
**Commit**: `docs(reports): record the storefree_write leaf and its stage deltas`
