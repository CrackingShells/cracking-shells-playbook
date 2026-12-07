# bench_generator_shards: report

Branch `task/rdm-read-path-bench_generator_shards`. The generator source is unchanged from `27ed133` to the fix `9ca88ba`
(the shard id streams); tests are those of `aae7323` onward. **Every master is regenerated after this leaf**: the tree is now a function of
N (coordinator ruling), so every master's hash changes, and the generator SHA in the key already separates old masters from new. Pilot masters
stay pilot data.

## Mutants G5 (merged master)

Each is a temporary patch of `crates/rdm-bench/src/generator.rs`, run with `cargo test --release -p rdm-bench --test generator --locked`, then reverted.

| mutant | applied on | failing tests |
|:--|:--|:--|
| the union overwrites a differing collision silently (the byte comparison is skipped) | `2da44a8` | `union_refuses_a_differing_collision` |
| the shards use different seeds (spine stream xor the shard number) | `2da44a8` | `spine_is_byte_identical_in_every_shard`, `union_refuses_a_differing_collision`, `union_refuses_a_name_that_is_not_a_spine_file_twice`, `union_of_untouched_shards_holds_every_file_once`, `sharded_master_opens_cold_with_no_diagnostics`, `sharded_master_matches_brute_force_recount` |
| a shard is dropped from the union | `2da44a8` | `sharded_master_matches_brute_force_recount`, `sharded_master_opens_cold_with_no_diagnostics` |
| a file of a shard is written with `std::fs` (a node rewritten as plain pretty JSON) | `3498a38`: **green, a gap**; `aae7323`: red | `every_record_of_a_sharded_master_is_in_the_stores_own_encoding` (added for this) |
| the merged master's cold-open diagnostics are not asserted empty | `2da44a8`: **green, a gap** (the first plant, a corrupt JSON, is an error and not a diagnostic); `3498a38`: red | `a_cold_open_with_a_diagnostic_is_an_error` (replants a dangling parent) |
| `master_hash` computed before the union (stand-in: the hash is not the union's) | `3498a38` | `sharded_master_matches_brute_force_recount` (the recount now compares the reported hash with the files) |
| (extra) the shards' op ids carry no shard infix | `3498a38` | `sharded_master_opens_cold_with_no_diagnostics` (it asserts the 20 shards left their op ids) |
| (coordinator) the unsharded path keeps the breadth-first fill | `3498a38` | `topology_is_independent_of_sharding` |
| (found by a test, no patch needed) the shard streams were shifted copies of one sequence | `aae7323` | `generator::tests::a_fresh_campaign_written_as_shards_has_the_cell_counts` failed on a node id minted by two shards; fixed in `9ca88ba` with `SplitMix::apart` |
| (verifier gap) the shards' bytes depend on the worker count (the shard spec's seed is xored with `jobs - 1`) | `6b2b603` | `the_master_hash_is_the_same_for_every_worker_count` |
| (verifier gap) the worker rule: `min(6)` becomes `min(7)` | `6b2b603` | `the_worker_count_is_the_rule_of_the_cores_and_the_environment` |
| (verifier gap) `RDM_BENCH_JOBS` is parsed without `trim` | `6b2b603` | `the_worker_count_is_the_rule_of_the_cores_and_the_environment` |
| (verifier gap) `FRESH_SHARDED_FROM` is 5 001 | `6b2b603` | `the_sharding_threshold_is_1600_aged_and_5000_fresh` |
| (verifier gap) the comparison `>=` against the threshold becomes `>` | `6b2b603` | `the_sharding_threshold_is_1600_aged_and_5000_fresh` |
| (verifier gap) a failing shard's error is dropped (`built?` becomes `let _ = built`) | `6b2b603` | `a_failing_shard_fails_the_generation_and_removes_its_shard_directory` |
| (verifier gap) the `.shards` sibling is left behind on failure (`built?` before the removal) | `6b2b603` | `a_failing_shard_fails_the_generation_and_removes_its_shard_directory` |
| (verifier gap) `leftovers` skips a `.tmp-<name>-<pid>.shards` sibling | `6b2b603` | `a_killed_sharded_run_leaves_a_sibling_that_the_next_generation_removes` |
| (verifier gap) the layout gives the extra nodes to the last subtrees instead of the first | `6b2b603` | `the_layout_of_500_and_of_a_few_nodes`, `the_layout_of_16k_nodes_is_the_balanced_fill_to_depth_4` |
| (verifier gap) the layout's level-4 parent is off by one | `6b2b603` | `the_layout_of_16k_nodes_is_the_balanced_fill_to_depth_4` only: the 500-node case (depth 3) stays green, which is why the 16k case was added |
| (verifier gap) the layout is a breadth-first-like fill (one more node per subtree, no remainder) | `6b2b603` | both layout tests |

The two gaps were closed by new tests (`every_record_...`, a corrected `a_cold_open_...`) and the mutants then seen red. `topology_is_independent_of_sharding`
replaces `unsharded_master_hash_is_unchanged` by the coordinator's ruling.

## Generation time and CPU

`cargo run --release`-built binary, `rdm-bench generate --nodes N --history 10`, `/usr/bin/time -l`, Mac (12 cores, 36 GB), 6 workers (`min(6, cores/2, shards)`).
**The host was busy by others throughout: load average 10 to 19 on 12 cores** at each start (recorded as a covariate, no gate).

| master | wall | CPU (user + sys) | peak RSS | size on disk (`du`) | note |
|:--|--:|--:|--:|--:|:--|
| 1.6k aged | 21.2 s | 71.3 s (23.8 + 47.5) | not taken | not taken | the budget row says 56 s CPU |
| 5k aged | 78.8 s | 291.7 s (172.1 + 119.6) | 464 MB | 260 MB | budget row 212 s CPU, ratio 1.38 |
| 16k aged, first run | 507.0 s | 1 949.6 s (1 601.1 + 348.6) | 1.49 GB | 812 MB | ratio to the note's 1 274 s: 1.53 |
| 16k aged, 5 workers (`RDM_BENCH_JOBS=5`) | 551.3 s | 1 966.6 s | 1.44 GB | | no gain: the host was loaded |
| **16k aged, final source `9ca88ba`** | **516.0 s (8 min 36 s)** | **2 026.3 s (1 676.5 + 349.7)** | **1.49 GB** | **812 MB** (99.7 MB of JSON, 208 000 files) | ratio 1.59; master hash `75ce240a4bdd739d` |

The 16k master was deleted after each run; `df` before and after showed 182 GiB free, unchanged to the digit shown. **Against the gates:** wall is under 10 min (8 min 36 s).
The CPU gate (within 1.5× of 1 274 s = 1 911 s) is **not met**: 1.53× and 1.59×, with 349 s of system time (about 17%) on a host at load 10 to 19. The note's predicted
wall (4 min 25 s to 5 min 15 s) was missed by 1.6 to 1.9×. A rerun on a quiet host is the way to tell the load from the code; no gate is applied by ruling.
Peak RSS is 1.49 GB, not the "tens of MB per worker" of the design note: about 250 MB per worker at 820 nodes (the store's state of one shard).

## Reuse

The store's create, replace and comment API through `CachedCampaign` (`Pass::write_one` is the old per-node loop), `GenFs`, `SplitMix`, `counter_clock` (now with an
offset), `hash_tree`, `check_counts`, `open_cold`, `make_read_only`, and the publication of `generate_master_within` (lock, temporary sibling, sidecar, settle, one rename),
unchanged. New: `layout`, `Pass`, `open_store`, `write_shard`, `union_shards`, `write_pool`, `workers`, `SplitMix::apart`. In `tests/generator.rs`: `recount_matches_the_cell` and
`opens_cold_with_no_diagnostics` run on the 1.6k aged master, which the binary shards.

## Findings

1. **Spec defect (budget note §2, "one shard per level-1 subtree, 820 nodes each").** The breadth-first fill puts 7 999 of the 15 979 nodes of a 16k master in one subtree
   (about 86 min by the model). Replaced by a balanced fill per level-1 subtree, now used for every N by the coordinator's ruling.
2. CPU 1.53 to 1.59× the note and wall 1.6 to 1.9× the prediction, on a host at load 10 to 19 (above). The Mac row of the budget (fixtures ready in 7 min 39 s, of which generation 5 min 42 s)
   would be about 3 min longer on this evidence.
3. Peak RSS 1.49 GB (above); the note's estimate was wrong.
4. `SplitMix::new(seed, stream)` streams are shifted copies of each other; any other code drawing neighbouring streams of one seed would collide (the seams and cells were not checked).
5. `--dest` writes shards to the sibling `<dest>.shards` and removes it; a killed run leaves it, and `generate --dest` then refuses a non-empty `.shards` (the masters path cleans it with the other `.tmp-` leftovers).
6. The test binary takes 2.8 to 6.5 min in a debug build on this loaded host (29 tests pass; the 1.6k aged generations and the topology test dominate); `cargo test --release` takes about 1.5 min.
