# intent_race: the intent-file failures of `conc_procs_p30_w4` are not an engine race

**So what.** The engine protocol is sound, so no engine change, guard or design change is made. The failure comes from the bench cell, which deletes `.rdm/` while its writer processes are still running. The fix belongs to `bench_cells`; it is described below and not applied here.

## The symptom

2 of about 36 four-writer windows failed on `.rdm/intent/<ulid>.json` with `No such file or directory` or `Invalid argument` (bench_cells report, "torn read" paragraph).

## What the engine does with an intent

Every touch of an intent file is under the writer lock, which is `flock` on `.rdm/lock` (fs4 1.1.0, `unix.rs`):

| call | file:function | lock |
|:--|:--|:--|
| the check, then the publish of the record | `intent.rs:begin`, from `write.rs:apply_plan` | held (`run` takes it first) |
| the listing and the reads of every record | `intent.rs:pending`, from `write.rs:recover_locked` | held (`run` and `recover`) |
| the removal | `intent.rs:complete` | held |

Nothing else in the crates reads or removes an intent: no reader, no builder, no watcher. The one unlocked writer of `.rdm/tmp/` is the builder's holder record, which recovery may delete, and that is harmless to the builder's own build. So a writer never reads another live writer's in-flight intent, and `pending` meeting a vanished record (`NotFound`, `continue`) could happen only after the lock was broken. The design (`store.md`, Intent and recovery, Lock) matches the code: recovery runs under the lock, and an intent is published by one rename.

## The root cause: `.rdm/` is removed under the live writers

`crates/rdm-bench/src/cells/concurrency.rs`, `procs_window`, on `task/rdm-write-path-bench_cells`:

1. `Writers::start` spawns the writer processes and `writers.go(seconds)` starts them. `pool.run` then runs the readers.
2. When the readers are collected, and the window is not a session window or a read failed, `pool.quit()` runs. It ends with `std::fs::remove_dir_all(self.dir.join(".rdm"))` (`ReaderPool::quit`).
3. Only after that does `writers.collect(seconds)` wait for the writers' `end`, and only then `drop(writers)`.

The four writers fire on the same one-second ticks and queue on one lock, so the last writer's last write is still in flight when the readers finish. `quit()` has to wait for about 26 reader processes to exit before it deletes, and that wait is the only slack. A write caught in it loses its `.rdm/` (lock file, `tmp/`, `intent/`) under it:

- `tmp` or `intent` vanishes: `ENOENT` on `.rdm/intent/<ulid>.json` (`begin`, `complete`).
- The directory and its `lock` are recreated by the next `Lock::acquire_as`, which does `create_dir` and opens a fresh `.rdm/lock`. Two writers then hold "the lock" on two inodes, which gives the second symptom class (duplicate ids, a recovery that finds files another writer made).

This matches the "after an unclean copy" remark: a window that fails kills the writers mid-write and leaves a dirty copy.

## Reproduction at the engine level

A throwaway integration test (deleted) ran W writer processes (the test binary re-run as a child, one `CachedCampaign` each, default `Fsync` tier) in a loop of create (intent), comment, delete (intent), with R reader processes on `SnapshotReader`.

| condition | runs | result |
|:--|:--|:--|
| no interference, W=4, R=0..30, 6 to 15 s | 24 | 22 clean; 2 `Locked` after the 5 s default timeout, tight loops with no pacing (lock contention, not a fault) |
| no interference, in-process, 4 threads with their own handles, create/delete loops, 0 or 8 readers | 5 | 0 errors |
| parent runs `rm -rf .rdm` halfway, W=4 | 19 | 13 error lines over the runs: `.rdm/intent/<ulid>.json: No such file or directory` (twice), `_amendments`, `_comments` and `.rdm/.gitignore` ENOENT, and `DuplicateId` ("the file already exists", sometimes "the interrupted write is held in .rdm/intent/...") |

`Invalid argument` was not seen; it is the same family (an `fsync` or `rename` on a directory or file that was unlinked), and I did not chase it. A 30-reader, 4-writer window under a load average of about 30 did not fail on its own in 24 runs.

## Verdict

- Code or design: neither. The lock, the intent and recovery are consistent, and `.rdm/` is untracked scratch that the engine does not claim to survive being deleted under a live writer (the lock file's inode is the lock).
- Fix: none in the engine. In `bench_cells`, collect and drop the writers (`writers.collect(seconds)?; drop(writers)`) before `pool.quit()` and before any restore that removes `.rdm/`. The same ordering applies to the failure path, where the writers should be killed before `.rdm/` is removed.
- Rejected engine changes: tolerating `NotFound` in `pending` or `complete` would hide a broken lock instead of fixing it (a vanished record only means "completed" while the lock is held); a lock that checks its inode against the path on every call would add a `stat` to every write for a fault that only a foreign `rm -rf` causes.
- Guard: none added. A test that is green on the base cannot show a fix, and the engine already has `lock.rs` and the crash guards for the protocol.

## Files touched

Only this report. The probe test and the build directory were deleted.
