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

## Addendum: finer shards (2026-12-08, after the verifier's finding)

**Why.** The cost of a store call grows with the size of the campaign it runs in (per shard about n^1.8 on the Mac: 100 nodes 1.9 s, 400 nodes 16.5 s, 800 nodes 58 s,
unsharded aged, user + sys), so 20 shards of 820 nodes cost more than 40 of about 420. The first note priced 400 shards (one per level-2 subtree) at 7.1 times the cost
because each would replay a spine of 421 nodes with their history; a shard needs far less of its ancestors than that, as follows.

**The plan (a function of N, through `layout(N)`).** Each level-1 subtree is cut in two **parts** at a level-2 boundary: the level-2 nodes (local nodes 1 to 20) are taken in order
and part 0 gets the first `k` of them with all their descendants, part 1 the rest, `k` being the cut that makes the two parts closest in size (`|2 * size(part 0) - L|`
least, the first on a tie, `k = 0` when the subtree is empty). A level-2 subtree is never split, so a node and its descendants are always written by one shard. Shard
`2 s + p` writes part `p` of level-1 subtree `s`: 40 shards, same thresholds (aged N >= 1.6k, fresh N >= 5k). At 16k the fanout fill puts every level-4 node below level-2
node 1 (local nodes 21 to 39 are its children), so a level-1 subtree is one level-2 subtree of 400 nodes (1 + 20 + 379) and 19 of 21 (1 + 20): the cut is `k = 1` and the
two parts are 400 and 399 nodes (399 and 399 in the last subtree). At 1.6k and 5k the parts are unequal (21 and 58; 21 and 228) and the shards are no larger than before.

**What the spine holds.** Every shard replays, as before, the root and the 20 level-1 nodes with their full history (21 nodes, 252 calls, same streams: byte-identical in every
shard, checked by the union). Part 1 additionally needs the order keys of the level-2 nodes it does not own: `create` places a node after the last sibling the store holds
(`write.rs::place`, `between(last key, none)`), so the keys of level-2 nodes `k + 1 .. 20` depend on the `k` before them. Part 1 therefore writes those `k` nodes as
**placeholders**: one `create` each (a node and its first amendment, no history, no comment), after the spine and before its own nodes, and **deletes their files at the end of
the shard**, before the union. The placeholders are written through the store like every other record, never reach the master, and are never counted (the recount is the cell's).
At 16k `k` is 1: one extra call. In general `k <= 20`.

**Why the history shape every cell measures is unchanged.** Each node of the master is written by exactly one shard through the same `create`, nine `replace` and two `comment`
calls, in its creation order; the tree, the counts (10 amendments and 2 comments per node) and the order keys are those of one store campaign for the same layout (a test compares
the order keys of a sharded and an unsharded master). The spine is unchanged. Only the ids, the amendment ULIDs and the op ids of the own records differ, as they did with 20 shards.
The amendment order in the union stays monotone: shard `j` takes the clock span `j + 1`, now 40 spans of 2^17 s (60 days, far inside 48 bits of ms).

**Predicted cost at 16k aged.** Per shard n = 21 + 1 + 400 = 422 nodes: 16.5 s x (422 / 400)^1.81 = 18.2 s by the unsharded model, against 58 s for the 820 of today. The measured
16k CPU on this tip was 1 716 s (load about 5), 1.48 times the model's 20 x 58 = 1 160 s (contention of six workers, and the system time). With the same factor: 40 x 18.2 x 1.48
= **about 1 080 s CPU (0.63 of today's), wall about 240 s**. If the spine and placeholders were free, the saving is 1 - 18.2 x 40 / 1 160 = 37%.

**Spec text.** The spec says 20 shards: it becomes 40 (the "one shard per level-1 subtree" clause becomes "two per level-1 subtree, split at a level-2 boundary"); the coordinator updates it.
