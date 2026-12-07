# The Windows replace gap: a reader sees neither file on windows-latest (v0)

Date: 2026-12-04

## Verdict

**The failure is real and reproducible, and it is not a bug in rdm's replace.** On `windows-latest` (Windows Server 2025, build 10.0.26100) a reader that opens a file while it is being replaced by rename sometimes gets `ERROR_ACCESS_DENIED` or `ERROR_FILE_NOT_FOUND`, even though the rename itself succeeds on its first attempt. I could not find a writer-side change that removes it: renaming with POSIX semantics directly, instead of through `std::fs::rename`, made no difference. On a Windows 11 host (build 26300) and on macOS the gap does not appear at all.

So the M1 invariant ("a reader sees the old content or the new, never neither") does not hold on that Windows build when several readers open the file at once. It held in 900 runs of the original guard on the same runner, because that guard has one reader and syncs each replace. The one CI failure was the rare hit of a mechanism that a harder guard hits on almost every run.

## The original failure

CI run 47299899532, attempt 1, `cargo test -p rdm-engine --features profile`:

```
the reader saw a torn file: result reads=16775 bad=5853 first=a failed read:
The system cannot find the file specified. (os error 2)
```

The `profile` feature is not the cause: its spans are outside `fs.rs`, and the same job's profile-off step passed minutes earlier on the same VM. It only changed timing.

## What the runner does

A throwaway branch (`probe/rdm-windows-gap`, not merged) ran three windows-latest jobs per round, all on Windows 10.0.26100, 4 logical CPUs, temp on C: and workspace on D:. The Defender service is on but real-time protection reports off.

| Experiment on windows-latest | Result |
|:--|:--|
| Original guard (1 reader, synced replaces), 180 whole-binary and 720 single runs | 0 failures |
| `std::fs::rename` stress, 1 and 4 reader threads, ~22,000 replaces | 0 missing files, 14 `ACCESS_DENIED` opens (all with 4 readers) |
| `ReplaceFileW` stress | 75% to 96% of reads missing the file (as documented for a multi-step call) |
| **Hammer** (4 reader threads in another process, no syncs, 3,000 replaces), whole binary | **180 of 180 runs fail** before the change, 88 of 90 after it |
| Hammer alone, with POSIX rename first | 66 of 120 runs fail |
| Bad reads, both cases (logged runs) | 1,273 `ACCESS_DENIED` runs (median 9 ms, max 833 ms); 110 `file not found` runs (median 150 to 177 ms, max 481 ms) |

The `file not found` error of the original failure appears in the hammer (`first=... os error 2` in 2 of the 88 failing runs after the change; 110 `missing` runs in the logs of 266 failing runs). The bad runs last milliseconds to hundreds of milliseconds, not microseconds.

## Where the gap is

An attempt log replaced `std::fs::rename` with the same call under the store's retry and logged every attempt, and what the target looked like right after any failure. Over 24 runs of 3,000 publishes: **no rename attempt failed**, and 39 bad runs were all counted inside a publish that succeeded on its first attempt (the count outside any publish was lost to console line wrapping; every bad run in the earlier logs overlapped a publish). So the retry is not what opens the window. The window is inside the operating system's rename-over, under concurrent opens. It is not specific to `std`'s two-step path: `std::fs::rename` calls `MoveFileExW`, then on `ACCESS_DENIED` a POSIX-semantics rename (`library/std/src/sys/fs/windows.rs`); calling the POSIX-semantics rename first, as a change to `RealFs::rename`, gave the same failures.

Microsoft's pages for [MoveFileExW](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-movefileexw) and [FILE_RENAME_INFORMATION](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntifs/ns-ntifs-_file_rename_information) do not state atomicity or promise that a concurrent open never sees the name missing. The second says that with POSIX semantics later opens get the new file, which is not what the runner shows.

## Why it does not reproduce elsewhere

| Host | Same hammer, same attempt log | Result |
|:--|:--|:--|
| bic-msi (Windows 11, build 26300, NTFS, Defender off, 20 CPUs) | 6 runs, ~11,800 publishes; 110 guard runs; ~7,000 stress replaces; pinned to 2 cores under load | 0 bad reads, 0 failed attempts |
| Mac (APFS) | 30 runs of both guards | 0 failures |
| windows-latest (build 26100, 4 CPUs) | 24 attempt-log runs | 16 had at least one bad run |

Candidates: the Windows build (26100 against 26300), the CPU count (the hammer failed 55% of runs alone and 98% of runs when it shared the machine with the other tests of the binary), or the runner's filter drivers. I cannot separate them without a second 26100 host.

## What changed on the branch

Tests only, in `crates/rdm-engine/tests/fs.rs`; no change to `src/`.

- The reader logs each run of bad reads (kind, start, end) and the writer logs each publish; a failure prints how many bad runs overlap a publish, how many publishes took 5 ms or more, and the longest bad run.
- A positive control, `the_reader_guard_catches_a_replace_that_is_not_atomic` (remove, pause, rename), fails the same guard on every platform: 30 of 30 on the Mac, 20 of 20 on bic-msi.
- The hammer, `many_readers_never_see_the_name_in_transition`: it fails reliably on windows-latest, where it detects the gap, so it is `#[ignore]`d on Windows with the reason; it runs everywhere else. Run it with `--ignored` there.
- The POSIX-first rename was written (commit 662a162) and reverted (0bdd7a5), because it did not help and would have added an `unsafe` block and a `windows-sys` dependency for nothing.

| Run | Before | After |
|:--|--:|--:|
| Original guard on windows-latest | 0 of 900 (1 CI failure in an unknown number) | unchanged |
| Hammer on windows-latest | not existing | 180 of 180 fail; ignored on Windows |
| Hammer on bic-msi and the Mac | not existing | 0 failures |

## Options for Eliott

1. **Accept and record it** as a known limit of Windows Server 2025 builds, next to the existing read-path limit. The invariant then reads "old or new, on a file system whose rename is atomic to openers".
2. **Retry on the read side.** The store's own reads on Windows could retry a short, bounded number of times on codes 2, 5 and 32 for a file it knows exists. It would not protect foreign readers, and a genuinely missing file would pay the wait; I did not write it because it changes what "not found" means in `cache.rs` and needs a decision.
3. **Find the cause below rdm**: run the hammer on a second Windows 11 24H2 (build 26100) host, or on a Windows Server 2022 runner, and report it to Microsoft if it holds.

## Housekeeping

- The probe branch `probe/rdm-windows-gap` is pushed to origin and should be deleted when this is read; nothing else was pushed, and no PR is open.
- `target/` on the Mac, `C:\Users\sshuser\rdm-diag2` and the transfer files on bic-msi, and the `jq-windows-amd64.exe` I downloaded to bic-msi (jqlang jq-1.8.2, checksum checked) are removed at the end.
- The stress program, loop scripts and CI logs are in the shared notes folder, outside the repository.
