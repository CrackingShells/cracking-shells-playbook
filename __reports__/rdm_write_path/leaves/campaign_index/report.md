# campaign_index leaf report

What it means for the next step: `Campaign` now keeps every relation and the structural diagnostics up to
date per mutation, and `derive()` is gone. In the probe, `run.apply` (where the whole-campaign derive
lived) fell from 178 ms to 0.25 ms at 16 000 x 10 and a write's `campaign.insert` takes about 0.09 ms.
Cold `Campaign::open` is no slower than the `derive()` it replaced: it now builds in bulk (16 000 nodes
20.3 ms against 30.2 ms at base, release; table "Cold open" below), after a first version that was 5.7 times slower. What is left of a write is the engine's: `sync_kind` (580 ms),
`run.clone` (50-60 ms), `write_through`, `plan` and the two `tree_rev` stages. Those belong to
`engine_write`, `derived_views` and the revisions leaves, and the op-cost rows stay `Red` for them.

Commits on `task/rdm-write-path-campaign_index` (rebased on `feat/rdm-write-path` at `441a37fd`): `5bf210b5`
indexes behind `TreeRead`, `1cb6bb54` the scope of every rule, `837e977e` guards for the counting rows,
`bc134b7f` the first report, then the verifier's fixes: `ca17a072` bulk open and the O(log R + r) reverse index,
`3c0a636b` O1 resolves orphans and the hot-target guards, `502e7426` the two schema spans registered. Steps 1 to 3
of the leaf share the diagnostics, index and path code, so they landed as three commits and not as the three listed lines.

## Gates

| Gate | Result | Evidence |
|:--|:--|:--|
| `cargo test -p rdm-schema -p rdm-engine --locked`, with and without `rdm-engine/profile`; oracles at `PROPTEST_CASES=2000` x3; `cargo +1.88 check --workspace --locked` | met | all exit 0 (oracles 8 passed in 340 s, 372 s, 338 s); clippy `-D warnings` clean for all targets, with and without `rdm-bench/profile`; the full workspace test is the coordinator's at merge |
| hygiene, `check_default_build.py` | met | `hygiene ok` against `feat/rdm-write-path`; `G1 ok` |
| cold open not slower than base | met | table "Cold open" below |
| schema spans registered | met | `span_sites.rs` lists `campaign/mod.rs` with `campaign.insert` and `campaign.remove` (COMPUTE); `seams.py --self-test` accepts a `campaign.insert` row and refuses an unregistered name, and fails when either the row or the `rdm-schema/src` lookup is removed |
| guards seen red | met | mutant table below |
| deletion list | met | colgrep over the worktree: `Campaign::derive`, `placed`, `by_path`, the `diagnostics: Vec` field on `Campaign` and the engine's own `ReverseIndex` are gone (hits left: `Opened`/`Decoded` output fields named `diagnostics`, the test-only `reference.rs` that keeps `placed`/`by_path` as the oracle, and `ReverseIndex` in `rdm-schema`; it moved there at the scaffold, not in this leaf). The test-only `Model` of `oracles.rs` and its test are deleted |
| only R01 4 rows | met | the symbols outside the rows are the deviation rows below |
| R01 8.2 guards unchanged | met | none modified; `oracles.rs` changes are the two the coordinator agreed |
| O1 and its dirty-owner mutants | met | `maintained_equals_derived` passes and went red under every mutant that deletes one row of the 4.2 table (D1-D8) |
| op-cost rows | not flipped | Campaign's own visits per op no longer grow (below); every row keeps `Red` for the causes named below. `op_cost.rs` is not in this leaf's globs, so the table was not edited |
| ancestor-depth probe | answered | below |

## Rows built (R01 4)

- `Campaign` fields: `children`, `parentless`, `named_roots`, `names`, `cycles`, `refs`, `diags` (counts) and a delta tracked outside equality. `placed`, `by_path`, `root` and the `Vec` of diagnostics are gone.
- Mutators `insert`, `remove`, `remove_subtree`, `undo` over the single primitive `replace` (`index.rs`); `open` builds in bulk (`Campaign::bulk`: one sort for `children` and `names`, one walk for the cycles, the reverse index from one sorted run, each owner's diagnostics once), held equal to the mutator path by `a_bulk_open_equals_the_same_nodes_inserted_one_by_one` (below).
- `ReverseIndex`: `build` and the engine's use of it share `from_records` (one sort); `replace_record` finds a record's run by binary search, O(log R + r). `links_of` reads a node's links from its typed fields (`node_links`); a unit test holds it equal to the declared pointers.
- Computed `depth`, `path`, `resolve`, `is_validated` by an ancestor walk (`climb`).
- Counted diagnostics: `Owner`, one commented row per rule of the 4.2 table in `dirty_owners`, `mark`, `diag_delta`, `DiagDelta`.
- `scope_of` (exhaustive) and `is_structural` in `scope.rs`.
- `impl TreeRead for Campaign`.

Lines against `641a0c4f`: 1 160 added, 464 removed over 7 files (diagnostics.rs 359 and index.rs 170 new; mod.rs 288 / 321; oracles.rs 219 / 139 of which the guards are most; scope.rs 65 / 4; scope test 56; links.rs 3).

## Guards and mutants

New or strengthened: O1 (TreeRead instantiation, computed paths against the reference, delta equals the diagnostics change), `undoing_every_mutation_restores_the_campaign`, `a_write_on_a_duplicated_id_is_undone_to_the_same_campaign` (no longer `should_panic`), `a_collision_under_a_missing_parent_follows_the_parent`, `the_campaigns_own_operations_do_not_visit_more_in_a_larger_campaign`, `a_copy_of_the_campaign_is_counted_by_its_size`, the two tests of `tests/scope.rs`.

Mutants were applied one at a time to the tree at `837e977e` (first round; commit column below, `837e977e` unless noted) (script in the scratchpad, since deleted) and run against `oracles` (or `scope`). "Fails" is the first-listed or only guard that went red.

| Mutant | Fails |
|:--|:--|
| D1 DuplicateId: `set_duplicate` adds no diagnostic | `maintained_equals_derived`, the duplicate-undo test, the undo proptest |
| D2 RootNameMismatch row deleted | `maintained_equals_derived` |
| D3 RootCount row deleted | `maintained_equals_derived`, the visit guard |
| D4a ParentMissing/NotDirectory, the node itself | `maintained_equals_derived` |
| D4b same, waiting children | `maintained_equals_derived`, refusal, undo, visit guard |
| D5a Cycle, the old cycle | `maintained_equals_derived`, undo proptest |
| D5b Cycle, the cycle a node closes | `maintained_equals_derived`, undo proptest |
| D6a NameCollision, old and new group | `maintained_equals_derived` |
| D6b NameCollision, waiting children's groups | survived the first guards; `a_collision_under_a_missing_parent_follows_the_parent` added, fails on it |
| D7 DanglingReference, referrers | `maintained_equals_derived`, refusal, undo |
| D8 ReferencesEmpty, own refs | `maintained_equals_derived`, refusal |
| I1 names not unindexed | five tests |
| I2 cycle members not unindexed | `maintained_equals_derived`, undo |
| I3 named roots not indexed | `maintained_equals_derived`, visit guard |
| I4 reverse refs not unindexed | refusal, `maintained_equals_derived`, undo |
| I5 children keyed without the order key | five tests |
| P1 `climb` ignores collisions | `maintained_equals_derived` |
| P2 `climb` ignores duplicated ids | `maintained_equals_derived` |
| P3 `resolve` ignores duplicated ids | survived; path/resolve comparison added to O1, fails on it |
| U1 `undo` does not restore duplicate counts | the duplicate-undo test, undo proptest |
| V1 `replace` scans the campaign | the visit guard |
| T1 `mark` does not clear the delta | `maintained_equals_derived`, undo |
| T2 delta never cancels | undo proptest |
| C1 clone not counted | survived; `a_copy_of_the_campaign_is_counted_by_its_size` added, fails on it |
| S1 `is_structural` drops DuplicateId | `exactly_the_seven_rules_of_damage_between_files_are_structural` |
| U2 `undo` replays oldest first | equivalent: every `Inverse` holds each id once, so replay order cannot change the result. Not guarded |

First round: 26 mutants, 22 red at once, 3 survived and then got a guard (D6b, P3, C1), 1 equivalent (U2).

Second round, at `ca17a072`/`3c0a636b` (fixes of the verifier's findings):

| Mutant | Fails |
|:--|:--|
| N4 referrers dirty only when the target disappears | `maintained_equals_derived` (forward O1, now that it resolves orphans) and the undo proptest |
| D3a whole-list visit count at removal from the reverse index | the visit guard, hot-target rows |
| D3b whole-list visit count at insertion | the visit guard, hot-target rows |
| D4 collision group not counted | `a_collision_group_is_walked_and_counted` |
| B1 cycle named by its largest member | `maintained_equals_derived`, undo proptest |
| B2 children sorted without the order key | refusal test, `maintained_equals_derived`, undo proptest |
| B3 bulk counts a diagnostic once per owner set | survived, equivalent: no two owners emit an identical diagnostic |
| B4 bulk skips the cycle diagnostics | `maintained_equals_derived`, undo proptest |
| B5 bulk skips DuplicateId | duplicate-undo test, `maintained_equals_derived`, undo proptest |
| B6 bulk skips the collision groups | `maintained_equals_derived`, undo proptest |
| B7 reverse-index runs not cut by target | refusal test, duplicate-undo test, `maintained_equals_derived`, undo proptest |
| B8 typed links read a leaf's parent on the directory row | the links unit test |
| B9 bulk skips the root-name diagnostics | `maintained_equals_derived`, undo proptest |

Third round (re-verifier's ordering mutants X1-X15). Four of them survived the second round, because O1 compares
each path with the reference and never the bulk build with the incremental one. Added: the property
`a_bulk_open_equals_the_same_nodes_inserted_one_by_one` (ids 1-9, parents 1-12 so parents go missing, self-parents, cycles with
tails, three names, three order keys, 0-2 references, duplicate records; bulk equals an empty open plus shuffled inserts, equals
removing every node and inserting again, equals a duplicate-bearing open followed by each first record) and two pinned
cases, `a_large_group_of_siblings_opens_as_it_is_inserted` (400 siblings, two names, keys `k`, `m`, `V`, id order against reverse order;
insertion sort hides a missing tiebreak below 20 elements) and `many_references_to_one_node_are_ordered_by_record_then_pointer` (12 references
to one node plus a second referrer; `/references/10` sorts before `/references/2` as a string).

| Mutant | Fails now |
|:--|:--|
| X2 `kids.sort_unstable()` loses the id tiebreak (`index.rs`) | the 400-sibling case |
| X3 `grouped.sort_unstable()` loses the id tiebreak | the 400-sibling case |
| X8 `replace_record` does not sort by `at` (`links.rs`) | the many-references case |
| X9 `from_records` does not sort by `at` | the many-references case, `a_refusal_changes_nothing`, `maintained_equals_derived` |
| children sorted without the order key (the X1/X4/X11 family) | five tests, the new property and both pinned cases among them |
| N4 (again, with the new generator) | `maintained_equals_derived`, the new property, the undo proptest, the many-references case |
| X7 | hangs: the run does not finish, which is a failure of the guards by timeout, not a red test |

The other X rows (X1, X4-X7, X10-X15) are the re-verifier's and were killed or equivalent at its round; its list is in its report and is not repeated here.

The verifier's own mutants N1-N18 (its list, not reproduced here) went red in the guards above, except N10
(a hidden whole-campaign scan inside an operation, which survives by design: only visits are counted, and a scan
that does not call `visit` is not seen; the `V1` row shows a counted scan is caught).

## Cold open (release, `Campaign::open`)

Run with a temporary test (deleted after) over `common::campaign::{dir_n, leaf_n}`: fan-out 20, the first
(n-2)/20+1 nodes directories, order keys `{i:07}`; "one node" has every leaf referencing node 2. Release,
`--features test-support`, base `641a0c4f` in a separate worktree and the head in this one, same machine (load about 3.5,
other agents running). Median (min-max) ms, n = 5; the 1.6k and 16k fan-out rows were repeated at n = 21 for the load noise.

| Case | base `641a0c4f` | first version of this leaf | now | now, n = 21 | base, n = 21 |
|:--|:--|:--|:--|:--|:--|
| 1.6k fan-out 20 | 2.48 (2.42-2.55) | 14.8 | 3.05 (2.42-4.86) | 2.00 (1.74-4.32) | 2.83 (2.48-5.44) |
| 16k fan-out 20 | 30.2 (29.6-31.5) | 196.5 | 20.3 (20.0-22.5) | 19.5 (19.4-21.4) | 29.8 (29.6-31.9) |
| 4k referrers of one node | 7.02 (7.01-7.21) | 78.5 | 5.99 (5.94-6.34) | | |
| 16k referrers of one node | 30.9 (30.6-33.0) | 688 | 25.7 (25.6-27.4) | 25.3 (25.1-26.7) | 30.9 (30.7-34.1) |

The re-verifier's open at 64k nodes: 151 ms at base, 97 ms now; with the hot target 156 ms at base, 124 ms now, linear.

Open is no slower than base beyond noise (and 1.5 times faster at 16k). The hot target is linear: 4k to 16k referrers 5.99 to 25.7 ms (4.3 times).
Two causes were behind the first version: per-node `replace` with a before-and-after diagnostic pass, and `links_of` serialising each
node to JSON (about 70 of 86 ms at 16k); the per-link `retain` + `sort` made the one-target case quadratic. Caveat: base `Campaign` held no
references (the engine builds its own `ReverseIndex` over nodes, comments and amendments), so `open` now also builds the node references; the engine
still builds its full index too, a duplication for a later leaf.

## Op cost (visits of `Campaign`, front site, 160 -> 16 000 nodes, from `op_cost`)

Before (oracles report): replace 1 005 -> 96 045, create 1 012 -> 96 052, rename 1 018 -> 96 058, move 1 018 -> 96 058, delete 1 019 -> 96 059.
Now: replace 189 -> 16 029, create 186 -> 16 026, rename 190 -> 16 030, move 195 -> 16 035, delete a leaf 185 -> 16 025.

The remaining growth is exactly n per op: it is the engine's one `Campaign::clone`, which I made count its copy
(`visit_n` of the node count) so the guard sees it. `Campaign`'s own mutators are constant in n
(`the_campaigns_own_operations_do_not_visit_more_in_a_larger_campaign` asserts equal visits at 160 and 16 000 nodes). All rows
stay `Red`: fs `stat` of every node file, the engine's clone, plan, `check_whole` and `tree_rev`, and the
allocations still grow, owned by `engine_write` and `derived_views`. Reading after an outside change and
the write after another writer still rebuild the campaign through `open`, which costs what `derive()` did or less (table above).

## Ancestor-depth probe

`__roadmap__`: 14 campaigns, 337 nodes. Depth (campaign root = 1): p50 5, p90 14, p99 18, max 19. The
deep ones nest by dependency level (rdm-read-path, rdm-write-path, roadmap-mcp-rework). That is deeper
than the spec's expected d <= 6. The generated masters are balanced with fan-out 20: at 16 000 nodes
`[1, 20, 400, 8 000, 7 579]`, so d <= 4. Link-cut trees are not needed: the ancestor walk is O(d log n)
at d <= 19 and n of hundreds for roadmaps. The spec's expectation of d <= 6 should read d <= 19.

## Stage deltas (probe)

`rdm-bench matrix --cells write_leaf_probe` (profile on, release, Mac, n = 3, origin `pilot`, at `eb963bb0`)
against the Mac baseline, `gain_table --per-stage`. The machine was loaded (load average 16 falling to 3,
other agents' test runs; `--ignore-builders`), so the small cells are noise and only the 16 000 x 10 cells
are read. Median ms per write:

| Stage | replace base -> now | create base -> now | move base -> now |
|:--|:--|:--|:--|
| `run.apply` (derive gone) | 178.5 -> 0.25 | 173.5 -> 0.19 | 179.1 -> 0.13 |
| `campaign.insert` (new span) | 0 -> 0.09 | 0 -> 0.09 | 0 -> 0.10 |
| `run.clone` | 60.0 -> 49.0 | 55.3 -> 65.7 | 62.8 -> 48.4 |
| `run.write_through` | 35.7 -> 29.0 | 33.9 -> 36.6 | 35.9 -> 28.7 |
| `run.plan` | 18.1 -> 14.4 | 15.3 -> 18.3 | 19.2 -> 13.9 |
| `rev.tree_rev` | 16.9 -> 13.2 | 16.9 -> 15.0 | 16.9 -> 13.3 |
| `sync_kind` | 580 -> 563 | 573 -> 603 | 582 -> 492 |

Finding: the stage that dominates a write is `sync_kind` at about 0.5 s, untouched by this leaf, followed by
`run.clone`. The other stages moved by load, not by design. Full tables stay in the scratchpad CSVs, which are deleted.

## Deviation rows (for R01's log)

| Date | What changed | Why |
|:--|:--|:--|
| 2026-12-20 | `Inverse` is a struct (`nodes`, `duplicates`), with `entries()`, `is_empty()` | R01 4.1 says "plus duplicate entries removed"; the 2026-12-18 row left the form to this leaf. The alias could not restore the count that a write clears. Agreed with the coordinator |
| 2026-12-20 | `dirty_owners` reads outside `TreeRead`: `children` (raw map, waiting children under a missing or leaf parent), `nodes[c]`, `refs.referrers`, `cycles.get`, and `slug` | `TreeRead::children` returns nothing for waiting children and a parent appearing must dirty them. `graph_view` needs `waiting(&NodeId)` plus the generic `referrers` and `cycle_of`, or keeps these reads |
| 2026-12-20 | `Rule` has 42 variants, not the 41 of the spec | counted by the exhaustive match in `scope_of` |
| 2026-12-20 | `campaign.insert` and `campaign.remove` spans (in `rdm-schema`), registered in `span_sites.rs` and found by `seams.py` in `rdm-schema/src` | R01 profiles the mutators; `502e7426` |
| 2026-12-20 | `links_of` reads `Record::Node` from typed fields (`node_links`), the generic pointer walk stays for comments and amendments | the JSON round trip was most of the cold open; guarded by a unit test against the declared pointers |
| 2026-12-20 | O1's generator gains `Step::Orphan`, `Step::Revive` and `Edit::RemoveOne` (`Campaign::remove`); Orphan prefers a node with children, Revive one whose children are waiting, weights 5 and 10 | the generator could not resolve an orphan, so mutant N4 was red only through the undo proptest; now red forward too; a default 64-case run resolves an orphan about 25-30 times (it was 0-3), counted by a scratch counter that is not kept |
| 2026-12-20 | visit guard gains hot-target rows (create under, refer to, remove a referrer of, remove a child of the hot node) with a slack of 40 for the log factor, and a collision-group row | red against the old `retain` + `sort` and an uncounted group |
| 2026-12-20 | `Campaign::clone` is hand-written and counts n visits | so an op that clones the campaign shows in `op_cost`; guarded by its own test |
| 2026-12-20 | `oracles.rs`: test-only `Model`, its `TreeRead` impl and its test deleted | `Campaign` implements `TreeRead` now; part of the deletion list |
| 2026-12-20 | `tests/scope.rs` added | guards `scope_of` and `is_structural`; `write.rs`'s `structural_rule` is for `engine_write` to replace |

Flags: `op_cost.rs` rows (not mine) stay `Red`; the spec's `d <= 6` is wrong.
