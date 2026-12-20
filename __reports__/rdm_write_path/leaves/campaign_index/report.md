# campaign_index leaf report

What it means for the next step: `Campaign` now keeps every relation and the structural diagnostics up to
date per mutation, and `derive()` is gone. In the probe, `run.apply` (where the whole-campaign derive
lived) fell from 178 ms to 0.25 ms at 16 000 x 10, a write's `campaign.insert` takes about 0.09 ms, and
nothing else on the write path moved. What is left of a write is the engine's: `sync_kind` (580 ms),
`run.clone` (50-60 ms), `write_through`, `plan` and the two `tree_rev` stages. Those belong to
`engine_write`, `derived_views` and the revisions leaves, and the op-cost rows stay `Red` for them.

Commits on `task/rdm-write-path-campaign_index` (from `641a0c4f`): `272a91be` indexes behind `TreeRead`,
`506cc310` the scope of every rule, `eb963bb0` guards for the counting rows. Steps 1 to 3 of the leaf share
the diagnostics, index and path code, which is not separable by file, so they landed as these three
commits and not as the three listed lines; the docs commit follows.

## Gates

| Gate | Result | Evidence |
|:--|:--|:--|
| `cargo test --workspace --locked`, with `--features rdm-engine/profile`, `cargo +1.88 check --workspace --locked` | met | all three exit 0; clippy `-D warnings` clean for all targets, with and without `rdm-bench/profile` |
| hygiene | met | `hygiene ok` against `feat/rdm-write-path` |
| guards seen red | met | mutant table below |
| deletion list | met | colgrep over the worktree: `Campaign::derive`, `placed`, `by_path`, the `diagnostics: Vec` field on `Campaign` and `ReverseIndex` in the engine's links are gone (hits left: `Opened`/`Decoded` output fields named `diagnostics`, the test-only `reference.rs` that keeps `placed`/`by_path` as the oracle, and `ReverseIndex` in `rdm-schema`, its new home). The test-only `Model` of `oracles.rs` and its test are deleted |
| only R01 4 rows | met | the symbols outside the rows are the deviation rows below |
| R01 8.2 guards unchanged | met | none modified; `oracles.rs` changes are the two the coordinator agreed |
| O1 and its dirty-owner mutants | met | `maintained_equals_derived` passes and went red under every mutant that deletes one row of the 4.2 table (D1-D8) |
| op-cost rows | not flipped | Campaign's own visits per op no longer grow (below); every row keeps `Red` for the causes named below. `op_cost.rs` is not in this leaf's globs, so the table was not edited |
| ancestor-depth probe | answered | below |

## Rows built (R01 4)

- `Campaign` fields: `children`, `parentless`, `named_roots`, `names`, `cycles`, `refs`, `diags` (counts) and a delta tracked outside equality. `placed`, `by_path`, `root` and the `Vec` of diagnostics are gone.
- Mutators `insert`, `remove`, `remove_subtree`, `undo` over the single primitive `replace` (`index.rs`); `open` builds through the same primitive.
- Computed `depth`, `path`, `resolve`, `is_validated` by an ancestor walk (`climb`).
- Counted diagnostics: `Owner`, one commented row per rule of the 4.2 table in `dirty_owners`, `mark`, `diag_delta`, `DiagDelta`.
- `scope_of` (exhaustive) and `is_structural` in `scope.rs`.
- `impl TreeRead for Campaign`.

Lines against `641a0c4f`: 1 160 added, 464 removed over 7 files (diagnostics.rs 359 and index.rs 170 new; mod.rs 288 / 321; oracles.rs 219 / 139 of which the guards are most; scope.rs 65 / 4; scope test 56; links.rs 3).

## Guards and mutants

New or strengthened: O1 (TreeRead instantiation, computed paths against the reference, delta equals the diagnostics change), `undoing_every_mutation_restores_the_campaign`, `a_write_on_a_duplicated_id_is_undone_to_the_same_campaign` (no longer `should_panic`), `a_collision_under_a_missing_parent_follows_the_parent`, `the_campaigns_own_operations_do_not_visit_more_in_a_larger_campaign`, `a_copy_of_the_campaign_is_counted_by_its_size`, the two tests of `tests/scope.rs`.

Mutants were applied one at a time to the tree at `eb963bb0` (script in the scratchpad, since deleted) and run against `oracles` (or `scope`). "Fails" is the first-listed or only guard that went red.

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

## Op cost (visits of `Campaign`, front site, 160 -> 16 000 nodes, from `op_cost`)

Before (oracles report): replace 1 005 -> 96 045, create 1 012 -> 96 052, rename 1 018 -> 96 058, move 1 018 -> 96 058, delete 1 019 -> 96 059.
Now: replace 189 -> 16 029, create 186 -> 16 026, rename 190 -> 16 030, move 195 -> 16 035, delete a leaf 185 -> 16 025.

The remaining growth is exactly n per op: it is the engine's one `Campaign::clone`, which I made count its copy
(`visit_n` of the node count) so the guard sees it. `Campaign`'s own mutators are constant in n
(`the_campaigns_own_operations_do_not_visit_more_in_a_larger_campaign` asserts equal visits at 160 and 16 000 nodes). All rows
stay `Red`: fs `stat` of every node file, the engine's clone, plan, `check_whole` and `tree_rev`, and the
allocations still grow, owned by `engine_write` and `derived_views`. Reading after an outside change and
the write after another writer still rebuild the campaign through `open` (n log n by design).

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
| 2026-12-20 | `dirty_owners` reads the raw `children` map (waiting children under a missing or leaf parent) outside `TreeRead` | `TreeRead::children` returns nothing for them, and a parent appearing must dirty them. `graph_view` needs the same raw accessor or must keep this |
| 2026-12-20 | `Rule` has 42 variants, not the 41 of the spec | counted by the exhaustive match in `scope_of` |
| 2026-12-20 | `campaign.insert` and `campaign.remove` spans (in `rdm-schema`) | R01 profiles the mutators; `span_sites.rs` is not this leaf's: profile build and tests pass, the span list and `EXPECTED` rows may need the two names |
| 2026-12-20 | `Campaign::clone` is hand-written and counts n visits | so an op that clones the campaign shows in `op_cost`; guarded by its own test |
| 2026-12-20 | `oracles.rs`: test-only `Model`, its `TreeRead` impl and its test deleted | `Campaign` implements `TreeRead` now; part of the deletion list |
| 2026-12-20 | `tests/scope.rs` added | guards `scope_of` and `is_structural`; `write.rs`'s `structural_rule` is for `engine_write` to replace |

Flags: `op_cost.rs` rows (not mine) stay `Red`; the spec's `d <= 6` is wrong; `span_sites.rs` as above.
