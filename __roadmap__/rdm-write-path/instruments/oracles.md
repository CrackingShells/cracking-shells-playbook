# Oracles and the op-cost guard

**Goal**: The guards every phase A leaf is judged by exist, and the keystone op-cost guard records which ops are still whole-campaign.
**Pre-conditions**:
- [ ] `../scaffold.md` is `done`
**Success Gates**:
- ⬜ [run] `cargo test --workspace --locked`, `cargo test --workspace --features rdm-engine/profile --locked` and `cargo +1.88 check --workspace --locked` pass
- ⬜ [run] `uv run crates/rdm-bench/study/hygiene.py oracles --base feat/rdm-write-path` passes
- ⬜ [static] Every guard this leaf adds or strengthens was seen red against a named or injected bug; the leaf report's mutant table lists mutant, commit and failing test
- ⬜ [static] Deletion list (R01 §5): a `colgrep` search scoped to the worktree finds none of this leaf's deleted symbols on the named path; confirms marked `// confirm:` are culled; probe code is deleted and its answer recorded
- ⬜ [static] The leaf built only its rows of R01 §4; any other symbol is an entry of R01's deviation log, dated and agreed by the coordinator. The leaf report gives lines added and removed
- ⬜ [run] The guards of R01 §8.2 listed as unchanged pass unmodified
- ⬜ [run] `cargo test -p rdm-engine --features test-support --test op_cost` passes with every op of R01 §8.1 recorded `Red` on today's code, and fails if a `Red` op meets the guard (strict expected failure)
- ⬜ [run] `cargo test -p rdm-engine --features test-support --test oracles` passes (O1 and O2), and O1 went red against a mutant that drops one orphan resolution from the reference comparison's input
**References**: [R01 §3.2, §8](../../../__reports__/rdm_write_path/01-design_write_path_v0.md) — the invariants, the guards and their scopes; `crates/rdm-engine/tests/store.rs` — `reverse_index_equals_brute_force_scan` and the `reverse::apply` op generator

## Step 1: Shared op generator and the reference
**Goal**: One generator and one reference serve O1, O2, O3 and C7.
**Implementation Logic**:
Move today's op generator out of `tests/store.rs` into `tests/common/ops.rs`, extended with renames, directory moves, deletes, kind changes and merge damage (missing parents, cycles, duplicate ids, two roots). Copy today's `Campaign::derive()` body into `tests/common/reference.rs` as `reference(nodes, duplicates) -> Derived`, compiled only in tests: it is the O1 oracle that outlives `derive()`. `reverse_index_equals_brute_force_scan` moves onto the generator (strengthened, not duplicated).
**Deliverables**: `crates/rdm-engine/tests/common/ops.rs`: fns `arb_ops`, `apply`; `crates/rdm-engine/tests/common/reference.rs`: fn `reference`, type `Derived`; `crates/rdm-engine/tests/store.rs`
**Consistency Checks**: `cargo test -p rdm-engine --test store --locked` (expected: PASS)
**Commit**: `test(rdm-engine): share one op generator and keep derive as the reference`

## Step 2: O1 and O2
**Goal**: Maintained state equals derived state after any sequence, and a refusal changes nothing.
**Implementation Logic**:
O1 (proptest): after every op, each `Campaign` accessor and the `Revisions` (tree and per directory) equal `reference` and a recomputation from `revs`. O2: random batches made to fail at a random op, and dry runs, leave `State`, the files and the snapshot byte-equal. Both pass today; their red is seen by mutation, and each phase A leaf reruns them.
**Deliverables**: `crates/rdm-engine/tests/oracles.rs`: tests `maintained_equals_derived`, `a_refusal_changes_nothing`
**Consistency Checks**: `cargo test -p rdm-engine --features test-support --test oracles --locked` (expected: PASS)
**Commit**: `test(rdm-engine): guard that maintained state equals derived state`

## Step 3: The op-cost guard
**Goal**: An op that still costs the whole campaign is caught deterministically, on every OS.
**Implementation Logic**:
`tests/op_cost.rs`: two campaigns with the same neighbourhood around the target, 160 and 16k nodes, the difference padded into a separate subtree. After a warm-up op, for each op (replace, create, rename, move, comment, delete a leaf, batch of 10, refused create, dry run, and a read after one outside change) count `Fs` calls by kind (`CountingFs` in `Options.fs`), visits (`rdm_schema::visits`, with the first sites at `Campaign`'s iteration accessors and the engine's loops over `State` maps) and allocations (a counting global allocator in this test binary only). `Fs` calls and visits must be equal; allocations may differ by at most 64. An expectation table marks each op `Red` or `Green`; a `Red` op that meets the guard fails the test too, so the leaf that makes an op incremental flips its row.
**Deliverables**: `crates/rdm-engine/tests/op_cost.rs`: test `op_cost_does_not_grow_with_the_campaign`, table `EXPECTED_OPS`, type `CountingAlloc`; visit sites in `crates/rdm-schema/src/campaign/mod.rs` accessors and `crates/rdm-engine/src/{store,write,cache}.rs` loops
**Consistency Checks**: `cargo test -p rdm-engine --features test-support --test op_cost --locked` (expected: PASS)
**Commit**: `test(rdm-engine): guard that an op's cost does not grow with the campaign`
