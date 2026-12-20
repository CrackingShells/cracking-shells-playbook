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
