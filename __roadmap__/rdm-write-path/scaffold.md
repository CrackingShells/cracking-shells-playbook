# Scaffold: freeze the shared interfaces

**Goal**: Every file that two leaves of one level would both touch exists in its final shape, so the leaves of each level change disjoint files, and the instruments can count what R01 promises.
**Pre-conditions**:
- [ ] `feat/rdm-write-path` holds R01 (approved 2026-12-17) and this roadmap, and `cargo test --workspace --locked` passes on it
**Success Gates**:
- ⬜ [run] `cargo test --workspace --locked`, `cargo test --workspace --features rdm-engine/profile --locked` and `cargo +1.88 check --workspace --locked` pass
- ⬜ [run] `cargo clippy --workspace --all-targets --locked -- -D warnings` passes, with and without `--features rdm-bench/profile`
- ⬜ [run] `uv run crates/rdm-bench/study/check_default_build.py` (G1) passes, and was seen red against two mutants: `rdm-engine` depending on `rdm-schema` with `profile`, and `rdm-engine`'s normal dependency on `rdm-schema` enabling `test-support`
- ⬜ [run] `uv run crates/rdm-bench/study/hygiene.py --check-ownership --roadmap __roadmap__/rdm-write-path` passes: every leaf of this campaign has an entry, globs are disjoint within each level, and `span_sites.rs` is the only shared file
- ⬜ [run] `cargo test -p rdm-engine span_sites` passes with the `snapshot.*` spans registered, and `uv run crates/rdm-bench/study/seams.py --negative-control` passes on a profile-on Mac smoke run at 1.6k
- ⬜ [static] The coordinator reviewed the frozen interfaces of steps 4 and 5 as an integration duty before level 1 is dispatched
**References**: [R01 §4, §5](../../__reports__/rdm_write_path/01-design_write_path_v0.md) — the symbols frozen here and the span names; [read-path scaffold](../rdm-read-path/scaffold.md) — the pattern this leaf follows; `crates/rdm-bench/study/hygiene.py`, `crates/rdm-engine/src/span_sites.rs`

## Step 1: Hygiene base and leaf ownership
**Goal**: Every leaf can prove mechanically that its diff stays in its own files.
**Implementation Logic**:
`hygiene.py` hard-codes `DEFAULT_BASE = "feat/rdm-read-path"` and `ROADMAP`. Make both come from `owned_paths.toml`'s header (`[campaign] base`, `roadmap`), with `--base` and `--roadmap` overriding, so one script serves both campaigns; add the case to `test_hygiene.py`. Rewrite `owned_paths.toml` for this campaign: each leaf's level and globs from its Deliverables, plus `__reports__/rdm_write_path/leaves/<leaf>/**`. `crates/rdm-engine/src/span_sites.rs` is listed as `shared` for the leaves that add spans; the coordinator resolves its conflicts at rebase. The read-path entries move to a section kept for history, not checked.
**Deliverables**: `crates/rdm-bench/study/hygiene.py`: fns `check_ownership`, `check_leaf`, the campaign header read; `crates/rdm-bench/study/owned_paths.toml`; `crates/rdm-bench/study/test_hygiene.py`: the base-from-header case
**Consistency Checks**: `uv run crates/rdm-bench/study/test_hygiene.py` (expected: PASS)
**Commit**: `chore(rdm-bench): point the hygiene gate at the write-path campaign`

## Step 2: Schema profiling and the span registry
**Goal**: `rdm-schema` can carry spans, and every span in the tree is registered, so `seams.py` passes on the first profile-on run.
**Implementation Logic**:
1. Fix the seam defect: `span_sites.rs::source_of` does not scan `snapshot/*.rs`, so the `snapshot.*` spans are unregistered. Make it scan them, and register them in `EXPECTED`.
2. Add `rdm-schema/profile = ["dep:stichotrope-rs"]` and `rdm-schema/src/span.rs` with the same `span!` and `NoSpan` shape as the engine's; `rdm-engine/profile` forwards `rdm-schema/profile`. Extend G1 with the mutant in the gate.
3. The span names of R01 §5 are the only names this campaign adds or removes. Each leaf adds its own sites and `EXPECTED` rows; a name outside §5 is a deviation.
**Deliverables**: `crates/rdm-engine/src/span_sites.rs`: fn `source_of`, `EXPECTED` rows for `snapshot.*`; `crates/rdm-schema/Cargo.toml`: feature `profile`; `crates/rdm-schema/src/span.rs`: macro `span`, type `NoSpan`; `crates/rdm-engine/Cargo.toml`: `profile` forwards `rdm-schema/profile`; `crates/rdm-bench/study/check_default_build.py`
**Consistency Checks**: `uv run crates/rdm-bench/study/check_default_build.py` (expected: PASS)
**Commit**: `build(rdm-schema): add the profile feature and register the snapshot spans`

## Step 3: The visit counter
**Goal**: The op-cost guard can count the work an op does, in a build the product never ships.
**Implementation Logic**:
Add `rdm-schema/test-support` (the crate has no `[features]` yet) and `rdm_schema::visits`: `visit(kind)`, `take() -> Visits`, a thread-local count per kind (an element yielded by a `Campaign` iteration accessor; an element of an engine loop over a `State` map). Without `test-support`, `visit` is an empty inline fn. `rdm-engine/test-support` forwards it. Extend G1: `rdm-engine`'s normal dependency on `rdm-schema` does not enable `test-support`. Place no visit site outside `visits.rs`: the sites belong to the leaves that own the loops, and `oracles` places the first ones.
**Deliverables**: `crates/rdm-schema/Cargo.toml`: feature `test-support`; `crates/rdm-schema/src/visits.rs`: fns `visit`, `take`, types `Visits`, `VisitKind`; `crates/rdm-engine/Cargo.toml`: `test-support` forwards `rdm-schema/test-support`; `crates/rdm-bench/study/check_default_build.py`
**Consistency Checks**: `cargo test -p rdm-schema --features test-support --locked` (expected: PASS)
**Commit**: `test(rdm-schema): count visits behind test-support`

## Step 4: Frozen interfaces, schema side
**Goal**: The level-4 leaves can work in parallel: `campaign_index` changes only `rdm-schema`, and no engine file changes for its signatures.
**Implementation Logic**:
Moves and signature changes only; behaviour is unchanged and every existing test passes unmodified.
1. `campaign.rs` becomes `campaign/mod.rs`.
2. `ReverseIndex`, `RecordRef` and `Referrer` move from `rdm-engine/src/links.rs` to `rdm-schema/src/links.rs`, beside `LINKS`; engine imports are updated, with no re-export shim left behind.
3. `pub type Inverse`; `Campaign::insert(&mut self, Node) -> Inverse` and `remove_subtree(&mut self, &NodeId) -> (Vec<NodeId>, Inverse)` return the prior values (bodies still call `derive()`; `campaign_index` replaces them). Engine call sites are adapted once, here.
4. `Campaign::diagnostics()` returns `impl Iterator<Item = &Diagnostic>` over today's `Vec`; callers adapted.
5. `trait TreeRead` declared with R01 §4.1's methods, no impl; `scope.rs` with `enum Scope` and its eleven variants, no fn.
**Deliverables**: `crates/rdm-schema/src/campaign/mod.rs`: type `Inverse`, fns `insert`, `remove_subtree`, `diagnostics`, trait `TreeRead`; `crates/rdm-schema/src/links.rs`: types `ReverseIndex`, `RecordRef`, `Referrer`; `crates/rdm-schema/src/scope.rs`: enum `Scope`; `crates/rdm-engine/src/links.rs` (the moved types gone); engine call sites
**Consistency Checks**: `cargo test --workspace --locked` (expected: PASS)
**Commit**: `refactor(rdm-schema): freeze the campaign's write interface`

## Step 5: Frozen interfaces, engine side
**Goal**: `revisions` and `change_journal` each change only their own module.
**Implementation Logic**:
1. `State.revs` becomes `State.revisions: Revisions`, a struct in `rev.rs` holding today's `revs` map, with `tree()` and `subtree(&NodeId)` delegating to today's `rev::tree_rev` and `rev::subtree_rev` scans. The rename touches `write.rs`, `store.rs`, `cache.rs` and the publish once, here.
2. `src/journal.rs` declares `Journal`, `Since` (`Changes(Vec<(RecordKind, String)>)` or `Gap`) and `Journal::since`, which returns `Gap`: the fallback R01 §3.3 defines, so nothing changes behaviour. `layout::JOURNAL_FILE`.
**Deliverables**: `crates/rdm-engine/src/rev.rs`: type `Revisions`, methods `tree`, `subtree`; `crates/rdm-engine/src/journal.rs`: types `Journal`, `Since`, fn `since`; `crates/rdm-engine/src/layout.rs`: const `JOURNAL_FILE`; `crates/rdm-engine/src/lib.rs`: `mod journal`
**Consistency Checks**: `cargo test --workspace --locked` (expected: PASS)
**Commit**: `refactor(rdm-engine): freeze the revision and journal interfaces`
