# engine_write: a write costs what it touches

## 1. Design (written before the code)

**So what.** Five steps take `Store::run` from O(n) under the writer lock to O(touched + c). Each step lands as one commit with its guard written first and seen red. Nothing O(n) runs under the lock; the O(n) catch-up after a journal `Gap`, a directory-stat mismatch, a watcher loss or a git move runs off the lock (R2), with one retake and then `Locked`. `expected_tree_rev` on macOS stays under the lock (E5) and is reported as its own class.

| Step | Types | Under the lock | Off the lock | Ops per write |
|:--|:--|:--|:--|:--|
| 1 undo log | `Working` loses `campaign` and `disk_revs`, gains `undo: Vec<Inverse>`, `touched: BTreeSet<NodeId>`; `Store::rollback` | ops mutate `state.campaign` in place; a refusal or dry run replays the inverses newest first | none | O(touched) per op instead of 2 clones of n |
| 2 scoped check | `Store::check_scoped` (replaces `check_whole`, `structural_rule`); `Campaign::diag_count` | for each `(file, rule)` in `diag_delta()` with `is_structural(rule)`: refuse unless present before (`now - added + removed > 0`) | none | O(delta log D) |
| 3 validate reads | `Store::read_set`, `Store::validate_reads`, a held `journal::Position` on `Store` | `journal.since(held.seq)`, three directory stats vs the header, force-reread of the read set, git stamp; append to the journal after the effects and before the intent is removed; `recover_locked` appends what it redoes | on `Gap`, poisoned journal, stat mismatch: record `position()` + stats, release, `revalidate_nodes` + `rebuild_if_stale`, retake, apply `since`; second overrun: `Locked` (`journal.retries`) | O(read set + changed records) |
| 4 plan and commit | `plan()` from `touched`; `write_through` becomes `Store::commit` | after-images of touched nodes only; `Revisions::{restructure,set}` per touched node | none | O(touched d) |
| 5 measure | none | none | Mac `write_leaf_probe`, bic-msi tick wait and file operations | n/a |

Order of one write: lock, recover (append what is redone), `refresh_for_write(exact)`, replay, `read_set`, `validate_reads`, apply ops in place, `check_scoped`, plan, dry run or refusal: rollback; else `apply_plan` (intent only for two or more effects), journal append, intent removal, commit, snapshot publish, receipt from the accumulator.

Reuse, not rewritten: `Campaign` mutators returning `Inverse`, `Campaign::undo/mark/diag_delta`, `scope_of`/`is_structural`, `Revisions::{set,restructure,tree,subtree}`, `Journal::{open,append,position,since}`.

Flags raised to the coordinator and ruled (b4806dec, 3cb6d68b): `Campaign::diag_count`; `Event::{JournalFallback,JournalRetry}` in `lock/observe.rs`; `Entries::poll_gap` in `cache.rs`; the forced reread of the read set as a deviation, to be measured (`run.validate_reads` p50/p99 on Mac and bic-msi, read-set sizes, cost of a stat of the same files); watcher loss and git move go off the lock as `Gap`s with their own op-cost rows.

## 2. Status at hand-off (steps 1 to 4 landed; step 5, the Mac probe and bic-msi runs, is the coordinator's)

**So what.** A write no longer does any O(n) work under the writer lock in visits or file system calls: every R1 row of `op_cost` is `Green` on the campaign and state counts, under the lock (round 2: the rebuild after another writer's write was hidden by a journal reread that read nothing, and now runs off the lock), and each is red against a mutant that keeps the node check under the lock. Two O(n) costs remain, both outside this leaf and both now measured apart and reported as expected-red: the memmoves of the cache's sorted tables (`derived_views`, `VisitKind::Shift`) and the allocations of the snapshot a write publishes, which decodes every warning of the campaign (`snapshot_layout4`, `snapshot::format::read_diagnostics`, about four allocations per warning). Neither could be told apart from this leaf's own work before the split.

| Step | Commit | State |
|:--|:--|:--|
| design | 1833c701 | done |
| 1 undo log + 2 scoped check | f27ee3b8, e10470d8 (revisions from before-images, no skip), fb90f99d (scoped check against whole on raw deltas) | done |
| `Shift` split of the state counter | 7ca6e862 | done (coordinator's ruling) |
| 3 validate reads, R2 retake, journal append in writes and recovery, `poll_gap` | 76b1ca67 | done |
| 4 plan and commit touch only touched records | none needed | the campaign and state counts of every row are constant; `plan`, `commit` and `replay` were already incremental after steps 1 to 3 |
| op-cost rows | bbe95af8 | 19 rows (4 new), three strict tables |
| guards of step 3 | ef2b1601, 647d3bcc, 8b96fe4e | `tests/read_set.rs`, 9 tests |
| lock rules R1 to R5 | 8de2fb7c | doc only |
| 5 Mac probe, bic-msi | none | not mine |
| round 2, verifier findings 1 to 8 (correctness and guards) | 0f275fad to 40644d21 | done; the performance findings are for a later dispatch |

**The state counter, attributed** (create at 160 and 16 000 nodes, before step 3; per call site):

| Site | 160 | 16 000 | Meaning | Where it went |
|:--|:--|:--|:--|:--|
| `cache.rs:375`, `sync_kind` per-name loop | 160 | 16 001 | node check under the lock in `refresh_for_write` | removed from the write path (step 3) |
| `cache.rs:123`, `Table::put` memmove | 151 | 15 991 | front insert shifts the sorted `Vec` | now `Shift`, `derived_views` |
| `cache.rs:353` walk | 8 to 12 | 8 to 12 | constant | |
| `rev.rs:259`, `store.rs:148` | 2, 2 | 2, 2 | constant | |
| `write.rs`, children of the parent (two sites) | 3, 3 | 3, 3 | constant | |

After step 3 the state count of a create is the constant part only (10 at the front); `shift` is 151 at the front and 0 at the back.

**Op-cost table.** `EXPECTED_OPS` (campaign, state, file system): `Green` for replace, create, rename, move, comment, delete a leaf, batch of 10, refused create, dry run, create at the bottom of a deep chain, write after another writer's one-record write (under the lock), and the four new rows (journal overrun, outside create, watcher loss, git move). `Red` for read after an outside change, create in a wide directory and move into a wide directory (they still grow in the campaign or file system counts; whose cost that is was not attributed here). The four new rows are counted under the lock only (`measure_lock`): the catch-up is O(n) by design, off the lock. `EXPECTED_SHIFT` (expected-red for `derived_views`): create, delete a leaf, batch of 10, create in a wide directory, create at the bottom of a deep chain. `EXPECTED_ALLOC` (expected-red for `snapshot_layout4`): every row that writes or reads after a change. "Write after another writer's one-record write" was `Red` before this leaf and is `Green` under the lock: the rebuild it paid there is gone (round 2: it was hidden, not gone, until the journal reread worked; `validate_reads` now answers `Stale` and the rebuild runs in `catch_up`, off the lock). Its twin row, "write after another writer's write, counted whole", is `Red` in `EXPECTED_OPS`, `EXPECTED_SHIFT` and `EXPECTED_ALLOC`: the rebuild still grows with the campaign, off the lock, until `derived_views` makes `Entries::build` incremental (that leaf flips the row). `Entries::build` now counts its rows as `State` visits.

| Mutant | Commit | Failing test |
|:--|:--|:--|
| undo log replayed oldest first | f27ee3b8 | `oracles::a_refusal_changes_nothing` |
| `Rule::Cycle`, `ParentNotDirectory`, `NameCollision` or `RootCount` dropped from `is_structural` | fb90f99d | `oracles::scoped_defect_equals_whole_on_raw_deltas` (this replaces the earlier "not caught" row) |
| read set is the touched files only (`place` drops the children) | ef2b1601 | `read_set::a_write_rereads_the_siblings_of_what_it_places_not_only_what_it_touches` |
| recovery redoes an intent record and does not append | 647d3bcc | `read_set::a_recovery_appends_what_it_redid_so_that_others_take_no_fallback` (needs `lock-trace`) |
| intent record removed before the journal append | 647d3bcc | `read_set::the_journal_is_appended_before_the_intent_record_goes` |
| `apply_plan` leaves the creates of a refused batch and its intent record | 8b96fe4e | `read_set::a_refused_batch_leaves_no_file_behind` |
| each fallback run under the lock (catch-up before the release) | bbe95af8 | `op_cost` rows "write after a journal overrun", "an outside create", "a watcher loss", "a git move" (fs calls, fs entries, visits) |
| node check kept under the lock (`refresh_for_write` for every write) | bbe95af8 | every `Green` row of `op_cost` (16 rows) |
| a journal that cannot be appended is ignored (`poisoned` never set) | 2634dc9a | `read_set::a_write_that_could_not_be_journalled_is_caught_up_by_the_others_after_the_next_append` (the verifier's sequence; replaces the "equivalent mutant" claim) |
| journal reread is a no-op (the names the journal gives are not reread) | 0f275fad | `read_set::a_retry_after_another_handle_made_the_write_replays_it_from_the_journal_alone` |
| the views rebuilt under the lock after another writer's write (`validate_reads` rebuilds instead of answering `Stale`) | 99bbf3c7 | `op_cost` row "write after another writer's one-record write" (`Green`, visits) and `read_set::the_views_are_not_rebuilt_under_the_writer_lock_after_another_writers_write` |
| the refresh after a failed apply run before the lock goes | 99bbf3c7 | `read_set::the_views_are_not_rebuilt_under_the_writer_lock_after_a_write_that_failed` |
| M12, the retake does not apply `since` | d6c16f5d | `read_set::a_change_that_lands_between_the_catch_up_and_the_retake_is_seen_by_the_write` |
| M13, `poll_gap` returns false | bf9de864 | `read_set::a_watcher_loss_or_a_git_move_sends_the_write_through_the_node_check` (a watcher loss from `CachedCampaign::lose_watch`, a real `git switch` in the campaign's repository) |
| M16, `forget_journal` is a no-op | bf9de864 | `read_set::an_outside_create_the_journal_never_recorded_is_found_by_the_other_handles_after_the_next_write` (also red in the two guards above and below) |
| M19, `take_back` does not append | bf9de864 | `read_set::a_refused_batch_leaves_the_journal_saying_what_the_directories_hold_and_the_outside_file_found` |
| `take_back` appends as a write that met no outside change | bf9de864 | the same test (second half) |
| a directory changed within a tick is not waited for | f378fa04 | `store::tick_tests::a_directory_changed_within_a_tick_is_waited_for_and_one_changed_before_is_not` (unit test, every OS, clock and pause injected) |
| `ParentNotDirectory`, `NameCollision`, `RootCount` or `Cycle` dropped from `is_structural` (run, 300 cases, round 2) | fb90f99d | `oracles::scoped_defect_equals_whole_on_raw_deltas` for each of the four (`scoped_equals_whole` too for `Cycle`) |

Guards of step 3 that need no mutant: a write through rdm, a same-size in-place edit that moves no directory stat, a torn journal, an overrun journal, a journal that is not one, a journal that cannot be appended (all with the watcher armed and deaf), a create half a millisecond after a write (every OS), a ring that wraps in both catch-ups (`Locked`, `journal.fallbacks` 2, `journal.retries` 1, no comment written, then one comment).

**FSEvents probe (macOS, 8 busy threads, real notifications, 120 rounds, an in-place same-size edit of the touched node, an outside create of a colliding name, an in-place rename of a sibling).** No injected edit escaped `validate_reads`: 0 of 120 writes went through on stale state. The probe code is deleted.

**Deviations and flags.**
- `forced reread of the read set` is kept as specified (measured in step 5).
- `poll_gap` ends a pass without a gap when the watcher is not armed after a catch-up: an unarmed watcher reports a gap for ever; what the write reads is reread and a create or delete moves a directory stat. A git move now sets `verify_pending` only together with a watcher loss, as before; a move alone runs the node walk.
- A catch-up that found a change the journal never recorded deletes `.rdm/journal` under the retaken lock (`forget_journal`): the append the write is about to make would otherwise refresh the header's directory stats and hide the outside change from every other handle. A recovery does the same when the header's stats differ from the disk's before it appends.
- A refused batch whose create collides after the lock was taken now deletes what it created, appends it to the journal and removes its intent record (`Store::take_back`); the old code left the first create and an intent record a recovery could never finish.
- `oracles.proptest-regressions` is outside my globs, so the shrunk case `Outside(SecondRoot)` then a create (the refused-batch rollback and its recovery) is not recorded there; it passes three times at 2000 cases. `Store::poisoned` is a field since round 2 (see below): an append that fails sets it, and the next that works drops the journal first.
- `Entries::deaf` and `CachedCampaign::deafen_watch` (test-support) in `cache.rs`, beyond `poll_gap`: the guards need an armed watcher that hears nothing.
- A directory that appears (`_comments` on the first comment, `.rdm/intent`) raises a watcher `Gap::Directory` in every other handle, which takes one catch-up and drops the journal. Once per campaign; the tests create them first.
- `op_cost`: the benches now hold an empty git repository (so the git move row has a stamp), and `EXPECTED_ALLOC` is a new table.
- `crates/rdm-bench/analysis/rdm_analysis/simulate.py` still names the removed spans `run.clone`, `run.check_whole`, `run.write_through` and `run.read_touched` (synthetic data, not mine).

**Round 2 (after the verifier failed the leaf): findings 1 to 8, commits 0f275fad, 8935e910, 99bbf3c7, 2634dc9a, f378fa04, bf9de864, d6c16f5d, 40644d21.** Fixed: the journal catch-up rereading nothing (the logical names the journal gives are converted by `RecordKind::from_logical` in `validate_reads`; one that is not logical is a `Gap`), the O(n) rebuild under the lock on its three paths, the silent poisoned journal, the NTFS wait before every baseline stat, the flaky `lock-trace` guards, the surviving mutants, the take-back hypothesis (it held: a refused write stamped the outside file into the header) and the leftovers. Not started, by instruction: the performance findings.
- `validate_reads` answers `Validated::Stale` when the files it read left the views behind the entries, and the plan loop does the same when the sibling it reads for a rebalance differs; both go through `Store::catch_up` (record the position, release, rebuild, retake, repeat once, then `Locked`). A stale rebuild is not counted as `journal.fallbacks` (the journal could say what changed); only its refusal is counted as `journal.retries`. The plan loop's stale path has no dedicated guard: it shares `catch_up` with the validation, which is guarded; a test needs a rebalance that renumbers a sibling edited in place, which I did not build.
- `migrate_publish_form` on macOS is one-time, pre-existing and O(n) under the lock; left as is.
- `refresh_for_write` for a batch that presents `expected_tree_rev` stays under the lock (E5), as before.
- `journal.fallbacks` and `journal.retries` are counted on the `Store` (`Store::journal_counts`, `lock-trace`) and in the process total, which the bench reads; the lock role counters stay process-wide (no guard reads them). `COUNTED` is gone; `read_set` under `lock-trace` passed 20 of 20.
- `settled_dir_stats` (store.rs) waits out the NTFS tick before the baseline stat of `Store::open`, of `validate_reads`, of the catch-up and of `journal_append`; the recovery's comparison of the header with the disk is not settled (a comparison, not a baseline). The decision is `within_tick`, the loop `dir_stats_after_tick` with the clock and the pause injected.
- `take_back` now appends as a write that met an outside change (it drops the journal first): the collision proves one. It no longer takes `outside`.
- `Entries::lose_watch`/`CachedCampaign::lose_watch` (test-support, cache.rs): a deaf watcher reports one loss at the next write. The `Spy` of `read_set.rs` calls its hook on `list_dir` too and can refuse a write.
- The op-cost table has 20 rows (the whole-cost twin of the other-writer row, expected-red for `derived_views`).
- `oracles.proptest-regressions` is outside my globs and was left as the runs rewrote nothing of it (restored after each mutant run).

## 3. Step 5: the per-leaf probe (Mac, dlb2, bic-msi), 2026-12-20, head 67d1d97f

**So what.** The stages this leaf owns dropped as R01 §4 says on the Mac: a replace costs 21.4 ms attributed at 1.6k and 229.7 ms at 16k before, and 1.47 ms and 2.75 ms now, and every write cell lands within 1.0 to 7.9 ms apart from batch of 100 (the snapshot's per-warning cost, `snapshot_layout4`'s). Four things did not go as designed and the coordinator should read them before the merge: (1) `run.commit` still grows about linearly with the campaign (0.13 ms at 1.6k, 1.32 ms at 16k, for a replace); (2) on bic-msi the fixed write cost did not drop (replace 108.2 to 87.2 ms median, all of it from removed O(n) stages; intent, publish and lock are the same or worse, the file operations per write are identical to the baseline, and `journal.append` adds 7 to 9 ms); (3) eight of the twelve write cells fail the harness's system-call signature on a real run, because a write now rereads its whole read set and the cells' read ceiling is the old path's; (4) `seams.py` does not pass on the profile-on probe. For `derived_views`: a stat is 7 to 10 times cheaper than a reread of the same file on the Mac and 4 times on dlb2 (Python probe), and 3 times cheaper inside the engine on bic-msi; it saves up to a fifth of a cheap write on the Mac and about 2 % of one on Windows (tables 3 and 4).

**What was run.** Mac: `rdm-bench matrix --host mac --grid write_leaf_probe` (priced first by `budget.py --emit-grid --grid write_leaf_probe --probe-runs 3`: Mac 5 m 18, dlb2 4 m 01, bic-msi 13 m 05, all inside their caps; Mac actual 2 m 46, bic-msi actual 7 m 47), release, profile on, 24 cells (12 write paths at 1.6k and 16k, history 10), n = 3, origin real, built from 67d1d97f3ce8 into a private target directory. Masters are the shipped ones (generator g1e2fdc9d80265a58). No Mac sleep or wake in the window (19:35 to 19:38, `pmset -g log`). Mac load average 1.4 to 2.3, bic-msi `cpu_busy_pct` at most 14.8.
- **A first run of the unmodified harness failed 36 of 72 runs on the system-call signature** (finding 3 below): 8 of the 12 write cells have no kept run, and one more run was excluded by a watcher timeout. The numbers below come from a second run of the same grid, same commit, with one scratch-only change in a copy of the tree: `ceiling_for_reads` in `crates/rdm-bench/src/cells/mod.rs` no longer fails a write that reads more than the old path (72 of 72 runs kept, `signature_ok` 1). No file of the worktree was touched; the same patched binary ran on bic-msi (36 of 36 kept). Both datasets are probes and carry no claim.
- **`gain_table --per-stage` was not used**: it needs a manifest per dataset and a probe produces none. As in the `revisions` leaf, `stages.csv` medians are compared directly: per cell, the median over runs of the span's exclusive time (summed over tracks) divided by that run's `store.run` hits, against `baseline/mac` (profile-on rows, same cells) for the Mac and `baseline_v3/bicmsi` for Windows. Per-write is used because writes per run differ (the baseline took 1 to 4 on the slow cells, now 10).
- Stage names: `run.clone` is now `run.rollback`, `run.check_whole` is `run.check_scoped`, `run.write_through` is `run.commit`, `run.read_touched` is `run.validate_reads`; `rev.tree_rev` and `snapshot.tree_rev` give way to `rev.delta`.

### Table 1: every stage of a replace, ms per write (Mac)
| Stage | 1.6k before | 1.6k now | 16k before | 16k now |
|:--|--:|--:|--:|--:|
| `sync_kind` (the node check under the lock) | 13.14 | gone | 145.08 | gone |
| `run.apply` | 3.12 | 0.04 | 44.63 | 0.04 |
| `run.clone` to `run.rollback` | 1.54 | gone | 15.00 | gone |
| `run.write_through` to `run.commit` | 0.81 | 0.13 | 8.92 | **1.32** |
| `snapshot.tree_rev` | 0.50 | gone | 5.15 | gone |
| `rev.tree_rev` | 0.45 | gone (`rev.delta` under 0.01) | 4.23 | gone |
| `run.plan` | 0.31 | 0.00 | 4.53 | 0.01 |
| `run.publish_snapshot` | 0.46 | 0.39 | 0.49 | 0.46 |
| `apply_plan.publish` | 0.37 | 0.29 | 0.39 | 0.29 |
| `apply_plan.intent` | 0.31 | 0.19 | 0.39 | 0.18 |
| `lock.acquire` | 0.16 | 0.15 | 0.19 | 0.15 |
| `store.run` (exclusive) | 0.14 | 0.11 | 0.45 | 0.12 |
| `run.check_scoped` (was `check_whole`) | under 0.01 | under 0.01 | under 0.01 | under 0.01 |
| `run.validate_reads` (was `read_touched`) | 0.003 | 0.037 | 0.011 | 0.034 |
| `journal.append` (new) | | 0.05 | | not listed (under 0.05) |
| **attributed total** | **21.4** | **1.47** | **229.7** | **2.75** |

### Table 2: the renamed stages and the totals, every write cell, ms per write (Mac, before to now)
| Cell | n | rollback | commit | validate_reads | apply | sync_kind | total |
|:--|--:|--:|--:|--:|--:|--:|--:|
| replace | 1.6k | 1.54 to 0 | 0.81 to 0.13 | 0.003 to 0.037 | 3.12 to 0.04 | 13.1 to 0 | 21.4 to 1.47 |
| replace | 16k | 15.0 to 0 | 8.92 to 1.32 | 0.011 to 0.034 | 44.6 to 0.04 | 145 to 0 | 229.7 to 2.75 |
| create | 1.6k / 16k | 1.56 / 13.8 to 0 | 0.80 / 8.47 to 0.14 / 1.45 | 0.005 / 0.016 to 0.047 / 0.056 | 3.06 / 43.4 to 0.02 | 12.9 / 143 to 0 | 21.2 / 224.6 to 1.64 / 3.30 |
| move | 1.6k / 16k | 1.52 / 15.7 to 0 | 0.77 / 8.97 to 0.14 / 1.33 | 0.005 / 0.019 to 0.046 / 0.061 | 3.04 / 44.8 to 0.01 / 0.02 | 12.9 / 145 to 0 | 21.1 / 231.9 to 1.87 / 3.20 |
| move_dir | 1.6k / 16k | 1.55 / 15.9 to 0 | 0.78 / 9.06 to 0.13 / 1.33 | 0.007 / 0.023 to 0.032 / 0.033 | 3.04 / 44.7 to 0.01 | 13.0 / 144 to 0 | 21.1 / 230.0 to 1.50 / 2.87 |
| rename_dir | 1.6k / 16k | 1.57 / 16.2 to 0 | 0.79 / 9.29 to 0.13 / 1.32 | 0.006 / 0.019 to 0.030 / 0.032 | 3.03 / 45.0 to 0.00 / 0.01 | 13.1 / 144 to 0 | 21.2 / 230.8 to 1.57 / 2.72 |
| comment | 1.6k / 16k | 1.43 / 15.5 to 0 | 0.64 / 7.24 to 0.03 / 0.19 | 0.003 / 0.010 to 0.024 / 0.025 | 0.01 to 0 | 12.3 / 143 to 0 | 15.6 / 173.8 to 0.83 / 0.96 |
| delete_subtree_10 | 1.6k / 16k | 1.64 / 15.6 to 0 | 1.04 / 10.1 to 0.32 / 2.40 | 0.022 / 0.065 to 0.049 / 0.080 | 3.28 / 44.3 to 0.04 / 0.05 | 13.2 / 143 to 0 | 22.8 / 230.2 to 2.85 / 5.87 |
| batch_1 | 1.6k / 16k | 1.47 / 15.8 to 0 | 0.77 / 9.08 to 0.14 / 1.32 | 0.003 / 0.011 to 0.034 / 0.033 | 3.03 / 44.4 to 0.04 | 12.9 / 144 to 0 | 20.9 / 229.8 to 1.44 / 2.75 |
| batch_10 | 1.6k / 16k | 1.56 / 14.1 to 0 | 1.04 / 8.93 to 0.30 / 1.50 | 0.011 / 0.023 to 0.115 / 0.125 | 29.4 / 408 to 0.35 / 0.36 | 13.4 / 143 to 0 | 52.6 / 593.3 to 6.31 / 7.91 |
| batch_100 | 1.6k / 16k | 1.63 / 15.3 to 0 | 3.11 / 10.8 to 1.89 / 3.10 | 0.095 / 0.145 to 0.969 / 0.993 | 289 / 4048 to 3.4 / 3.6 | 13.1 / 142 to 0 | 398.5 / 4277 to 173.7 / 147.1 (see below) |
| dryrun_batch_10 | 1.6k / 16k | 1.39 / 14.1 to 0.05 / 0.06 | n/a | 0.011 / 0.024 to 0.116 / 0.115 | 29.2 / 423 to 0.34 / 0.35 | 12.5 / 144 to 0 | 44.8 / 595.9 to 1.01 / 1.00 |
| refused_batch_10 | 1.6k / 16k | 1.39 / 15.6 to 0.05 / 0.06 | n/a | 0.014 / 0.040 to 0.136 / 0.146 | 29.1 / 413 to 0.34 / 0.34 | 12.3 / 145 to 0 | 44.0 / 581.6 to 1.33 / 1.42 |

`run.check_scoped` is under 0.001 ms in every cell (batch_100: 0.001). Dropped as designed: `sync_kind`, `run.apply`, `run.clone`, `rev.tree_rev`, `snapshot.tree_rev`, `run.plan`, `run.rollback` (now only on a refusal or a dry run, 0.05 ms), `store.run`. The `load_file.read` of a move rose from 0.07 to 0.36 ms and of a refused batch from 0.18 to 0.45 ms: the forced reread of the read set (table 3).

### Table 3: `run.validate_reads` (Mac, microseconds of the span's inclusive time per write; "files" is `load_file.read` hits per write, the read-set size; worst is the largest single call of 30, the nearest to a p99)
| Cell | files | 1.6k p50 (us) | 1.6k worst (us) | 16k p50 (us) | 16k worst (us) |
|:--|--:|--:|--:|--:|--:|
| replace | 1 | 75 | 114 | 67 | 85 |
| comment | 1 | 60 | 118 | 60 | 84 |
| batch_1 | 1 | 69 | 97 | 67 | 87 |
| move_dir, rename_dir | 5 | 157, 161 | 264, 268 | 132, 131 | 183, 177 |
| create | 8.5 | 226 | 376 | 223 | 342 |
| batch_10, dryrun_batch_10 | 10 | 302, 288 | 506, 412 | 315, 284 | 516, 404 |
| delete_subtree_10 | 16.5 | 398 | 697 | 387 | 653 |
| move | 23 to 24 | 483 | 725 | 508 | 560 |
| refused_batch_10 | 31 to 33 | 668 | 849 | 753 | 875 |
| batch_100 | 100 | 2710 | 3070 | 2740 | 3361 |

The p50 is the median over runs of a run's mean per call, the worst is the largest of 30 calls (3 runs of 10), so neither is a true percentile over many calls; both are flat in the campaign size (1.6k against 16k) and linear in the files read: about 27 us per file at batch of 100, a fixed 45 to 60 us for the three directory stats and the journal position. It is 2 to 5 % of a one-file write, 25 to 50 % of a move, a dry run or a refusal (which do nothing else), and under 2 % of a batch of 100.

### Table 4: the cost of a stat of the same files, against a reread
Python probe (`os.stat` and open-read-close of a random sample of the shipped master's record files, 30 repeats, warm; 1.6k and 16k masters agree), per file:
| Host | stat | reread (open, read) | ratio | stat of 1000 files, p50 / p99 |
|:--|--:|--:|--:|:--|
| Mac (APFS) | 1.6 to 2.1 us | 15.5 to 19.4 us | 8 to 10 | 1.6 ms / 3.7 ms (1.6k), 2.1 ms / 5.1 ms (16k) |
| dlb2 (ext4) | 1.0 to 1.1 us | 4.5 to 4.8 us | 4 to 4.6 | 1.1 ms / 1.2 ms |
| bic-msi (NTFS, Falcon on) | 19 to 22 us | 94 to 99 us (n up to 100); 463 to 850 us at 1000 files | 5 | 21 ms / 34 ms (1.6k), 22 ms / 26 ms (16k) |

Inside the engine, from the probe's own spans (`load_file.*` exclusive per file, cells create, move, batch, refused at 1.6k): Mac stat 2.0 us, read 15.2 us, digest 0.3 us; bic-msi stat 275 us, read 734 us, digest 1.5 us. Windows' engine figures are 10 to 14 times the Python ones: a first touch of a file under Falcon against the probe's warm repeats, so the engine's are the ones that apply. dlb2 was not run through the matrix (the brief asked for the stat cost only).

What this decides for the `derived_views` gate: replacing the forced reread by a per-file stat would save, per file, about 13 us on the Mac, 3.5 us on dlb2 and 0.46 ms (engine) on bic-msi. That is 0.35 ms of a 1.9 ms move on the Mac (18 %), 0.6 ms of a 1.3 ms refused batch (45 %), 0.03 ms of a replace (2 %); on bic-msi 10 files of a create save about 4 ms of an 81 ms write (5 %), and a replace under 1 %. The Mac's cheap writes and the refusals are where it matters; Windows is dominated by its fixed cost (below).

### Table 5: bic-msi, replace at 1.6k, ms per write (`baseline_v3/bicmsi` against now; the create cell, whose I/O spans are stable to 5 %, in the last column)
| Span | before | now | change | create before to now |
|:--|--:|--:|--:|--:|
| `apply_plan.publish` | 18.41 | 22.85 | +24 % | 17.70 to 18.42 |
| `run.publish_snapshot` | 16.33 | 18.49 | +13 % | 17.91 to 16.05 |
| `apply_plan.intent` | 11.48 | 13.20 | +15 % | 10.53 to 10.06 |
| `lock.acquire` | 7.56 | 11.51 | +52 % | 7.94 to 7.94 |
| `run.apply` | 18.71 | 0.45 | gone | 19.01 to 0.17 |
| `run.rollback` | 11.27 | gone | | 11.74 to gone |
| `run.commit` | 6.99 | 2.46 | -65 % | 7.34 to 1.97 |
| `snapshot.tree_rev` + `rev.tree_rev` | 5.50 | gone | | 5.97 to gone |
| `run.plan` | 2.25 | 0.03 | | 2.31 to 0.02 |
| `journal.append` (new) | | 9.12 | | 7.34 |
| `run.apply_plan` exclusive (new) | 0.01 | 2.53 | | 2.44 |
| `run.validate_reads` exclusive | 0.04 | 2.11 | | 1.81 |
| `journal.catch_up` (new) | | 0.94 | | 0.64 |
| `run.tick_wait` (new) | | 0.63 | | 0.70 |
| **attributed total** | **105.9** | **91.2** | | 109.4 to 80.9 |
| run median (runs.csv) | 108.2 | 87.2 | -19 % | 109.1 to 78.5 |

Run medians of the other cells (before to now, ms): create 109.1 to 78.5, comment 58.3 to 49.1, batch_1 111.5 to 80.0, move_dir 105.7 to 75.8, rename_dir 106.6 to 79.6, move 101.5 to 95.6, dry-run batch 231.5 to 58.9, refused batch 237.6 to 47.5, batch_10 408.9 to 215.8, batch_100 3284 to 2129, delete_subtree_10 130.9 to 159.7. The last is a loaded cell: every span of it, `lock.acquire` included, ran 1.5 to 2 times its baseline, so it is not read. The replace cell's lock and intent increases are in the same noise band (create's are not).

**Reading it.** The 15 to 30 ms bic-msi gained are the removed O(n) stages (`run.apply`, `run.rollback`, `run.commit`, the revision folds, `run.plan`); the I/O the gate names (publish, intent, lock) did not move for create and rose for replace, and this leaf added 7 to 9 ms of `journal.append`, 2 ms of `validate_reads`, 2.5 ms of unspanned work in `run.apply_plan`, 0.6 to 0.9 ms of `journal.catch_up` and 0.6 to 0.7 ms of tick wait. So the "fixed write cost owned here" is not reduced, and the file operations behind it were not touched.

### Table 6: file operations per write on bic-msi (replace at 1.6k, durability process, counted from `CountingFs` over the run and, for the lock, from `lock.rs`, which calls `std::fs` and is not counted)
| Phase | creates (dirs / files) | writes | flushes (calls, no-ops at tier process; `sync_dir` is a no-op on Windows at every tier) | renames / links | deletes | other |
|:--|:--|--:|--:|:--|--:|:--|
| intent (begin and complete) | 2 `create_dir_all` / 1 temp file | 1 | 1 `sync_file`, 3 `sync_dir` | 1 rename | 1 | 1 read (existence check) |
| publish (two effects: a put and a create) | 4 `create_dir_all` / 2 temp files | 2 | 2 `sync_file`, 4 `sync_dir` | 1 rename, 1 hard link | 1 (the temp name after the link) | none |
| lock (`acquire` and release) | 1 `create_dir` (exists), 1 `create_dir_all` / 1 lock-file open, 1 temp file for the holder record | 1 | 0 | 1 rename | 1 (holder record) | 1 `LockFileEx`, 1 `UnlockFileEx` |
| the write in all | 6 `create_dir_all` | 3 `write_new` | 3 `sync_file`, 7 `sync_dir` | 2 rename, 1 `hard_link` | 2 `remove_file` | read 3 (5 before), `list_dir` 2, stat 14 (5 before) |

The whole-write row is `CountingFs` and is identical to `baseline_v3/bicmsi` in every method except read (5 to 3) and stat (5 to 14: the three directory stats, the journal's stats, the tick wait's stats). The split by phase is from the code (`intent::begin/complete`, `apply_plan`, `Lock::acquire_as`) and adds up to those totals. Create: the same but read 10.5, stat 22.5. These counts are constant in the campaign (op_cost holds them); none was removed by this leaf. By contract: the intent is what lets recovery finish a batch of two or more effects; the temp file and rename make each file whole or absent; the hard link is how a create refuses to replace a name. The lock's holder record (about 4 of the lock's ~9 calls: directory, temp file, rename, delete) is advisory and best effort in the code (`let _ = atomic_replace`), so it is the one group no crash-safety contract asks for; whether to drop it is the coordinator's.

### Table 7: the NTFS tick wait (bic-msi, `run.tick_wait`, option B)
230 spans over 10 write paths (every write on Windows enters it; a dry run does not). Per call: p50 (median of run means) 0.70 ms, mean 0.87 ms, smallest 0.21 ms, largest 3.2 ms (the p99 of 230 calls is about 3.0 ms, from run maxima: 2.4 to 3.2 ms in the five cells with the largest). It is 0.7 to 1.2 % of a write, against a 170 ms hold line. How often it slept cannot be counted from the spans (no per-call counter): a call that does not sleep costs 0.2 to 0.55 ms (three stats on Windows), the mean is 0.87 ms and each sleep adds at least 1 ms, so it slept in at most about 35 % of writes, probably 15 to 30 %.

### Findings for the coordinator (what did not drop, or broke)
1. **`run.commit` is not O(touched).** Replace 0.13 ms at 1.6k to 1.32 ms at 16k, comment 0.03 to 0.19, batch_10 0.30 to 1.50, create 0.14 to 1.45: about a tenfold rise for a tenfold campaign, with the campaign and state visit counters of op_cost constant. It also grows on a replace and a comment, which move nothing in `EXPECTED_SHIFT`, so it is not only the sorted tables' memmove. Cause not found (no instrumentation inside `commit`); candidates are a copy of a campaign-sized table when a snapshot still shares it, and a walk the counters do not see. It is now the largest stage left at 16k (48 % of a replace).
2. **bic-msi's fixed write cost is not lower** (table 5), and the file operations are unchanged (table 6). The leaf's gate ("report the change in the three spans") is a report, and the report says: no gain, and `journal.append` plus validation added 11 ms.
3. **The harness signature rejects eight write cells.** `ceiling_for_reads` holds a write's `read` calls to the old path's: create 3 to 4, delete_subtree_10 13 to 14, move_dir and rename_dir 4 to 5 against 7, move 4 against 25 or 26, refused batch 12 against 32 to 34, on the first write. The forced reread of the read set (the deviation this report flags) is what reads more. `bench_cells`' model needs a new ceiling before the after-A matrix, or those cells yield no data. The harness worked as designed; no product change is implied.
4. **`seams.py` fails on this probe**, `python3 -I seams.py --data <probe> --cells <probe grid> --host mac`: `check_names`, `check_units` and `check_take_shape` PASS; `check_calls` fails for the dry-run and refused cells (`load_file.stat` hits are 100 or 320 or 340 where `CountingFs` counts 130, 350 or 370: the three directory stats of `validate_reads` are an `Fs` call with no `load_file.stat` span, 3 per write); `check_stage_sites` fails on `snapshot.diagnostics_edit`, which is in `span_sites.rs` as a tuple rustfmt broke over four lines, which the check's line match does not see. The other failures (no window cell, no build-off path at two sizes, `check_today`, `check_data`, `check_analysis_runs`) come from running it on a probe grid that has none of the study's other cells; the baseline's seams runs used its full grid. Either the three stat calls get their own span or `check_calls` learns them; either is a change outside this leaf.
5. **batch_100 `run.publish_snapshot` is 114 to 140 ms per write**, against 21 and 61 before, with the baseline's writes per run at 1 to 3 and now 10: each write adds 100 nodes whose warnings the publish decodes (`snapshot_layout4`'s cost), so a run of 10 averages over a larger campaign. Not this leaf's; not comparable with the baseline on writes per run.
6. **Not read**: Windows delete_subtree_10 (loaded), and the Mac probe's `load_file.read` rise on move and refused (table 3 explains it).

### Made and removed
- Mac, in `/private/tmp/claude-501/s/543988991217/scratchpad/ew_probe/`: a target directory (release, profile on), two shipped masters cloned with `cp -c` (1.6k and 16k, history 10), the run copies the matrix made, the unmodified and the scratch-patched trees and binaries, the CSVs and logs. All deleted at the end; only tables are kept, here.
- dlb2: `~/ew_statcost.py`, run and removed; nothing else.
- bic-msi: `ew-src`, `ew-target`, `ew-run`, `ew-src.tgz`, the build and run scripts and logs, `rdm-bench-ew-on.exe`, `ew-statcost.py`, and the working copy `wp-home\work\n1600-h10-...` with its `.method` file; the two build launches that died with their ssh session left only the partial target, also removed. `wp-home\masters` (30 entries) and every `gen16k*` untouched (read for the stat probe only); free space back to 348.2 GB.

## 4. Round 3 (finish) and round 4: design (written before the code)

**So what.** A write's read set stops being read from the disk. Under the lock it drains its own handle's watcher and rereads the files that drain names, beside the journal's names. The cost is O(changes), whatever the width of the parent. On macOS the write first waits, before the lock, for the marker barrier on that same watcher, so the drain sees every outside edit made before the call. A gap of any kind (overflow, a record directory that came or went, a watcher error, a barrier timeout) goes to the existing catch-up off the lock.

| Piece | Where | Rule |
|:--|:--|:--|
| Drain names | `write.rs` `validate_reads`, `cache.rs` `Entries::reread_reported` (shared with `revalidate_notified`) | After `poll_gap` (the drain), reread the names it kept; no forced reread of the read set |
| Unarmed watcher | `validate_reads` | A watcher that cannot vouch (a gap still standing after the catch-up) keeps the forced reread of the read set, as today: the only O(k) path left, and only when the OS gives no events |
| Barrier | `watch/macos.rs` `Backend::await_marker`, `Shared::arrived: Condvar` paired with the `reported` mutex; `Watch::barrier` called by `Store::run` before `take_writer` | The wait ends on the stream thread's `notify_all`, not a 2 ms poll. Timeout (10 s) or marker failure raises `Gap::Error` on the watcher: the drain then sends the write to the catch-up |
| Marker | empty dot-directory in the root | `Reported::entry` raises a gap only for record-directory names, so other handles ignore it |
| E5 | `run` | `expected_tree_rev` no longer calls `refresh_for_write` under the lock; the barrier-then-drain path serves it. `refresh_for_write` stays for the full snapshot publish only |
| `delivery` feature | `watch/mod.rs` | macOS barrier is product code; the polling `await_delivery` of Linux and Windows and `CachedCampaign::await_delivery` stay behind `delivery` (tests, bench) |

Guards (each red before the fix, or with the mutant named in section 5): the drain comes after the barrier on the same watcher (mutants: no barrier; barrier after the drain), the parent's view comes from that drain (the name-collision guards), a barrier timeout or a gap falls back to the catch-up (`journal.fallbacks`), a second handle's marker leaves the reported set unchanged, an outside child process rewrites a sibling in place. Round 3 leftovers: S1 `run.commit` (found and fixed or priced in section 5), G-a (guard of the plan's stale branch), the `migrate_publish_form` paragraph.

## 5. Round 3 (finish) and round 4: result

**So what.** On every OS a write now rereads only the files its own watcher and the journal name, so its cost no longer depends on the width of the directory it writes in, and macOS pays for that with one wait before the lock: 7.9 ms on a 16k-node campaign, a constant (report 05's tau, about 11 ms per write, independent of n and k). The write's own latency on the Mac rises from 3.4 and 2.8 ms to 12.3 and 12.5 ms, almost all of it that wait; the time the writer lock is held does not move (about 10 ms at p50, set by the O(n) sorted-table insert that `derived_views` owns). One thing is not closed: on Windows the op-cost guards still need a platform rule (section 5.5).

### 5.1 Round 3 items

| Item | Status | Commit |
|:--|:--|:--|
| S1 `run.commit` grows with n | Cause found, not this leaf's. `entries.wrote_amendment` (`Table::put` in `cache.rs`, a sorted `Vec` insert, `VisitKind::Shift`) costs about 2.0 ms of every 16k replace; the rest of `commit` (revisions, restructure, reverse, ops, encode, decode) is under 0.2 ms. `cache.rs` outside `poll_gap` is `derived_views`'. Priced: about 2 ms of a 3.4 ms write before round 4 | none (priced) |
| S2 `journal.append` +7 to 9 ms on bic-msi | The second open is gone and the append takes its position from itself. Re-measure: see 5.6 | `f66ddfff`, `563feea4` |
| S3 lock holder record in place | done | `b933b1cf` |
| S4 each directory made once per handle | done | `8bbe4efd` |
| S5 bench held a write's rereads to the read set | superseded: the bench no longer holds reads (5.4); the restatement of the read set it added is deleted | `b5dde558`, `72c6c59e`, `3c093e24` |
| S6 spans for the directory stats, a span tuple rustfmt split | done | `aa6361df`, `b406272d` |
| G-b a journal name that is no record file is a gap | done, guarded | `c6402969` |
| name collisions through the (parent, name) index | done | `ee801840` |
| rustfmt | done | `4fc45016` |
| G-a guard for the plan's stale branch | not built, and the branch is not reached: an assert on it, run across the whole engine suite with `test-support` and `lock-trace`, never fired. By construction it cannot fire either: `read_set` already holds the parent's children, which are what a rebalance renumbers. It stays as the fail-safe for a put the set missed; the `read_set` doc said the opposite and now says why (`92e60e86`). Removing it is a one-line decision for the coordinator; it costs a filter over the plan's puts per write | `92e60e86` (doc) |
| `migrate_publish_form` paragraph | below | none |

**`migrate_publish_form` (`write.rs`, macOS only).** Under the writer lock a handle's first write checks one marker (a `symlink_metadata`, not an `Fs` call, so no row of a write's signature). If the store lacks the marker it republishes every record file by replace-by-rename of its own bytes (so each gets a new inode, which macOS needs to report a later unlink), syncs each directory once, and writes the marker last. That is O(files) once per store, not per write: the flag `publish_form_seen` ends the check for the handle, and the marker ends it for the store. A store written by this engine from the start has the marker; only a store an older engine made pays, once, on its first macOS write, with the lock held.

### 5.2 Round 4: what changed

| Piece | Commit |
|:--|:--|
| A node is placed by the neighbours at its end of the sorted children (`bounds`, O(log k)), not by a listing of every sibling | `a0862c2c` |
| The barrier before the lock (macOS), the drain and the reread of only the named files (every OS), `Condvar` wake-up, a timeout is a gap | `5500a543` |
| Docs: `lock.rs` module doc, `store.md` (the node check under the lock goes with E5's amendment) | `dedd92dc` |
| The bench holds a write to its stats and listings, not to its reads | `72c6c59e` |
| `op_cost` settles the watcher before it measures (three commits, 5.5) | `b7cfe1e5`, `288096a0`, `f4271a49` |
| rustfmt, the wide-row comment, the read-after-outside-change row | `60c0f317`, `6fcf4f8d`, `868fd15f` |
| The read-set restatement of the cells deleted | `3c093e24` |

The `delivery` feature stays defined and nothing in the product uses it any more: the macOS barrier is product code. It still gates `Watch::await_delivery` on Linux and Windows and `CachedCampaign::await_delivery`, which the tests and the bench call.

### 5.3 Guards, and the mutant that makes each red

| Guard | Mutant (restored afterwards) | Red |
|:--|:--|:--|
| a write sees an edit in place made just before the call; a sibling renamed in place by another process is a name collision; a barrier that times out goes through the catch-up and still sees the edit | no barrier | 3 |
| the same | the barrier after the drain | 3 |
| a watcher loss or a git move goes through the node check | the drain before the barrier | 1 |
| the timeout test | a timeout that is not a gap | 1 |
| the name-collision guards | the names not reread | 2 |
| `the_barrier_wakes_when_the_stream_reports_its_marker` | no `notify_all` | 1 |
| `another_handles_marker_leaves_the_reported_set_unchanged` | the root arm a gap on any directory | 1 |
| `a_placement_in_a_wide_directory_visits_no_sibling` | `Last` by a full filter scan: State 109 against 15 949 | 1 |

The outside-writer guard runs a child process that rewrites a sibling in place; it passes on the Mac, on Linux (dlb2) and on Windows (bic-msi).

### 5.4 Mac, 16k nodes, history 10, 5 runs of 10 writes, release (before is `4fc45016`, after is the round-4 head; the machine was busy, load average 3.0 to 3.6 before and 3.3 to 4.7 after)

| Cell | Before median (p95) ms | After median (p95) ms |
|:--|--:|--:|
| `write_create_process` | 3.43 (4.01) | 12.33 (15.64) |
| `write_replace_process` | 2.75 (3.21) | 12.52 (14.05) |

The mean `run.barrier` span is 7.9 ms per write, 64 % of the after latency; the rest of the rise (about 1 ms) is within the noise of the higher load. 30 reader processes and 4 writers (`conc_procs_p30_w4`, load 4 to 23, noisy), accepted writes only: hold p50 10.03 to 10.52 ms, hold p99 48.3 to 39.4 ms; wait p50 0 in both, wait p99 48.5 to 43.4. So the hold is unchanged: it is the sorted-table insert (S1), not the validation.

**The wide rows.** In `op_cost` the file system and State counts of a create and a move into a wide directory are now constant from 160 to 16 000 siblings (create State 5, move State 11). The campaign visits still grow by about 14 (the log term of `rdm-schema`'s children index) and the allocations still grow (`snapshot_layout4`), so the two `EXPECTED_OPS` rows "create in a wide directory" and "move into a wide directory" stay Red; a comment on them says why.

**The bench no longer holds reads.** A write's `read` count is the number of changes made outside it that its watcher names, and the cells' `prepare` makes some (their stamps), so it is not a function of the cell's shape and a ceiling on it failed small campaigns. The bench holds stats and listings to the full path's counts; that a write reads no sibling is held where the changes are known, by `read_set` and `op_cost`.

**Bench tests that fail on this Mac, not in write-path code and not this leaf's.** At `4fc45016`, `cargo test -p rdm-bench --test cells --test generator` gave 18 failed tests (20 lines with the summaries): the cost table has no row for macos, the counting-fs test (stat 4 against 1), `cold_open` stat 2080 against 2083, the k-rule, the writers' window, and the sharded-master tests. After round 4: 7 failed, then 6 after the dead code went (`counting_fs_counts_the_stores_calls_through_options_fs`, `the_cold_open_runs_in_a_session_of_its_own`, `the_k_rule_decides_after_the_first_iteration`, `every_write_of_a_window_of_writers_...`, `signature_of_every_cell_holds_on_a_small_campaign` (only `cold_open`, as at baseline), `sharded_master_opens_cold_with_no_diagnostics`). Every write cell's signature now passes.

### 5.5 Windows (bic-msi): what the guards found

- **Baseline failure, now fixed.** `a_watcher_loss_or_a_git_move_sends_the_write_through_the_node_check` failed at `4fc45016`: Windows gives a stat no change time (`FileStat::ctime` is `None`), so an in-place edit that restores size and modification time leaves a node check nothing to see. The test now moves the modification time on Windows, the one signal that platform has. This is a platform limit, not a defect of the check.
- **`op_cost` is timing-sensitive on Windows and was made not to be.** Two causes, both in how time reaches the count, neither a function of the campaign's size: (1) the watcher delivers an op's events late, so a write measured right after the previous op rereads them (one stat each): `settle` now waits until the watcher has been quiet for 500 ms on Windows (50 ms elsewhere), reading until it is; (2) the tick wait (`run.tick_wait`, NTFS only) stats the three record directories again after each 1 ms pause, so the stats of a write depend on how soon after its last effect it stats: `store::tick_pauses()` (a thread-local counter, `test-support` only) gives the pauses and the guard takes 3 stats per pause out of the count, in the unlocked and the lock-held measures.
- Result at the final head (`92e60e86`): `op_cost` 12 of 12 and `read_set` 17 of 17 passed in four full runs in a row (one with `notify`; three repeats), and `lib`, `cache`, `oracles`, `watch_removals` and `notify` passed. The runs before the tick normalization failed one `op_cost` row each time (a different row each run, stat 12 against 9, or 14 against 17), which is how the cause was found.

### 5.6 Remote runs and what is pending

- **Linux (dlb2), final head:** `lib` 38, `notify` 9, `cache` 4, `op_cost` 12, `watch_removals` 18, `read_set` 6 groups: all passed.
- **macOS:** `op_cost` 10 of 10 repeats on the head before the tick normalization (that change is in the test and under `test-support` only); `read_set` 20 of 20 under `lock-trace`; the workspace passes except the six `rdm-bench` tests of 5.4.
- **Not measured: S2.** The `journal.append` cost on bic-msi (Table 5) needs a release `rdm-bench` build with `profile` and a 1600-node matrix run there; it was not done, so the leaf makes no claim about it. The second open of the journal is gone by construction; the effect on NTFS is to be read from the after-A matrix.
- **Hygiene:** `hygiene.py engine_write` fails only on ownership of `crates/rdm-bench/src/cells/write.rs` (18 lines in two earlier-round commits, `b5dde558` and `4fc45016`, in a file `bench_cells` owns; the coordinator should fold it into `bench_cells`' merge). `check_default_build.py`: G1 ok. Workspace clippy with `-D warnings` and `cargo fmt --check`: clean.
- **Waits used for the remote runs:** every build and test on bic-msi was started detached (`Invoke-CimMethod Win32_Process Create`, a script that writes an `.exit` file) and waited on with `wait_for.sh --cmd` on that file (`tr -d '\r'` for Windows line ends), re-armed after each harness timeout. On dlb2 the job was started with `setsid nohup` and a `.exit` file and waited on the same way. Before the instruction arrived, three earlier Windows runs were polled with short `sleep` checks; those results are the older logs, not the ones cited above. One launch had a typo in the PowerShell flag and never started: I found it by the missing log, not by the exit file, and relaunched. Remote directories and files (`ew4-*`) were removed from both hosts; no process of mine remains on either.

## 6. Round 5: the verifier's findings

**What this means.** A write's drain can no longer be written before its barrier, the E5 path and the placement search each have a guard that goes red, and the plan's dead reread is gone. All on the Mac; no remote host was used. Red evidence is by mutation on the commit's own code, run before the commit.

| # | Finding | Commit | Red evidence |
|:--|:--|:--|:--|
| 1 | The order of barrier and drain was a call-site convention | `a03d5a73` | `Watch::poll_delivered` runs `barrier` then `poll`; `Entries::settle_for_write` is the write's only drain, and `poll_gap` (the read's) is private to `cache.rs`. The guard `a_write_drain_names_the_file_edited_in_place_just_before_it` (`watch/mod.rs`, 50 rounds) fails at round 0 with `poll` moved before `barrier`. A Windows barrier plugs into `Watch::barrier`, and every write has it. |
| 2 | E5 had no guard | `654b1c6d` | `a_write_presenting_the_tree_revision_is_refused_after_an_outside_edit_just_before_the_call` (`read_set.rs`): with the barrier removed, 3 of 3 runs return `Ok` instead of `Stale`. |
| 3 | `bounds` had no model test | `fbc9932f` | `bounds_equal_a_vec_ordered_by_order_and_id` (64 cases, up to 6 children, 9 steps) fails with the id half of the tie-break reversed in `at`. |
| 4 | The plan's reread of puts outside the read set (G-a) | `53193ff3` | Deleted with its `'attempt` loop and the ids `Validated::Valid` carried. Reasoning confirmed in the code: `w.insert` runs only from `op_replace` (its own node; `name`, `parent_id`, `order` cannot change), `op_relocate`, `op_create` and `rebalance` (children of a parent `place` was given, which `read_set` adds). |
| 5 | Hard-coded `3 *` in `without_tick_stats` | `6ac40318` | `store::RECORD_DIRS` is shared with `dir_stats`; no behaviour change. |

**A change of timing to know about (superseded: section 7 puts the drain back under the lock, behind the barrier).** In round 5 the first-pass drain happened before the lock, so an outside in-place edit that lands between the drain and the lock is concurrent with the call, as the ruling accepts for a barrier under the lock too. Later passes (after a catch-up) do not drain again: the node check ran, and the journal and the directory stats cover other writers. What the drain could not vouch for (a loss, a git move, a watcher not armed) stands for every pass of that write: a first version took it once, and a rebalance then wrote a sibling from the cache under an unarmed watcher (`a_rebalance_rewrites_a_sibling_from_the_disk_not_the_cache` went red), so `Entries::unvouched` is read, not taken.

## 7. Round 6: design

**What this means.** The write's drain goes back under the writer lock, the barrier stays before it, and the compiler keeps the order. The marker leaves the campaign root. The six bench tests are settled one by one, and the flaky one has a cause that is not the marker.

| Item | Design | Why this one |
|:--|:--|:--|
| 1. Drain under the lock | `Watch::barrier` returns a `Delivered`, a proof with a private field (the id of its watcher). `Watch::poll_delivered` takes it by value, and `debug_assert`s that it is this watcher's. `run` calls `Entries::barrier_for_write` before `take_writer`, and `Entries::settle_for_write` with the proof at the first pass under the lock; a catch-up retakes the lock and does not drain again, so the "cannot vouch" flag stands for every pass. A handle with no watcher gets `Delivered::unwatched()`. | Type-state: barrier-then-drain is not a convention any more. The ruling is "barrier before the lock, drain under it", and the window an outside edit can land unseen in is the hold, not the lock wait (hundreds of ms with 30 writers). Linux and Windows: `barrier` returns the proof at once, which is where a Windows barrier plugs in if the probe needs one. |
| 1. Guard | `lock::observe::drained()`, called by `settle_for_write`, counts per thread whether a writer lock is held (`Held` keeps the depth); `observe::drains()` reads it. `read_set.rs`: one drain per write, under the lock, none in the catch-up. | The counter sits at the drain, so moving the drain moves the count; a trace of lock spans alone would not see it move. |
| 2. Marker in `.rdm/` | The marker is `layout::rdm_dir(root).join(name)`; a write's barrier makes `.rdm/` through `layout::make_rdm_dir` (as its lock does); `watch::is_private_dir` takes the directory's name from `rdm_dir`, so `layout.rs`, which is not this leaf's, is unchanged. `classify` (macOS) takes the armed marker under `.rdm/` before it drops the rest. The read-only wait (`await_delivery`: tests and the bench) makes `.rdm/` only for the marker and removes it again. | A campaign that is only read must stay as it was (the bench holds a working copy equal to its master). Linux and Windows keep the root marker of the test-only wait: their watchers are not recursive, and a write's barrier is free there. |
| 3. Tests 1 to 4 | The three stats are needed: the baseline is the journal position and directory stats taken before the first walk, so that a write between them and the walk is seen; without it the first write of every handle takes the node check, O(n). They stay, and the expectations follow `rdm_engine::store::RECORD_DIRS`. | A fixed cost of an open, 3 stats; removing it moves an O(n) onto the first write. |
| 3. Test 5 | A refusal is a `Locked`: the wait ran out (no take), or the catch-up overran twice (3 takes, refused with the lock held). The second is decided on state read under the lock. Inherent; the test's contract says so. | A refusal that depends on campaign state cannot be decided before the lock. |
| 3. Test 6 | Not the marker (it is never in a record directory, and `listed` reads only those). The spine differs by exactly 1000 ms in every ULID of a shard: the generator's clock moves one second per reading, and a write reads it once per lock take, so a write that catches up (a watcher gap, which 40 shards of FSEvents streams under load raise on their own timing) read it once more. The write reads the clock once and every retake names that instant. | The clock a store is given is a seam; the number of its readings per write must not depend on what the OS reported. |

## 8. Round 6: result

**What this means.** The write's drain is under the lock again, with the barrier before it, and the compiler holds the order. The marker is out of the campaign root. Five of the six bench tests are green for a reason; the sixth (`sharded_master_opens_cold_with_no_diagnostics`) was a defect of this leaf (the clock), now fixed. One other bench test, `a_writer_that_ends_mid_window_or_in_opening_gives_the_copy_back_and_the_matrix_goes_on`, is load-sensitive and is not a round-6 regression (see the end). Mac only; no remote host was used.

| # | Item | Commit | Red evidence |
|:--|:--|:--|:--|
| 3 (test 6) | The write reads the store's clock once, for every take of its lock | `dea588b3` | `a_write_reads_the_stores_clock_as_often_with_a_catch_up_as_without_one`: `left: 4, right: 3` with the retake reading the clock again, green with the fix. The generator test failed on its own, on varying shards (s26, s02, ...), by exactly 1000 ms in every ULID of a shard (the generator's clock moves one second a reading). Five consecutive runs of the built test binary green after the fix. The marker was not the cause: `listed` reads only the record directories. |
| 1 | Drain under the lock, on a `Delivered` proof of the barrier | `251b9f47` | `a_write_drains_its_watcher_inside_the_lock` (lock-trace): with the drain before the lock it fails with `(1, 1)` against `(1, 0)` (drains outside, under the lock). The adapted 50-round guard `a_write_drain_names_the_file_edited_in_place_just_before_it` fails at round 0 with the barrier skipped. |
| 2 | The marker in `.rdm/`; `classify` takes the armed one there first | `d5db7831` | `the_barriers_marker_is_in_the_private_directory_and_never_in_the_campaign_root`: with the marker back in the root and read by `classify`, it fails at "a marker was listed in the campaign root". `another_handles_marker_leaves_the_reported_set_unchanged` is unchanged and green. A second guard, `a_read_only_wait_for_delivery_leaves_no_private_directory_behind`, is red when a reader's wait makes `.rdm/` as a write's does (the bench's `copy_dirty` check found `.rdm` and `.rdm/publish-form.2` after a cold open): the read-only wait made `.rdm/` only for the marker and removes both. |
| 3 (tests 1 to 4) | The three baseline stats of an open are kept, the expectations follow `RECORD_DIRS` | `18648916` | The four failed on the round-5 head with `stat 4` against `1` and a signature of 323 against 320; green here. Without the baseline stats the first write of every handle takes the node check, O(n), so they are a fixed cost of an open. `cells/read.rs` is another leaf's: the cold open's row is wrapped in `cells/mod.rs::cold_open_calls`; moving the three into `read::cold_calls` is cleaner and needs that glob. |
| 3 (test 5) | A refused write may hold the lock: inherent | `95bc8695` | A refusal is a `Locked` from the lock wait (no take, no hold) or from the catch-up's bound (3 takes, a hold of about 5 ms, refused with the lock held), which depends on what other writers did, so it cannot be decided before the lock. On the round-5 head a refused row had `(3, 8643832)` against `(0, 0)`. The contract now says a hold if and only if a take, at most 3 takes. |

`90ea9d3b` runs rustfmt on the files this round changed; `72178f62` is the design.

**Load-sensitive, and older than this round.** `a_writer_that_ends_mid_window_or_in_opening_gives_the_copy_back_and_the_matrix_goes_on` fails when the machine is loaded: the `die` and `panic` faults end writer 1 only after one write of its own was accepted, and under load (load average 12 and above, from the 30-process cells of the same test binary and from other sessions) writer 1 had none in the 8 s window, so the run is not excluded. On the round-5 head (`0921416c`, no round-6 change) it failed 2 of 3 runs of `--test cells`; on the round-6 head it failed 3 of 7 and passed 4 of 4 of the later ones, alone it passed 3 of 3. The fault is in `cells/concurrency.rs`, which is not this leaf's. The fix belongs there (end the writer after its first write whatever its outcome, and have the test accept a resync of zero paths for it), and I did not make it. It is a known defect, to be fixed before merge.

## 9. Round 7: design

**What this means.** The load-dependent test is a defect of the test, and under it sits a behaviour of the leaf worth knowing: under heavy load a writer can be refused every write of a window. Nothing in the engine is wrong, and R3 (`fair_lock`) is where it is cured. The read-only delivery wait no longer removes `.rdm/`.

| Item | Design | Why this one |
|:--|:--|:--|
| 1. The flaky test | Measured first, base (`e867270b`) against the round-6 head (`59f30168`), the cell `conc_procs_p30_w4` (4 writers, 26 readers, 8 s window) under 14 `yes` burners (load average 25 to 45 on 12 cores), 8 runs each: base had no refusal and every writer 2 to 4 accepted writes; the head refused about 1.6 writes a writer, and a writer had no accepted write in 3 of 8 runs. The test itself: base 0 of 5 failed, head 1 of 5 (`1:die`, `excluded=0`). The fault now fires after the writer's first write is answered, whatever the answer, and the test accepts a resync of zero paths. | The round-6 head refuses what the base never refused because R2 is in: a write whose views lag rebuilds them with the lock released and retakes, and a retake that finds another writer's write refuses after `MAX_CATCH_UPS`, as the ruling says ("then `Locked`"). A bound is not a defect; starvation by the unordered retake is R3's (FIFO waiters, `fair_lock`, still pending). The test cannot depend on winning a write in a window. |
| 2. Cold-open row | `read::cold_calls` counts the three record-directory stats; the wrapper `cold_open_calls` and the import in `cells/mod.rs` are gone. | The row belongs with the read cells. |
| A. Read-only wait | `Watch::deliver` has no `for_write`: both the barrier and `await_delivery` make `.rdm/` with `make_rdm_dir` and nothing removes it (macOS; Linux and Windows wait on a marker in the root and make none). The bench takes away a `.rdm/` that holds only `publish-form.2`: `cells::delivered` in the parent's waits, and `cells::await_delivery` after the reader pool has answered, never in a reader process (its siblings wait on the same `.rdm/` at once). `matrix.rs`, where a tolerant `manifest` would have gone, is not this leaf's. | Chosen over "wait with no marker when `.rdm/` is absent": that wait proves nothing, since only a marker created in the stream proves delivery. A reader that removed the `.rdm/` it made raced a writer whose `make_rdm_dir` found it there and whose lock `open` then got ENOENT (`StoreError::Io`), and its bare `create_dir` left no marker, so the next macOS write migrated every record (O(n)). It was also a candidate source of the item-1 flake: it is not (the failing runs show refusals, not `Io`). |
| B. Catch-up bound | `write::MAX_CATCH_UPS = 2`, used by `catch_up` and by the refused-write test (`takes <= MAX_CATCH_UPS + 1`). | A bound with a name; the doc no longer says "repeated once". |
| C. Section 5 | The stale sentence points to section 7. | |

## 10. Round 7: result

**What this means.** The load-dependent test is fixed by its design, the cause of the load behaviour is named, and the leaf is green on the Mac, dlb2 (Linux) and bic-msi (Windows). One decision is left to the coordinator: how a loaded host should not starve a writer (see the table).

| # | Item | Commit | Evidence |
|:--|:--|:--|:--|
| 1 | The flaky test: a test flaw on top of a behaviour of R2 | `13713be7` | Cell `conc_procs_p30_w4` under 14 burners (load 25 to 45 on 12 cores), 8 runs each. Base: 0 refusals, every writer 2 to 4 accepted writes. Round-6 head: about 1.6 refusals a writer, and a writer with no accepted write in 3 of 8 runs; the test itself failed 1 of 5 (base 0 of 5). The base has no R2 and holds the lock for its whole catch-up, so it never refuses; R2 retakes after an off-lock rebuild, another writer's write makes the views lag again, and after `MAX_CATCH_UPS` the write is refused, as the ruling says. Nothing is wrong in the code; what is missing is R3, FIFO waiters (`fair_lock`, pending). Fixed in the test: the fault fires after the writer's first write is answered, whatever the answer, and a resync of zero paths is accepted. After: 5 of 5 under the same load, 3 of 3 unloaded. Total accepted writes a run are alike (base about 11, head 12 to 14). |
| 2 | Cold-open row in `read.rs` | `108c9f96` | `cold_open_calls` is gone; the `cold_open` row of `cells_expected` still holds (workspace tests). |
| A | Read-only wait keeps `.rdm/` | `8be83748`, `ca8b61b4` | Guard `a_read_only_wait_for_delivery_leaves_only_the_publish_form_marker`: red with a bare `create_dir` (`left: [], right: ["publish-form.2"]`). A first version expected `.rdm/` on every OS and failed on dlb2: caught by the cross-OS gate, the test now says Linux and Windows make none. |
| B | `MAX_CATCH_UPS` | `70a7e629`, `13713be7` | Used by `catch_up` and by the refused-write test's `takes <=` bound. |
| C | Section 5 text | `b2b0cbf7` | Points to section 7. |
| 3 | Cross-OS | | `cargo clippy -p rdm-engine --all-targets --features test-support` with `-D warnings` on `x86_64-unknown-linux-gnu` and `x86_64-pc-windows-msvc`, also with `delivery,lock-trace`: clean, no C dependency stopped it. `cargo test -p rdm-engine --locked --features test-support` and `--test read_set` with `test-support,lock-trace`: dlb2 all green (read_set 21 tests), bic-msi all green (read_set 20). |
| 4 | Workspace clippy | | `-D warnings`, clean after the last change. |

The lock-trace guards need `lock-trace`, which `cargo test --workspace` does not turn on; that is the coordinator's to wire in CI.

## 11. Round 8: design

**What this means.** The regression is real and the cause is not a gap the journal cannot explain: the retake finds the journaled writes of other writers, rereads their files in O(changes), and then rebuilds all the derived views, because nothing applies a reread file to them. The rebuild is O(n), runs with the lock released, and another writer commits meanwhile, so the next retake finds the views stale again. Two parts fix it, one for the cause and one for the guarantee of progress.

**Probe (item 1).** `lock-trace` build of the head (`8387afff`) with a throwaway counter in `validate_reads` (not committed), cell `conc_procs_p30_w4` at 1.6k, 8 s window, 14 `yes` burners (load average 8 rising to 26 at the start of each run), 4 runs. Every retake or first pass that did not end `Valid` is one row:

| Cause of a catch-up | Count (4 runs) |
|:--|--:|
| first pass: views stale after rereading what the journal and the watcher named | 43 |
| retake: the same | 76 |
| barrier timeout, watcher overflow or error, watcher not armed, git move (the `unvouched` drain) | 0 |
| record-directory stats changed | 0 |
| journal gap or ring overflow | 0 |
| first pass with no usable baseline or a position the journal does not know (the cell's first pass after a cold open) | 12 |
| writes refused with `Locked` (`writes_refused` of the cell: 8, 7, 8, 8) | 34 counted at the refusal point |

Of the 43 catch-ups after a stale first pass, 42 met a stale retake and took a second; 34 of those met a third stale retake and were refused. The coordinator's reading is refuted in its mechanism (`settled_dir_stats` never differs from the header, nothing is a gap) and confirmed in its effect: a retake that finds other writers' journaled writes does not make progress.

**Design.**

| Part | What it does | Rule |
|:--|:--|:--|
| (a) The journal explains it | `validate_reads` keeps a list of the files it rereads (the journal's names and the watcher's). When the views were exact before the rereads and the entries now lag them, `apply_files` brings the campaign, the revisions, the reverse index, the op index and the file diagnostics up to those files exactly as `commit` does for a write's own: `Campaign::insert` and `remove`, `Revisions::restructure` and `set` with the before-images, `replace_record`. O(changes). It answers `false`, touching nothing, for what it does not apply (a comment or an amendment rewritten or removed, a record that breaks a rule of its own, a file not named after its id), and the write rebuilds off the lock as before. | R1: the hold is O(touched + c). R2: only what the journal cannot explain is caught up off the lock. |
| (b) Progress by the lock | After `MAX_CATCH_UPS` catch-ups off the lock the write does the next one under the lock it holds (`catch_up_locked`: the node check if the gap asks for it, the rebuild if the views lag, then the baseline). It never refuses for this; `Locked` is left to the lock-wait timeout of `take`. Counted as `journal_retries`, whose meaning changes from "refused" to "fell back to the lock". | R2 as ruled said "a second overrun refuses"; this is the coordinator's ruling of round 8. R1's price for an event the journal cannot explain (a ring that wrapped twice, a watcher that lost events): the whole catch-up under the lock, as on the base. |

Not in this round: the cost of `apply_files` for a retake that finds thousands of changed files (it is O(changes) with the cost of `commit` per node; a ring overrun is a gap and goes to (b)).

**Guards.** (1) `journaled_writes_landing_between_each_catch_up_and_its_retake_never_refuse_the_write` (read_set): another handle commits a journaled write at each `HoldEdge::Retaking` (a new test edge, between a catch-up and its retake), up to `MAX_CATCH_UPS + 1` times; the write is accepted and the lock is held over fewer than 100 visits on a 300-leaf campaign (a rebuild walks all). Red on `8387afff` with `Locked`. (2) `what_another_writer_did_is_applied_as_a_cold_open_holds_it` (oracles): the follower's views equal a cold open's after each step another handle made. (3) The wrapping-ring test now expects the write to commit once, with 3 node checks and one retry counted.

## 12. Round 8: result

**What this means.** The 4-writer refusals are gone: 0 of 247 writes refused in 8 runs under round 7's load (round 7: about 1.6 refused per writer on the head, 0 on the base), and no writer was left without an accepted write. The fall to the lock never fired in the bench, so its price (below) is the price of an event the journal cannot explain, not of the common case.

| Item | Commit | Evidence |
|:--|:--|:--|
| Design and probe | `a8fb0b06` | section 11 |
| (a) apply the journaled files to the views; `HoldEdge::Retaking` seam; guard `journaled_writes_landing_between_each_catch_up_and_its_retake_never_refuse_the_write`; oracle `what_another_writer_did_is_applied_as_a_cold_open_holds_it` (32 cases; red when `apply_files` skips `revisions.set`) | `89165276` | the guard is red on `8387afff` with `Locked { holder: None }`; `op_cost` row "write after another writer's write, counted whole" flips Red to Green |
| (b) the last catch-up under the lock | `6df08fff` | the wrapping-ring test now expects one accepted write; guard also green with (b) removed (it is (a)'s guard), so (b) is guarded by the wrapping-ring test alone |

**Load rerun** (`conc_procs_p30_w4`, 1.6k, 8 s window, 14 `yes` burners, load average 4 rising to 29, 8 runs, `lock-trace` release build): writes accepted per run 29, 32, 31, 29, 31, 31, 32, 32; refused 0 in every run; every second of every run had at least one accepted write and each writer attempts once a second, so no writer was without one; `journal_fallbacks` and `journal_retries` 0 in the 26 reader counters of every run (the writers' counters are not in the cell's output; no refusal and one take per write show the same); no write took the lock more than once (`takes` 1). Hold per accepted write: p50 6.9 ms, p99 304 ms, max 377 ms (the maximum is each run's first write, a create after a cold open; same as round 7).

**The fall to the lock, forced** (temporary, not committed: `apply_files` made to answer `false` and the elapsed time of `catch_up_locked` logged; same load; every such write refused 0 times). The time is the whole catch-up under the lock, with no node check (`node_check=false`):

| Campaign | Samples | p50 | p99 | max |
|:--|--:|--:|--:|--:|
| 1.6k | 25 | 804 ms | 1 148 ms | 1 254 ms |
| 16k | 10 | 1 653 ms | 2 115 ms | 2 199 ms |

These are measured with 14 burners on 12 cores, so they include being descheduled (the rebuild is O(n), 16k is only 2x the time of 1.6k because load dominates); they are a ceiling, not the unloaded cost. It is R1's price for what the journal cannot explain: a ring that wrapped twice during catch-ups, a watcher that lost events, a record the views do not apply (a comment or amendment rewritten or removed). The whole-campaign fallback (a ring or watcher overflow) fired 0 times in 8 runs of 8 s; the fall to the lock happens only when `apply_files` bails or the ring wraps, neither of which the cell does.

**For the coordinator.**
- `cache.rs`: `reread_reported` now returns the names it reread, and three read accessors (`node_entry`, `comment_entry`, `amendment_entry`) were added. That file is in the engine_write globs but ruled `derived_views`' beyond `poll_gap`; this needs a ruling (alternative: move the three accessors to `derived_views`).
- `journal_retries` now counts falls to the lock, not refusals; `Locked` only comes from the lock-wait timeout.
- One unloaded probe run had `first:unvouched` 81 and 84 node-check catch-ups, which I could not explain (cell setup under no load); not seen under load.

## 13. Round 9: design

**What this means.** The two round-8 observations were one cause, and it was not under the lock: a handle opened before the first write of a campaign held no journal position, and its first write met the journal another writer had made since as a position it could not use, so it ran the whole node check, O(n), with the lock released. Three of the four writers of the 4-writer window did, and the cell counted their off-lock time as hold. The fix keeps the first write of every handle at O(changes). Four smaller items of the round-8 review are also done.

**Probe (item 1).** Throwaway counters in `validate_reads`, `catch_up`, the watcher's `poll`, the barrier and each stage of `run`, with the elapsed time since the call began (`lock-trace` build, release, not committed; log lines tagged by process id). Cell `conc_procs_p30_w4`, 1.6k, 8 s window, head `fc437836`.

| Observation | Count | Cause |
|:--|--:|:--|
| Writes by the master generator (the first run on a new `RDM_BENCH_HOME` generates the 1.6k master through 4 threads of the engine) with `first:unvouched` and `watch:gaps_bits=0b1000` (`Gap::Directory`) | 82 of 29 104 | The generator creates `_comments/` and `_amendments/` while 4 handles watch the root: a record directory appearing is a gap, by design. These are round 8's "81 unvouched" and "84 node-check catch-ups" (91 here): they came from generating the master, not from the cell's writers. Not a write path of a campaign. |
| The cell's own writers, unloaded, 3 runs, 105 writes | 0 unvouched, 9 first passes with `first:seq_mismatch`, 9 node checks, all off the lock | The "12 cold-start first passes" of round 8 (3 a run, 4 runs). |
| The cell's own writers, 14 burners, 4 runs, 134 writes | 0 unvouched, 12 `first:seq_mismatch`, 12 node checks off the lock, 170 to 215 ms each (the time the probe puts between the first pass and the retake) | The same: 3 of the 4 writers of every run. |

Why `first:seq_mismatch`: the master has no `.rdm/journal`, so each handle opens with `Baseline { seq: None }`. The first writer to finish makes the journal (with a random first `seq`, `journal::new_base`); the three others then find `(None, Some(head))`, which `validate_reads` answered with a journal gap. A gap on the first pass is a node check with the lock released: O(n) of stats, 170 to 215 ms at 1.6k under load, 3 of 4 writers, once per handle.

The 377 ms first-write hold of rounds 7 and 8 was that off-lock check counted as hold: the cell's `hold_ns` is the writer's time from its first take to its release, and an off-lock catch-up lies inside it. In the probe the lock was held for 4 to 20 ms by every first write, at every stage (`lock_taken` to `published`), and no write ran a node check under the lock. The watcher never failed to vouch for a write of the cell (0 `unvouched` in 239 writes), the barrier never timed out, and the git stamp never moved.

**Design (item 2).**

| Part | What it does | Rule |
|:--|:--|:--|
| Baseline `(None, Some(head))` | On the first pass only, a handle with no journal position and a journal that exists takes the header's directory stats as the stats the directories must stand at, and names what changed from the watcher alone. The watcher was armed before the first walk and is drained after the barrier, and a write it cannot vouch for already goes to the node check (`unvouched`), so the journal has nothing more to say: the records could not be asked for anyway, since the first `seq` of a journal is random. The baseline then holds the position, so the next write asks the journal as before. A retake keeps the journal gap: it has no drain of its own. So does a write that redid an interrupted operation first: its files were written by this handle after the drain, no watcher has named them, and the journal is the one the recovery just made. That case was found by `a_write_recovers_an_interrupted_operation_and_the_cache_follows` (fails on Linux and macOS with the first form of the fix, `86d0d9e9`). | R1: the first write is O(changes) like any other. R2: nothing O(n) runs, under the lock or off it. |
| Catch-up under the lock (item E) | After `catch_up_locked` the write goes on from the state it established and validates no more. `Locked` comes only from the lock-wait timeout. An edit that lands during the hold is concurrent with the call, and exactness covers the edits completed before it began. A test seam, `HoldEdge::CaughtUpLocked`, lets a test land one. | R1, R2. |
| One tail (item F) | `put_node_views`, `delete_node_views`, `add_comment_views`, `add_amendment_views` and one `restructure` serve `commit` and `apply_files`. | The two cannot drift (O3). |

No whole check is left that cannot be avoided for a case the cell meets. A node check is still run, off the lock, for what the watcher or the journal cannot explain: a watcher that lost events or is not armed, a git move, an outside create or delete (the directory stats), a ring that wrapped, and a handle whose first write finds the journal poisoned. Under the lock it runs only after two catch-ups off the lock were overtaken (`catch_up_locked`), which the bench never reached.

**Guards.**
- `a_handles_first_write_runs_no_node_check_when_another_writer_made_the_journal_after_its_open` (read_set, `lock-trace`): two handles on a campaign of 300 leaves with no journal, one writes, the other's first write runs no node check (`journal_fallbacks` and `journal_retries` unchanged) and holds the lock over fewer than 100 visits. Red on `fc437836`: 1 node check.
- `an_outside_edit_landing_during_the_catch_up_under_the_lock_is_not_owed_and_the_write_is_accepted` (read_set): an outside node file is made at `HoldEdge::CaughtUpLocked`; the write is accepted. Red on `fc437836`: panics in `catch_up_locked`.
- O3 (`what_another_writer_did_is_applied_as_a_cold_open_holds_it`): the follower's write is asserted accepted, and each step is followed by an order-only reposition, a leaf whose file has an unknown-key warning, or two creates in two writes. Red with a mutant of `put_node_views` that skips the `file_diags` update.

## 14. Round 9: result

**What this means.** The first write of a handle no longer runs a node check anywhere, and the cell's 300 to 380 ms first-write hold at 1.6k is gone: first writes now hold as long as later ones. At 16k the first write costs more than at 1.6k but no more than a later one under the same load, and nothing is refused. One loaded first write at 1.6k (253 ms) is not explained.

`conc_procs_p30_w4`, `lock-trace` release build, 8 s window, 4 writer processes, 1.6k and 16k nodes. Hold is the cell's `hold_ns` (first take to release). The Mac was not idle (load average 9 to 12 unloaded, 11 to 26 under 14 `yes` burners): the table carries it, it is not a gate.

| Nodes | Condition (runs) | Writes | Refused | Later-write hold p50 / p99 / max (ms) | First-write hold p50 / max (ms) | Node checks (cell writers) |
|:--|:--|--:|--:|:--|:--|:--|
| 1.6k | before, unloaded (3) | 93 | 0 | 9.1 / 32.8 / 33.2 | 8.8 / 15.2 | 9, off the lock |
| 1.6k | before, loaded (4) | 118 | 0 | 7.9 / 51.8 / 87.7 | 10.2 / **383.2** | 12, off the lock |
| 1.6k | after, unloaded (3) | 96 | 0 | 8.6 / 36.0 / 40.8 | 12.9 / 55.6 | 0 |
| 1.6k | after, loaded (4) | 121 | 0 | 8.0 / 35.4 / 52.1 | 9.2 / 253.4 | 0 |
| 1.6k | after, loaded, timed build (3) | 90 | 0 | 7.3 / 30.7 / 35.3 | 10.2 / 33.1 | 0 |
| 16k | after, unloaded (3) | 78 | 0 | 17.6 / 137.5 / 138.6 | 51.7 / 134.4 | 0 |
| 16k | after, loaded (4) | 104 | 0 | 17.3 / 111.5 / 163.1 | 43.4 / 198.3 | 0 |

- Node checks under the lock: 0 in every row, before and after. Before, the checks were off the lock and the cell counted them as hold. Unvouched first passes in the cell's writers: 0 in every run (the 82 of the unloaded round-8 probe were the master generator).
- 16k has no "before" arm in this round. Its holds are the cost of the stages (about 8 ms for validation at 16k per write, 2 to 4 ms for the apply and commit tails at the same scale, in the per-stage probe) and of the 4 writers sharing the lock; a first write is above a later one by its cold caches and its first `publish` (a first write p50 of 52 ms against 18 ms later, at 16k).
- Not explained: one loaded 1.6k first write at 253 ms (every stage of `run` was under 34 ms for all four writers in its run; the time is outside `run`, probably the process descheduled at a load average near 24). It did not come back in the 3 runs that followed (max 33 ms), and the 16k loaded first-write max (198 ms) is of the same kind.
- The probe's seam is off the committed build: these numbers are from builds that carry the throwaway counters of this round, whose cost is a few lines of `eprintln` a write; the committed build without them was gated by the tests below, not re-measured.

## 15. The ruling on the fallbacks under the lock (item H)

The fallbacks that take the whole campaign under the lock (`catch_up_locked`, and `apply_files` answering `false` so that the views are rebuilt) fire only on outside events: a git merge or checkout, a hand edit of a record file, a ring that wrapped, a watcher that lost events. The engine's own operations never reach them: they create comments and amendments and never rewrite or remove one, and a node they write is a node `apply_files` applies. A campaign worked on through the engine alone sees none of them.

## 16. Round 10: two exactness holes of round 9

**What this means.** The rule is that writers serialize through the lock, so a write that takes the lock after another writer released it builds on that writer's committed write, always, and sees the outside edits completed before its call. Round 9 broke it twice, both by trusting the watcher where the journal or the first drain held the answer. Both are closed at O(changes); the first write of a handle still runs no node check.

**Hole Q1 (from `32e274a4`): lost update between engine writers.** Handle A opened before `.rdm/journal` existed, so its journal position is `None`. Interleaving: A runs its barrier; writer B commits, journals and releases after that barrier and before A's lock; A drains, and FSEvents has not delivered B's files past A's marker. With `(None, Some(head))` the journal was never asked, and A recorded `head.seq`, so B's records were never replayed to A; `dirs == header`, so there was no gap. A's views lacked B's write, and an `expected_tree_rev` taken before B's write was accepted. Fix: on that first pass the journal is applied from its first record (`Journal::since_start`: the first `seq` is random, so the first record is found by walking back from the last to a slot nothing was written to, in chunks of 64; O(changes) since the journal is new; a ring that has wrapped is a gap and the write catches up as before). Guard: `a_handles_first_write_builds_on_the_write_of_a_writer_that_made_the_journal_after_its_open` (read_set): A's watcher is deaf (any OS), so B's files are never delivered; with `expected_tree_rev` taken before B's write A must get `Stale`; without it A comments on a node only B made, and its receipt's `tree_rev` equals a cold handle's. No read of A ends the test. Plus `since_start_answers_every_record_of_a_new_journal_and_a_gap_once_the_ring_wrapped` (unit). Red on `cb2cc11e`: `want Stale, got Ok(..)`.

**Hole Q3 (from `cd4542be`): edits completed before the call, skipped after the catch-up under the lock.** `run` broke out right after `catch_up_locked`. The second validation had done three things that were skipped: `reread_reported` for the first drain's files, the forced reread of the read set under `unvouched`, `rebuild_if_stale`. When every pass finds a gap (a wrapped ring) the first drain's files are never read, and a comment is checked by name only, so an in-place edit of a comment completed before the call was lost. Fix: the tail of `validate_reads` is now `read_reported`, which `run` also calls after `catch_up_locked` (rebuilding instead of answering `Stale`); O(changes), and no revalidation for edits landing during the hold. Guard: `an_edit_in_place_completed_before_the_call_is_seen_when_every_pass_finds_a_gap` (read_set): the ring wraps before the call and in each catch-up; a comment is rewritten in place to carry the request's `op_id`; the write must replay it from the op index. Red on `cb2cc11e`: "a second comment was written for an `op_id` the file already carried".

**Item 3.** `a_handles_first_write_runs_no_node_check_...` no longer ends with a read of A: B creates a node, A comments on it (refused unless A built on B's write) and the receipt's `tree_rev` is compared with a cold handle's. It passes on `cb2cc11e` too: its watcher is live, which is the case it covers (no node check); Q1 is the deaf case.

**Shas.** Fix and guards `137d6258`.

**Gates.** Mac: workspace tests, `read_set` with `test-support,lock-trace` (3 runs), `op_cost` (2 runs), clippy `-D warnings`, `cargo fmt --check`, hygiene, `G1 ok`: all pass. dlb2 (Linux) `cargo test -p rdm-engine --features test-support`: pass. bic-msi (Windows): pass (exit 0).

**Load run.** `conc_procs_p30_w4`, 1.6k, 1 run under 14 `yes` burners (load average 28.6), `lock-trace` release build: 29 writes, 0 refused, 0 node checks and 0 journal retries in the writers, every write 1 lock take. Later-write hold p50 7.4 ms, p99 133.6 ms, max 169.0 ms (n=25); first writes (n=4) 140, 14, 43 and 232 ms, the cold-cache first create under a load of 28, of the kind round 9 left unexplained, with no catch-up in them.

## 17. Round 11: design (written before the code)

**What this means.** Round 10's first-write rule (`since_start`) is complete only if the journal it reads is the first one since the handle opened. An engine recreation in between (`forget_journal`, `poison`) hides the writes that only the old journal held, and on macOS a write that FSEvents did not deliver is then lost to A: a lost update. The rule stops depending on the watcher by naming the journal's generation: a first-pass `since_start` is trusted only for generation 0, the journal that was made where none ever existed. Any other generation is a `Gap`, so the write takes the catch-up off the lock, as before round 10.

**Technique.** An epoch counter. The header carries `generation` (`u64`) after `seq`.
- A journal created where there was no file has generation 0.
- A recreation reads the old generation first and writes old + 1. Recreation no longer deletes the file: `forget_journal` and `poison` overwrite the magic in place (what `poison` already did as its fallback), so the file, and the generation bytes at offset 24, survive until the next append, which finds an unreadable header and writes `raw generation + 1` with a new random base. Deleting stays only as the fallback when the file cannot be overwritten.
- An unreadable or torn old header gives a nonzero value: the raw `u64` at offset 24 if the file is at least 32 bytes long (garbage included), plus 1 saturating, at least 1; a non-empty file shorter than that gives 1. A file of length 0 (just created by the append that is writing it) is generation 0.
- Only the first pass of a first write (`(None, Some(head))`) reads the generation: `head.generation == 0` takes `since_start`, anything else falls to the existing journal gap.

**Layout.** `LAYOUT` goes from 1 to 2 and the header from 168 to 176 bytes. A journal written by the previous build is another layout: `parse_header` answers `None`, so every reader answers `Gap` and the next append recreates it with a nonzero generation. Chosen: fall to `Gap`, never read the old layout as generation 0, because the old build deleted and recreated journals freely and a layout-1 file cannot say whether it was recreated. The cost is one catch-up per process after an upgrade. A build that reads layout 2 as layout 1 does the same.

**Guards.** `read_set`: A opens with no journal; B writes (journal, generation 0); the journal is recreated through a `test-support` hook (`CachedCampaign::forget_journal`, the engine's own `forget_journal`); C writes (generation 1); A is deaf. With `expected_tree_rev` taken before B's write A must get `Stale`; without it A's comment on a node only B made must succeed and its `tree_rev` equal a cold handle's. Unit tests in `journal.rs`: generation 0 on a new file, +1 across a recreation by `poison` and across an unreadable header, nonzero for a torn one. Ring wrap: a `test-support` seam (`first_base`, in the style of `between_reads`) fixes the first `seq` of the next new journal, so that one case always crosses slot CAP-1 to 0 and another wraps exactly a multiple of CAP times; complete answers its records, wrapped answers `Gap`.

**Residual, stated.** A journal the process can delete but not overwrite loses its generation on the fallback delete; no process can write records into a file the engine cannot write, so the case is outside the contract with deleting `.rdm/`. The fallback delete also fires when the file opens for write but the 8-byte overwrite fails, and it then loses the generation too.

**Notes (outside the contract, and a bound).** Deleting `.rdm/` from outside while writers run, for example `git clean -X`, is outside the store's contract: it also removes the lock. A first write that lags the journal by r records rereads up to r files under the lock, bounded by the journal's capacity, not by n.

## 18. Round 11: result

**Done.** Generation in the header (layout 2, 176 bytes); `forget_journal` and `poison` overwrite the magic in place, so the next append writes old + 1 (nonzero for a torn or too short header, 0 only for an empty new file); a first pass with `(None, Some(head))` trusts `since_start` only for generation 0, else a gap. A layout-1 journal reads as a gap (the safe reading). Guard `a_handles_first_write_builds_on_a_write_only_the_journal_before_a_recreation_recorded` (read_set, hook `CachedCampaign::forget_journal`): red with the generation condition removed ("want Stale, got Ok(..)", the e35a429f behaviour), green with it. Ring wrap: `first_base` seam plus `since_start_answers_across_the_slot_where_the_ring_wraps_and_a_gap_for_every_full_turn` (cross CAP-1 to 0, one, two and three exact turns). `tests/journal.rs` needed its header length, layout number and "another layout" value updated (outside the leaf's globs, flagged to the coordinator).

**Gates.** Mac: workspace tests, `read_set` (2 runs, `test-support,lock-trace`), `op_cost`, clippy `-D warnings`, fmt, G1: pass. Hygiene: fails only on `tests/journal.rs` outside the globs. dlb2: pass. bic-msi: pass on the second full run; the first stopped at `watch::windows::tests::a_dropped_backend_closes_its_handles` (process handle count 92 against 91, a watcher test this change does not touch), which passed in a lib rerun and in the full rerun.

## 19. Round 12: the flaky Windows handle test

**What it means.** `watch::windows::tests::a_dropped_backend_closes_its_handles` is no longer flaky: it asks the two directory handles themselves, not the process. Round 11 saw it fail once (92 handles against 91) because a whole-process handle count races with every other test thread of the binary.

**The change.** After `Backend::open` the root and `nodes/` each refuse a `CreateFileW` with share mode 0 (`FILE_FLAG_BACKUP_SEMANTICS`), which proves the check discriminates; after the drop both open. A handle that outlives the backend makes the second open fail with a sharing violation. The backend owns no event handle (the overlapped read uses the directory handle and a boxed `OVERLAPPED`), so there is nothing else to check. No `windows-sys` feature was added.

**Evidence, bic-msi.** Red with `Drop` closing only the root's handle (the `nodes/` handle leaked): "a handle of ...\nodes outlived its backend ... (os error 32)". Green 20 of 20, each repetition one full `cargo test -p rdm-engine --lib --features test-support` (45 tests, parallel threads at their default).

**Also.** The "Residual" paragraph of section 17 and the `journal` module doc now say the fallback delete of `forget` also fires when the file opens for write but the 8-byte overwrite fails, which loses the generation too. Rebased onto `feat/rdm-write-path` (f3539692), which gives the leaf `tests/journal.rs`; hygiene ok.
