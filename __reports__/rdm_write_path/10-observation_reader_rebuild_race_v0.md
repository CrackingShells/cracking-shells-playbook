# Reader rebuild race on a writer's new node — Observation (v0)

Date: 2026-12-22

---
type: observation
topic: rdm_write_path
spotted-during: checking how often a reader full rebuild happens, for the kept-store decision
date: 2026-12-22
domain: code
confidence: plausible
urgency: low
deferred-because: phase B patches a change of shape instead of rebuilding, which makes a false trigger cheap; fixed earlier only if the after-A pilot shows rebuilds dominate a battery cell
---

## What Was Noticed

- A writer publishes its own new or deleted node into the snapshot (`publish_written` splices it into the node
  slack, 1,024 nodes by default). Readers are not meant to rebuild for a writer's change.
- A reader decides "change of shape" in `republish` by calling `shape_changed` **before taking any lock**. That is
  one stat per node file, compared with the snapshot.
- A writer saves its node file first and patches the snapshot afterwards. A reader that looks in between sees a node
  on disk that the snapshot lacks, and calls `rebuild_and_follow`.
- `rebuild` takes the builder lock and builds without checking the shape again, so the full rebuild may be
  needless: 37–46 s on the Mac and 256–287 s on bic-msi at 16k, or a journal catch-up with the kept store.

## Context

Eliott asked how often a full rebuild happens, to weigh the kept store against a transient one. With 1 writer
creating and deleting nodes, the read-path campaign installed 0 builds in every 16k cell on 3 hosts. With 4 writers,
rebuilds did occur: the concurrency probe's Builder call took 256–287 s on bic-msi, and derived_views' scale test
(4 writers creating a node every 2 s) saw one rebuild in some runs and none in others. That on-and-off pattern
fits a timing window. bic-msi's battery projects at 24.7 h against a 7.5 h cap, mostly from `conc_procs_p30_w4` at
16k (≈394 min). If needless rebuilds drive that cell, this race is worth fixing before the battery.

## Location Map

- `crates/rdm-engine/src/snapshot/reader.rs`: `republish` (the `shape_changed` call before `take(Role::Patch)`), `shape_changed`, `rebuild_and_follow`
- `crates/rdm-engine/src/snapshot/rebuild.rs`: `rebuild` (no shape recheck after the builder lock)
- `crates/rdm-engine/src/snapshot/publish.rs`: `publish_written`, `commit_outcome` (`Source::Reader` + new node → `NeedFull`)
- `crates/rdm-engine/src/snapshot/txn.rs`: `splice_nodes` (slack bound)
- `crates/rdm-bench/src/cells/concurrency.rs`: writers create and delete leaves (`Writing.created`)
- `__reports__/rdm_read_path_efficiency/09-findings_redesign_v0.md`, table `conc` (builds installed 0, 1 writer)
- `__reports__/rdm_write_path/leaves/derived_views/report.md` §2.7 (scale test, opens 0 or 1)
- `__reports__/rdm_write_path/leaves/concurrency_probe/report.md` (Builder call 256–287 s)

## Evidence

| Observation | Value | Source |
|:--|:--|:--|
| builds installed, 1 writer, 16k, 3 hosts × 4 cells × 3 runs | 0 | report 09 of the read path, table `conc` |
| rebuilds seen in the 4-writer scale test | 1 in some runs, 0 in reruns | derived_views §2.7 |
| shape check before the lock | `if self.shape_changed(files)? { return self.rebuild_and_follow(); }` precedes `take(.., Role::Patch, ..)` | `reader.rs::republish` |
| no recheck in the build | `rebuild` goes from `take(Role::Builder)` straight to opening a store | `rebuild.rs::rebuild` |

## Re-observation Steps

1. Run one reader and one writer on a copy of the 16k master, with lock-trace on.
2. Have the writer create and delete nodes in a loop. Add a test-support delay between `apply_plan` and
   `publish_written` to widen the window.
3. Count `BuildInstalled` and `RebuildStats.opens`/`journal`. Any count above 0 with no outside edit confirms it.

## Hand-off Questions

Working theory: the window between a writer's file save and its snapshot patch, while it holds the writer lock.
The fix is to check the shape again under the patch lock, which the writer also takes, or after the builder lock
before opening a store, and to drop the build if the snapshot already holds the node.

- Answered while writing this: `Role::Patch` is the writer's `.rdm/lock`, tried once (`lock.rs` module table).
  A reader that holds it sees no writer mid-write, so moving `shape_changed` after the `take` closes the race. If
  the lock is busy, the reader returns `false` and looks again later, as it already does for a patch.
- How many rebuilds per run does `conc_procs_p30_w4` at 16k incur on bic-msi, and what share of the cell's time?
  The after-A pilot was asked for this number.
- Does a `git checkout` (an outside change of shape) still rebuild exactly once after the fix?

## Scope Boundary

This report authorizes no engine change before the after-A pilot reports the rebuild share. The fix is either a
coordinator-approved pre-battery patch or part of `snapshot_backing` Step 1b, point 4.
