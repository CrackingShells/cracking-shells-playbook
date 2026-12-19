# Revisions

**Goal**: `tree_rev` and every `subtree_rev` are read in O(1) from multiset-hash accumulators updated in O(d) per change.
**Pre-conditions**:
- [ ] `../findings_baseline.md` and `../concurrency_probe.md` are `done`
**Success Gates**:
- ⬜ [run] `cargo test --workspace --locked`, `cargo test --workspace --features rdm-engine/profile --locked` and `cargo +1.88 check --workspace --locked` pass
- ⬜ [run] `uv run crates/rdm-bench/study/hygiene.py revisions --base feat/rdm-write-path` passes
- ⬜ [static] Every guard this leaf adds or strengthens was seen red against a named or injected bug; the leaf report's mutant table lists mutant, commit and failing test
- ⬜ [static] Deletion list (R01 §5): a `colgrep` search scoped to the worktree finds none of this leaf's deleted symbols on the named path; confirms marked `// confirm:` are culled; probe code is deleted and its answer recorded
- ⬜ [static] The leaf built only its rows of R01 §4; any other symbol is an entry of R01's deviation log, dated and agreed by the coordinator. The leaf report gives lines added and removed
- ⬜ [run] The guards of R01 §8.2 listed as unchanged pass unmodified
- ⬜ [run] O1's revision rows (I4) pass, and went red against a mutant that skips one ancestor's update on a move
- ⬜ [static] D3 hash probe answered: cost per `add` and `sub` at 16k and accumulator size for the 256-bit modular sum and for LtHash; the modular sum is used (W5, approved 2026-12-17)
- ⬜ [static] Every pinned revision value that changed (values change once, D3) is listed in the leaf report
**References**: [R01 §4.3, W5](../../../../../../__reports__/rdm_write_path/01-design_write_path_v0.md) — `RevAcc`, `Revisions`, the writer source; `crates/rdm-engine/src/rev.rs`; `crates/rdm-engine/src/snapshot/publish.rs`

## Step 1: The revision hash probe
**Goal**: The accumulator's representation is fixed from a measurement.
**Implementation Logic**:
Probe outside the suite (`probes/rev_hash/`, its own workspace): a 256-bit modular sum of SHA-256 line hashes and LtHash (1024 × 16-bit lanes), each truncated to 64 bits for the revision. Record cost per `add` and `sub` at 16k and the size; delete the probe code.
**Deliverables**: `__reports__/rdm_write_path/leaves/revisions/probe_rev_hash.md`
**Consistency Checks**: `test ! -e probes/rev_hash` (expected: PASS)
**Commit**: `docs(reports): record the revision hash probe`

## Step 2: Accumulators
**Goal**: Revisions are maintained by delta.
**Implementation Logic**:
`RevAcc` (`add`, `sub`, `finish`; Clarke et al. 2003). `Revisions` gains `tree` and `subtree` per directory. A rev change adds its delta to each ancestor, O(d); a move subtracts the node's accumulator along the old path and adds it along the new; a cycle component has no accumulator and its `subtree_rev` is walked on demand.
**Deliverables**: `crates/rdm-engine/src/rev.rs`: type `RevAcc`, fns `add`, `sub`, `finish`; `Revisions` fields `tree`, `subtree`, fns `set`, `remove`, `moved`
**Consistency Checks**: `cargo test -p rdm-engine --features test-support --test oracles --locked` (expected: PASS)
**Commit**: `feat(rdm-engine): maintain revisions as multiset hashes`

## Step 3: Readers of the accumulators
**Goal**: No revision read scans the campaign.
**Implementation Logic**:
`rev::tree_rev` and `rev::subtree_rev` answer from `Revisions`; the sorted-lines bodies are deleted. The snapshot's writer source takes `store.tree_rev()`, deleting the scan at `snapshot/publish.rs:352-361` for writers; the reader source keeps it until `snapshot_layout4` (named interim). Add the `rev.delta` span. Flip the op-cost rows this makes `Green`.
**Deliverables**: `crates/rdm-engine/src/rev.rs`: fns `tree_rev`, `subtree_rev`; `crates/rdm-engine/src/snapshot/publish.rs`: the writer source; `crates/rdm-engine/src/span_sites.rs`: `rev.delta`
**Consistency Checks**: `cargo test --workspace --features rdm-engine/test-support --locked` (expected: PASS)
**Commit**: `perf(rdm-engine): read revisions from their accumulators`

## Step 4: Per-leaf probe and leaf report
**Goal**: The coordinator sees whether this leaf's stages dropped as R01 §4 says.
**Implementation Logic**:
Probe, exploratory (R01 §9.1): on the Mac, `rdm-bench matrix --grid write_leaf_probe` (profile-on write cells at 1.6k and 16k × 10, n = 3) on this leaf's head, then `python -m rdm_analysis.gain_table --per-stage` against the Mac baseline. A stage that did not drop as the design says is a finding for the coordinator, not a gate failure. The probe's CSVs stay in the scratchpad; only the table goes in the report. Write the leaf report: rows built, deletion list checked, mutant table, stage deltas, lines added and removed, flags raised.
**Deliverables**: `__reports__/rdm_write_path/leaves/revisions/report.md`
**Consistency Checks**: `uv run crates/rdm-bench/study/hygiene.py revisions --base feat/rdm-write-path` (expected: PASS)
**Commit**: `docs(reports): record the revisions leaf and its stage deltas`
