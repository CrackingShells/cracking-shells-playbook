# Bench generator

**Goal**: `crates/rdm-bench/src/generator.rs` builds a master campaign of a given size and history through the store's own create and amend API only, keyed, written once and read-only, with G5 seen red against named mutants. **[verifier]** A fresh verifier attacks it (R01 verifier table, plus the sanity line).
**Pre-conditions**:
- [ ] `scaffold` is merged into `feat/rdm-read-path`, so `generator.rs` has `Spec`, `Meta`, `generate` and `master_path` with error-returning bodies
- [ ] For Steps 2 to 5: the (sub-)coordinator has read `__reports__/rdm_read_path_efficiency/leaves/bench_generator/00-design.md` and said "go"
**Success Gates**:
- ✅ [static] The design note `__reports__/rdm_read_path_efficiency/leaves/bench_generator/00-design.md` exists and answers R01's question: the write strategy for about 176k records (which store call, which durability tier, whether batched), and its time measured on the Mac
- ✅ [run] `cargo test -p rdm-bench --test generator --locked` passes (G5): a generated campaign opens cold through the store with no diagnostics, and a brute-force recount of its files (nodes, amendments, comments) by walking the directory with `std::fs`, independent of the store, equals the cell's expected counts for fresh (1 amendment per node, no comments) and aged (10 amendments and 2 comments per node), and `Meta.master_hash` equals a hash recomputed over the files
- ✅ [run] G5 seen red against each of these mutants, recorded with its commit and failing test in `__reports__/rdm_read_path_efficiency/leaves/bench_generator/01-report.md`: aged history writes 9 amendments per node; aged history writes 1 comment per node; a node file written with `std::fs` instead of the store (a shape the store would never write); the master key that omits the seed (reuse across seeds); a `master_hash` that is not recomputed from the files
- ✅ [run] `cargo test -p rdm-bench --test generator --locked master_is_keyed_renamed_and_read_only` passes: the master key is `(nodes, history, seed, generator SHA)`, the master is written to a temporary directory then renamed, and it is read-only afterwards (a second `generate` with the same key writes nothing)
- ⬜ [run] The time to generate the 16k × 10× master on the Mac is measured with `cargo run --release -p rdm-bench -- generate` and recorded in the leaf report with the master's size on disk, and the master is deleted afterwards — **Partly met, carried to `pilot` (coordinator, at the merge):** 160, 500, 1.6k and 5k aged and 16k fresh were measured (4.2 s, 26.9 s, 267 s, 2 684 s, 901 s); 16k aged is extrapolated at about 8 h (7 to 10 h) from the fitted cost per call, and the pilot generates it and records the true time.
- ✅ [static] A verifier attacks whether the history shape is the one a real producer writes, the durability tier, and master reuse across seeds (R01 verifier table, plus the sanity line: an equivalent of each new helper that already existed, leftovers in the diff, the hot path's measured cost at 16k × 10×, fit to consumers)
- ✅ [run] `uv run crates/rdm-bench/study/hygiene.py bench_generator` passes
- ✅ [static] Its consumers (`bench_cells`, `pilot`, every run, the redesign's rerun) can use the output as it is
**References**: [R01 Part 2, G5 and "Trust boundaries"](../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — the guard and the fixtures rule; [R01 Part 3, "What to reuse"](../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — the store's own create and amend API; [R01 Part 1, Cells](../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — fresh and aged; `crates/rdm-engine/src/store.rs` — the store API and `Options`

## Step 1: Design note
**Goal**: The write strategy and its cost are decided and approved before the generator is written.
**Implementation Logic**:
Write one page. Cover: what exists and is reused (the store's create and amend entry points, the comment API, any hashing the engine already exposes, with colgrep hits), the data layout of a master (one directory per key under a masters root, the record counts for fresh and aged at 160, 500, 1.6k, 5k and 16k), the hot loop (about 176k records at 16k × 10×, which calls, which `Durability` tier, batched or not) with a time estimate and then a measurement on the Mac, and what is not built (no parallel writers, no synthetic files, no second hashing routine). R01 says "about 176k records" while 16k nodes with 10 amendments each and 2 comments each is 208k files: the note reconciles the count and states which it uses. The (sub-)coordinator answers "go" or "change" before Step 2.
**Deliverables**: `__reports__/rdm_read_path_efficiency/leaves/bench_generator/00-design.md`
**Consistency Checks**: `test -s __reports__/rdm_read_path_efficiency/leaves/bench_generator/00-design.md && grep -q 'Durability' __reports__/rdm_read_path_efficiency/leaves/bench_generator/00-design.md` (expected: PASS)
**Commit**: `docs(reports): design the bench generator`

## Step 2: G5 first
**Goal**: The fidelity guard exists and fails against the stub.
**Implementation Logic**:
Write `crates/rdm-bench/tests/generator.rs` with three tests: `generated_campaign_opens_cold_with_no_diagnostics`, `brute_force_recount_matches_the_cell` (fresh and aged, at 160 and 1.6k nodes so the suite stays quick) and `master_hash_is_recomputed_from_the_files`. The recount walks the master with `std::fs` and counts node, amendment and comment files by their names and directories; its expected counts come from the cell's definition in R01, not from `Meta`. Run it against the scaffold's stub to see it red.
**Deliverables**: `crates/rdm-bench/tests/generator.rs`: tests `generated_campaign_opens_cold_with_no_diagnostics`, `brute_force_recount_matches_the_cell`, `master_hash_is_recomputed_from_the_files`
**Consistency Checks**: `cargo test -p rdm-bench --test generator --locked` (expected: FAIL)
**Commit**: `test(rdm-bench): guard the fidelity of generated campaigns`

## Step 3: Generate through the store
**Goal**: `generate` writes fresh and aged campaigns through the store's API and fills `Meta`.
**Implementation Logic**:
Implement `generate(&Spec, dest)`: a seeded RNG for names and order keys, one create per node (which writes its first amendment, so fresh is 1 amendment per node), then for aged, nine more amendments and two comments per node through the store's amend and comment calls, at the durability tier and batching the design note chose. Return `Meta` with the node, amendment and comment counts and `master_hash`, computed over the sorted relative paths and file bytes with a hash the engine already exposes. No file is written outside the store.
**Deliverables**: `crates/rdm-bench/src/generator.rs`: fn `generate`, fn `hash_tree`, type `Meta` populated
**Consistency Checks**: `cargo test -p rdm-bench --test generator --locked` (expected: PASS)
**Commit**: `feat(rdm-bench): generate campaigns through the store`

## Step 4: Masters keyed, atomic and read-only
**Goal**: A master is generated once per key, appears only when whole, and cannot be modified by a run.
**Implementation Logic**:
Test first: `master_is_keyed_renamed_and_read_only` checks that `master_path` differs when any of nodes, history, seed or generator SHA differs, that the same key returns the existing master without writing, that a master is never visible half-written (it is built in a temporary sibling directory and renamed), and that its files and directories are read-only (permissions on Unix, the read-only attribute on Windows). The generator SHA is a hash of the generator's own source obtained with `include_str!("generator.rs")`, so no build script is needed. Implement `master_path` and the reuse path.
**Deliverables**: `crates/rdm-bench/src/generator.rs`: fns `master_path`, `generate_master`, `make_read_only`; `crates/rdm-bench/tests/generator.rs`: test `master_is_keyed_renamed_and_read_only`
**Consistency Checks**: `cargo test -p rdm-bench --test generator --locked master_is_keyed_renamed_and_read_only` (expected: PASS)
**Commit**: `feat(rdm-bench): key masters and keep them read-only`

## Step 5: Seen red, measured, reported
**Goal**: G5 is shown to catch its bugs and the 16k × 10× generation time is on record.
**Implementation Logic**:
Apply each mutant of the Success Gates as a temporary patch, run `cargo test -p rdm-bench --test generator --locked`, record the failing test, revert. Run `cargo run --release -p rdm-bench -- generate` for 16k nodes aged, record the wall time and the size on disk, check `df -h /System/Volumes/Data` before, and delete the master after. Write `01-report.md` with the mutant table (mutant, commit, failing test), the measurement, what was reused and the record-count reconciliation.
**Deliverables**: `__reports__/rdm_read_path_efficiency/leaves/bench_generator/01-report.md`: sections "Mutants G5", "Generation time at 16k x 10x", "Reuse", "Findings"
**Consistency Checks**: `cargo test -p rdm-bench --test generator --locked && test ! -e crates/rdm-bench/study/data/masters` (expected: PASS)
**Commit**: `docs(reports): record the generator mutant table and its cost`
