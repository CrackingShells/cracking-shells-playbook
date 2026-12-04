# The Windows replace gap: one CI failure of `reader_sees_old_or_new_never_partial` (v0)

Date: 2026-12-04

## Verdict

**The cause is not found, and the fix is not written.** The failure did not reproduce on bic-msi in any form tried (0 missing-file reads in about 7,000 `std::fs::rename` replaces under stress, 0 of 110 runs of the guard). The one CI occurrence cannot be explained from its log alone. What this report leaves is what is established, what is ruled out, a guard that now says more when it fails, and the one experiment that can settle it, which needs Eliott's word to push.

## The evidence

CI run 47299899532, attempt 1, job `test (windows-latest)`, step `cargo test -p rdm-engine --features profile`:

```
the reader saw a torn file: result reads=16775 bad=5853 first=a failed read:
The system cannot find the file specified. (os error 2)
```

| Fact from the log | Reading |
|:--|:--|
| Image `windows-2025-vs2026` 20261123.321.1, Windows Server 2025, build 10.0.26100; rustc 1.100.1 | Same compiler as bic-msi (1.100.1, LLVM 23.1.5) |
| The profile-off step of the same job passed minutes earlier, on the same VM | Not a fixed property of that VM: an episode, or a timing-dependent one |
| The other three guards of `tests/fs.rs` passed in the same run, in parallel | The held-open retry path was fine |
| 35% of 16,775 reads failed, all in a test that ended in the usual time | A missing-file read returns in microseconds, so 35% of reads is a small share of the time: consistent with a brief gap at many replaces, not with one long stall. This is an inference; the old guard logged no timing |
| The error is `NotFound`, never a short or mixed read | Content atomicity held; only the name was briefly absent |

## What the replace does on Windows

`atomic_replace` ends in `RealFs::rename`, which calls `std::fs::rename` under a retry for codes 5 and 32. In this toolchain `std::fs::rename` on Windows is (std source, `library/std/src/sys/fs/windows.rs`, `rename`):

1. `MoveFileExW(MOVEFILE_REPLACE_EXISTING)`.
2. Only if that returns `ERROR_ACCESS_DENIED`: open the source with DELETE access and call `SetFileInformationByHandle(FileRenameInfoEx)` with `REPLACE_IF_EXISTS | POSIX_SEMANTICS`.

A reader holding the target open is the case that triggers step 2, so a spinning reader makes step 2 the hot path. The `profile` spans are not in this path.

What Microsoft documents (none of these pages states atomicity, and none says whether a concurrent open can see the name missing):

- [MoveFileExW](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-movefileexw): silent on atomicity and on open handles.
- [FILE_RENAME_INFORMATION](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntifs/ns-ntifs-_file_rename_information): without POSIX semantics a file cannot be renamed over a target with open handles; with them, the replace goes through, existing handles stay valid and later opens of the name get the new file.
- [ReplaceFileW](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-replacefilew): a multi-step call whose error 1176 documents a state where the replaced file no longer exists.

## Reproduction on bic-msi

Windows 11 build 10.0.26300.9974, NTFS, Defender real-time protection off (per the brief; my own query for it returned nothing), 20 logical CPUs, rustc 1.100.1. A stress program (scratchpad only, copy in the notes folder) drives each primitive against concurrent readers in-process.

| Experiment | Replaces | Missing-file reads |
|:--|--:|--:|
| `std::fs::rename`, 1 and 4 readers, 8 s each | 1,886 | 0 |
| `MoveFileExW` alone | 746 | 0 (the writer got code 5 on 3,001 attempts, as the docs imply) |
| `FileRenameInfoEx` POSIX directly | 2,234 | 0 |
| `FileRenameInfo` legacy | 736 | 0 (code 5 on 2,943 attempts) |
| `ReplaceFileW`, 1 and 4 readers | 908 | 955,948 of 1,014,778 reads (94%) |
| `std::fs::rename`, 16 CPU burners plus a scanner thread opening files without delete sharing | 905 | 0 (the writer got code 32 on 2,399 and code 5 on 1,014 attempts) |
| `std::fs::rename`, pinned to 2 cores, 8 burners plus scanner, 15 s each | 657 | 0 |
| Guard unchanged, plain loop | 40 runs | 0 failed |
| Guard unchanged, pinned to 2 cores with 4 busy jobs | 30 runs | 0 failed |

Two readings. First, `std::fs::rename` is gap-free on this host, including through the POSIX fallback, so whatever happened on the runner depends on something this host lacks: the Windows build (26100 against 26300), the filter-driver stack, or the volume. Second, `ReplaceFileW` shows the guard's mechanism can see a gap when one exists; `ReplaceFileW` is not in rdm's path.

## What is ruled out and what is not

- **Ruled out: a test artefact.** The reader only reads; the writer removes only `.rdm/tmp/` files; nothing deletes `node.json`.
- **Ruled out as a cause: the `profile` feature.** The spans are outside `fs.rs`. They can only have moved timing; a profile-off run on the same VM did not fail, which says the failure is rare, not that the feature caused it.
- **Open, unverified:** the std POSIX fallback leaves a gap on Windows Server 2025 build 26100, or a filter driver on the hosted runner (Defender is on there) opens one. Both need a Windows 26100 host to test. bic-msi cannot stand in.

## What changed in the repository

Tests only, in `crates/rdm-engine/tests/fs.rs`; no change to `src/`.

- The reader now logs each run of consecutive bad reads (kind, start, end) and the writer logs when each publish began and ended. A failure prints how many bad runs overlap a publish, how many publishes took 5 ms or more (the retry ran), the slowest publish, and the longest bad run. The next occurrence will say whether the gap sits inside one rename or around a retry.
- A positive control, `the_reader_guard_catches_a_replace_that_is_not_atomic`: the same guard over a deliberately non-atomic publish (remove, 1 ms pause, rename) must fail. It passed 30 of 30 on the Mac and 20 of 20 on bic-msi, so the guard cannot be passing for lack of sight.

| Run | Before | After |
|:--|--:|--:|
| Guard on bic-msi, failures | 0 of 40 | 0 of 40 |
| Guard on the Mac | not run | 30 of 30 green |
| Positive control: gap detected | not existing | 20 of 20 (bic-msi), 30 of 30 (Mac) |

The failure rate on the machine that failed (the CI runner) is one in an unknown number of runs; I have no denominator for it.

`cargo test --workspace --locked`: green on the Mac. On bic-msi everything is green except `rev_tracks_value_not_formatting`, which spawns `jq`; bic-msi has none and I did not download one.

## Candidate hardening, not applied

Skip the `MoveFileExW` attempt on Windows and go straight to `FileRenameInfoEx` with POSIX semantics, falling back to `std::fs::rename` when the volume rejects it. That removes the two-step dance but changes nothing if the gap is inside the POSIX call itself, which is the leading unverified candidate. I did not apply it without a reproduction.

## To settle it

Run the unchanged guard in a loop, and the stress program, on `windows-latest`. That needs a push, which I have not done. A throwaway branch with a `workflow_dispatch` loop of, say, 200 runs of the guard would give a rate on the build that failed, and with the new diagnostics, the shape of the gap.

## Housekeeping

- Built in `target/` of this worktree and in `C:\Users\sshuser\rdm-diag*` on bic-msi, with transfer files in the home directory; all removed at the end.
- The stress program, the loop scripts and the attempt-1 CI log are kept in the shared notes folder, outside the repository.
