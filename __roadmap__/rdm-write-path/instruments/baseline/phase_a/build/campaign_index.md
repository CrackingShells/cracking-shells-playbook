# Campaign index

**Goal**: `Campaign` maintains every derived relation and its structural diagnostics per mutation, in O(log n + k + d + r), with no `derive()`.
**Pre-conditions**:
- [ ] `../findings_baseline.md` and `../concurrency_probe.md` are `done`
**Success Gates**:
- ⬜ [run] `cargo test --workspace --locked`, `cargo test --workspace --features rdm-engine/profile --locked` and `cargo +1.88 check --workspace --locked` pass
- ⬜ [run] `uv run crates/rdm-bench/study/hygiene.py campaign_index --base feat/rdm-write-path` passes
- ⬜ [static] Every guard this leaf adds or strengthens was seen red against a named or injected bug; the leaf report's mutant table lists mutant, commit and failing test
- ⬜ [static] Deletion list (R01 §5): a `colgrep` search scoped to the worktree finds none of this leaf's deleted symbols on the named path; confirms marked `// confirm:` are culled; probe code is deleted and its answer recorded
- ⬜ [static] The leaf built only its rows of R01 §4; any other symbol is an entry of R01's deviation log, dated and agreed by the coordinator. The leaf report gives lines added and removed
- ⬜ [run] The guards of R01 §8.2 listed as unchanged pass unmodified
- ⬜ [run] O1 (`maintained_equals_derived`) passes, and went red against each mutant that deletes one row of R01 §4.2's dirty-owner table
- ⬜ [run] The op-cost rows for replace, create, rename, move and delete of a leaf no longer fail on `Campaign`'s visits (flipped to `Green` where the engine side is already incremental, else kept `Red` with the remaining cause named)
- ⬜ [static] Ancestor-depth probe answered: the depth distribution of the repository's `__roadmap__` campaigns and of the generated masters, and whether link-cut trees are needed (expected: no, d ≤ 6)
**References**: [R01 §4.1, §4.2, §6](../../../../../../__reports__/rdm_write_path/01-design_write_path_v0.md) — the fields, the mutators, `TreeRead`, the dirty owners and why ids are keys (W1) and paths are computed (W2); `crates/rdm-schema/src/campaign/mod.rs`

## Step 1: Indexes behind TreeRead
**Goal**: The maintained fields exist and `Campaign` implements `TreeRead`.
**Implementation Logic**:
Split `campaign/mod.rs` into `mod.rs` and `index.rs`. Add `parentless`, `named_roots`, `names`, `cycles` and `refs` (the moved `ReverseIndex`, node records only), each a `BTreeMap` or `BTreeSet` keyed by stored values. `insert` removes the old node's keys and adds the new ones; `remove` (new) leaves its children waiting under its id in `children`; `remove_subtree` calls `remove` deepest first; `undo` replays an `Inverse` through them. `Campaign::open` builds through `insert` in id order, so open and write share one path. Implement `TreeRead` for `Campaign`; the maintenance functions read only through it (W4).
**Deliverables**: `crates/rdm-schema/src/campaign/index.rs`; `crates/rdm-schema/src/campaign/mod.rs`: fields `parentless`, `named_roots`, `names`, `cycles`, `refs`, fns `insert`, `remove`, `remove_subtree`, `undo`, `open`, `impl TreeRead for Campaign`
**Consistency Checks**: `cargo test -p rdm-engine --features test-support --test oracles --locked` (expected: PASS)
**Commit**: `feat(rdm-schema): maintain the campaign's indexes per mutation`

## Step 2: Computed paths
**Goal**: Depth, path, resolution and the validated set cost O(d log n), with no stored path.
**Implementation Logic**:
Replace `placed` and `by_path` with ancestor walks: `is_validated`, `depth`, `path` walk to the root, rejecting a hop that is a duplicate, a name collision, a non-directory parent or a cycle member; `resolve` walks names from the root through `names`. Run the ancestor-depth probe, record its answer, delete its code.
**Deliverables**: `crates/rdm-schema/src/campaign/mod.rs`: fns `is_validated`, `depth`, `path`, `resolve`; fields `placed`, `by_path` gone
**Consistency Checks**: `cargo test -p rdm-engine --features test-support --test oracles --locked` (expected: PASS)
**Commit**: `feat(rdm-schema): compute paths by walking ancestors`

## Step 3: Diagnostics by counting
**Goal**: Structural diagnostics are maintained by dirty owners, and every rule declares its scope.
**Implementation Logic**:
`campaign/diagnostics.rs`: `diags: BTreeMap<Diagnostic, u32>` maintained by R01 §4.2's owners (subtract the dirty owner's old diagnostics, add its new ones; Gupta, Mumick and Subrahmanian 1993); `diagnostics()` yields each key `count` times in `Diagnostic` order; `mark()` and `diag_delta()`. In `scope.rs`, `scope_of(Rule) -> Scope` by exhaustive match over the 41 variants, and `is_structural(Rule)` for the seven rules `write.rs::structural_rule` lists. Delete `derive()` and the `diagnostics` `Vec`.
**Deliverables**: `crates/rdm-schema/src/campaign/diagnostics.rs`: field `diags`, fns `diagnostics`, `mark`, `diag_delta`, type `DiagDelta`; `crates/rdm-schema/src/scope.rs`: fns `scope_of`, `is_structural`; `Campaign::derive` gone
**Consistency Checks**: `cargo test -p rdm-engine --features test-support --test oracles --test op_cost --locked` (expected: PASS)
**Commit**: `feat(rdm-schema): maintain structural diagnostics by counting`

## Step 4: Per-leaf probe and leaf report
**Goal**: The coordinator sees whether this leaf's stages dropped as R01 §4 says.
**Implementation Logic**:
Probe, exploratory (R01 §9.1): on the Mac, `rdm-bench matrix --grid write_leaf_probe` (profile-on write cells at 1.6k and 16k × 10, n = 3) on this leaf's head, then `python -m rdm_analysis.gain_table --per-stage` against the Mac baseline. A stage that did not drop as the design says is a finding for the coordinator, not a gate failure. The probe's CSVs stay in the scratchpad; only the table goes in the report. Write the leaf report: rows built, deletion list checked, mutant table, stage deltas, lines added and removed, flags raised.
**Deliverables**: `__reports__/rdm_write_path/leaves/campaign_index/report.md`
**Consistency Checks**: `uv run crates/rdm-bench/study/hygiene.py campaign_index --base feat/rdm-write-path` (expected: PASS)
**Commit**: `docs(reports): record the campaign_index leaf and its stage deltas`
