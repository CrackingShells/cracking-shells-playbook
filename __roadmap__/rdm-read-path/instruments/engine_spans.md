# Engine spans

**Goal**: Every stage in R01's span list has a `span!` site in `crates/rdm-engine/src/`, behind the `profile` feature, with the engine's guard suite unchanged in the default build and passing with the feature on (G2).
**Pre-conditions**:
- [ ] `scaffold` is merged into `feat/rdm-read-path`, so `rdm-engine` has the `profile` feature and `src/span.rs` (`span!`, `NoSpan`, `CALL`, `IO`, `COMPUTE`)
**Success Gates**:
- ✅ [run] `cargo test -p rdm-engine --features profile --locked` passes (G2) and `cargo test --workspace --locked` passes with no features
- ✅ [run] G2 seen red against two named mutants, recorded with the failing test in `__reports__/rdm_read_path_efficiency/leaves/engine_spans/01-report.md`: a `load_file` stat span that wraps a second `fs.stat` call (an expression evaluated twice, caught by the engine's effect-count rows in `tests/cache.rs`); a `WriterLock::acquire` span whose block swallows the `?` error (a control-flow change, caught by `tests/lock.rs`)
- ✅ [run] `cargo test -p rdm-engine --features profile --locked span_sites_cover_the_stage_list` passes: every block name in the list of Step 2 and Step 3 occurs inside a `span!(` call in the named source file, on the named track
- ✅ [run] `uv run crates/rdm-bench/study/check_default_build.py` passes (G1) and `cargo clippy --workspace --all-targets --locked -- -D warnings` passes with and without `--features rdm-bench/profile`
- ✅ [static] G2 passes on macOS, Linux and Windows: the Mac locally, the other two through the G2 step the scaffold already placed in `rust.yml`, on the coordinator's push (Eliott's word); the run's URL is recorded in the leaf report
- ✅ [static] The sub-coordinator's sanity read of the diff finds no span inside an expression that changes evaluation order, no helper that duplicates `span.rs`, and no edit to `span.rs`
- ✅ [run] `uv run crates/rdm-bench/study/hygiene.py engine_spans` passes
- ✅ [static] Its consumers (`bench_cells`, `seams`, P1, every later change to the engine) can use the output as it is
**References**: [R01 Part 2, "Spans in rdm-engine" and G2](../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — the span list and the guard; `crates/rdm-engine/src/span.rs` — the frozen wrapper, not to be edited; `crates/rdm-engine/src/cache.rs`, `write.rs`, `lock.rs`, `store.rs`, `rev.rs` — where the sites go

## Step 1: Site list test, first
**Goal**: The list of expected sites exists as a test that fails until every site is placed.
**Implementation Logic**:
Add a `#[cfg(all(test, feature = "profile"))] mod span_sites;` in `lib.rs` and write `src/span_sites.rs`: a table of (source file, block name, track) and the test `span_sites_cover_the_stage_list`, which reads each file with `include_str!` and asserts the block name occurs inside a `span!(` call with that track. The test does not need the profiler's bodies, so it passes on the scaffold's stub once the sites exist. Block names are `<function>[.<sub-stage>]`, frozen here for `seams.py` and `stages.csv`: `cached.open`, `cached.read`, `cached.recover`, `cached.replace`, `cached.create`, `cached.move_node`, `cached.delete_subtree`, `cached.comment`, `cached.batch` (the `CachedCampaign` entry points), `entries.revalidate`, `sync_kind`, `load_file`, `load_file.stat`, `load_file.read`, `load_file.digest`, `load_file.decode`, `load_file.rev`, `entries.build`, `entries.build.<index>` (one per index that `build` constructs), `store.run`, `run.refresh`, `run.read_touched`, `run.clone`, `run.apply`, `run.check_whole`, `run.plan`, `run.encode`, `run.apply_plan`, `apply_plan.intent`, `apply_plan.publish`, `run.write_through`, `run.tree_rev`, `lock.acquire`, `store.diagnostics`, `rev.tree_rev`. Tracks: the call surface on `CALL`, stat/read/lock on `IO`, digest/decode/rev/build/plan/encode/tree_rev on `COMPUTE`.
**Deliverables**: `crates/rdm-engine/src/span_sites.rs`: const `EXPECTED`, test `span_sites_cover_the_stage_list`; `crates/rdm-engine/src/lib.rs`: the `mod span_sites` declaration
**Consistency Checks**: `cargo test -p rdm-engine --features profile --locked span_sites_cover_the_stage_list` (expected: FAIL)
**Commit**: `test(rdm-engine): list the span sites the study needs`

## Step 2: Read-path spans
**Goal**: The cache's read path is attributed stage by stage.
**Implementation Logic**:
Place `span!` at: the `CachedCampaign` entry points in `cache.rs`; `Entries::revalidate`; `sync_kind`; `load_file` with sub-blocks for stat, read, digest and decode, each calling `add_bytes` where a size exists (read, digest, decode) and a `load_file.rev` block; `Entries::build` with one sub-block per index; `Store::diagnostics` in `store.rs`; `rev::tree_rev` in `rev.rs`. Each guard is bound to a named variable so it lives to the end of its scope, and no span wraps an expression whose evaluation order matters. Run the guard suite with and without the feature after each file.
**References**: [R01 Part 2, G2](../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — what a misplaced guard can break
**Deliverables**: `crates/rdm-engine/src/cache.rs`: spans `cached.*`, `entries.revalidate`, `sync_kind`, `load_file.*`, `entries.build.*`; `crates/rdm-engine/src/store.rs`: span `store.diagnostics`; `crates/rdm-engine/src/rev.rs`: span `rev.tree_rev`
**Consistency Checks**: `cargo test -p rdm-engine --features profile --locked --test cache` (expected: PASS)
**Commit**: `feat(rdm-engine): span the cached read path`

## Step 3: Write-path and lock spans
**Goal**: Every stage of `Store::run` and the writer lock is attributed.
**Implementation Logic**:
Place `span!` on the `Store::run` stages in `write.rs` (refresh, read_touched, clone, apply, check_whole, plan, encode, apply_plan with its intent and publish sub-blocks, write_through, tree_rev) and on `WriterLock::acquire` in `lock.rs`. The lock's system calls bypass `Fs`, so its span is the only attribution of it (R01 Part 2). fsync and directory sync are timed at the `Fs` boundary by `CountingFs` in `bench_cells`, not by spans here: that gap between P1's stage list and the span list is reported as a finding.
**Deliverables**: `crates/rdm-engine/src/write.rs`: spans `store.run`, `run.*`, `apply_plan.intent`, `apply_plan.publish`; `crates/rdm-engine/src/lock.rs`: span `lock.acquire`
**Consistency Checks**: `cargo test -p rdm-engine --features profile --locked span_sites_cover_the_stage_list` (expected: PASS)
**Commit**: `feat(rdm-engine): span the write path and the writer lock`

## Step 4: G2 seen red, report
**Goal**: G2 is shown to catch the two bugs it exists for, and the evidence is on record.
**Implementation Logic**:
Apply each of the two mutants as a temporary patch, run `cargo test -p rdm-engine --features profile --locked`, record the failing test, revert. Write `01-report.md` with the mutant table (mutant, commit, failing test), the list of sites, what was reused, and the findings: the stages of P1 with no span (fsync, dir sync, list) and where they are timed instead.
**Deliverables**: `__reports__/rdm_read_path_efficiency/leaves/engine_spans/01-report.md`: sections "Mutants G2", "Sites", "Findings"
**Consistency Checks**: `cargo test -p rdm-engine --features profile --locked && cargo test --workspace --locked` (expected: PASS)
**Commit**: `docs(reports): record the engine span mutant table`
