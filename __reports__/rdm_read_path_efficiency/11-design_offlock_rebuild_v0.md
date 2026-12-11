# Design: the snapshot rebuild leaves the writer's lock (before any code)

Report type: design note (phase 1 of the fix in report 10). Base: feat 7f0d16c5, code read at b51157e4. Date: 2026-12-11.
Status: approved by the coordinator with the six decisions and two conditions recorded in the last section.

## What it means for the next step

The fix is smaller than it looks if the lock gets one owner. Three things in this note change what report 10 proposed, and
need a decision before code:

1. **Validating "no writer published since the build began" cannot work.** The bench writes a comment every second and a
   rebuild at 16000 x 10 takes 4 to 440 s, so the check would fail on every build and the rebuild would loop for ever. The
   swap checks only what protects correctness (it holds the lock, so no writer is mid-write), and the ordinary repair path
   catches up on what was written during the build (section 2, B).
2. **Three other places in the reader wait for the lock or hold it long**, not two: the open (ten-minute wait), the
   in-place full rebuild, and `resume` (a reader that fell back to its own store calls `publish_snapshot`, which waits up
   to `lock_timeout`). All three go through the new path.
3. **Without a hold-off, the fix creates a new storm.** Today a rebuilding reader holds the lock, so 29 other readers
   fail their try at once and cheaply. Off the lock, each of them would take the lock, read, find "full rebuild needed",
   release, and repeat on every call, which starves the writer the same way (report 10, last row of section 4). So a
   reader that finds a rebuild under way elsewhere stops trying for a short time.

## 1. One owner for the lock protocol

`lock.rs` becomes the only module that touches a lock file. Its module doc carries report 10's events and overlap table, so
the model lives next to the code that enforces it. Every acquisition names a role; the role fixes the file, the wait and
the longest hold. Nothing else in the crate calls `WriterLock::acquire` (the tests keep it as the low-level primitive).

| role | who | file | wait | longest hold |
|:--|:--|:--|:--|:--|
| writer | `Store::lock`, `Store::publish_snapshot` | `.rdm/lock` | up to `lock_timeout` (5 s) | one write (its own full publish when the light path cannot take it; see 7) |
| patch | a reader bringing named files up to date | `.rdm/lock` | none (one try) | one light patch, milliseconds |
| swap | the builder, to install a finished file | `.rdm/lock` | up to `SWAP_WAIT` = 250 ms | a rename |
| builder | one reader at a time, for a whole rebuild | `.rdm/builder.lock` | none (one try) | the build; blocks no writer, no patch |

`take(root, role, ..)` returns the held lock, records the holder, and counts. A reader can reach only patch (no wait),
swap (bounded, once per build, by a process that is already inside a rebuild) and builder (no wait). No reader can reach
a waiting take of the writer lock, and none holds it longer than a patch or a rename. The structure is the guard: the
wait of each role is in one table, not in call sites.

```mermaid
sequenceDiagram
    participant K as reader that notices (builder)
    participant O as other readers
    participant W as writer
    participant F as .rdm/snapshot
    K->>K: patch says full rebuild needed (lock released at once)
    K->>K: builder lock: free, taken
    O->>O: builder lock busy: answer from the snapshot, flag stale, hold off 200 ms
    K->>K: open a store, write .rdm/snapshot.new (no lock, W keeps writing into F)
    K->>W: swap: take .rdm/lock (up to 250 ms)
    K->>F: rename snapshot.new over snapshot, release
    O->>F: a file differs: read the id in the header, it changed: reopen, mark unknown
    O->>O: sweep, patch what the build missed (comments written during it)
```

## 2. The four parts, placed in that shape

**A. Notice a replaced file (the reader).** The snapshot header gets an 8-byte file id at offset 32 (random: a hash of
the clock, the pid and a counter, with the existing `digest`; no dependency). `Snap` reads it at open. When
`SnapshotReader::differs` finds a difference against the generation held, it reads the id at the path (one open and one
8-byte read) and compares. If the id changed, or the path is gone: reopen (`Live::open`), mark the reader unknown (the
next tree or history call sweeps), count `reopens`, and judge the file against the new one. This runs only when a file
differs, so a call that finds nothing changed costs nothing more. The id works on all three OS; inode numbers are not
portable (Windows needs a handle query, and they are reused after a delete). The layout version goes from 2 to 3, so an old
file is "another layout" and is rebuilt through the path below.
Detail to keep: `answer_from_snapshot` decides "a newer snapshot was published meanwhile" by comparing the generation; a
reopened file can have the same number, so it compares (reopens, generation).

**B. Rebuild off the lock (the builder).** New module `snapshot/rebuild.rs`, one function, three steps:

1. builder lock (no wait); if busy the result is `Busy`.
2. store (a fresh `CachedCampaign::open`, or the reader's own fallback store, refreshed) and `publish_full` into
   `.rdm/snapshot.new` (not `.rdm/tmp`, which the writer's recovery empties). The existing writer is reused: `publish_full`
   and `Snap::create` take the target path as a parameter instead of building it.
3. swap: writer lock, role swap; drop the file handle; `rename(snapshot.new, snapshot)`; release. If the swap lock stays
   busy past 250 ms, or the rename fails, the side file is removed and the result is `Dropped`; the next difference starts
   again.

*What the swap validates, and what it does not.* It validates by holding the lock: no writer is mid-write, and the rename
is atomic. It does not compare generations. The installed file is an image of the disk at the moment the build began;
every file a writer, git or a hand wrote after that differs from its record by signature, and the existing repair path
patches it, one light patch per reader call, under the patch role. A node created during the build is the one case the
reader cannot patch (it needs a store), so it starts another build, which converges unless nodes are created faster than
one per build; if the rerun shows otherwise, the extension is one catch-up round before the swap (refresh the store, patch
the side file off the lock with the writer's light path), not a validation. Not built now.

*Readers that still hold the old file.* Nothing happens to them: they keep a consistent, older image through their open
handle (Unix, and Windows if the probe in section 5 passes), answer from it per file as today, and at their first
difference reopen through A. The old inode goes when the last handle closes.

*The builder lock file.* `.rdm/builder.lock`, whole-file advisory like the writer lock, with its holder record in
`.rdm/builder.json`. Each build writes its own side file, `.rdm/snapshot.new.<pid>-<nanoseconds>`, and the builder that
holds the lock first removes every side file it finds (any belongs to a dead or superseded builder, a `kill -9` included).
Deleting `.rdm` under a builder gives a new `.rdm` with a new builder lock, so two builders can overlap once and make two
transient stores; because the side names differ, the first one's rename finds no file and is dropped, and it can never install
the second one's half-written file. (An earlier version of this note called the overlap harmless on a shared side name; it
was not.)

*Hold-off.* A reader that gets `Busy` keeps the files as `pending`, answers stale and does not try a repair again for
`BUILD_HOLDOFF` = 200 ms. Reopening through A is not held off, so the swap is picked up at once. Held off after the
builder lock only, not after a busy writer lock, so the existing test of a change seen before a lock timeout is unchanged.
A dropped build is held off too, and the hold-off doubles with each drop in a row (200 ms up to 12.8 s), so a rename that is
always refused cannot become a rebuild on every call; a swap resets it.

**B'. One builder at a time.** The builder lock above; it is the only thing that keeps memory at one transient store
(about 1 GB at 16000 x 10) instead of one per reader.

**C. Open without waiting for the writer lock.** `obtain` becomes: `Live::open`; else `rebuild`; on `Busy` the opener polls
`Live::open` every 50 ms and retries the builder lock. It waits for a result only the builder can give, bounded by the
builder's life (the kernel frees the lock when it dies, and the opener then builds), with no timeout and no writer lock. This
replaces the ten-minute loop. The alternative, a store of its own at once, costs 29 GB when 30 readers open together,
which is the case the wait exists for. `resume` uses the same `rebuild`, passing its own fallback store, so a fallback
reader no longer waits on the writer lock either.

## 3. What is deleted

| item | file |
|:--|:--|
| `OPEN_WAITS` and its doc | `snapshot/mod.rs` |
| `obtain`'s loop, its `own` closure and the lock witness | `snapshot/reader.rs` |
| `publish_in_full` (the rebuild under the patch lock) | `snapshot/reader.rs` |
| `Store::publish_snapshot_held`, and `CachedCampaign::publish_snapshot_held` | `write.rs`, `cache.rs` |
| `take_lock` and the holder construction | `write.rs` (moves into `lock.rs` as `take`) |
| `use crate::write::take_lock` | `snapshot/mod.rs` |
| the `Snap::create(root)` path that is built inside the function | `snapshot/format.rs` |

Kept, with their role: `pending` (the watcher's drained names are lost without it; now also holds files across a hold-off);
the zero-wait republish (it is the patch role, minus its rebuild tail). `lock_timeout` stays in `Config` for the stores the
reader opens. No test becomes obsolete: `one_process_builds_after_an_outside_create_or_a_foreign_snapshot` is the guard for
the builder lock and is adapted (it counts builds and store reads; both still hold).

## 4. Observability

Already recorded: per reader, `ReaderStats` (`republishes`, `full_publishes` = rebuilds it ran and swapped, `stale_answers`),
printed with the pid in the bench's reader log, so who ran each rebuild is known. The writer's wait the bench records is the
harness mutex of the in-process cells (`harness.writer_lock_wait`), not the engine lock, so the writer's longest lock wait
is not recorded today.

Added, the minimum, built the way the profiling spans are (Eliott's condition):
- `lock/observe.rs`, behind the `lock-trace` feature of `rdm-engine`, off by default and forwarded by an `rdm-bench` feature of
  the same name (not depended on outright, so `cargo test --workspace` does not turn it on). Without the feature every call
  is an empty inline function and its two guard types are zero-sized: no atomic, no field with content, no extra type. The
  product calls it at the acquire and release points of `lock.rs` and at the three outcomes of the rebuild; never in a read.
- With it: per role `taken`, `refused`, longest wait and longest hold, and the process's `reopens` and rebuild outcomes
  (`swapped`, `dropped`, `busy`). `ReaderStats` is unchanged.
- the holder record gets `role` (`LockHolder.role`, serde default `"writer"`), so a `Locked` message reads "locked by pid N as
  swap". It stays in the product: it is part of the error a user reads. This touches `rdm-schema/src/error.rs`.
- the bench, with the feature, prints `engine_writer_lock_wait_max_ns` and `engine_writer_locks` from the cell process, `csv.rs`
  parses them into the row `engine.writer_lock_wait_max`, and the reader log line carries the reader process's trace.

The "unknown" host stays a finding: std has no hostname call, and the portable fix is a dependency. Role and pid identify
the holder on one machine.

## 5. Windows

What the code relies on: files opened by std are opened with all three share modes, including delete, so renaming over
`.rdm/snapshot` and deleting `.rdm` while readers hold it should succeed, and a reader's open handle goes on reading the old
image. This is assumed, not checked here (no Windows host in this session). Hazards: a rename or delete that fails with
access denied (the build is `Dropped`, no harm); a deleted name that stays "delete pending" while a handle is open, so the
writer cannot recreate `.rdm/snapshot` (the bench's restore would then fail to publish).
bic-msi check: the two guard tests are the probe, since they do exactly this (a reader holds the old file open while the
builder renames over it; a reader holds the file while `.rdm` is deleted and recreated). Run them there, then the
`conc_procs_p*_w1` cells at 16000 x 10 in session order. A failure in either guard is the finding, not a flake.

## 6. Guards (exactly two, red on b51157e4)

1. *A writer never waits more than milliseconds while a reader rebuilds after a change of shape.* New, in
   `tests/snapshot.rs`, built from the existing hooked-fs fixture of the builder test: a reader on a campaign where a node was
   created outside is slowed in its reads so the rebuild lasts over a second; once its rebuild has begun, a writer with a
   200 ms `lock_timeout` writes a comment from another thread. Pass: the comment succeeds in under 200 ms. On b51157e4 the
   writer gets `Locked`.
2. *A reader that held the snapshot from before `.rdm` was deleted serves the new one.* New: the reader opens, `.rdm` is
   deleted and a comment file removed (the bench's restore), a handle publishes a fresh snapshot, the reader asks for that
   node. Pass: the answer is right and the reader ran no rebuild and no patch (`full_publishes == 0`, `republishes == 0`;
   both fields exist on b51157e4). On b51157e4 the reader rebuilds in full under the lock.

Both are cheap, and both are the Windows probe. The counter assertions use fields that exist on b51157e4, so the red run
needs only the test files copied onto that commit.

## 7. Size, cost, and what stays open

| | lines (estimate) |
|:--|:--|
| `lock.rs` (roles, doc of the model, stats, holder role) | +110 |
| `snapshot/rebuild.rs` (new) | +70 |
| `reader.rs` (reopen, hold-off, rebuild call sites) | +60 / -70 |
| `format.rs`, `publish.rs`, `mod.rs`, `cache.rs`, `write.rs` | +45 / -50 |
| `rdm-schema/src/error.rs`, bench (2 files) | +16 |
| tests (two new guards, one adapted) | +85 / -10 |
| total | about +390 / -130; the lock module doc is 60 of the added lines |

Memory during a build: one transient store, held by the process that owns the builder lock, never one per reader. Hot path:
unchanged, no system call is added to a call that finds nothing different; the reopen check and the hold-off run only when a
file differs.

Residual, not fixed in this branch (findings):
- The builder's own call blocks for the build, as the rebuilding reader's does today; it no longer blocks writers or other readers.
- A writer's own full publish (compaction due, no room, interrupted publish) still holds the writer lock for the whole build.
- The unfair polled lock (report 10): the hold-off and the short holds make it matter less.
- The holder record's "unknown" host (std has no hostname call; the portable fix is a dependency).
- An opener that finds no snapshot while a builder is alive but stuck waits with no bound, by design: the alternative is a store
  per opener, about 1 GB each at 16000 x 10.
- The build now reads the files while a writer may be mid-write, where the old rebuild ran under the writer lock. Its
  diagnostics after a half-applied multi-file write (an intent record half done) are unverified. A stress probe is the check,
  not a kept test.

## Changes after review

- The id at the path is read once per call (and once under the patch lock), not once per file that differs.
- No file at the path (a `git clean -X`) is not a fault: the reader answers from the image it holds, stale, and the next repair
  rebuilds through the one builder. A store of its own is the fallback only if the build fails.
- The writer's page pool is reset when the file id it last wrote to changes, since its page numbers belong to the old file.
- A study-contract change: the stages `engine.writer_lock_wait_max`, `engine.snapshot_reopens`, `engine.builds_swapped`,
  `engine.builds_dropped` and `engine.builds_busy` are harness-style span rows (hits, no site, no track), counted per window over
  the cell's process and its reader processes, with the trace reset at the start of each window.

## Decisions taken, and two conditions

Decisions: swap waits up to 250 ms; no generation check at the swap (with a 1 s write rate and a 4 to 440 s build the check
fails on every build); the opener waits for the builder, its only end being the builder's liveness; `role` in `LockHolder`
with a serde default so an old record still parses; the two bench edits; layout 2 to 3, where a v2 file goes down the
rebuild path (never an error or a reader's own store), shown by the existing foreign-snapshot test.

Condition A, the publisher invariant, written in the lock module doc and enforced in the patch role: under `.rdm/lock` a
publisher writes only to the file that is at `.rdm/snapshot` now. The writer reopens by path at each publish; a reader's patch
writes through its held handle, which after a swap is the old unlinked file. So under the lock, before patching, the patch
role reads the id at the path (one positional read); if it differs it reopens and patches the new file.

Condition B: everything on the deleted list goes in this branch, with every doc comment, report reference and test name that
names it.

Original questions, for the record:

1. Swap waits up to 250 ms (recommended) or tries once and drops the build on a busy lock.
2. No generation validation at the swap, repair by the existing path (recommended; reason in the first section).
3. The opener polls for the builder's result instead of building a store of its own (recommended).
4. `role` in `LockHolder`, which touches `rdm-schema`.
5. The bench's two small edits for the writer's longest lock wait.
6. Snapshot layout version 2 to 3.
