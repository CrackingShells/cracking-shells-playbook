# bench_generator_shards: design note (before code)

Branch `task/rdm-read-path-bench_generator_shards` from `feat/rdm-read-path` 0d2b524. Numbers: budget note `03-design_harness_budget_v0.md` §2 and
`bench_generator/00-design.md`; the cost model below is the budget's, rescaled to its measured point (800 nodes aged = 60.3 s, Mac), and is
checked in Step 4. It reproduces 63.1 s for 820 nodes.

## Why not one batch inside one store call

`rdm-engine/src/write.rs::plan` builds `amendment: Option<Amendment>`, one per call, minted from the call's header note. A batch of N nodes in
one call writes one amendment for N nodes. A master would then hold about N/B amendments instead of 10 per node: `_amendments/` (the largest
record directory, D = 10N) shrinks tenfold, the per-node history the read cells walk is gone, and G5's recount (10 amendments and 2 comments per
node) is false. The history shape is exactly what every cell measures, so a faster master of another shape is the wrong master. The store call
also cannot be changed here (not this leaf's file, and the revalidation per call is the defect under study). Sharding keeps one store call per
record and cuts the size N the per-call cost depends on. This **supersedes** the line "no sharded campaigns merged by file copy" of
`bench_generator/00-design.md` (§ What is not built): a monolithic 16k aged master costs about 13.3 h on the Mac (quadratic extrapolation from
1.6k aged, 282.6 s), and the file copy is only the union, every record being still written by the store.

## What is reused (colgrep hits, scoped to this worktree)

`generator.rs`: `write_campaign` (the create, replace and comment calls, `amend`, `mint_id`, `producer_header`), `dir_node` and `leaf_node`,
`GenFs`, `counter_clock`, `SplitMix`, `hash_tree`, `check_counts`/`expected_counts` (the G5 recount), `open_cold`, `make_read_only`, and the
`generate_master_within` publication (lock, `.tmp-<name>-<pid>` sibling, sidecar, settle, one rename). New code: `shard_plan`, `write_shard`,
`replay_spine`, `union_shards`, `workers`. `generator.rs` keeps no `crate::` dependency.

## Finding that changes the plan: the shapes must be balanced

The plain BFS fill (`parent = (i-1)/20`) puts level-2 and deeper nodes under the first level-1 nodes. Computed for N = 16 000: level 4 holds 7 579
nodes, all under level-1 node 1, so one "level-1 subtree" shard holds **7 999 nodes** and the other nineteen 420. With the model that shard
costs **5 153 s (86 min)**, 4 times the whole budget, and the wall is that one shard. (At 5k the largest shard is 420 nodes against a mean of
249: 1.7× over.) The budget's "820 per shard" holds only for equal subtrees. So above the threshold the fill is per shard: each shard owns
`own = (N-21)/20` nodes (the first `(N-21) mod 20` shards one more), numbered locally by the same rule (local index m has parent local
`(m-1)/20`, local 0 being the shard's level-1 node, directory iff `m*20+1 < own+1`). Same depth (0 to 4 at 16k), same file counts, and
same per-directory fan-out; the topology differs from the monolithic master by the placement of the last level only. The key stays
`(nodes, history, seed, generator SHA)`; the generator SHA changes with the source, so no existing master is re-keyed. Below the thresholds
`write_campaign` is untouched, hence `unsharded_master_hash_is_unchanged`.

## Topology is a function of N (coordinator ruling, 2026-12-07)

The balanced fill above is not a property of sharding: `write_campaign` (one store campaign) uses it for every N too, through the same `layout(N)`
(level-1 nodes 1..20, each level-1 subtree owning its share of the other nodes, numbered locally by the fanout-20 rule; below 21 nodes only the root and
part of level 1 exist). So the shape of a master depends on its node count only, never on whether it was written as shards: the 1.6k aged (sharded)
and 1.6k fresh (one campaign) masters have the same tree, and the shape does not change at the sharding threshold inside SQ1's five sizes, which would
have confounded the history comparison and the slope. The gate `unsharded_master_hash_is_unchanged` is replaced by `topology_is_independent_of_sharding`
(500 aged, one campaign against 20 forced shards, shapes compared as the multiset of (depth, depth-first position of the parent, child count)). Every
master's hash changes with this leaf (the generator SHA is in the key, so no old master is reused; pilot masters stay pilot data), and every master is
regenerated after it.

## Shard plan

| | rule |
|:--|:--|
| threshold | 20 shards for aged N >= 1.6k and fresh N >= 5k (budget §2); one store campaign otherwise. Both exceed 421, so the spine nodes are directories |
| spine | node 0 (root) and nodes 1..20 (level 1), with their full history, written by every shard in the same order from the same seed: same ids, same clock, same bytes |
| own subtree | shard s (0..19) owns the `own` nodes above, under level-1 node s of the spine, 12 store calls each aged (1 create, 9 replaces, 2 comments), 1 fresh |
| record names | **node ids**: after the spine the shard opens the store a second time on its directory (a cold open of 21 nodes) with `SplitMix::new(seed, 1000+s)` for the ULIDs and for node ids (its `taken` set holds the spine ids). **Amendment and comment ids** are ULIDs: the 80 random bits come from that same stream, and the 48-bit time from the clock below. **Op ids** get an `s<k>` infix after the spine so the union holds no duplicate op id |
| order key | a ULID sorts by time. The shard's counter clock restarts at `spine_end + s * 2^17` seconds (the engine reads the clock at most about 13 times per call, 10 000 calls per shard, so 2^17 > any shard's span; asserted by the union). The union holds shard 0's amendments, then shard 1's, and so on, each in call order, all after the spine: the amendment order of the master is monotone and causal (a node's amendments follow its create). 20 × 2^17 s is 30 days, far inside 48 bits of ms |

Opening the store twice avoids changing the engine: `Options.rng` and `Options.clock` are fixed at open.

## Union

1. Each shard removes its `.rdm/` (scratch) and returns its **spine name set**, the file names of the three record dirs listed just after the spine.
2. Single thread, per record dir: the union holds the names seen in memory (`HashSet`, 208 000 names at 16k aged, about 10 MB). For a shard's name:
   in the spine set of the shard and already in the union: compare the bytes with the first shard's copy, fail with the path if they differ, delete
   the duplicate; absent: `rename` into the temporary master; present and not a spine pair: fail with the path. The check is before the rename
   because `std::fs::rename` silently replaces, on POSIX and on Windows.
3. Assert the time ranges of the own ULIDs of consecutive shards do not overlap (names are in memory: O(F)).
4. Remove the shard directories at once; then the existing steps on the union: cold open with **zero diagnostics**, `hash_tree`, the recount
   (cell definition), `make_read_only`, sidecar, settle, one rename from the temporary sibling. `master_hash` is taken on the union, after it.

**Cost of the byte-identical check at 16k aged:** the spine is 21 nodes x 13 files = 273 files; 19 duplicate copies = 5 187 byte comparisons, each two
reads of about 480 B (99.7 MB over 208 000 files): 10 374 small reads at 20 to 30 us = **0.2 to 0.3 s**, plus 5 187 deletes. The disjointness
check is 208 000 hash inserts (about 20 ms). The renames, 202 813 of them at 10 to 20 us on APFS, are **2 to 4 s**; the check is under 10% of the union.
Disk peak is one copy of the master (renames, not copies): about 0.9 GB at 4 KB blocks, plus the 5 187 duplicates (21 MB).

## Hot loop at 16k x 10x (208 000 files, 16 000 nodes)

Per shard: 21 + 799 = 820 nodes, about 9 800 store calls, **63 s** (model 63.1 s; budget 63 s). Twenty shards: **1 262 s CPU** (budget 1 274 s).
Workers: `workers = min(6, cores / 2, shards)`, `RDM_BENCH_JOBS` overrides when set (`main.rs` is not this leaf's file); the Mac has 12 cores, so 6.
Twenty equal shards on 6 workers are 4 rounds (3 x 6 + 2): ideal wall **4 x 63 = 252 s (4 min 12 s)**; with each shard 1.25x slower under 6-way
contention (efficiency 0.8) **315 s (5 min 15 s)**; the budget's 4 min 25 s divides the CPU by 4.8 and is the optimistic reading. Add union (2 to 4 s),
`hash_tree` 6.9 s, cold open, read-only and settle (budget: 23 s for the lot): **about 4 min 40 s to 5 min 40 s, under the 10 min goal**. Five
workers would give the same 4 rounds with less contention; the rule stays as the leaf says, and Step 4 times both if the first run is over 5 min.
Memory: each worker holds one store of about 10 700 files (the cache and the `GenFs` mirror of its own directory), estimated at tens of MB;
six workers plus the union's name set stay well under 1 GB, **to be measured** as peak RSS in Step 4 (the 16k gate asks for it).

Superlinear parts: a shard costs `a n + b n^2` with n = 820 fixed, so the total is linear in N at fixed shard size; P is fixed at 20, so beyond
16k (the largest cell) it grows as N^2/P. At 32k aged, shards of 1 600 own nodes cost about 220 to 280 s each: 20 x that is 75 to 95 min CPU. Holding
820 per shard there needs P = N/800, i.e. a deeper spine (see below). Not reached by any cell; reported, not shipped.

## The ten masters (aged = history 10, 13 files per node; fresh = 2)

| nodes | history | shards | files | CPU s (budget table) | wall s at 6 workers, eff. 0.8 |
|--:|--:|--:|--:|--:|--:|
| 160 | 1 | 1 | 320 | 0 | 0 |
| 160 | 10 | 1 | 2 080 | 4 | 4 |
| 500 | 1 | 1 | 1 000 | 1 | 1 |
| 500 | 10 | 1 | 6 500 | 29 | 29 |
| 1 600 | 1 | 1 | 3 200 | 8 | 8 |
| 1 600 | 10 | 20 | 20 800 | 56 | 12 |
| 5 000 | 1 | 20 | 10 000 | 8 | 2 |
| 5 000 | 10 | 20 | 65 000 | 212 | 44 |
| 16 000 | 1 | 20 | 32 000 | 50 | 10 |
| 16 000 | 10 | 20 | 208 000 | 1 274 | 265 (252 to 315, above) |

Serial sum of walls 374 s (6 min 14 s); the budget's 5 min 42 s has the five unsharded masters (42 s in all) beside the sharded ones. All are
generated once on the Mac and shipped; nothing regenerates elsewhere.

## Would 400 shards (level-2 subtrees) be cheaper than 20?

No. A level-2 shard must replay a spine of 1 + 20 + 400 = 421 nodes with their history (the ancestors of its subtree) plus its own 39 nodes
(16k): 460 nodes, 22 s by the model, times 400 = **8 960 s CPU, 7.1 times the 1 262 s of 20 shards**, and 9 000 s of it is replay. Its
only gain would be balance and a lower wall for P > 20 hosts, not at 12 cores. Level-2 shards (or P > 20) are the answer only for N well above 16k.

## Tests and guard (Step 2 sketch)

The two `sharded_master_*` tests share one aged 1.6k, 20-shard master (20 800 files, one generation per test binary, `OnceLock`); the recount is
`std::fs` and the cell's counts, never `Meta`'s. `spine_is_byte_identical_in_every_shard` and `union_refuses_a_differing_collision` use shard
directories kept by a test hook (`write_shard` is a function, the union takes directories). The six G5 mutants of the leaf are applied in Step 4.

## Deliberately not built

Comment batching B = 20 (budget §2, "not counted"); a copy-the-spine shortcut (the spine is replayed through the store, to keep every record
store-written); any `main.rs` flag (the environment variable carries the worker count); a two-level spine or P > 20; parallel union (3 s
single-threaded); per-host regeneration.
