# Leaf report: revisions

**So what.** `tree_rev` and every `subtree_rev` are read in O(1) from 256-bit modular-sum accumulators that a write updates along the ancestors of what it changed, O(d). The modular sum is used (W5), 64 times cheaper than LtHash per update. No op-cost row flips to `Green` yet: the clone in `Store::run`, owned by `engine_write`, still costs the campaign, so this leaf's gain shows in the profile as the `rev.tree_rev` stage disappearing from writes, and `engine_write` and `derived_views` must call `Revisions::{set, remove, moved}` as `write_through` does now.

## Rows built (R01 4.3)
| Row | Built |
|:--|:--|
| `RevAcc` | `add`, `sub`, `finish` as specified, plus `AddAssign<&RevAcc>` and `SubAssign<&RevAcc>` (the coordinator ruled no veto): a move adds a whole accumulator. 4 little-endian `u64` limbs, 32 bytes. `finish` is the first 16 hex of the SHA-256 of the 32 bytes of the sum, so all 256 bits reach the 64 that are kept |
| `Revisions` | fields `tree`, `subtree` (directories not in a `parent_id` cycle), fns `set`, `restructure` (deletes and moves; was `remove` and `moved`), readers `tree`, `subtree`. `revs` stays readable, and is changed only by `set` and `remove` |
| `rev::tree_rev`, `rev::subtree_rev` | kept as fns, bodies replaced by an unsorted fold into a `RevAcc` |
| `snapshot/publish.rs` writer source | `Source::Writer(store)` takes `store.tree_rev()`; the reader source keeps its scan until `snapshot_layout4` |
| span | `rev.delta` in `span_sites.rs`, on `set`, `remove`, `moved` |

Algorithm and op counts. `set` hashes one line twice (new, old) and adds the difference to the tree and to each directory from the node up to its top: one SHA-256 pair and d 256-bit additions. `remove` is the same with the line subtracted. `moved` takes, for each node whose parent changed, its accumulator (its subtree's, or a leaf's single line) from the old strict ancestors and adds it to the new ones, deepest-first out so that a mover inside another carries what remains: O(m d log m) for m moves. A node that changes kind makes each node under it a move, and the accumulator of the node itself is made or dropped. Where a move starts or ends in a `parent_id` cycle, the component is summed again from its lines (O(component), damage only). A cycle member has no accumulator and its `subtree_rev` is walked on demand. A `remove` per deleted node costs O(|S| d), not O(|S| + d): R01 names O(|S|), the extra factor is the depth, at most 6 on the generated masters.

Reuse: `Campaign::{parent, get, children, subtree}`, `rev::rev`, `rev::hex16`, the visit sites of `rdm_schema::visits`, the oracle in `tests/oracles.rs` (unchanged, `revisions_disagree`). No new helper outside R01 4.3 except `Revisions::build` (deviation 1).

## Gates
| Gate | Met | Evidence |
|:--|:--|:--|
| tests with and without `profile`, MSRV | met | `cargo test --workspace --locked`: exit 0; with `--features rdm-engine/profile`: exit 0; `cargo +1.88 check --workspace --locked`: finished; `cargo clippy --workspace --all-targets` (default and `profile`, with `test-support`) `-D warnings`: clean |
| hygiene | met | after the coordinator added `tests/store.rs` (567c47ec): `hygiene ok`. |
| hygiene (before) | flagged only `tests/store.rs` |  `uv run crates/rdm-bench/study/hygiene.py revisions --base feat/rdm-write-path` |
| guards seen red | met | mutant table below |
| deletion list | met | colgrep over `crates/rdm-engine/src` finds no `fn lines`, no `rdm-tree`/`rdm-subtree` domain, no sorted-lines body, no writer-source scan in `publish.rs`; the reader-source scan stays. `disk_revs` is `engine_write`'s deletion, not this leaf's. No `// confirm:` was written, so none to cull. The probe code is deleted (`test ! -e probes/rev_hash`) |
| rows built only | met with the deviations below | |
| unchanged guards pass unmodified | met | `structure_rows`, `failed_batch_writes_nothing`, `requests_breaking_a_rule_are_refused`, `check_nodes.rs`, `notify.rs`, `crash_prefix.rs`, `crash_kill.rs`, `cached_read_equals_cold_read`, the snapshot-growth test: green, files untouched. The one test file edited is `tests/store.rs` (pinned values, deviation 3) |
| O1 revision rows | met | `maintained_equals_derived` (revision rows through `revisions_disagree`) green on the leaf; red against M1 (skip one ancestor on a move: "subtree_rev(n_00000002) ... after Move { id: 124, dir: 1 }") |
| D3 probe | met | `probe_rev_hash.md`: modular sum 136 ns per add or sub, 32 B; LtHash 8.7 us, 2 KiB; same 2^-64 margin after truncation |
| pinned values | met | below |

## The probe's answer (full text: `probe_rev_hash.md`)
| | accumulator | add | sub | 16k directory accumulators |
|:--|--:|--:|--:|--:|
| 256-bit modular sum | 32 B | 135.9 ns | 137.4 ns | 500 KiB |
| LtHash, 1024 x 16 bit | 2048 B | 8711 ns | 8679 ns | 32 MB |

## The persisted revision form (reaches LAYOUT 4 in phase B)
A revision is 16 lowercase hex characters: the first 8 bytes of SHA-256 over the 32 little-endian bytes of `sum mod 2^256`, where `sum` adds the SHA-256 digest (read as a 256-bit little-endian integer) of each line `<id> <rev>\n`. The tree and every subtree use the same form; the former `rdm-tree` and `rdm-subtree` domain lines are gone, so a `TreeRev` and a `SubtreeRev` over the same lines are equal, which their types keep apart. The empty set sums to zero and finishes to `SHA-256(32 zero bytes)[..8]`. An independent recomputation in Python from the files' revs reproduces the engine's value (below).

## Pinned values that changed (D3: once)
| Where | Before | After |
|:--|:--|:--|
| `tests/store.rs` `tree_rev_changes_on_node_ops_not_comments`, `tree_rev` of `base()` | `fc89487f2b437ecf` | `677ccf64e077b399` |
| same test, `subtree_rev` of `n_00000002` | `a2193ef8f52ef79a` | `f9c8a5c53874f91f` |

Both new values were computed outside the engine (`rev_values.py` in this directory, from the hash definition alone, no engine code); the Python result equals the engine's. Each `rev` is unchanged. Nothing else in the workspace pins a revision; any master or run that stored a `tree_rev` is stale by one value change (the data are not read by the code).

## Mutant table
Mutants were applied by text substitution on the tree of `2342f0f6` and reverted; the guard tests are the `rev::guards` unit tests (`cargo test -p rdm-engine --lib --features test-support rev::`) unless the last column says otherwise.

| Mutant | Commit | Failing tests |
|:--|:--|:--|
| M1 a move skips one new ancestor | 2342f0f6 | `a_moved_directory_leaves_every_old_ancestor_and_reaches_every_new_one`, `a_moved_leaf_is_moved_with_its_one_line`, `a_node_moved_out_of_a_deleted_subtree_is_kept_and_the_rest_goes`, `two_moves_in_one_batch_that_nest_keep_every_accumulator`, `a_created_directory_and_a_node_moved_into_it_in_one_change`, `a_node_that_changes_kind_takes_or_gives_up_the_nodes_under_it`; and `oracles::maintained_equals_derived` |
| M2 old places left in an arbitrary order | 2342f0f6 | `two_moves_in_one_batch_that_nest_keep_every_accumulator` |
| M4 a delete leaves the ancestors' accumulators | 2342f0f6 | `a_node_moved_out_of_a_deleted_subtree_is_kept_and_the_rest_goes` |
| M5 a move out of a cycle is not summed again | 2342f0f6 | `a_move_that_breaks_a_cycle_and_one_that_closes_it_are_summed_again` |
| M6 a rev change forgets its old line | 2342f0f6 | 9 of the 10 guards, among them `a_changed_leaf_reaches_every_ancestor` |
| M7 a change stops at the parent | 2342f0f6 | 9 of the 10 guards, among them `a_changed_leaf_reaches_every_ancestor` |
| M8 a move leaves the old ancestors | 2342f0f6 | `a_moved_directory_leaves_every_old_ancestor_and_reaches_every_new_one`, `two_moves_in_one_batch_that_nest_keep_every_accumulator`, `a_moved_leaf_is_moved_with_its_one_line`, and 2 more |
| M9 `tree()` rescans every line | 2342f0f6 | `the_work_of_a_change_does_not_grow_with_the_campaign` |
| M10 `subtree()` rescans the subtree | 2342f0f6 | `the_work_of_a_change_does_not_grow_with_the_campaign` |
| M11 a change of kind is not handled | 2342f0f6 | `a_node_that_changes_kind_takes_or_gives_up_the_nodes_under_it` |

A first mutant, "attach in arbitrary order", survived, because the order into the new places does not matter (each adds a fixed amount); the sort was deleted rather than kept. M10 survived the first version of the op-count guard, which read a small subtree; it reads the root now.

The op-count guard `the_work_of_a_change_does_not_grow_with_the_campaign` builds the same neighbourhood with 100 and with 10,000 extra leaves in an untouched directory, runs a rev change, a directory move, a delete and a create through `remove`, `moved`, `set`, reads the tree and the root's subtree, and asserts that the visit counts (a site on every ancestor step, on every resummed node and on the fold of `tree_rev`/`subtree_rev`) are equal and non-zero.

## Callers of the full fold (`rev::tree_rev`, `rev::subtree_rev`)
The write path never calls them. What remains, all O(n) or O(subtree):
1. `snapshot/publish.rs`, reader source (`Source::Reader`): a reader holds no store; it goes at `snapshot_layout4`.
2. `snapshot/live.rs` `Live::subtree_rev`: the live snapshot's scan; it goes at `snapshot_layout4`.
3. `Revisions::subtree` for a cycle member, and for a leaf (one line): damage only.
4. `tests/oracles.rs` `revisions_disagree` and the `rev::guards` tests: the oracle.

## Deviations and flags (for R01's log)
| # | Date | Symbol | Why |
|:--|:--|:--|:--|
| 1 | 2026-12-20 | `Revisions::build(revs, &Campaign)` | `cache.rs` built `Revisions { revs }` as a literal; the new fields need the campaign to sum the ancestors, once, at open or rebuild. Agreed by the coordinator |
| 2 | 2026-12-20 | `Revisions::moved` also handles a node that changes kind (leaf to directory and back), and `set` and `remove` are called per node | the oracle O1's generator has `KindChange`; a node under a leaf is a top, so a kind change moves the nodes under it. Not in R01 4.3's text |
| 3 | 2026-12-20 | `tests/store.rs` edited (pinned values and the recipe comment) | the two pinned values are the D3 change itself. The coordinator added the file to `[owner.revisions]` (567c47ec); only the two values and the comment changed |
| 4 | 2026-12-20 | `write.rs` `write_through` takes the old campaign by `mem::replace` and calls `remove`, `moved`, `set`; the `expected_subtree_rev` check reads `Revisions::subtree` instead of the full fold over `w.disk_revs` | the coordinator's ruling on the two call sites; `w.disk_revs` stays for `engine_write` to delete |
| 5 | 2026-12-20 | `dictionary.json` | the new span `rev.delta` may need an entry; the dictionary is the coordinator's. `rev.tree_rev` no longer runs on a write, only on the full fold |

Finding for the coordinator: `Entries::build` still runs `Revisions::build` (O(n d)) on a rebuild, which is `derived_views`' to remove; and `plan.deletes` costs one `remove` per node of a deleted subtree. No op-cost row flips here: every row stays `Red` for the clone and the diff in `Store::run`, which `engine_write` deletes.

## Stage deltas (Mac, release, profile-on, `write_leaf_probe`, n = 3, medians of 3 runs)
Data stayed in the scratchpad. Same grid as the baseline's `write_leaf_probe` part (24 cells: 12 write cells at 1600 and 16000, history 10); 71 of 72 runs kept, one excluded by the harness (a watcher timeout on `write_dryrun_batch_10_process`, 16000, a host-load effect). Compared with `baseline/mac` profile-on rows (exclusive ns per run, same writes per run). The Mac was loaded (another session's `cargo test` ran during the probe), so only the stages this leaf touches are read.

| Cell | Stage | Baseline per run | Now per run | Per write |
|:--|:--|--:|--:|--:|
| `write_replace_process` 16000 | `snapshot.tree_rev` | 20.62 ms (4 writes) | gone | 5.2 ms -> 0 |
| | `rev.tree_rev` | 16.91 ms | gone | 4.2 ms -> 0 |
| | `rev.delta` (new) | - | 0.04 to 0.06 ms | about 0.01 ms |
| `write_replace_process` 1600 | `snapshot.tree_rev` + `rev.tree_rev` | 9.54 ms (10 writes) | gone | 0.95 ms -> 0 |
| `write_comment_process` 16000 | `rev.tree_rev` | 10.31 ms (5 writes) | gone | 2.1 ms -> 0 |
| `write_move_dir_process` 16000 | `snapshot.tree_rev` + `rev.tree_rev` | 37.4 ms (4 writes) | gone | 9.3 ms -> 0 |
| `write_batch_100_process` 16000 | `snapshot.tree_rev` + `rev.tree_rev` | 9.4 ms (1 write) | gone | 9.4 ms -> 0 |

So the full revision fold, about 9.4 ms per write at 16k x 10 (4 % of the 230 ms in run_mac's table), is replaced by a delta of about 0.01 ms. Every other stage is within a few percent of the baseline (`sync_kind` +4 %, `run.clone` +6 %, `run.apply` +4 %), which is the loaded host and not this leaf: none of them runs revision code. Finding, not a gate failure: `write_batch_100_process` 16000 shows `apply_plan.publish` 20.6 -> 53.3 ms and `load_file.read` 2.3 -> 7.8 ms, stages this leaf does not touch; one run's host load, to be rechecked on a quiet host. Cost left per write at 16k x 10 is `sync_kind` (63 %), `run.apply`, `run.clone`: `engine_write`'s, as run_mac said.

Mutants of the verification round, against `dfc4aaac`'s tree (`rev::guards`, 14 tests now):

| Mutant | Commit | Failing tests |
|:--|:--|:--|
| I16 `tree()` loops over every line with no visit site | dfc4aaac | `the_work_of_a_change_does_not_grow_with_the_campaign` (lines hashed 12 at 100 leaves, more at 10,000), `a_deleted_subtree_is_taken_once_from_its_ancestors` |
| I17 no `place` dedupe | dfc4aaac | `a_directory_that_becomes_a_leaf_and_its_child_moving_out_in_one_batch` |
| D4 the old scan, `movers.iter().any(..)` with a visit per comparison | dfc4aaac | `a_batch_of_moves_costs_its_movers_and_no_more` (250 vs 1000 movers) |
| D6 every deleted node removed one by one | dfc4aaac | `a_deleted_subtree_is_taken_once_from_its_ancestors` (lines hashed grow with S) |
| D6 the deleted top is not taken from its ancestors | dfc4aaac | `a_deleted_subtree_is_taken_once_from_its_ancestors`, `a_node_moved_out_of_a_deleted_subtree_is_kept_and_the_rest_goes`, the op-count guard |
| D2 `build` always takes the climbing way | dfc4aaac | `build_hashes_each_line_once_and_sums_every_directory` (walk bound 2n) |
| LAYOUT left at 3 | c853e0b1 | `tests/revisions.rs::a_snapshot_of_layout_3_is_rebuilt_and_serves_the_current_tree_rev` (full publishes 0, expected 1) |

The verifier's mutants I1 to I17: its 13 invented ones were killed by the guards of the first round. I13 hangs rather than going red (a loop the guards cannot bound, so the test run times out and counts as caught). I16 and I17 are the two that the verifier named for the new guards; both are red above. I1 to I15 are the verifier's, not rerun here.

The guards changed in this round: the op-count guard's batch now has nesting moves, a deleted subtree, a kind change with a node created under it, a rev change and a create, and it compares the state elements walked and the lines hashed (`RevAcc::line` calls, counted under `test-support`) at 100 and 10,000 extra leaves. New: `a_batch_of_moves_costs_its_movers_and_no_more`, `a_deleted_subtree_is_taken_once_from_its_ancestors`, `a_directory_that_becomes_a_leaf_and_its_child_moving_out_in_one_batch`, `build_hashes_each_line_once_and_sums_every_directory`.

## Verification round (coordinator's rulings D1 to D7)
- **D1 layout.** `LAYOUT = 4` in `snapshot/mod.rs`, with the doc line. Phase B's layout is 5 (R01 and the snapshot_layout4 leaf record it). Guard in `tests/revisions.rs` (a new file, in the leaf's globs): the header of a published snapshot is set to the literal 3, the reader must rebuild it (one full publish) and serve the store's `tree_rev`. Red with the bump reverted. `plant_old_layout` writes `LAYOUT - 1`, which is 3 now but 2 if the bump were reverted, so the existing layout case cannot see the revert; the new guard writes the literal.
- **D2 build.** `Revisions::build` is one pass: the nodes and the revs are walked together in id order, one line hash per node, each line goes to the tree and to its directory's slot (found by a multiplicative hash of the id, `IdHasher`, a private 10-line hasher used for the one table of the call), then the directories add into their parents deepest first. A campaign with a node that has no depth takes the old way (`set` per node). Span `rev.build`, registered in `span_sites.rs`. Release, Mac, medians of 5 process runs (each the median of 20 calls), `build` against `rev::tree_rev` over the same revs:

| nodes | `tree_rev` fold, 5 medians (ms) | `build`, 5 medians (ms) | `build`, min to max over all calls |
|--:|:--|:--|:--|
| 1 600 | 0.062, 0.062, 0.062, 0.062, 0.063 | 0.109, 0.110, 0.110, 0.111, 0.113 | 0.109 to 0.129 |
| 16 000 | 0.620, 0.620, 0.627, 0.627, 0.629 | 1.273, 1.293, 1.294, 1.342, 1.366 | 1.236 to 1.446 |

The gate is not met as written: `build` is about 2.1 times the fold at 16 000 (1.8 at 1 600), and 10 times faster than the `set` loop it replaced (13.6 ms). The floor is the fold's own 0.62 ms of SHA-256, which `build` pays too; the rest is the 1 600 directory sums the fold does not make (a probe of the parent's slot per leaf, a sort by depth, 1 600 id clones for the map). The shapes tried: a `BTreeMap` of sums, 2.27 ms; a hash table of slots, 1.29 to 1.37 ms. Going lower means keeping the directory sums out of `build`, which is `derived_views`' to decide (it owns the rebuild that calls it). Flag for the coordinator, not a quiet change. Shape of the probe: a 3-level tree with one directory per ten nodes; the probe test is deleted.
- **D4.** `place` keeps a `BTreeSet` of the ids placed and counts a visit per placement. 22 ms for 4 000 movers is gone: the guard checks 250 against 1 000 movers walk linearly.
- **D6.** `Revisions::restructure(before, after, deleted, candidates)` replaces `remove` (now private) and `moved` (now `plan_moves` and `apply_moves`). The moves run first; each deleted top then takes its sum once from the tree and from the accumulators of its parent's ancestors in `after`, and the S entries go with no hashing: O(S + d). It falls back to the old order (every deleted node one by one, then the moves) only when a move touches a `parent_id` cycle or a deleted directory has no sum (a cycle member). The kind-change children that are deleted or created are no longer placed as movers: the deletion takes their lines and the creation adds them. `write.rs` calls `restructure` once.
- **D5.** (a) `RevAcc::line` calls counted under `test-support`, asserted equal at 100 and 10 000 leaves; I16 red. (b) the widened batch: D4 and D6 are red against the old code (rows above) and green now. (c) the dir-becomes-leaf scenario; I17 red.
- **D3 design docs.** `store.md` and `contracts.md` define `tree_rev` and `SubtreeRev` as multiset hashes, with the 2^-64 margin, and say the root's `SubtreeRev` and the `tree_rev` are one value. `contracts.md` no longer says "as tree_rev over the subtree".
- **Flags.** `dictionary.json` (the coordinator's) may need `rev.delta` and `rev.build`. `simulate.py` and `planted.json` still name `rev.tree_rev` in the write stages: routed to the after_a refit. Deviation 2 grows: `moved` and `remove` are replaced by `restructure` (the three call sites are `write.rs`, the guards and nothing else).


## Lines
Code under `crates`, base 6c1ae42c to HEAD: +1050 / -48. Per file: rev.rs +963/-23 (the `rev::guards` module is 400 lines of it); tests/revisions.rs +50 (new); publish.rs +14/-8; write.rs +12/-6; store.rs +4/-9 (the pinned values and the comment that now points at `rev_values.py`; the earlier +9/-7 was before the comment was shortened); snapshot/mod.rs +3/-1; cache.rs +2/-1; span_sites.rs +2. Also added: `rev_values.py`, `probe_rev_hash.md`, this report, and the design-doc edits (`store.md` and `contracts.md`, +5/-5).

## SHAs
On `task/rdm-write-path-revisions`, base `6c1ae42c`: `7bcbd3cb` probe record, `2342f0f6` accumulators, `e1486164` readers, `b1fc27a6` `rev_values.py`, `c5564e0f` store test comment, `1a231f0e` first report, `c853e0b1` layout 4 and its guard, `dfc4aaac` build, `place` and subtree delete, `16fe800e` design docs, then the commit of this report update.
