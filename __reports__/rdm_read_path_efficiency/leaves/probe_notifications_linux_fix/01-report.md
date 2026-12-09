# Probe: does the Linux fix make change notifications exact, and does Windows overflow silently? (findings)

Date: 2026-12-09. Leaf `probe_notifications_linux_fix`. Follows the baseline probe P6 (`../probe_notifications/01-report.md`).

## What this means for option B (replace the per-file `stat` walk with OS change notifications)

- **Linux is exact with the fix, and the fix is cheap.** When the watcher is told about a new directory, putting a watch on it and then listing it once recovers every file `git checkout` wrote there before the watch existed. Over 10 repeats at each of 10, 1 000 and 16 000 files, the fix-on arm missed **0 of 170 100** expected paths; the fix-off arm, run in the same session on the same host, lost files in 27 of 30 repeats. The cost is one extra watch and one `read_dir` per new directory.
- **Windows can lose events, and nothing tells the caller.** A fast writer (16 threads, 200-character names, about 4 000 to 8 000 files per second) made `ReadDirectoryChangesW` overflow: up to 1 455 of 40 000 files were never reported, and the crate (`notify` 8.2.2) gave no rescan flag and no error. A consumer that is slightly slow (200 microseconds per event) lost 53 to 73 percent of the files. This matches what the crate's source does with the overflow signal (it ignores the byte count). **So on Windows option B cannot trust the absence of a signal: it needs its own bound** (a full walk after a burst or on a timer, or its own handler for the overflow signal, which means direct `ReadDirectoryChangesW` bindings). `git checkout` itself never overflowed (16 000 files, 0 missed, repeating the baseline).
- **The crate builds under the 1.88 MSRV.** `notify` 8.2.2 itself declares 1.88; what needs 1.91 is its newest helper `notify-types` 2.3.1 (and `notify` 9.0.0). With the root workspace's `rust-version = "1.88"` and `resolver = "3"`, cargo picks `notify-types` 2.2.0 by itself. No pin is needed, but the dependency decision should record that a lock refresh must keep that resolver (see the crate answer).

## Results

Probe code: committed on the leaf branch as `chore(probes): rebuild the notification probe with the watch-then-list switch` (4241ed42), the P6 harness restored from git history (`1441ca8b^`) with a `--fix on|off|both` switch, a flood writer and a consumer delay added. The source and lock hashes on dlb2 and bic-msi matched the worktree (`main.rs` sha256 196b03cd...). Built `--release --locked`, dlb2 with `cargo +1.88`. The consumer of events is a channel filled by the backend's own thread, so a loss is the backend's. Expected values were written before the runs: Linux fix-on 0 missed, fix-off the baseline's misses; Windows an overflow from a fast enough writer, silent.

| host | machine | filesystem | version | notes |
|:--|:--|:--|:--|:--|
| dlb2 | 28 cores, Ubuntu 24.04 | ext4 | Linux 7.0.0-42, git 2.43.0, rustc 1.88 (build), `notify` 8.2.2 + `notify-types` 2.2.0 | max_user_watches 65536, max_queued_events 16384; load 0.07 at start, 0.39 after the last case (nothing else running) |
| bic-msi | Raider GE76 12UGS, Windows 11 | NTFS | git 2.36.1.windows.1, cargo 1.100.1, same lock | `notify` 8.2.2 buffer 16 KiB; CPU 0 to 12 percent between runs |

### dlb2, `git checkout` bursts into new directories, fix off against fix on (same session, arm order alternating per repeat, 10 repeats)

Gate: zero missing with the fix on; fix off reproduces misses. Missed is by exact path; all misses are `add_in_new_dir` files under a directory whose creation was reported. No rescan flag or error in any of the 60 runs.

| case | files changed | expected fix off | seen fix off (repeats with a miss; per-repeat misses) | expected fix on | seen fix on |
|:--|--:|:--|:--|:--|:--|
| checkout_10 | 10 | misses, as the baseline's small burst | 8 of 10; 1 of 3 new-dir files in each | 0 missed | 0 of 10 repeats missed |
| checkout_1000 | 1 000 | misses (baseline worst 31 of 250) | 10 of 10; 1,1,1,1,1,2,3,6,14,24 | 0 missed | 0 of 10 repeats missed |
| checkout_16000 | 16 000 | misses (baseline worst 158 of 4 000) | 9 of 10; 0,1,1,1,1,1,1,1,2,13 | 0 missed | 0 of 10 repeats missed |

Fix off reproduces the loss in kind (silent, new directories only, always under a reported directory, no flag) but at the low end of the baseline's size: the baseline's three 16 000 repeats lost 158, 31 and 1; these ten lost at most 13 and usually 1. The loss depends on how fast the watcher thread follows the writer, so the size moves between sessions; the exactness of the fix does not depend on it (0 in all 30 fix-on runs, 98 000 events per 16 000 run).

### bic-msi, a writer fast enough to overflow `ReadDirectoryChangesW` (fix switch off; this OS has no new-directory race)

Writer: threads create files `d<k>/<name>` as fast as they can into pre-made directories, truth is every path created. "Rate" is files created per second over the writing phase, while the machine was otherwise idle. Three repeats per row, fix off.

| threads | name length | consumer delay per event | files | rate (files/s) | expected | seen (missed per repeat) | rescan flag or error |
|--:|--:|--:|--:|--:|:--|:--|:--|
| 8 | 100 | 0 | 40 000 | 1 624 to 2 498 | 0 or overflow | 0, 0, 0 | none |
| 8 | 200 | 0 | 40 000 | 1 413 to 2 055 | 0 or overflow | 0, 0, 0 | none |
| 16 | 200 | 0 | 40 000 | 3 935 to 4 829 | overflow | 475, 1 455, 1 055 | none |
| 8 | 200 | 200 us | 20 000 | 1 455 to 3 954 | overflow | 14 601, 10 568, 11 003 | none |
| 16 | 200 | 500 us | 20 000 | 3 897 to 8 107 | overflow | 18 087, 17 585, 17 690 | none |
| git checkout | 16 000 | 0 | 16 000 | minutes per run | 0 (baseline) | 0 (1 repeat) | none |

How an overflow reaches the caller: **it does not.** In every row with a loss the crate delivered fewer events than a complete run would (75 156 to 78 487 against 80 001, down to 2 366 at the slowest consumer) and no `Flag::Rescan`, no `Err`, no log. This is what the source does: `notify` 8.2.2 `windows.rs`, `handle_event`, takes the completion's byte count as `_bytes_written`, never reads it, re-arms the read and parses an empty buffer, so the zero-byte successful completion that Windows uses to say "overflow" is swallowed. Highest rate that did not overflow: 2 498 files per second (8 threads, 100-character names); the first overflow came at about 3 900 to 4 800 files per second with the same 16 KiB buffer. A realistic read-path consumer does work in its callback, which is the delayed rows. Only one `git checkout` repeat at 16 000 files was run on Windows (about 15 minutes each, and P6 had already shown 3 of 3 clean), so the tail of the matrix was stopped.

## The crate and its MSRV (for the coordinator's dependency decision)

| choice | builds under 1.88? | evidence | cost |
|:--|:--|:--|:--|
| `notify` 8.2.2 with `notify-types` 2.2.0 | yes | `cargo generate-lockfile` in a manifest with `rust-version = "1.88"` locks exactly this ("highest Rust 1.88 compatible versions", it reports `notify` 9.0.0 and `notify-types` 2.3.1 as available but needing 1.91); `cargo +1.88 check --locked` on the Mac and `cargo +1.88 build --release --locked` on dlb2 both succeed; `cargo metadata` shows `notify` 8.2.2 declares 1.88 and every Windows-only dependency (`windows-sys` 0.61.2 at 1.71, `windows-link` at 1.71) is below it. The Windows build ran on rustc 1.100.1, not 1.88. | 18 packages in the probe's lock; no pin needed under the root's `resolver = "3"` and `rust-version = "1.88"`; the lock must be refreshed with that resolver, or `notify-types` pinned `=2.2.0`. Does not report a Windows overflow. |
| `notify` 8.2.2 plus a periodic or burst-triggered full walk on Windows | yes, as above | the table above | Keeps one crate; Windows exactness rests on option A's walk as the bound |
| direct bindings: `inotify` 0.11.5 (1.70), `windows-sys` 0.61.2 (1.71) | yes (declared MSRVs) | `cargo metadata` | We own the recursion, the new-directory race and, on Windows, the zero-byte overflow check, so the overflow becomes detectable; more code and tests, per OS |
| `notify` 9.0.0 | no, needs 1.91 | `cargo generate-lockfile` output | n/a |

The recommended reading: `notify` 8.2.2 for Linux and macOS (with the fix above), and on Windows either the full-walk bound or direct `ReadDirectoryChangesW` bindings, since the crate cannot say it overflowed. That decision stays with the coordinator and Eliott; no root `Cargo.toml` or `Cargo.lock` was touched.

## Fix as probed

On every reported creation or move-in whose path is a directory: add a recursive watch on it, then walk it once (recursively) and treat every entry as reported. Files written after the watch is in place are reported by the backend; files written before it are in the walk. The probe's version lives in the consumer callback, using the crate's `watch` call; `store_b_notifications` can do the same in its own event loop.

## Caveats

- Fix off reproduces the baseline's kind of loss but not its worst size (13 against 158 of 4 000); see Results.
- The Windows flood rate is limited by file creation on this machine (about 2 000 files per second per 8 threads); the overflow thresholds are this machine's, with its IT-managed security software, and say "possible and silent", not "at this rate everywhere".
- The delayed-consumer rows model a callback that does work; they are not `git checkout`. The consumer delay sits in the crate's own thread.
- Same-tick, rename-over and in-place cases were not rerun; P6 covered them.

## What was reused, and the cleanup

- Reused: the P6 probe (`main.rs`, case definitions, scoring, ground truth from `git diff`, repeat count of 3 raised to 10), recovered from git history, and the `notify` crate with its own `[workspace]` and lock. Nothing new elsewhere.
- Host scratch deleted: dlb2 `~/rdm-redesign/probe_notifications_linux_fix/` (sources, `target`, scratch trees); bic-msi `%USERPROFILE%\rdm-redesign\probe_notifications_linux_fix\` (verified `Test-Path` False, no `git`, `cargo` or probe process left). The crate sources downloaded to dlb2's shared `~/.cargo/registry` were left (shared cache). The Windows run was stopped by killing its own PowerShell and probe processes. No setting or package was changed on any host.
