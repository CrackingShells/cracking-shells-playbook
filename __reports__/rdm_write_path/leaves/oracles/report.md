# Oracles leaf report

What it means for the next step: every phase A leaf now has the three guards it is judged by. The
maintained-equals-derived guard (O1) and the refusal-changes-nothing guard (O2) pass on today's code and
were seen red against injected bugs. The keystone guard (`op_cost`) is red on today's code in the way the
design predicts: all ten ops cost the whole campaign, in all three dimensions. Each op sits in the strict
table `EXPECTED_OPS` as `Red`; a leaf that makes an op incremental must flip its row to `Green`, and a row
that is `Red` while the op does not grow fails the test. One more guard is red on purpose: undoing a write
on a duplicated id (flips when `campaign_index` decides duplicates).

## Keystone: what each op costs today (160 nodes against 16 000)

Fs calls are `list_dir` / `read` / `stat`; the other kinds (`create_dir_all`, `hard_link`, `rename`,
`sync_*`, `write_new`, `remove_file`) are equal at both sizes. Visits are `campaign` / `state`.

| Op | Row | Fs calls 160 -> 16k | Visits 160 -> 16k | Allocations 160 -> 16k | Still whole-campaign in |
|:--|:--|:--|:--|:--|:--|
| replace | Red | stat 163 -> 16 003 | 160/161 -> 16 000/16 001 | 11.9k -> 1.02M | fs, visits, allocations |
| create | Red | stat 164 -> 16 004 | 161/162 -> 16 001/16 002 | 11.5k -> 1.01M | fs, visits, allocations |
| rename | Red | stat 165 -> 16 005 | 161/164 -> 16 001/16 004 | 11.4k -> 1.01M | fs, visits, allocations |
| move | Red | stat 166 -> 16 006 | 161/166 -> 16 001/16 006 | 11.5k -> 1.01M | fs, visits, allocations |
| comment | Red | stat 163 -> 16 003 | 161/161 -> 16 001/16 001 | 7.3k -> 0.70M | fs, visits, allocations |
| delete a leaf | Red | stat 164 -> 16 004 | 166/161 -> 16 006/16 001 | 11.2k -> 1.01M | fs, visits, allocations |
| batch of 10 | Red | stat 178 -> 16 018 | 165/170 -> 16 005/16 010 | 24.1k -> 1.76M | fs, visits, allocations |
| refused create | Red | stat 167 -> 16 007 | 0/165 -> 0/16 005 | 6.9k -> 0.65M | fs, visits, allocations |
| dry run | Red | stat 167 -> 16 007 | 166/165 -> 16 006/16 005 | 9.5k -> 0.88M | fs, visits, allocations |
| read after one outside change | Red | read 1, stat 1 (equal) | 330/523 -> 32 010/48 043 | 28.9k -> 2.74M | visits, allocations |

Reading: the per-write `stat` of every node file (the macOS node check) is the whole fs growth, one per
node; the visits are one per node per whole-campaign loop (the write's `plan`, the clone, the build); the
allocations are about 65 per node. The read after an outside change costs two whole-campaign rebuilds
(about 2 visits per node) although one file changed. Observed identically on two consecutive runs (all
counts but the allocation totals of a few units are deterministic).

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

The guard seeing an op become incremental (a `Red` flipping to pass) is not demonstrable without a leaf;
what is shown is its converse (rows strict, equal sizes pass the comparison), and that each count is
compared on its own.

## What was built (R01 4 rows only)

| File | What |
|:--|:--|
| `tests/common/ops.rs` | one generator: `start`, `Step`, `Damage`, `Scenario`, `arb_ops`, `arb_scenario`, `create_op`, `with_reference`, `to_op`, `apply`, `Pure` |
| `tests/common/reference.rs` | `reference` (a verbatim copy of `derive()`), `Derived::disagreement` over every accessor |
| `tests/oracles.rs` | O1 `maintained_equals_derived`, O2 `a_refusal_changes_nothing`, the expected-red `a_write_on_a_duplicated_id_is_undone_to_the_same_campaign` |
| `tests/op_cost.rs` | the keystone, `EXPECTED_OPS`, `CountingAlloc`, a counting `Fs`, four guards of the guard |
| `tests/store.rs` | `reverse_index_equals_brute_force_scan` moved onto the shared generator, assertions unchanged |
| `rdm-schema/src/campaign/mod.rs`, `rdm-engine/src/{cache,store}.rs` | `visit(..)` call sites in the iteration accessors and table loops (empty inline fn without `test-support`; `check_default_build.py` passes) |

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
3. Spec defect: `CountingFs` lives in `rdm-bench`; the engine's integration tests cannot depend on it
   without a `Cargo.toml` edit. `op_cost.rs` carries a ten-method counting `Fs` over `RealFs` instead. If
   it should be shared, `CountingFs` has to move to `rdm-engine` behind `test-support`.
4. Spec defect: `Inverse` is documented as replayable "through insert and remove", but only
   `remove_subtree` exists, and it also removes adopted orphans: the inverse of an insert over a ghost
   parent would delete the orphan children too. Covered here for duplicates only; `campaign_index` should
   decide.
5. `write.rs` has no visit site: it has no loop over a state map today. Its whole-campaign work is the
   clone (seen in the allocations) and `plan()`'s `nodes()` loop (seen through the accessor).
6. Blind spots of the keystone, for `review_a` and `review_b` to read for: the hashing scans of
   `tree_rev` and `subtree_rev` live in `rev.rs` (not owned by this leaf, no site; allocations only), and
   `Table::insert` into a sorted `Vec` is an O(n) memmove that neither allocates nor is counted.
7. Duplicate ids cannot arise on disk (they are `file_id_mismatch`), so O1's duplicate coverage is at the
   `Campaign` interface only.
8. Deleting the root through the store is accepted today; the generator can empty the campaign.
