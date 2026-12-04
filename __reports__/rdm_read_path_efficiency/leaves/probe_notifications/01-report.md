# Probe P6: do change notifications report every change? (observation)

Date: 2026-12-04

---
type: observation
topic: rdm_read_path_efficiency/leaves/probe_notifications
spotted-during: probe P6 of the rdm-read-path measurement campaign (leaf `probe_notifications`), run on the Mac, dlb2 and bic-msi
date: 2026-12-04
domain: code
confidence: confirmed
urgency: medium
deferred-because: n/a, this is the leaf's own deliverable; it feeds `architecture_report`, which decides whether option B can replace the per-file `stat` walk
---

## Answer

Measured through the raw `notify` 8.2.2 backend (recursive watch, no debouncer), with the real actors (`git checkout`, the store's temp-file-then-rename, in-place writes), three repeats per case.

- **macOS (FSEvents, APFS): yes for these cases.** All 18 repeats of all six cases reported every changed path (0 missed, no rescan flag, 0 late), including the 16 000-file burst. The documentation promises that a buffer loss is signalled (MustScanSubDirs), and none occurred.
- **Linux (inotify, ext4): only with a fallback, and the loss is silent.** Files that `git checkout` writes into a directory it has just created are sometimes never reported: `notify` adds the watch for the new directory only after it has read the directory's Create event, and never replays files already inside. Worst repeat: 31 of 250 such files missed at 1 000 and 158 of 4 000 at 16 000; the 10-file burst lost none. No overflow flag came with any loss. Modify, delete, rename-over, in-place and same-tick were all reported in full.
- **Windows 11 (NTFS, ReadDirectoryChangesW): yes in every measurement, but not provably.** All cases reported every path, including the 16 000-file burst (0 missed in 3 of 3 repeats), so the large silent loss I expected did not happen. The `notify` 8.2.2 source still has no path by which an overflow could reach the consumer (see Fallback), and this probe never provoked one; the "yes" holds at `git checkout` speed only.

Four of the 18 expectations did not hold: three were wrong and one was right in kind but wrong in size (Results, column match). The expected column was written from the documentation before any run and is reproduced unchanged.

## Results

Probe: `probes/notifications/src/main.rs` at HEAD `0cbd104ae75d9df0bc0501b5637ccccc98332662` (committed; `git diff` clean before copying; the source and lock hashes on dlb2 and bic-msi matched the worktree). Built `--release --locked`. Three repeats per case (`--repeat` 3), each in a fresh scratch tree; the quiet window was 2 s and the tail 3 s; where repeats differ the worst repeat is shown. The consumer of events is the fastest possible one (a channel filled by the backend's own thread), so a loss here is the backend's.

| host | OS | machine | filesystem | kernel or OS version | relevant limits and notes |
|:--|:--|:--|:--|:--|:--|
| Mac | macOS 26.6.2 (25G83) | Mac15,7, Apple M3 Pro | APFS | Darwin 25.6.0, git 2.50.1 | FSEvents via notify 8.2.2 (latency 0, FileEvents, NoDefer); 1-minute load at each run 3.0 to 4.4 (16 000 burst 4.4) |
| dlb2 | Ubuntu 24.04 (Linux) | 28 cores, 125 GB RAM | ext4 | Linux 7.0.0-42-generic, git 2.43.0, rustc/cargo 1.100.1 | max_user_watches 65536, max_queued_events 16384, max_user_instances 128; load 0.01 at build and 0.43 at run; notify-types 2.3.1 needs rustc 1.91 or newer, so the 1.88 toolchain on dlb2 cannot build this probe |
| bic-msi | Windows 11 Pro 10.0.26300 | Raider GE76 12UGS | NTFS | 10.0.26300, git 2.36.1.windows.1, cargo 1.100.1 | notify 8.2.2 buffer 16 KiB (BUF_SIZE 16384); CPU 13 % at the first check, 2 % before the build, 3 % before the run; Defender real-time off |

Expected (written from the documentation before the runs, unchanged) against seen. Seen is reported / missed / spurious / rescan or overflow flag / late. "files changed" is the number of paths changed in the case (same_tick: 1 000 files edited twice in each of two phases).

| host | case | files changed | expected | seen (reported / missed / spurious / rescan or overflow flag / late) | match? |
|:--|:--|--:|:--|:--|:--|
| Mac | checkout_10 | 10 | All 10 reported, 0 missed, no rescan, 0 late. Per-file events cover modify, delete and files in new directories. | 10 / 0 / 0 / none / 0 (3 repeats) | yes |
| Mac | checkout_1000 | 1000 | All 1000 reported, 0 missed, no rescan. Spurious 0 (directory events excluded by definition). | 1000 / 0 / 0 / none / 0 (3 repeats) | yes |
| Mac | checkout_16000 | 16000 | 0 missed and no rescan is the expectation. The docs promise that any buffer loss is signalled by MustScanSubDirs (+ UserDropped/KernelDropped), so a loss would be a rescan flag with a path "/" and never silent. A silent loss would be a surprise. | 16000 / 0 / 0 / none / 0 (3 repeats, about 52 000 notify events each) | yes |
| Mac | rename_over | 20 | 20 of 20 targets reported (rename flag on the target path, temp paths also reported), 0 missed, no rescan. | 20 / 0 / 0 / none / 0 (3 repeats; via .rdm/tmp and via same-directory temp both complete) | yes |
| Mac | in_place | 20 | 20 of 20 reported (ItemModified), 0 missed, no rescan. | 20 / 0 / 0 / none / 0 (3 repeats) | yes |
| Mac | same_tick | 1000 | A (back to back): 0 trials with no event; events per trial 1 or more (FSEvents ORs flags of one path, notify splits them per flag bit). B (reactive): 0 trials silent after the second edit: FSEvents hooks the vnode operation and does not depend on the mtime tick. | 1000 / 0 / 0 / none / 0; A events per trial min 1, mean 2.3 to 3.0, max 6; B 0 of 1000 silent, first edit always seen (3 repeats) | yes |
| dlb2 | checkout_10 | 10 | modify and delete: all reported. add_in_new_dir: 3 of 3 files mostly missed (git makes the directory and writes into it within microseconds, before notify reads Create(dir) and adds the watch), with the Create(folder) event reported. Silent: no rescan. | 10 / 0 / 0 / none / 0 (3 repeats) | no: nothing missed |
| dlb2 | checkout_1000 | 1000 | modify (500) and delete (250): 0 missed. add_in_new_dir: most of the 250 missed (roughly 80 to 100 percent; only a file written after the watch is added is seen, normally the later ones of each 8-file directory), each of the 32 new directories reported by Create(folder). Silent: no rescan expected at this size. | worst repeat 969 / 31 / 0 / none / 0 (missed 31, 30, 9; all add_in_new_dir, all under a directory whose Create was reported) | no: right kind, silent and no rescan, but 4 to 12 percent missed, not 80 to 100 |
| dlb2 | checkout_16000 | 16000 | modify (8000) and delete (4000): 0 missed unless the queue overflows; add_in_new_dir (4000): most missed as at 1000 (about 500 directories). IN_Q_OVERFLOW (16384 queued events) is possible but not expected, because notify drains the fd on its own thread; if it fires it is signalled (Flag::Rescan), so the add_in_new_dir loss is the silent part. | worst repeat 15842 / 158 / 0 / none / 0 (missed 158, 31, 1; all add_in_new_dir, all under a reported directory; no overflow; about 96 000 notify events) | partly: modify and delete complete, no overflow, loss silent and only in new directories as expected; magnitude at most 4 percent, not most |
| dlb2 | rename_over | 20 | 20 of 20 targets reported (MOVED_TO in the target's directory watch, MOVED_FROM in .rdm/tmp or the same directory), 0 missed, no rescan. | 20 / 0 / 0 / none / 0 (3 repeats) | yes |
| dlb2 | in_place | 20 | 20 of 20 reported (IN_MODIFY), 0 missed, no rescan. | 20 / 0 / 0 / none / 0 (3 repeats) | yes |
| dlb2 | same_tick | 1000 | A: 0 trials with no event; events per trial 1 or 2 (identical unread IN_MODIFY are merged by the kernel, so fewer than the 2 writes is normal). B: 0 silent: the second write queues a new IN_MODIFY after the first was read. | 1000 / 0 / 0 / none / 0; A exactly 2 events per trial, B 0 of 1000 silent (3 repeats) | yes |
| bic-msi | checkout_10 | 10 | All 10 reported, 0 missed (the subtree watch covers new directories natively, no race), no rescan. Modify events may be a little late (written to disk only). | 10 / 0 / 0 / none / 0 (3 repeats) | yes |
| bic-msi | checkout_1000 | 1000 | Uncertain. The 16 KiB buffer holds about 400 entries of this path length, and 1000 files give 3000 or more entries, so an overflow is plausible but depends on how fast the completion routine re-arms. Expectation: some paths missed (between 0 and 30 percent), and if so silent: no rescan, no error, because notify 8.2.2 never reports the zero-byte completion. | 1000 / 0 / 0 / none / 0 (3 repeats, 2457 notify events each) | yes: inside the stated range, at 0 |
| bic-msi | checkout_16000 | 16000 | Large silent loss: more than 30 percent of the 16000 missed, no rescan flag and no error (OS signals an overflow with 0 bytes, notify 8.2.2 drops it). This is the worst result for option B. | 16000 / 0 / 0 / none / 0 (3 repeats, 37 143 notify events each) | no: nothing missed |
| bic-msi | rename_over | 20 | 20 of 20 targets reported (RENAMED_NEW_NAME on the target, RENAMED_OLD_NAME on the temp path), 0 missed, no rescan. | 20 / 0 / 2 / none / 0 (spurious 1, 2, 2; the paths were not recorded, probably directory events of .rdm or its tmp) | yes |
| bic-msi | in_place | 20 | 20 of 20 reported (FILE_ACTION_MODIFIED), 0 missed, no rescan; possibly late because last-write is detected when the cache is written. | 20 / 0 / 0 / none / 0 (3 repeats) | yes |
| bic-msi | same_tick | 1000 | A: 0 trials with no event; events per trial 1 or more (NTFS merges identical consecutive entries for a file). B: 0 silent after the second edit. | 1000 / 0 / 0 / none / 0; A exactly 2 events per trial, B 0 of 1000 silent (3 repeats) | yes |

Caveats. (1) Same-tick phase B waits for the first edit's event and then writes at once; a trailing event of the first edit could hide a lost second edit, so "0 silent" is an upper bound on the second edit's reliability only as far as the first edit yields a single event (inotify and NTFS gave exactly two per pair in phase A). (2) Windows never overflowed: `git checkout` of 16 000 files took minutes there, slower than the backend drains. A faster writer was not tried. (3) Counts per kind are the generator's (modify half, delete a quarter, add in new directories a quarter); missed is by exact path, a reported parent directory does not count as covering a file.

## Fallback

Option B's fallback must treat a notification as a hint and keep a way to rebuild from a walk. It must (a) walk the whole tree whenever a rescan or error event arrives (FSEvents MustScanSubDirs, inotify `IN_Q_OVERFLOW`, a watcher `Err`), none of which fired in 54 repeats here, so this path is untested; (b) on Linux, walk every directory whose Create (or move-in) event is reported, after the watch for it is in place, because files written into a new directory before the watch was added are lost without any signal, and this was measured: up to 31 of 250 and 158 of 4 000 files in the `git checkout` bursts, 0 of 3 in the 10-file burst; (c) on Windows, not trust the absence of a rescan: the OS reports a buffer overflow as a successful completion with zero bytes, and `notify` 8.2.2 (`windows.rs`, a 16 KiB buffer) neither reads the byte count nor emits `Flag::Rescan` or an `Err`, so an overflow would be swallowed with no signal at all; no overflow occurred in these runs, but the fallback needs its own bound (a periodic or burst-triggered full walk, or an own handler for the zero-byte completion) rather than the library's flag; (d) accept coalesced bursts: the number of events per path varies by OS (1 to 6 per same-tick pair on FSEvents, always 2 on inotify and NTFS), so events cannot be counted, only used to mark a path dirty, and the path's state must be re-read after the event; (e) accept late and duplicate events (none arrived late in these runs). **A silent loss exists: inotify through `notify` 8.2.2 loses files in newly created directories with no flag, so on Linux option B cannot replace the walk without fallback (b); on macOS and Windows no silent loss was measured, with the Windows overflow path untested and silent by construction.**

## What was reused, and the cleanup

- Reused: the `notify` crate (the only dependency, its own lock `probes/notifications/Cargo.lock`, root `Cargo.lock` unchanged), `git` as the real actor and for ground truth (`git diff --no-renames --name-only`), the store's own write pattern (`atomic_replace` in `crates/rdm-engine/src/fs.rs`: stage under `.rdm/tmp/`, `sync_all`, rename; read directly, no colgrep search was needed), and the `notify` 8.2.2 source in `~/.cargo/registry` for what each backend maps to a rescan flag. No helper was added elsewhere.
- Ran from HEAD `0cbd104ae75d9df0bc0501b5637ccccc98332662`.
- Scratch on all three hosts was removed: the Mac scratch trees were removed by the probe (nothing under `p6-*` remains in the scratchpad); on dlb2 `~/rdm-probe-p6` (sources, target and the CARGO_HOME registry inside it) was deleted and verified gone with no `git` or probe process left; on bic-msi `%USERPROFILE%\rdm-probe-p6` was deleted, `Test-Path` returned False and no `git` or probe process remained. No sysctl, config or package was changed on any host.

## Scope boundary

This report does not authorize changing the rdm store, the roadmap statuses or any host; it states what P6 measured so that `architecture_report` can decide.
