# Typed decode

**Goal**: Option D (typed decode, one `rev` encode), built only if `p1_rerun_after_ab` names decode at 10% or more of a path
**Pre-conditions**:
- [ ] `p1_rerun_after_ab` names decode at 10% or more of a path; otherwise this leaf is marked blocked with its numbers
**Success Gates**:
- ⬜ [static] Design note `__reports__/rdm_read_path_efficiency/leaves/store_d_typed_decode/00-design.md` (what is reused, with its colgrep hits; the data layout; the hot path and its cost at 16 000 x 10x; the slot it fills in the read seam of `store_read_setting`; what is not built) has the coordinator's go before any code
- ⬜ [run] The drift and jq-hex oracles pass; the stored format is unchanged
- ⬜ [run] The decode stage gains 2x or more on its path at 16 000 x 10x (P1 cells, 3 runs per host); otherwise the change is deleted and the leaf blocked
- ⬜ [run] `cargo test --workspace --locked` passes; CI is green on the three OS
- ⬜ [run] `uv run crates/rdm-bench/study/hygiene.py store_d_typed_decode` passes
- ⬜ [static] Its consumers (the reruns, `architecture_v1`) can use the output as it is (the coordinator's sanity read of the diff at merge: an existing equivalent of each new helper, leftovers, the hot path's cost)
**References**: [R08 Redesign as gated experiments](../../../../../../../../../../../../../../../__reports__/rdm_read_path_efficiency/08-design_redesign_experiments_v0.md) — R07 section 3 (D); [R07 Architecture report v0](../../../../../../../../../../../../../../../__reports__/rdm_read_path_efficiency/07-architecture_read_path_v0.md) — the direction; [Campaign README, Gotchas](../../../../../../../../../../../../../../../__roadmap__/rdm-read-path/README.md) — the shared preamble (no leaf is alone), quoted in every brief; [Redesign README, Gotchas](../../../../README.md) — the product-code charter

## Step 1: Design note
**Goal**: D's tagged form is chosen on cost.
**Implementation Logic**:
Write the design note (gates), from the `cells_ceilings` report's note that `Node` has no tagged `Deserialize`.
**Deliverables**: `__reports__/rdm_read_path_efficiency/leaves/store_d_typed_decode/00-design.md`
**Consistency Checks**: `test -s __reports__/rdm_read_path_efficiency/leaves/store_d_typed_decode/00-design.md` (expected: PASS)
**Commit**: `docs(reports): design the typed decode`

## Step 2: Typed decode and one encode
**Goal**: Decode and `rev` cost what they must.
**Implementation Logic**:
Implement the typed decode and the single `rev` encode, then measure the stage.
**Deliverables**: `crates/rdm-engine/src/codec.rs`, `rev.rs`
**Consistency Checks**: `cargo test --workspace --locked` (expected: PASS)
**Commit**: `perf(rdm-engine): decode records into typed nodes`
