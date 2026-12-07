# Bench generator: sharded generation

**Goal**: `crates/rdm-bench/src/generator.rs` builds a master of 2 000 to 208 000 files as 40 shards (two per level-1 subtree; 20 in the first design, changed after verification) written through the store's own API, merged by a rename union with a byte-identical collision check, so that the 16k × 10× master is generated once, on the Mac, in under 10 minutes of wall time. G5 extends to the merged master. **[verifier]** **[design note]** A fresh verifier attacks it (R01 verifier table, plus the sanity line).
**Pre-conditions**:
- [x] [M] `bench_generator` is merged: `cargo test -p rdm-bench --test generator --locked` passes on the tip before this leaf starts
- [ ] [N] For Steps 2 to 4: the coordinator has read `__reports__/rdm_read_path_efficiency/leaves/bench_generator_shards/00-design.md` and said "go"
- [ ] [M] `df -h /System/Volumes/Data` shows at least 5 GB free before the 16k aged measurement of Step 4
**Success Gates**:
- ⬜ [static] The design note exists and states: why a batch inside one store call is not an option (`rdm-engine/src/write.rs::plan` writes one amendment per call, so a batch of N nodes would write one amendment for N nodes and change the history shape that every cell measures); the hot loop at 16k × 10× (below); what is reused (the store's create, amend and comment API, `hash_tree`, the G5 recount); that it supersedes the line "no sharded campaigns merged by file copy" of `bench_generator/00-design.md` (§ What is not built), because the per-call revalidation is the defect under study and a monolithic 16k aged master costs about 13.3 h on the Mac; how record names stay disjoint across shards and how the amendment order key stays monotone in the union; the worker count and memory
- ⬜ [run] `cargo test -p rdm-bench --test generator --locked` passes with the new tests `sharded_master_opens_cold_with_no_diagnostics` and `sharded_master_matches_brute_force_recount` (aged 1.6k, 20 shards; the recount is `std::fs` and independent of the store), `spine_is_byte_identical_in_every_shard`, `union_refuses_a_differing_collision`, and `topology_is_independent_of_sharding` (the node topology is a function of N only: an unsharded and a 20-shard generation of the same 500 aged campaign give the same shape, compared as the multiset of depth, parent position and child count, not as ids; coordinator ruling 2026-12-07 on the design note, because a shape that changed at the shard threshold would confound history and size with topology. Every master is regenerated after this leaf; the generator SHA in the key separates the old ones)
- ⬜ [run] G5 seen red against each of these mutants, with commit and failing test in `__reports__/rdm_read_path_efficiency/leaves/bench_generator_shards/01-report.md`: the union overwrites a differing collision silently; the shards use different seeds (a spine that differs); a shard is dropped from the union; a file of a shard is written with `std::fs`; the merged master's cold-open diagnostics are not asserted empty; `master_hash` computed before the union
- ⬜ [run] `cargo test -p rdm-bench --test generator --locked master_is_keyed_renamed_and_read_only` still passes: the key stays `(nodes, history, seed, generator SHA)`, and the merged master appears whole by one rename from a temporary sibling
- ⬜ [run] `cargo run --release -p rdm-bench -- generate --nodes 16000 --history 10` takes at most 10 min of wall time on the Mac (the note predicts 4 min 25 s at 6 workers, efficiency 0.8), and the report holds wall time, CPU time, peak RSS and size on disk, beside the same measures at 5k aged; the CPU at 16k aged is within 1.5× of the note's 1 274 s; the master is deleted afterwards
- ⬜ [run] `uv run crates/rdm-bench/study/hygiene.py bench_generator_shards` passes
- ⬜ [static] Its consumers (`bench_sessions`' `pack` and rehearsal, `pilot`, every run, the redesign's rerun) can use the output as it is: one master per key, read-only, generated once and shipped; nothing regenerates per host
**References**: [R01 Part 2, G5 and "Trust boundaries"](../../../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — the guard; `__reports__/rdm_read_path_efficiency/03-design_harness_budget_v0.md` §2 (to be committed from the scratchpad note `budget/00-design.md`) — shards, union, times; `__reports__/rdm_read_path_efficiency/leaves/bench_generator/00-design.md` — the layout this extends

**Hot loop at 16k × 10× (208 000 files, 16 000 nodes).** As first designed: 20 shards, one per level-1 subtree of the fanout-20 tree (superseded after verification by 40 shards, two per level-1 subtree, with one-call placeholders for the first half's level-2 nodes: 16k × 10× CPU 1 716 s → 1 111 s; see `00-design.md`, "Addendum: finer shards"). Each shard replays an identical spine (root, the 20 level-1 nodes and their history, same seed, so the same ids and bytes) and writes its own subtree of 820 nodes at 12 store calls per node (one create, nine amends, two comments), about 9 800 calls. Measured on the Mac: 800 nodes aged 60.3 s, so about 63 s per shard and 1 274 s CPU in all, against 13.3 h monolithic (quadratic extrapolation from the 1.6k aged measurement of 282.6 s). Wall on 6 workers at efficiency 0.8: 4 min 25 s for this master, 5 min 42 s for all ten. Union: one rename per file, plus a byte comparison of the 19 duplicate spines. `hash_tree` once per master: 6.9 s. Cost per shard is quadratic in the shard size, and P is fixed at 20, so total cost grows as N^2.2 / P^1.2: fine up to 16k, which is the largest cell; the note says what P would have to be above it.

## Step 1: Design note
**Goal**: The shard plan, the union and their cost are decided and approved before code.
**Implementation Logic**:
Write one page with the items of the first gate. Add a table of the ten masters (nodes, history, shards, files, CPU, wall at 6 workers) and the thresholds: 20 shards for aged N at or above 1.6k and fresh N at or above 5k, one store campaign otherwise. State the worker count rule: at most `min(6, cores / 2, shards)`, read from the environment variable `RDM_BENCH_JOBS` when set, because `main.rs` is not this leaf's file. Answer whether 400 shards (level-2 subtrees) would be cheaper than 20. The coordinator answers "go" or "change" before Step 2.
**Deliverables**: `__reports__/rdm_read_path_efficiency/leaves/bench_generator_shards/00-design.md`
**Consistency Checks**: `test -s __reports__/rdm_read_path_efficiency/leaves/bench_generator_shards/00-design.md && grep -q 'write.rs' __reports__/rdm_read_path_efficiency/leaves/bench_generator_shards/00-design.md` (expected: PASS)
**Commit**: `docs(reports): design the sharded generator`

## Step 2: G5 for the merged master, first
**Goal**: The guard exists and fails against today's code.
**Implementation Logic**:
Add the five tests of the second gate to `crates/rdm-bench/tests/generator.rs`. The recount walks the merged master with `std::fs` and expects the counts of the cell's definition (aged: 10 amendments and 2 comments per node), never `Meta`'s. `topology_is_independent_of_sharding` forces 20 shards on a 500 aged campaign through a test-only parameter and compares its shape with the unsharded generation; both paths use the balanced per-level-1-subtree fill of the design note.
**Deliverables**: `crates/rdm-bench/tests/generator.rs`: tests `sharded_master_opens_cold_with_no_diagnostics`, `sharded_master_matches_brute_force_recount`, `spine_is_byte_identical_in_every_shard`, `union_refuses_a_differing_collision`, `topology_is_independent_of_sharding`
**Consistency Checks**: `cargo test -p rdm-bench --test generator --locked sharded_master` (expected: FAIL)
**Commit**: `test(rdm-bench): guard the merged master of a sharded generation`

## Step 3: Shards and the union
**Goal**: `generate_master` writes shards in parallel and merges them whole.
**Implementation Logic**:
Add the shard plan, the spine replay, a bounded worker pool, and the union: every shard's files are renamed into one temporary directory; a name that already exists must be byte-identical (the spine) or the generator fails with the path; then the existing G5 steps run on the union: cold open without diagnostics, recount, `hash_tree`, read-only, settle, publish by one rename. Every record of every shard is written through the store; no file is written by hand. The shard directories are removed at once after the union. `generator.rs` keeps no `crate::` dependency, since `tests/generator.rs` includes it by path.
**Deliverables**: `crates/rdm-bench/src/generator.rs`: fns `shard_plan`, `write_shard`, `replay_spine`, `union_shards`, `workers`; `generate_master` calls them above the thresholds
**Consistency Checks**: `cargo test -p rdm-bench --test generator --locked` (expected: PASS)
**Commit**: `feat(rdm-bench): generate large masters as shards merged by rename`

## Step 4: Mutants, timing, report
**Goal**: G5 is shown to catch the new bugs and the 16k × 10× time is on record.
**Implementation Logic**:
Apply each mutant of the third gate as a temporary patch, record the failing test, revert. Time 5k aged and 16k aged as the fifth gate says, with `df` before and the master deleted after. Write `01-report.md`. Nothing is left in the worktree: shards, masters, target dirs.
**Deliverables**: `__reports__/rdm_read_path_efficiency/leaves/bench_generator_shards/01-report.md`: sections "Mutants G5 (merged master)", "Generation time and CPU", "Reuse", "Findings"
**Consistency Checks**: `cargo test -p rdm-bench --test generator --locked && test ! -e crates/rdm-bench/study/data/masters` (expected: PASS)
**Commit**: `docs(reports): record the sharded generator's mutants and cost`
