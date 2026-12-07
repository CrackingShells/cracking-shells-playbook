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
| (finer shards) the placeholders are not written (part 1 starts at the first level-2 key) | `e182ac0` | `topology_is_independent_of_sharding` (the order keys of the sharded and the unsharded master differ) |
| (finer shards) the placeholders' files are left in the shard (merged into the master) | `e182ac0` | `sharded_master_matches_brute_force_recount` |
| (finer shards) the cut is always 0 (part 0 empty, part 1 everything) | `e182ac0` | `the_parts_of_16k_nodes_are_two_balanced_shards_per_subtree`, `the_parts_of_500_nodes_cut_where_the_halves_are_closest` |

The two gaps were closed by new tests (`every_record_...`, a corrected `a_cold_open_...`) and the mutants then seen red. `topology_is_independent_of_sharding`
replaces `unsharded_master_hash_is_unchanged` by the coordinator's ruling.

## Generation time and CPU (20 shards, the first measurement; superseded by "Finer shards" below)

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

## Finer shards: 40 shards instead of 20 (measured 2026-12-08)

The plan is the addendum of `00-design.md`: two shards per level-1 subtree, cut at a level-2 boundary, the second writing the level-2 nodes of the first as placeholders (a `create` each,
files deleted before the union). **The spec's "20 shards" becomes 40.** Same binary build, `/usr/bin/time -l`, 6 workers unless said, Mac M3 Pro 12 cores. Load average (1 min) at start and end;
other sessions were running, so load is a covariate and not a gate. Old = the 20-shard source (tip `83e60ff`, the coordinator's and the earlier implementer's rows).

| master | source | workers | wall | CPU (user + sys) | peak RSS | load before / after | master hash |
|:--|:--|--:|--:|--:|--:|:--|:--|
| 1.6k aged | old | 1 | 44.6 s | 42.3 s (16.4 + 25.9) | 106 MB | 4.5 / 4.5 | `ea45ac6101eef75c` |
| 1.6k aged | old | 6 | 19.3 s | 68.5 s (22.6 + 45.9) | 115 MB | 1.5 / 4.6 | `ea45ac6101eef75c` |
| 1.6k aged | old | 6 | 19.1 s | 68.0 s (22.6 + 45.4) | 113 MB | 10.3 / 11.3 | same |
| 1.6k aged | 40 shards (`e182ac0`) | 1 | 46.6 s | 44.0 s (12.9 + 31.1) | 106 MB | 16.8 / 10.3 | `f00ab432598d6095` |
| 1.6k aged | 40 shards | 6 | 20.5 s | 77.3 s (17.9 + 59.4) | 104 MB | 18.8 / 17.3 | `f00ab432598d6095` |
| 1.6k aged | final (`e182ac0` + mirror) | 1 | 45.0 s | 42.7 s (11.7 + 31.0) | 105 MB | 10.0 / 8.6 | `f00ab432598d6095` |
| 1.6k aged | final | 6 | 20.2 s | 76.7 s (16.3 + 60.4) | 113 MB | 5.4 / 10.0 | `f00ab432598d6095` |
| 5k aged | old (earlier implementer) | 6 | 78.8 s | 291.7 s (172.1 + 119.6) | 464 MB | 10 to 19 | |
| 5k aged | 40 shards | 6 | 61.9 s | 236.3 s (100.8 + 135.5) | 366 MB | 4.4 / 10.1 | `7b7e167acf76a39f` |
| 5k aged | final | 6 | 58.6 s | 224.1 s (92.4 + 131.7) | 361 MB | 8.1 / 19.4 | `7b7e167acf76a39f` |
| 16k aged | old (coordinator) | 6 | 386.6 s | 1 716 s (1 421 + 295) | 1.40 GB | about 5 | |
| 16k aged | old (earlier implementer) | 6 | 516.0 s | 2 026 s (1 676 + 350) | 1.49 GB | 10 to 19 | `75ce240a4bdd739d` (before the balanced-order change) |
| 16k aged | 40 shards (`e182ac0`) | 6 | 319.7 s | 1 201 s (849.2 + 352.1) | 1.14 GB | 9.4 / 6.2 | `bb0d5d525f93a003` |
| **16k aged, final** | 40 shards + mirror | 6 | **271.9 s (4 min 32 s)** | **1 111 s (772.4 + 338.8)** | 1.49 GB | 17.5 / 9.3 | `bb0d5d525f93a003`, 208 000 files, 813 MB on disk |

The master hash is the same for 1 and 6 workers at 1.6k, and the same before and after the mirror change at 1.6k, 5k and 16k (the byte-identity is shown by the hash). The 1.6k hash differs from the old plan's
(`ea45...`) because the shards differ (ids and amendment ULIDs of the own records), as the key says. **16k aged CPU: 1 716 s to 1 201 s (0.70) with the 40 shards alone, to 1 111 s (0.65) with the mirror;
the CPU gate (within 1.5 x of 1 274 s = 1 911 s) is met at 0.87 x.** The load of the new runs (9 to 17) was at or above the old reference's (5), so the gain is not load. Predicted in the addendum: 1 080 s; measured 1 201 s. 
Wall at 16k is 4 min 32 s to 5 min 20 s against 6 min 27 s. At 1.6k aged the change is neutral (the parts are 21 and 58 nodes, so the shards were already small; extra spine replays and placeholders cost about the same as they save), 5k gains 19% CPU.
All measured masters were deleted; `df` showed 182 GiB free before each 16k run.

### Where the system time goes (1.6k aged, 1 worker: 60 to 70% of the CPU)

`sample` of the writer for 12 s (1 ms ticks, one writer thread): `linkat` 1 821, `open` 1 605, `rename` 1 250, `unlink` 810, `write` 488, `close` 331, `stat` 135, `mkdir` 63 ticks, against about
2 000 ticks of user code. A temporary counter in `GenFs` (not kept) on 100 aged nodes (1 200 store calls) gives per call: `create_dir_all` 5.3, `write_new` 2.7, `rename` 1.6, `hard_link` 1.1, `remove_file` 1.9,
`read` 2.8, `list_dir` 5.0 and `stat` 653 (all served from the mirror, no syscall). A Python micro-benchmark of the raw operations in the scratch directory gives `create` 94 to 138 us, `link` 280 to 300 us,
`rename` 340 to 370 us, `unlink` 50 to 70 us. So the system time is the engine's write protocol (temporary file, hard link, rename, unlink, intent file: about 6 metadata operations per call, 0.3 ms each on APFS) and
is not reachable from `generator.rs`: `GenFs` forwards every write byte for byte by design. What `GenFs` itself cost was in the user time: `list_dir` cloning the names (about 0.25% of the ticks, left as is) and
`stat`, `list_dir` and `entry` parsing the path into components to find its record directory (about 2.4% of the ticks): **fixed** by reading the directory from the text of the path (`594d39b`): **630.6e9 to 594.5e9 instructions retired (-5.6%) and 13.6 s to 12.0 s of user time at 1.6k on one worker**, same hash. Instructions retired repeat to 0.2%
between runs (630.6e9 and 629.5e9), so this is not noise. A memo of `create_dir_all` (5 calls per store call, `mkdir` 63 ticks, about 0.5%) was not tried: too small to measure by either clock.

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
7. **Spec text:** the spec says 20 shards, "one per level-1 subtree" and 820 nodes per shard; it is now 40 shards (two per level-1 subtree, cut at a level-2 boundary, about 420 nodes each at 16k) and the spine plus the placeholders.
   The thresholds, the key and the byte-identity of the spine are unchanged. A shard of 16k holds 21 spine nodes, at most 20 placeholders (1 at 16k) and 399 or 400 own nodes.
8. **Not done, and the reason:** a third cut (shards of about 270 nodes) needs the level-2 node 1 (400 nodes at 16k, a quarter of the work of the subtree) cut at level 3, whose parents are level-2 nodes: the shards would
   replay level-2 parents with their full history to keep the ids. The model gives about 20% more CPU saving at 16k for that; not built.
9. **Findings outside the owned files (rdm-engine, rdm-schema):** about 3% of the writer's ticks are `cache::listed` re-validating every listed name with `CommentId::is_valid` per call, which runs `check_ulid` with
   `ULID_ALPHABET.contains(c)` per character (a `memchr` per character): a byte table would do; and the write protocol costs about 6 APFS metadata operations per call, 60 to 70% of the CPU at the sizes of the shards.
