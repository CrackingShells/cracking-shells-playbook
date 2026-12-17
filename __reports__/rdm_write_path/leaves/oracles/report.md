# Oracles leaf report

What it means for the next step: every phase A leaf now has the three guards it is judged by. The
maintained-equals-derived guard (O1) and the refusal-changes-nothing guard (O2) pass on today's code and
were seen red against injected bugs. The keystone guard (`op_cost`) is red on today's code in the way the
design predicts: all ten ops cost the whole campaign, in all three dimensions. Each op sits in the strict
table `EXPECTED_OPS` as `Red`; a leaf that makes an op incremental must flip its row to `Green`, and a row
that is `Red` while the op does not grow fails the test. One more guard is red on purpose: undoing a write
on a duplicated id (flips when `campaign_index` decides duplicates).

## Keystone: what each op costs today (160 nodes against 16 000)

Every op runs at two sites, one with the touched neighbourhood in front of the padding and one behind
it (so an early-exit scan cannot hide), and is judged on seven counts: fs calls, fs bytes, fs entries
listed, visits (`campaign` / `state`, each site counting the rows it walks through `visit_n`),
allocations, allocated bytes and peak live bytes. Slacks: 64 allocations, 16 KiB. All 14 rows are `Red`,
at both sites. The figures below are the front site; the back site differs by a few units.

| Op | Row | Fs 160 -> 16k | Visits 160 -> 16k | Allocations / bytes / peak 160 -> 16k | Whole-campaign in |
|:--|:--|:--|:--|:--|:--|
| replace | Red | stat 163 -> 16 003, entries 162 -> 16 002 | 1005/485 -> 96 045/48 005 | 11.8k -> 1.06M / 1.2 -> 67.6 MB / 0.48 -> 50.6 MB | all seven |
| create | Red | stat 164 -> 16 004 | 1012/647 -> 96 052/64 007 | 11.4k -> 1.06M / 1.1 -> 72.1 MB | all seven |
| rename | Red | stat 166 -> 16 006 | 1018/505 -> 96 058/48 025 | 11.4k -> 1.06M | all seven |
| move | Red | stat 167 -> 16 007 | 1018/509 -> 96 058/48 029 | 11.5k -> 1.06M | all seven |
| comment | Red | stat 164 -> 16 004 | 164/506 -> 16 004/48 026 | 7.2k -> 0.74M | all seven |
| delete a leaf | Red | stat 165 -> 16 005 | 1019/663 -> 96 059/64 023 | 11.2k -> 1.06M | all seven |
| batch of 10 | Red | stat 178 -> 16 018 | 4458/1323 -> 416 298/128 043 | 24.8k -> 1.84M | all seven |
| refused create (asserts `ParentMissing`) | Red | stat 172 -> 16 012 | 0/562 -> 0/48 082 | 6.8k -> 0.68M | all seven |
| dry run | Red | stat 172 -> 16 012 | 1071/578 -> 96 111/48 098 | 9.7k -> 0.92M | all seven |
| read after an outside change | Red | equal (1 stat, 1 read) | 1233/562 -> 112 113/48 082 | 29.0k -> 2.92M / 2.6 MB -> 8.36 GB | visits, allocations, bytes, peak |
| create in a wide directory | Red | stat 176 -> 16 016 | 1072/930 -> 96 112/95 970 | 12.3k -> 1.09M | all seven |
| move into a wide directory | Red | stat 177 -> 16 017 | 1078/789 -> 96 118/79 989 | 12.5k -> 1.09M | all seven |
| create at the bottom of a deep chain | Red | stat 176 -> 16 016 | 1085/735 -> 96 125/64 095 | 12.2k -> 1.06M | all seven |
| move a directory to the bottom of a deep chain | Red | stat 179 -> 16 019 | 1092/591 -> 96 132/48 111 | 12.0k -> 1.06M | all seven |

Reading: the per-write `stat` of every node file is the whole fs growth, one per node, and the listing
returns every entry; the visits are about six `campaign` and three `state` per node per op (the clone,
`derive()`, the plan, the cache table moves); allocations are about 65 per node and allocated bytes about
4 KB per node. The read after an outside change costs two rebuilds of the campaign and, at 16 000 nodes,
allocates 8.4 GB for one changed file, which is the largest line of the table. The deep chain is a
constant 40 directories at both sizes, so a cost that grows with depth is not seen (the depth is not
the quantity that scales here); the wide directory holds the padding.

## Mutants

Each mutant is one edit, run against the named test binary, and reverted.

| Mutant | Commit it was run at | Failing test | Seen |
|:--|:--|:--|:--|
| orphan resolution dropped from the reference's input (pure model) | guard that maintained state equals derived state | `maintained_equals_derived` | red |
| the same, in the store comparison | same | `maintained_equals_derived` | red |
| `Campaign::insert` keeps the duplicate count | same | `maintained_equals_derived`, and the duplicate-undo guard (no longer panics) | red |
| `remove_subtree` keeps the duplicate count | same | `maintained_equals_derived` | red |
| `write_through` skips the revision insert | same | `maintained_equals_derived`, `a_refusal_changes_nothing` | red |
| `write_through` skips the revision removal on delete | same | `maintained_equals_derived`, `a_refusal_changes_nothing` | red |
| a cycle reported under `Rule::NameCollision` | same | `maintained_equals_derived` | red |
| a failed batch op skipped and the rest written | same | `a_refusal_changes_nothing` | red |
| a dry run that writes | same | `a_refusal_changes_nothing` | red |
| a refused op leaks the working campaign into the state | same | `a_refusal_changes_nothing` | red |
| the reverse index not updated for a put | base of this leaf (`store.rs`) | `reverse_index_equals_brute_force_scan` (moved onto the shared generator) | red |
| row `replace` claimed `Green` | guard that an op's cost does not grow | `op_cost_does_not_grow_with_the_campaign` | red |
| both campaigns the same size (every `Red` op meets the guard) | same | `op_cost_does_not_grow_with_the_campaign`, ten "expected Red, does not grow" lines | red |
| growth ignores visits | same | `growth_is_judged_on_each_count_and_the_allocation_slack_is_exact` | red |
| growth ignores fs calls | same | same | red |
| allocation slack 64 -> 4096 | same | same | red |
| `nodes()` does not count | same | `the_counters_see_what_the_accessors_and_loops_walk` | red |
| `diagnostics()` does not count | same | same | red |
| `subtree()` does not count | same | same | red |
| the cache's table loop does not count | same | same | red |
| the node check's walk over the listing does not count | same | same | red |
| the store's file-warning loop does not count | same | same | red |
| the amendments loop does not count | same | same | red |
| the allocator counts nothing | same | `the_allocator_counts_the_allocations_of_this_thread_only` | red |
| a neighbourhood placed below the padding at both sites (an early-exit scan sees both at the front) | verifier follow-up | `the_two_neighbourhoods_sit_on_either_side_of_the_padding_at_both_sizes`, `a_scan_that_stops_at_its_hit_is_seen_from_the_back_and_not_from_the_front` | red |
| growth ignores fs bytes | same | `growth_is_judged_on_each_count_and_the_slacks_are_exact` | red |
| growth ignores fs entries | same | same | red |
| growth ignores allocated bytes (a streamed whole-file rewrite that allocates one buffer at a time) | same | same | red |
| growth ignores peak bytes | same | same | red |
| the allocator does not count a reallocation's growth | same | `the_allocator_counts_the_allocations_bytes_and_peak_of_this_thread_only` | red |
| `CountingFs` does not count the entries a listing returns | same | `the_counting_fs_counts_bytes_and_entries` | red |
| `Table::put` memmove with no site | same | `cache::sites::an_insert_and_a_remove_at_the_front_count_the_rows_they_shift` | red |
| `Table::take` memmove with no site | same | same | red |
| a `std::thread::spawn` in `lib.rs` | same | `no_product_code_spawns_a_thread_outside_the_watcher` | red |
| the refused create refused for another reason (a name twin) | same | `op_cost_does_not_grow_with_the_campaign` (the rule is asserted, not `unwrap_err()`) | red |
| the op index misses a written comment (a skipped `ops()` comparison would not see it) | same | `maintained_equals_derived`, `a_refusal_changes_nothing` | red |
| the op index misses a written amendment | same | same | red |
| the duplicate-undo test breaks for another reason (no duplicate in the setup) | same | `a_write_on_a_duplicated_id_is_undone_to_the_same_campaign` fails its own setup assertion, not the expected panic | red |
| the write skips the reverse index update of a node (O1 now compares it after every step) | same | `maintained_equals_derived`, `a_refusal_changes_nothing` | red |

A first run of the op index mutants survived: the generator sent no `op_id`, so the index was always
empty and its comparison vacuous. The generator now gives every request a fresh `op_id`; both mutants
are red since. `History.op_id` is set by the client's node, which the generator does not fill, so
`replace_node` is covered only through the comparison of the whole `Held` (an op index that is empty on
both sides), not seen red.

The guard seeing an op become incremental (a `Red` flipping to pass) is not demonstrable without a leaf;
what is shown is its converse (rows strict, equal sizes pass the comparison), and that each count is
compared on its own.

## What was built (R01 4 rows only)

| File | What |
|:--|:--|
| `tests/common/ops.rs` | one generator: `start`, `Step`, `Damage`, `Scenario`, `arb_ops`, `arb_scenario`, `create_op`, `with_reference`, `to_op`, `apply`, `Pure` |
| `tests/common/reference.rs` | `reference` (a verbatim copy of `derive()`), `Derived::disagreement` over every accessor |
| `tests/oracles.rs` | O1 `maintained_equals_derived`, O2 `a_refusal_changes_nothing`, the expected-red `a_write_on_a_duplicated_id_is_undone_to_the_same_campaign` |
| `tests/op_cost.rs` | the keystone, `EXPECTED_OPS`, `CountingAlloc`, the moved `CountingFs`, two sites, seven counts, a thread-spawn guard, guards of the guard |
| `tests/store.rs` | `reverse_index_equals_brute_force_scan` moved onto the shared generator, assertions unchanged |
| `rdm-schema/src/{visits,campaign/mod}.rs`, `rdm-engine/src/{cache,write,store}.rs` | `visit(..)` call sites in the iteration accessors and table loops (empty inline fn without `test-support`; `check_default_build.py` passes) |

Proptest case counts: O1 64, O2 48, reverse index 24 (each overridable by `PROPTEST_CASES` through
`soak_cases`); `op_cost` is deterministic, no cases. O1 also ran clean at 300 cases.

Time: `op_cost` takes about 55 s (a 2.1 s wait after each op outlasts the racy-file window, for both
sizes; without it small and large would differ by the clock). O1 and O2 take about 4 s together.

## Proposed deviations and spec defects

1. `reference(slug, nodes, duplicates)` takes a `slug` the spec's `reference(nodes, duplicates)` lacks
   (`derive()` needs the campaign's name).
2. Extra test-only symbols beyond R01 4: `Pure`, `Step`, `Edit`, `Damage`, `Scenario`, `to_op`,
   `damaged_start`, `with_duplicates`, and the expected-red duplicate-undo test (`#[should_panic]`, flips
   strictly when `campaign_index` decides duplicates).
3. `CountingFs` (with `Journal`, `MethodCount`, `SyscallCounts`) moved from `rdm-bench` to
   `crates/rdm-engine/src/fs/counting.rs` under `cfg(feature = "delivery")`, re-exported as
   `rdm_engine::fs::CountingFs`; `crates/rdm-bench/src/countingfs.rs` is a `pub use` and `seams.py`
   reads the new path. `MethodCount.items` (entries a listing returned) is new; the calls, ns and bytes
   columns of `stages.csv` are unchanged. The ten trait methods and the Windows `list_dir_stat` override
   are byte-identical. `hygiene.py oracles` flags five files as outside the leaf's globs
   (`rdm-bench/src/countingfs.rs`, `rdm-bench/study/seams.py`, `rdm-engine/src/fs.rs`,
   `rdm-engine/src/fs/counting.rs`, `rdm-schema/src/visits.rs`): the coordinator extends the ownership.
4. Spec defect: `Inverse` is documented as replayable "through insert and remove", but only
   `remove_subtree` exists, and it also removes adopted orphans: the inverse of an insert over a ghost
   parent would delete the orphan children too. Covered here for duplicates only; `campaign_index` should
   decide.
5. New `visits::visit_n(kind, n)` (test-support only; `visit` delegates to it). Sites now stand in
   every whole-container walk of the owned files: `Table::put`/`take` memmoves, the `Check::Name` fast
   path, `sync_kind`'s drains and inserts, `each_file`, `write.rs` (the working clone, the delete walk,
   the sibling rebalance and both name-collision checks), `Campaign::derive()` passes. `Campaign::len`
   and `is_empty` were added for the write.rs site.
6. Blind spots of the keystone: the hashing scans of `tree_rev` and `subtree_rev` live in `rev.rs`
   (owned by the `revisions` leaf; allocations only); name twins cannot be in the padding because a cold
   open with a diagnostic is an error (the padding carries unknown-key warnings and step references
   instead); the deep chain is a constant 40 directories at both sizes; a node's `History.op_id` is not
   generated, so only comments and amendments fill the op index.
7. `tree_read_disagreement<T: TreeRead>` is generic over get/parent/children/named/parentless/
   named_roots/cycle_of/referrers/is_duplicate. `Campaign` does not implement `TreeRead` today, so it
   is run on a model in `oracles.rs` (and seen to fail on four wrong models); `campaign_index`
   instantiates it on `Campaign`.
8. Pre-existing and not mine: `cargo test -p rdm-bench --locked` fails
   `cells::the_dictionary_enumerates_every_path_and_ceiling_mode` on `feat/rdm-write-path` as it
   stands: `dictionary.json` names `conc_procs_p30_w4`, `project_outline`, `write_batch_100_process`,
   `write_batch_1_process`, `write_dryrun_batch_10_process`, `write_move_dir_process`,
   `write_refused_batch_10_process` and `write_rename_dir_process`, which `expected_paths()` of
   `cells.rs` lacks. Neither file is touched here.
9. Duplicate ids cannot arise on disk (they are `file_id_mismatch`), so O1's duplicate coverage is at the
   `Campaign` interface only.
10. Deleting the root through the store is accepted today; the generator can empty the campaign.
