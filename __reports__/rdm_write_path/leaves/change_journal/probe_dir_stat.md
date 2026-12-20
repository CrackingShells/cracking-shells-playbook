# Probe: does a directory's stat change on every create, rename-over and unlink inside it?

Report type: observation (R01 §8.3, `change_journal` step 1). Run 2026-12-20; the probe's code is deleted and was never committed.

## What this means for the next step

1. **APFS (Mac) and ext4 (dlb2): W3's three directory stats hold as designed.** Every create, rename-in, rename-over and unlink moved the directory's modification time and change time, singly and back to back, in 8 000 tight-loop operations each, with 0 missed.
2. **NTFS (bic-msi): they hold for rename and unlink, and fail for a create inside the same tick.** NTFS stamps a directory with a 1 ms tick (modification-time steps of 999 to 1001 µs). A create that follows another within that tick leaves the stat unchanged: 821 of 2 000 back-to-back creates (41 %), where each create took about 0.5 ms. Rename-in, rename-over and unlink missed 0, 0, 0 and 1 of 2 000.
3. **The consequence is one window, not a general failure.** If another process creates a record file within 1 ms of the stat the last rdm writer recorded in the journal header, a later comparison sees the same stat and misses the create. Outside creates are the only thing the directory stats exist for (rdm writers are in the journal), so on Windows the journal cannot promise to see an outside create made inside that window. `engine_write` decides how Windows closes it; the options, with their costs, are at the end. Nothing in `change_journal`'s own rows depends on the answer: `position()` and `append` carry the three stats as given.
4. **R01 §7's fallback ("that OS lists names on every write") is the expensive option on Windows**: 16k names listed under the lock at Windows' large-directory cost, which R1 forbids. The cheaper options below keep R1.

## Method

A single-file Rust program (std only), run per host on a scratch directory on the volume of the repository's other work. For each of four operations, in a directory `nodes/` with 2 000 pre-made files and a sibling `tmp/`:

- **create**: `fs::write` of a new name;
- **rename_new**: a file staged in `tmp/` renamed to a name that does not exist (`Fs::rename_new`);
- **rename_over**: a file staged in `tmp/` renamed over an existing name (the publish of a replace);
- **unlink**: `fs::remove_file`.

The directory's signature (the fields of `FileStat`: identity, mtime, size, and ctime on Unix) was taken before and after each operation. *Tight*: 2 000 operations with nothing between them, so most pairs fall in one tick. *Spaced*: 200 operations, 15 ms apart. *Pair*: stat, create, stat, create, stat, 2 000 times, asking whether the second create left the stat as the first had. A second program counted, over 1.5 s of creates, the distinct directory mtimes, the longest run of creates with an unchanged stat, and the spread of the mtime steps.

## Answers

| | APFS (Mac, Darwin 25.6.0) | ext4 (dlb2, Linux 7.0.0) | NTFS (bic-msi, Windows, Falcon on) |
|:--|:--|:--|:--|
| create, tight (unchanged of 2 000) | 0 | 0 | **821** |
| rename_new, tight | 0 | 0 | 0 |
| rename_over, tight | 0 | 0 | 0 |
| unlink, tight | 0 | 0 | 1 |
| every op, spaced 15 ms (unchanged of 200) | 0 | 0 | 0 |
| pair: second create in the first's tick left the stat as it was | 0 of 2 000 | 0 of 2 000 | 0 of 2 000 (see note) |
| smallest mtime step seen | 28 µs | 6 µs | 502 µs (create), 1 ms typical |
| fields that moved | mtime, ctime, size (not on rename_over) | mtime, ctime (size rarely) | mtime (size rarely) |
| creates in 1.5 s / distinct mtimes / longest unchanged run | 14 316 / 14 317 / 0 | not run | 2 752 / 1 477 / 2 and 2 897 / 1 472 / 2 |

Note on the pair row: it does not contradict the tight row. The pair loop's three stats, a create and a write cost about 1 ms together on NTFS, so the second create usually fell in the next tick; the tick counter shows the miss at a create rate of 1 per 0.5 ms.

- **rename_over leaves the size unchanged** on every OS: it replaces a name with a name. The mtime and ctime move, which is all the comparison needs. A directory stat that compared size alone would miss it.
- **ext4's pass depends on the kernel.** dlb2 runs Linux 7.0, whose file systems stamp a changed directory with a fine-grained time when someone has just read it. A kernel older than 6.13 uses the coarse clock tick (1 to 4 ms) and would show the same window as NTFS. Not tested: no such host is in the fleet; the answer is for dlb2's kernel.
- **APFS** has nanosecond mtimes and ctimes and no tick visible at 28 µs.

## Options for Windows (for `engine_write` and the coordinator; not built here)

| Option | Cost | Closes the window? |
|:--|:--|:--|
| A. List names on every write (R01 §7's fallback) | O(n) names under the lock; violates R1 | yes |
| B. Wait out the tick: after the last effect, if the directory's mtime is within 2 ms of now, sleep to the next tick and take the stat | up to about 1 to 2 ms under the lock on Windows only, against a 170 ms hold line | yes: the recorded stat is from a tick no later change can share |
| C. A racy rule as for files: a recorded stat whose mtime is within 2 ms of the recording clock is stored as unknown, so the next comparer lists that directory once | O(n) listing at every write that follows another within 2 ms; at 30 writes/s it is nearly every write | yes, at A's cost under load |
| D. Accept the window and record it | none | no: an outside create within 1 ms of an rdm write is missed until the next node check or git stamp |

B is the cheapest that closes it. The header already holds the stats `append` is given, so B changes only the caller.

## Cleanup

dlb2: `~/cj_probe_tmp` and `/tmp/cj_dir_stat.rs` removed, listing checked. bic-msi: `%TEMP%\cj_probe`, `cj_dir_stat.rs` and `cj_tick.rs` removed, `Test-Path` False and zero `cj_*` entries in `%TEMP%`; `wp-home\masters` and `gen16k*` untouched. bic-msi's build used `VCToolsVersion=14.44.35207` for the one process only, as `run_bicmsi` did. Mac: scratch directories removed. `probes/dir_stat/` never existed in the tree.
