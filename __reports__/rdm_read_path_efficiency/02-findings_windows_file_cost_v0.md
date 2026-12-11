# Findings: where a file costs time on Windows (bic-msi)

**Status:** probe, exploratory (feeds P3 ceilings and the architecture report; confirms nothing).
**Date:** 2026-12-07. **Question (Eliott):** why is bic-msi so much slower than dlb2 and the Mac, and is
there a Windows-specific way to open files faster?

## Method

A standalone probe binary, built from the engine at 3c72738 (`rdm-engine`, `rdm-schema` copied with
`git archive`, outside the workspace), run on the same master on each host:
`n1600-h10-s20261204-g5916612953db8d36`, 20 800 files (nodes, amendments, comments).
Each measure walks every file; the figure is the median over 5 repetitions, in ns per file.
Two builds: the system allocator and mimalloc (`#[global_allocator]`), to isolate the allocator in decode.
The page cache was warm, as agents meet it. No load gate (busy-machine rule).

| Measure | What it does per file |
|:--|:--|
| `list_names` | `read_dir`, names only (what `Fs::list_dir` does today) |
| `list_with_meta` | `read_dir` plus `DirEntry::metadata()` |
| `stat_by_path` | `std::fs::metadata(path)` (what `Fs::stat` does today) |
| `open_only` / `close_only` | `File::open` on every file holding the handles, then drop them all |
| `read_std` | `std::fs::read` (what `Fs::read` does today) |
| `read_bgclose_fg` | open + `read_to_end`, the handle sent to a closer thread (the rustup technique) |
| `decode` | `codec::decode` from bytes already in memory |

## Results (ns per file, median of 5)

| Measure | Mac (M3 Pro, APFS) | dlb2 (i9, ext4) | bic-msi (i7-12700H, NTFS) | bic-msi / dlb2 |
|:--|--:|--:|--:|--:|
| `list_names` | 428 | 243 | 1 853 | 7.6× |
| `list_with_meta` | 1 388 | 961 | **1 226** | 1.3× |
| `stat_by_path` | 975 | 965 | **234 973** | 243× |
| `open_only` | 13 034 | 1 182 | **562 100** | 476× |
| `close_only` | 2 150 | 568 | 82 479 | 145× |
| `read_std` | 16 309 | 2 503 | 763 583 | 305× |
| `read_bgclose_fg` | 19 612 | 3 490 | 1 219 278 | 349× |
| `decode`, system allocator | 5 392 | 6 785 | 40 658 | 6.0× |
| `decode`, mimalloc | 3 602 | 5 201 | 22 044 | 4.2× |

bic-msi spread (min–max over the 5 repetitions): `stat_by_path` 29 339–247 061; `open_only`
525 375–595 946; `read_std` 717 685–796 086; `decode` (system) 36 273–47 054. One `stat_by_path`
repetition ran 8× faster than the others; the cause is not identified.

The bic-msi figures agree with the pilot's in-engine spans at 1.6k aged (stat 176–229 µs, read 624 µs,
decode 63 µs per call).

## What the numbers say

1. **The gap is the open, not the CPU and not JSON.** Opening a file costs 562 µs on bic-msi against
   1.2 µs on dlb2. A read (764 µs) is almost all open (562) and close (82). JSON decode is 22–41 µs, about 3–5% of a read.
   Efficiency cores could explain the remaining 4–6× in decode, not the 300× in I/O.
2. **`std::fs::metadata(path)` pays for an open on Windows.** It costs 235 µs, the same order as an open,
   while `DirEntry::metadata()` from the listing costs 1.2 µs: the directory enumeration already returns
   size and times. On Linux and macOS the two cost the same (about 1 µs), so this is a Windows-only lever.
   For a warm read with no change (1 list, N stats, 0 reads) at 20 800 files that is about 4.9 s today
   against about 25 ms from the listing alone: a ceiling of about 190× on bic-msi, and none on Unix.
3. **The filter stack sets the open cost.** bic-msi runs CrowdStrike Falcon (`CSAgent`, 7 instances in
   `fltmc`); Defender real-time protection is off. The Mac also runs CrowdStrike, and its open (13 µs)
   is 11× dlb2's, which has neither. The probe cannot separate CrowdStrike from the other filters
   (UCPD, CldFlt, bfs, luafv, Wof, FileInfo), and CrowdStrike is IT-managed, so it is a fixed condition
   of the use environment, not a variable.
4. **Closing on a background thread does not help.** `read_bgclose_fg` is slower than `read_std` on all
   three hosts (bic-msi 1 219 against 764 µs): close is only 11% of a read on bic-msi, and a second
   thread doing closes slows the opens.
5. **The allocator halves decode on Windows.** mimalloc takes decode from 40.7 to 22.0 µs on bic-msi
   (1.8×), against 1.5× on the Mac and 1.3× on dlb2. Decode is only 3–5% of a read, but it runs on every
   cold open and every changed file of every agent: it is a gain to take, not to weigh away (Eliott,
   2026-12-07: "there are no small gains at scale").

## Consequences for the campaign

- **P3, option A** gains a Windows-specific ceiling: revalidation from `DirEntry` metadata instead of a
  stat per path. The `Fs` trait has no listing-with-metadata call today (`list_dir` keeps names only),
  so the architecture report must weigh adding one.
- **Every avoided open is worth about 0.6 ms on bic-msi.** Any design that opens fewer files per call
  (A's narrower revalidation, B's notification instead of a walk) is worth up to 300× more there than
  on dlb2. Option C (fewer, larger history files) was dropped on 2026-12-04, before this number
  existed; whether it should be reconsidered is Eliott's call.
- **The pilot manifest records bic-msi's antivirus state as Defender off.** It must also record
  CrowdStrike Falcon active (evolution-log correction, pending).
- **bic-msi's matrix time is inherent to what is measured.** Its per-stat cost is the defect under
  study, so its wall-clock budget cannot be cut by the harness without changing the cells.

## Decisions

| Date | Who | Decision |
|:--|:--|:--|
| 2026-12-07 | Eliott | On Windows the store takes size and times from the directory listing, not from a stat by path. It lands with the redesign leaves; the baseline runs keep today's path, so the gain is measured |
| 2026-12-07 | Eliott | No gain is dismissed as small: mimalloc for decode, and bulk listing metadata on macOS (`getattrlistbulk`) and Linux (batched `statx`), are measured as P3 ceilings like the large ones |
| 2026-12-07 | Eliott | Option C (fewer, larger history files) stays dropped: git merges and append-only integrity get worse, and cheap stats through the other lanes should be enough |
| 2026-12-07 | Eliott | Measure `GetFileInformationByName` (by-name stat without an open; bic-msi runs 26H2, build 26300) beside the listing. Rust std 1.99 does not use it: `metadata()` opens a handle with no access rights, then queries it |
