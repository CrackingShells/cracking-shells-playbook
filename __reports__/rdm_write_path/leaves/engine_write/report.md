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

**So what.** A write no longer does any O(n) work under the writer lock in visits or file system calls: every R1 row of `op_cost` is `Green` on the campaign and state counts, and each is red against a mutant that keeps the node check under the lock. Two O(n) costs remain, both outside this leaf and both now measured apart and reported as expected-red: the memmoves of the cache's sorted tables (`derived_views`, `VisitKind::Shift`) and the allocations of the snapshot a write publishes, which decodes every warning of the campaign (`snapshot_layout4`, `snapshot::format::read_diagnostics`, about four allocations per warning). Neither could be told apart from this leaf's own work before the split.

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

**The state counter, attributed** (create at 160 and 16 000 nodes, before step 3; per call site):

| Site | 160 | 16 000 | Meaning | Where it went |
|:--|:--|:--|:--|:--|
| `cache.rs:375`, `sync_kind` per-name loop | 160 | 16 001 | node check under the lock in `refresh_for_write` | removed from the write path (step 3) |
| `cache.rs:123`, `Table::put` memmove | 151 | 15 991 | front insert shifts the sorted `Vec` | now `Shift`, `derived_views` |
| `cache.rs:353` walk | 8 to 12 | 8 to 12 | constant | |
| `rev.rs:259`, `store.rs:148` | 2, 2 | 2, 2 | constant | |
| `write.rs`, children of the parent (two sites) | 3, 3 | 3, 3 | constant | |

After step 3 the state count of a create is the constant part only (10 at the front); `shift` is 151 at the front and 0 at the back.

**Op-cost table.** `EXPECTED_OPS` (campaign, state, file system): `Green` for replace, create, rename, move, comment, delete a leaf, batch of 10, refused create, dry run, create at the bottom of a deep chain, write after another writer's one-record write, and the four new rows (journal overrun, outside create, watcher loss, git move). `Red` for read after an outside change, create in a wide directory and move into a wide directory (they still grow in the campaign or file system counts; whose cost that is was not attributed here). The four new rows are counted under the lock only (`measure_lock`): the catch-up is O(n) by design, off the lock. `EXPECTED_SHIFT` (expected-red for `derived_views`): create, delete a leaf, batch of 10, create in a wide directory, create at the bottom of a deep chain. `EXPECTED_ALLOC` (expected-red for `snapshot_layout4`): every row that writes or reads after a change. "Write after another writer's one-record write" was `Red` before this leaf and is `Green` now on the campaign and state counts: the rebuild it paid under the lock is gone.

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
| ignoring `JournalPoisoned` | none | equivalent, see deviations: the flag was removed |

Guards of step 3 that need no mutant: a write through rdm, a same-size in-place edit that moves no directory stat, a torn journal, an overrun journal, a journal that is not one, a journal that cannot be appended (all with the watcher armed and deaf), a create half a millisecond after a write (every OS), a ring that wraps in both catch-ups (`Locked`, `journal.fallbacks` 2, `journal.retries` 1, no comment written, then one comment).

**FSEvents probe (macOS, 8 busy threads, real notifications, 120 rounds, an in-place same-size edit of the touched node, an outside create of a colliding name, an in-place rename of a sibling).** No injected edit escaped `validate_reads`: 0 of 120 writes went through on stale state. The probe code is deleted.

**Deviations and flags.**
- `forced reread of the read set` is kept as specified (measured in step 5).
- `poll_gap` ends a pass without a gap when the watcher is not armed after a catch-up: an unarmed watcher reports a gap for ever; what the write reads is reread and a create or delete moves a directory stat. A git move now sets `verify_pending` only together with a watcher loss, as before; a move alone runs the node walk.
- A catch-up that found a change the journal never recorded deletes `.rdm/journal` under the retaken lock (`forget_journal`): the append the write is about to make would otherwise refresh the header's directory stats and hide the outside change from every other handle. A recovery does the same when the header's stats differ from the disk's before it appends.
- A refused batch whose create collides after the lock was taken now deletes what it created, appends it to the journal and removes its intent record (`Store::take_back`); the old code left the first create and an intent record a recovery could never finish.
- `oracles.proptest-regressions` is outside my globs, so the shrunk case `Outside(SecondRoot)` then a create (the refused-batch rollback and its recovery) is not recorded there; it passes three times at 2000 cases. `journal_poisoned` is not a field: after a failed append the handle holds no baseline, which makes every later position a gap, and the other handles see the file or the stats. An ignored `JournalPoisoned` could not be made red.
- `Entries::deaf` and `CachedCampaign::deafen_watch` (test-support) in `cache.rs`, beyond `poll_gap`: the guards need an armed watcher that hears nothing.
- A directory that appears (`_comments` on the first comment, `.rdm/intent`) raises a watcher `Gap::Directory` in every other handle, which takes one catch-up and drops the journal. Once per campaign; the tests create them first.
- `op_cost`: the benches now hold an empty git repository (so the git move row has a stamp), and `EXPECTED_ALLOC` is a new table.
- `crates/rdm-bench/analysis/rdm_analysis/simulate.py` still names the removed spans `run.clone`, `run.check_whole`, `run.write_through` and `run.read_touched` (synthetic data, not mine).
