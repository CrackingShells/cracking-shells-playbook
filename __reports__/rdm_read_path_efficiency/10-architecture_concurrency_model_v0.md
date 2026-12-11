# The concurrency model of the snapshot read path, and why writes still fail

Report type: architecture (before the fix). Build examined: b51157e4 (tag `rdm-redesign-b51157e48fef`), read
from the code, not from the design notes. Date: 2026-12-11.

## What it means for the next step

A read during a write does not fail. The write fails: a reader holds the writer's lock for a full rebuild of the
snapshot (39.6 s in the Mac reproduction), and the writer gives up after its 5 s wait. That reader is the only
place where the code still breaks the rule "a read during a write never fails, never waits on and never takes
the lock". The bench triggers it, but the MCP server can hit it too: after a `git checkout` that adds, removes or
moves nodes, the first reader to notice rebuilds under the lock, and every agent write fails during that time.

The fix this report recommends has two parts:

1. A reader notices when the snapshot file it holds was replaced, and reopens it.
2. A reader never rebuilds under the writer's lock. It builds off to the side, one builder at a time, and takes
   the lock only for the milliseconds of a rename.

It needs Eliott's go before any code is written.

## 1. Who does what, and when

The lock is `.rdm/lock`, an advisory whole-file lock. A process takes it by polling: one try, then sleeps that
double from 5 ms up to 50 ms, until a timeout (5 s by default). Nothing queues the waiters, so the order is not
fair. The lock is released on drop or when the process dies.

| actor | event | takes the lock? | how long it holds it |
|:--|:--|:--|:--|
| writer (an agent's comment, edit, create) | write the files one by one, then publish the pages it touched to the snapshot, root last | yes, waits up to 5 s | milliseconds; a full rebuild when the snapshot cannot be patched |
| reader, every call | check each file it answers from with a `stat` against the snapshot's record, copy the pages, re-check their stamps | no | — |
| reader, a file differs | compare with the newest snapshot generation once more, then try the lock once with no wait (the fix in b51157e4); if busy, answer from the snapshot and keep the file in a bounded "look again" set | one try, no wait | — |
| reader, the lock was free | patch the snapshot for the files that changed | yes | milliseconds |
| **reader, the change has a new shape** (a node created, deleted, moved; a record file removed; compaction due) | **open the whole campaign and rebuild the snapshot, still under the lock** | **yes** | **4 to 440 s, measured at 16000 x 10** |
| reader, at open, no usable snapshot | wait for the lock in 5 s slices for up to ten minutes, then build in full under it | **yes, waits** | the whole build |
| bench, between cells | restore the copy: delete `.rdm` (with the snapshot), put back the touched files | no | — |
| outside (git, a hand edit) | change, add or remove record files | no | — |

The reader keeps the snapshot file open from the moment it opens, and never checks that the file is still the one
at `.rdm/snapshot`. The writer's full publish rewrites the file in place (`Snap::create` opens the existing file,
without truncating it), so in normal use the file is replaced only when `.rdm` is deleted: by the bench's
restore, by `git clean -X`, or by hand.

## 2. What happens when two events overlap

| | writer | reader's answer | reader's patch | reader's full rebuild under the lock |
|:--|:--|:--|:--|:--|
| **writer** | the second waits up to 5 s, then fails with "campaign locked" | the reader restarts or reads the previous generation; it never fails | the reader's one try loses; it answers from the snapshot and looks again later | **the writer waits 5 s and fails** |
| **reader's answer** | | no conflict | the reader restarts on a stamp mismatch | the reader restarts up to 64 times, then falls back to a store of its own |
| **reader's patch** | | | one wins, the other answers and looks again later | the same lock: one at a time |

The only overlap where a failure comes out is the reader's full rebuild against a writer. The ten-minute wait at
open is the same kind of problem: it is the only place where a reader waits.

```mermaid
sequenceDiagram
    autonumber
    participant B as bench session
    participant W as writer (the cell's process)
    participant K as reader kept from the previous cell
    participant L as .rdm/lock
    B->>B: previous cell ends: restore deletes .rdm and the cell's comments
    B->>W: next cell: no snapshot on disk
    W->>L: take, publish a new snapshot file, release
    B->>K: go (K still holds the old, deleted snapshot file)
    K->>K: its old image disagrees with the restored files
    K->>L: one try, no wait: free, taken
    K->>K: patch on the old image: a record file was removed, so a full rebuild
    K->>K: open 160 000 files and rebuild, lock held
    W->>L: next comment: polls for 5 s
    L-->>W: still held: "campaign locked by pid K"
    K->>L: released after 39.6 s
```

## 3. The evidence

| claim | evidence |
|:--|:--|
| the writer fails, never a reader | failing process: the cell's own writer thread, `take_lock` waited 5000 ms and returned `Locked` |
| the holder is a reader kept from the previous cell | pid 29875 belongs to the p30 pool, and again to the p16 pool: the session keeps its readers across cells |
| it was rebuilding | probe log: patch refused after 1 ms for 2 files, then `publish_in_full took_ms=39605` |
| only after another cell | every failure on both hosts is at session position 1 or later (Mac positions 1 and 3, dlb2 1 to 3); position 0 starts with a fresh pool |
| it depends on load | the rebuild takes more or less than the writer's 5 s depending on load: 2 of 12 runs failed on the Mac and 4 of 12 on dlb2, not all |
| why the first fix seemed to work | it was measured with standalone `cell`, which starts a fresh pool on a fresh copy and never restores |
| "on unknown" in the message | the holder record's host field comes from `HOSTNAME` or `COMPUTERNAME`; the bench's children do not export it |

The fixed build fails at more pool sizes than the old one, which failed only at p30. The old build waited for
the lock and then answered stale, while the fixed build takes the lock as soon as it is free, so any kept reader
that notices starts the rebuild at once. This explanation was not tested.

## 4. The textbook patterns, and where ours departs from them

| our mechanism | textbook pattern | where it departs | cost |
|:--|:--|:--|:--|
| pages copied on write, root last, a stamp per page checked after the copy | copy-on-write publish (RCU) with a version check (seqlock) | old pages are reused after a fixed delay, not when readers are known to be gone | a stalled reader restarts, then falls back to its own store; speed only |
| an answer comes from one snapshot generation, checked file by file against the disk | snapshot isolation (MVCC) | only the current and previous pages are kept | none for the calls we serve |
| one lock for writers | a single-writer mutex | **readers also take it to repair the snapshot, including a full rebuild** | a repair blocks every writer for its whole length: **the failure** |
| validate, then commit under a short exclusion | optimistic concurrency | the commit can be a full rebuild, so the exclusion is not short | as above |
| the snapshot file held open from open | a handle to a versioned object, reopened when the version changes | the handle is never compared with the path | a deleted and recreated snapshot is never seen; the reader keeps finding differences that only a rebuild clears |
| polling `try_lock` | a fair queue | none: whoever polls at the right moment wins | a writer can lose for its whole 5 s to frequent pollers (a separate finding) |

## 5. What the model serves, and what a fix must keep

The consumer is the rdm MCP server: long-lived readers, many reads, rare writes by agents (one a second at most),
and occasional edits by git or by hand.

| property | what it buys (measured) | a fix must not |
|:--|:--|:--|
| readers share one snapshot file and hold no store | 30 readers cost a few MB instead of about 30 GB | make readers hold a store, or fall back to their own store on every change of shape |
| an answer costs one `stat` and a page copy, without a lock | about 364k reads/s in 30 processes on dlb2 | add a system call to a call that finds nothing changed |
| a write publishes only the pages it touched | a write costs what it touches | rebuild what a patch can cover, or overwrite a page that a live root names |
| one writer of the snapshot at a time | correctness | let two processes write the same snapshot file |

## 6. The fix

| part | what | where it runs | cost |
|:--|:--|:--|:--|
| **A. Notice a replaced file** | when a file differs, before trusting the result, check whether `.rdm/snapshot` is still the file the reader holds; if it is not, reopen it, then decide | only when a file differs; the hot path is unchanged | one check per difference |
| **B. Rebuild off the lock** | on a change of shape, the reader builds a new snapshot into a side file from a store it opens without the lock. Then it takes the writer's lock, checks that no writer published since the build began, and renames the side file into place. If a writer did publish, it drops the build; the next difference starts it again. Other readers pick up the new file through A | the lock is held only for the check and the rename | one transient store during the build, as today |
| **B'. One builder at a time** | a separate builder lock, tried once with no wait, so that after a `git checkout` one reader builds while the others answer from the snapshot and look again later. Today the writer lock plays this role; without it, 30 readers would each build a store of about 1 GB | before the build | none |
| **C. Open without waiting** | a reader that finds no usable snapshot at open uses the same off-lock build instead of waiting up to ten minutes | at open | none beyond B |

Not proposed: a longer lock timeout, which only hides the problem, and a fair lock queue. Once no one holds the
lock for more than milliseconds, the unfair queue matters much less. It stays a finding.

Risks to check before claiming the fix works on all three OS:
- On Windows, renaming over a file that other processes hold open, and identifying the file without device and
  inode numbers (a random id in the snapshot header would work on every OS).
- Memory during a build: one transient store, never one per reader. The builder lock must hold.

The bench keeps its restore as it is. Deleting `.rdm` under live readers is what `git clean -X` does to a real
MCP server, so the engine must survive it. Once part A is in place, the kept readers reopen instead of
rebuilding, and the restore no longer contaminates the next cell.

## 7. How to check it

- A guard test for each part, red on b51157e4:
  - a writer never waits more than milliseconds while a reader rebuilds after a change of shape;
  - a reader that keeps the old snapshot after `.rdm` is deleted and recreated serves the new one.
- The matrix's own path: the `conc_procs_p*_w1` cells under snapshot at 16000 x 10, in session order (position 1
  and later), on the Mac, dlb2 and bic-msi, with the rebuild count and the writer's longest lock wait recorded
  per run.
- The rerun's other cells are unaffected: the write cells already pass under notify and snapshot on the Mac.
