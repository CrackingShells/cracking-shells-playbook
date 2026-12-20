# Leaf report: revisions

**So what.** `tree_rev` and every `subtree_rev` are read in O(1) from 256-bit modular-sum accumulators that a write updates along the ancestors of what it changed, O(d). The modular sum is used (W5), 64 times cheaper than LtHash per update. No op-cost row flips to `Green` yet: the clone in `Store::run`, owned by `engine_write`, still costs the campaign, so this leaf's gain shows in the profile as the `rev.tree_rev` stage disappearing from writes, and `engine_write` and `derived_views` must call `Revisions::{set, remove, moved}` as `write_through` does now.

## Rows built (R01 4.3)
| Row | Built |
|:--|:--|
| `RevAcc` | `add`, `sub`, `finish` as specified, plus `AddAssign<&RevAcc>` and `SubAssign<&RevAcc>` (the coordinator ruled no veto): a move adds a whole accumulator. 4 little-endian `u64` limbs, 32 bytes. `finish` is the first 16 hex of the SHA-256 of the 32 bytes of the sum, so all 256 bits reach the 64 that are kept |
| `Revisions` | fields `tree`, `subtree` (directories not in a `parent_id` cycle), fns `set`, `remove`, `moved`, readers `tree`, `subtree`. `revs` stays readable, and is changed only by `set` and `remove` |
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
Mutants were applied by text substitution on the tree of `e4744bb8` and reverted; the guard tests are the `rev::guards` unit tests (`cargo test -p rdm-engine --lib --features test-support rev::`) unless the last column says otherwise.

| Mutant | Commit | Failing tests |
|:--|:--|:--|
| M1 a move skips one new ancestor | e4744bb8 | `a_moved_directory_leaves_every_old_ancestor_and_reaches_every_new_one`, `a_moved_leaf_is_moved_with_its_one_line`, `a_node_moved_out_of_a_deleted_subtree_is_kept_and_the_rest_goes`, `two_moves_in_one_batch_that_nest_keep_every_accumulator`, `a_created_directory_and_a_node_moved_into_it_in_one_change`, `a_node_that_changes_kind_takes_or_gives_up_the_nodes_under_it`; and `oracles::maintained_equals_derived` |
| M2 old places left in an arbitrary order | e4744bb8 | `two_moves_in_one_batch_that_nest_keep_every_accumulator` |
| M4 a delete leaves the ancestors' accumulators | e4744bb8 | `a_node_moved_out_of_a_deleted_subtree_is_kept_and_the_rest_goes` |
| M5 a move out of a cycle is not summed again | e4744bb8 | `a_move_that_breaks_a_cycle_and_one_that_closes_it_are_summed_again` |
| M6 a rev change forgets its old line | e4744bb8 | 8 of the 10 guards, among them `a_changed_leaf_reaches_every_ancestor` |
| M7 a change stops at the parent | e4744bb8 | 8 of the 10 guards, among them `a_changed_leaf_reaches_every_ancestor` |
| M8 a move leaves the old ancestors | e4744bb8 | `a_moved_directory_leaves_every_old_ancestor_and_reaches_every_new_one`, `two_moves_in_one_batch_that_nest_keep_every_accumulator`, `a_moved_leaf_is_moved_with_its_one_line`, and 2 more |
| M9 `tree()` rescans every line | e4744bb8 | `the_work_of_a_change_does_not_grow_with_the_campaign` |
| M10 `subtree()` rescans the subtree | e4744bb8 | `the_work_of_a_change_does_not_grow_with_the_campaign` |
| M11 a change of kind is not handled | e4744bb8 | `a_node_that_changes_kind_takes_or_gives_up_the_nodes_under_it` |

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

## Lines
Code, excluding the probe record and this report: 663 added, 45 removed (rev.rs +626/-23, of which the `rev::guards` unit tests are about 290 added lines; publish.rs +14/-8; write.rs +11/-6; store.rs tests +9/-7; cache.rs +2/-1; span_sites.rs +1).

## SHAs
Base `567c47ec` on `feat/rdm-write-path`. On `task/rdm-write-path-revisions`: `5a6c23d4` probe record, `6371a83a` accumulators, `160b5940` readers, `10cadc45` `rev_values.py`, `e8ed4d6d` store test comment (the 567c47ec rebase renumbered the earlier commits), then the commit of this report.
