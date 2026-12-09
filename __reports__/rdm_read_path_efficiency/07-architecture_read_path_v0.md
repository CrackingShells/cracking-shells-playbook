# rdm read path: the architecture choice (v0)

---
type: architecture
topic: rdm_read_path_efficiency
date: 2026-12-09
version: v0
prior-version: none
status: draft for Eliott's reading
approval: pending (Eliott); nothing is added to the roadmap before it is recorded here
decision-required: choose
---

Every number below is a row of `06-findings_baseline_v0.md` (the findings report), cited by its row id, or is marked **derived** (arithmetic on cited rows, shown) or **sourced** (read from a named file). The cost of the profiler (about 5%, accepted on 2026-12-09) is in every stage share and every option ceiling, uncorrected. Option C (history in fewer, larger files) stays dropped. Nothing in this report is code.

## 1. In plain language

**What the baseline says.** Today an rdm call costs time in proportion to the whole campaign, on all three operating systems, even when it touches one node or nothing changed. The cause is one thing: on every read the store lists three directories and asks the file system about every file, history included. That check is 97% of a read with nothing changed on the Mac (62 + 34% in `P1-mac-warm_read_nochange-16000x10`) and 94% on Linux (`P1-dlb2-warm_read_nochange-16000x10`). On Windows it is 94% already at 1 600 nodes (`P1-bicmsi-warm_read_nochange-1600x10`), where one read of a 16 000-node campaign takes about 43 s (sourced: `leaves/run_bicmsi/01-report.md`, finding 3). Nothing else in a read costs enough to matter.

**The three ways to make that check cheaper, and what each can gain** (a gain is today's time over the redesigned time, per OS):

| Idea | In words | Best case on a warm read at 16 000 nodes with 10x history | Still grows with the campaign? |
|:--|:--|:--|:--|
| A | Check only the node files one by one, and trust the history files by their name | about 5.6x on the Mac, 6.1x on Linux (derived, section 3) | yes: 12.7x more for 10x more files |
| B | Ask the operating system which files changed, and look only at those | up to 33x on the Mac, 17x on Linux (derived from the shares above). Its own measured ceiling is **not usable**: it timed a map lookup, not a read (section 3) | no, if it works |
| D | Decode and hash each file faster | 1.3x at most on any path (derived, section 3) | no, but too small to matter alone |
| E | One shared read-only snapshot in memory for every process, updated page by page, no lock | **not measured**; the baseline bounds only its memory premise (about 1 GB per handle) | no, if it works |

**The mix I recommend, argued from those rows and not adopted from anyone's prior:**

1. **A is the floor, and B is the fast path on top of it.** A is the only option whose ceiling is both measured and at least 2x on every OS, and it is exact. B removes the walk altogether, but it needs two things the baseline does not give: a real ceiling for it, and a fix for Linux, where the notification service silently misses some files (the notification test, called P6 in the study; section 5). B's fallback is A.
2. **E is promising for the 30-agent fleet and is not committed.** It is the only option that removes the 1 GB of memory per handle and the one-handle lock, which together stop 30 processes on the Mac and cap Linux at 22.6 reads/s (`SQ3-dlb2-procs_p30_w0`, against a line of 300). It needs a probe first (leaf 1b, `snapshot_probe`, in section 8).
3. **D does not clear the 2x rule in this baseline and is not in the mix yet.** Typed decoding is 4.5x faster than decoding through a generic value on the Mac (`P3-mac-decode_typed-16000x10` against `P3-mac-decode_value-16000x10`), but decoding is a stage of 10% or more on one path only (Linux cold open, 35%), where a 3.3x faster decode gains 1.3x. It is reconsidered after A and B, when decode will be a larger share of what remains.

**What it changes next.** Two probes first (a real ceiling for B, and E's probe), a rerun of the Linux notification test with a fix, then the store changes in the order of section 8, and the whole battery rerun on the redesigned store as the closing evidence.

**What this does not fix.** After a change, the store rebuilds its reverse index, which is 35% (Mac) and 39% (Linux) of a read after a change (`P1-mac-warm_read_after_change-16000x10`, `P1-dlb2-warm_read_after_change-16000x10`), and a batch of 10 writes spends 36 to 49% in applying the plan (`P2-dlb2-write_batch_10_process-16000x10`). None of A, B, D or E targets those stages. They are reported as uncovered, with a leaf to bound them.

**What Eliott decides** (full wording in section 10):

- Approve the mix in section 7, or send it back.
- Accept narrowing the store's promise (I10, the rule that a cached read equals a cold read) to "every change a real actor makes", with a guard (section 5).
- Choose how B stays exact on Linux (section 10, question 2).
- Whether the redesign is read by the study's lines alone or also by the gain per OS (already ruled: both; section 10 says how).

## 2. Where the cost goes

```mermaid
graph LR
    R[Warm read, nothing changed] --> L[List 3 directories<br/>nodes, comments, history]
    L --> W[Walk every name in order]
    W --> S[Stat every file<br/>load_file.stat]
    S --> K[Keep entry if same,<br/>re-read if changed or racy]
    K --> Q[Answer from memory]
    classDef hot fill:#7f1d1d,color:#fecaca
    class L,W,S hot
```

The walk is `sync_kind` (sourced: `crates/rdm-engine/src/cache.rs`, `sync_kind` calls `listed` and then `load_file` per name, with the sort and the name merge). `sync_kind` is the listing plus the walk; `load_file.stat` is the per-file call. Share of each path (3 runs per cell, exploratory, coverage 0.75; only stages of 10% or more are named, as R01 requires):

| Path | Mac, 16 000 nodes x 10x | Linux (dlb2), 16 000 x 10x | Windows (bic-msi), 1 600 x 10x |
|:--|:--|:--|:--|
| Warm read, nothing changed | stat 63 + walk 34 (`P1-mac-warm_read_nochange-16000x10`) | walk 56 + stat 38 (`P1-dlb2-warm_read_nochange-16000x10`) | stat 94 (`P1-bicmsi-warm_read_nochange-1600x10`) |
| Single-node read | stat 62 + walk 34 (`P1-mac-single_node_read-16000x10`) | walk 56 + stat 38 (`P1-dlb2-single_node_read-16000x10`) | stat 94 (`P1-bicmsi-single_node_read-1600x10`) |
| Tree revision (`tree_rev`, the hash of the whole tree's state) | stat 63 + walk 34 (`P1-mac-tree_rev-16000x10`) | walk 55 + stat 37 (`P1-dlb2-tree_rev-16000x10`) | stat 94 (`P1-bicmsi-tree_rev-1600x10`) |
| Warm read after a change | reverse index build 35, stat 32, walk 17 (`P1-mac-warm_read_after_change-16000x10`) | reverse index 39, walk 17, cached read 14, stat 12 (`P1-dlb2-warm_read_after_change-16000x10`) | stat 82 (`P1-bicmsi-warm_read_after_change-1600x10`) |
| Cold open | file read 86 (`P1-mac-cold_open-16000x10`) | decode 35, reverse index 22, file read 12 (`P1-dlb2-cold_open-16000x10`) | file read 64, stat 23 (`P1-bicmsi-cold_open-1600x10`) |
| One-node replace (write) | stat 57 + walk 31 (`P2-mac-write_replace_process-16000x10`) | walk 45 + stat 29 (`P2-dlb2-write_replace_process-16000x10`) | stat 92 (`P2-bicmsi-write_replace_process-1600x10`) |
| Batch of 10 writes | stat 38, plan application 37, walk 21 (`P2-mac-write_batch_10_process-16000x10`) | plan application 49, walk 25, stat 16 (`P2-dlb2-write_batch_10_process-16000x10`) | stat 86 (`P2-bicmsi-write_batch_10_process-1600x10`) |

*What follows from it.*

- Every read and every write of one kind spends 74 to 97% on checking files that did not change. This is the only target all three OS share, and it is why the cost grows with the campaign (`SQ1-mac-snr-h10`, `SQ2-mac-wrn-h10` and the other 30 cells read against, slopes 0.96 to 1.58, section 1 of the findings report).
- The writes' own stages are not where the time is: the full clone of the campaign on a write (S1 in the earlier sustainability review) and the double encoding of `rev` appear in no write row at 10% or more, so they are not targets (R01 P2's question, answered no).
- Three stages at 10% or more are outside the checking: cold open's file read and decode, the reverse index after a change, and plan application in batches. They are not removed by A or B.
- Windows' share is measured at 1 600 nodes only (the probes do not run at 16 000 there); shares are compared there by which stage leads, not by size.

## 3. Option ceilings

How each ceiling is read: today's cost is the profile-off warm read of the same size (16 runs), each ceiling is a 3-run cell on the profile-on build (so about 5% heavier, uncorrected), and a ratio near 2x would not be a finding (K11 of the findings report). Rows are cited in full.

### Option A: check fewer files

A as stated lists the three directories and trusts history files by name. Its cheapest honest ceiling is therefore not `list_stat_nodes` alone, which lists only the node directory (sourced: `crates/rdm-bench/src/cells/ceilings.rs`, `list_stat_nodes`), and so would miss a new amendment. A real A does both the listing of all three directories (`list_only`) and a stat of every node file (`list_stat_nodes`). Adding the two rows double-counts the node listing, so the sum is a conservative ceiling.

| OS, size | Listing of three directories | Stat of node files | Sum (derived) | Today | Gain (derived) |
|:--|:--|:--|:--|:--|:--|
| Mac 16 000 x 10x | 102 ms (`P3-mac-list_only-16000x10`) | 47.1 ms (`P3-mac-list_stat_nodes-16000x10`) | 149 ms | 838 ms | 5.6x |
| Mac 1 600 x 10x | 8.78 ms (`P3-mac-list_only-1600x10`) | 2.97 ms (`P3-mac-list_stat_nodes-1600x10`) | 11.8 ms | 70 ms | 6.0x |
| Linux 16 000 x 10x | 83.4 ms (`P3-dlb2-list_only-16000x10`) | 18.6 ms (`P3-dlb2-list_stat_nodes-16000x10`) | 102 ms | 618 ms | 6.1x |
| Linux 1 600 x 10x | 6.46 ms (`P3-dlb2-list_only-1600x10`) | 1.54 ms (`P3-dlb2-list_stat_nodes-1600x10`) | 8.0 ms | 43.1 ms | 5.4x |
| Windows 1 600 x 10x | 9.02 ms, interval [8.5, 55.9] (`P3-bicmsi-list_only-1600x10`) | 277 ms, interval [34, 288] (`P3-bicmsi-list_stat_nodes-1600x10`) | 286 ms | 4.15 s | 14.5x |

*What follows from it.*

- A clears the 2x rule on every OS (5.4x to 14.5x), so it is recommended.
- **A cannot meet the flat-cost line alone.** From 1 600 to 16 000 nodes its Mac sum grows 12.7x and its Linux sum 12.75x (derived from the rows above): the slope is about 1.1 where the line is 0.1.
- **A cannot meet 300 reads/s on one handle.** 300 reads/s is 3.3 ms per read; A's sums are 102 and 149 ms (derived).
- **On Windows the per-file call is the cost.** `P3-bicmsi-stat_by_name-1600x10` (stat by path, today's way) is 1.0x of today, and the 277 ms of A's node stat is about 173 us per file (derived: 277 ms over 1 600). Ten times the nodes gives about 2.8 s per read at 16 000 (derived by linear extrapolation, not measured).
- Windows has a better A: listing with metadata (`P3-bicmsi-list_with_meta-1600x10`, 45.9 ms, 90.5x), about 0.46 s at 16 000 (derived, same extrapolation). That is the way Eliott chose for the Windows store; it needs the guard of section 5. On macOS listing with metadata gains only 1.5x (`P3-mac-list_with_meta-16000x10`, below the rule) and on Linux 2.7x (`P3-dlb2-list_with_meta-16000x10`): the best form of A differs per OS.
- Linux extras: batched `statx` with io_uring is slower than the plain loop (`P3-dlb2-list_statx_uring-16000x10` 254 ms against `P3-dlb2-list_statx_loop-16000x10` 225 ms) and is not worth its build.

### Option B: ask the system what changed

| Row | What it says | What it cannot say |
|:--|:--|:--|
| `P3-mac-read_no_revalidate-16000x10`, `P3-dlb2-read_no_revalidate-16000x10`, `P3-bicmsi-read_no_revalidate-1600x10` | 15.9 ns, 16.2 ns, 72.3 ns | **It is not B's ceiling.** The cell does one ordinary read to get the store, then times a map lookup of one node and reports the time per lookup (sourced: `ceilings.rs`, `no_revalidate`). It bounds the cost of answering from memory, not the cost of a read |
| Shares of the warm read, `P1-mac-warm_read_nochange-16000x10` and `P1-dlb2-warm_read_nochange-16000x10` | 97% and 94% are the check B removes | A share is a bound by Amdahl's rule, not a measured ceiling |

*Derived upper bounds if B removes the whole check:* 1 / (1 - 0.97) = 33x (Mac), 1 / (1 - 0.94) = 17x (Linux, and Windows at 1 600). They clear 2x by a wide margin. They are not the P3 ceiling the rule asks for: B is recommended **conditionally**, and its first leaf is the ceiling cell that times a revalidation-free read (finding F6 and observation O07 of the findings report are confirmed as a cell defect by the source).

### Option D: faster decoding and encoding

| What | Mac | Linux | Windows (1 600) |
|:--|:--|:--|:--|
| Typed decode against decode through a generic value | 3.8 ms against 17 ms: 4.5x (`P3-mac-decode_typed-16000x10`, `P3-mac-decode_value-16000x10`) | 6.17 ms against 20.2 ms: 3.3x (`P3-dlb2-decode_typed-16000x10`, `P3-dlb2-decode_value-16000x10`) | 25.6 ms against 127 ms: 5.0x, typed interval [7.2, 37] ms (`P3-bicmsi-decode_typed-1600x10`, `P3-bicmsi-decode_value-1600x10`) |
| Same decode under the mimalloc allocator | 10.6 ms (`P3-mac-decode_value_mimalloc-16000x10`) | 16.1 ms (`P3-dlb2-decode_value_mimalloc-16000x10`) | 12.8 ms (`P3-bicmsi-decode_value_mimalloc-1600x10`) |
| One encode of `rev` against two | 6.65 against 8.08 ms: 18% less (`P3-mac-rev_one_encode-16000x10`, `P3-mac-rev_two_encodes-16000x10`) | 12.4 against 14.2 ms: 13% less (`P3-dlb2-rev_one_encode-16000x10`, `P3-dlb2-rev_two_encodes-16000x10`) | 45.7 against 50.6 ms, intervals overlap (`P3-bicmsi-rev_one_encode-1600x10`, `P3-bicmsi-rev_two_encodes-1600x10`) |
| Hashing | 334 us, 256 us (`P3-mac-digest-16000x10`, `P3-dlb2-digest-16000x10`) | | |

These are fixed-size microbenchmarks and do not grow with the campaign; the findings report makes no ratio against a path for them. Their target path is cold open (decode) and the paths that re-read after a change.

*What follows from it.* Decode is a stage of 10% or more on one path only, Linux cold open (35%, `P1-dlb2-cold_open-16000x10`). By Amdahl's rule a decode 3.3x faster gains 1 / (1 - 0.35 x (1 - 1/3.3)) = 1.3x there (derived). On the Mac cold open, decode is under 10% and is not a target (`P1-mac-cold_open-16000x10` lists only the file read). Digest and `rev` appear in no path at 10% or more. **D does not clear the 2x rule on any path of this baseline.** The coordinator's reading that D belongs in the mix is therefore not carried: the decode speed-up is real and cheap, and D is held for the rerun of P1 after A and B (section 7), because removing 94 to 97% of a warm read leaves cold open and the read after a change as the paths where decode's share is larger.

### Option E: the shared snapshot has no ceiling here

What the baseline bounds, and what it does not:

| Bounded by the baseline | Row or source | Reading |
|:--|:--|:--|
| Memory per handle | about 29 787 MB for 30 handles at 16 000 x 10x, so about 1 GB each (sourced: `leaves/run_mac/01-report.md`, finding 1; findings K3) | The premise of sharing: 30 processes cannot run on a 36 GB Mac (`SQ3-mac-procs_p30_w0`) |
| Decode cost per record | `P3-dlb2-decode_typed-16000x10` and `P3-dlb2-decode_value-16000x10`: 6.2 and 20.2 ms per fixed sample | What a publisher pays to turn files into snapshot pages; typed decoding is cheaper |
| Cost of answering from memory once loaded | 13 to 72 ns per lookup (`P3-dlb2-read_no_revalidate-16000x10`, `P3-bicmsi-read_no_revalidate-1600x10`) | Lookup cost in a hot map: a reader of a loaded snapshot should not be limited by lookup |
| One-handle concurrency limit | Threads on one handle: 1.61 to 1.01 reads/s from 1 to 30 threads on Linux (`P4-dlb2-threads_t1_w0-16000x10`, `P4-dlb2-threads_t30_w0-16000x10`); 1.18 to 0.69 on the Mac (`P4-mac-threads_t1_w0-16000x10`, `P4-mac-threads_t30_w0-16000x10`) | More threads do not help: the hypothesis (3 runs per cell) is that the handle's lock is the limit. Processes do help on Linux: 22.6 reads/s at 30 (`SQ3-dlb2-procs_p30_w0`), 47% of 30 times the single-process rate (derived: 22.61 / (30 x 1.59), `P4-dlb2-procs_p1_w0-16000x10`) |

| Not bounded by the baseline | Why it decides |
|:--|:--|
| Size of the snapshot at 16 000 x 10x and its build time | The 1 GB per handle is a heap of decoded structures, not a layout; a binary layout may be smaller or not |
| Reads/s of 30 readers mapping one snapshot | No cell mapped anything |
| Cost and visibility of a page-by-page update while readers read (torn pages, publication latency) | No write ever touched a snapshot |
| Page faults and cold-page cost on each OS, with the page size at its OS value (16 KiB on Apple Silicon, usually 4 KiB on x86 Linux, from `sysconf(_SC_PAGESIZE)`; `GetSystemInfo` on Windows, with the 64 KiB allocation granularity limiting where a mapping starts) | Needs the probe |
| Windows rules for replacing or extending a file while it is mapped | Needs the probe on bic-msi |
| Who notices that files changed | **E does not remove the check, it moves it.** A snapshot still has to be kept equal to the files on disk (I10), so its single writer still runs A or B. E saves the 30-fold repetition and the memory, not the check |

The probe that must bound E before the redesign commits to it is leaf `snapshot_probe` in section 8. Known techniques are named here only as design references, not as measurements: shadow paging and the copy-on-write pages of LMDB (readers take no lock, one writer), and read-copy-update for swapping the in-process snapshot.

## 4. Combinations

```mermaid
graph TD
    subgraph Publisher_one_per_campaign
        B1[B: change notifications] -->|fallback, exact| A1[A: list + stat nodes<br/>or listing metadata on Windows]
        A1 --> D1[D: typed decode,<br/>one rev encode]
        D1 --> SNAP[(E: shared snapshot,<br/>page by page)]
    end
    SNAP -->|map read-only, no lock| R1[Reader process 1]
    SNAP --> R2[Reader process 2]
    SNAP --> R30[Reader process 30]
```

Each mix is read against the study's lines (flat cost: slope under 0.1; 300 reads/s with 30 readers at 16 000 nodes x 10x) and against the gain per OS. "Gain" below is derived from the ceilings of section 3 on the warm read at 16 000 x 10x, Mac then Linux.

| Mix | Gain per OS (Mac, Linux, Windows) | Slope under 0.1? | 300 reads/s? | Exact (I10)? | Work | Verdict |
|:--|:--|:--|:--|:--|:--|:--|
| A | 5.6x, 6.1x, 14.5x (1.6k) | no, about 1.1 | no: 102 to 149 ms per read on a handle | with the guard of section 5 | low | the floor |
| A + D | same: D adds under 1.3x on any path | no | no | same | low | not worth its own step |
| B + A as fallback | up to 33x, 17x, 17x (shares, not a ceiling) | yes if the notified set is small | plausible, if the lock stops limiting | on Linux only with the fix | medium; 3 back-ends | recommended once B's ceiling and the Linux fix exist |
| B + A + D | as above; D matters on cold open and after a change | yes | plausible | same | medium | candidate after the P1 rerun |
| B + A + E | as above; memory per process drops | yes | the only mix that removes both the lock and the 1 GB | same | high: layout, publishing, Windows mapping | recommended if the snapshot probe passes |
| E + A without B | no flat cost: the publisher still checks every file | no | readers yes, publisher no | with the guard | high | dominated by the line above |

*What follows from it.* Only a mix with B has any chance of the flat-cost line, because only B stops the per-file check. Only a mix with E removes the 30-process memory and the lock. A is in every mix as the exact fallback and the floor.

**The 2x rule, by mix:** A (5.4x to 14.5x), B (bound 17x to 33x, ceiling to be measured) and E (no ceiling) are above it or pending; D is below it everywhere (1.3x at most) and is marked so.

## 5. Contracts changed

| Contract | Today | Redesign | Source of the change |
|:--|:--|:--|:--|
| I10: a cached read equals a cold read for every external change class | Holds, at the cost of a stat of every file | Narrowed for history files to "every change a real actor makes", plus a guard (below) | A, and the same-name rewrite test (called P5 in the study) |
| The stat walk | One call per file on every read | A names the walk's inputs by kind: node files by stat (or by listing metadata on Windows), history files by name only. B replaces the walk with a set of changed names | A, B |
| Notification completeness | Not used | Linux notifications silently miss some files; macOS and Windows missed none in the tests | B, and the notification test (called P6 in the study) |
| Decode path | Through a generic value, then typed; `rev` encodes twice | Typed decode, one encode | D (held) |
| S1, S2, S13 and `tree_rev` | A write clones the whole campaign; a handle is `read(&mut self)` behind one mutex with a synchronous API and a sleep-poll lock; `tree_rev` walks | For writers, no change: S1 and `rev` are in no write row at 10%. `tree_rev` costs what the check costs, so A and B fix it for free (`P1-mac-tree_rev-16000x10`). For readers under E: `read(&self)` on an immutable snapshot, no mutex | E |
| Listing metadata on Windows | Not used | The store revalidates from the listing (Eliott, 2026-12-07 amendment A2). Guard needed: metadata cached in a directory listing may be out of date after a rename-published file, so the first use of a listing's metadata for a file is confirmed by one stat | A on Windows |

**The guard for A's name-only history check** (from the same-name rewrite test (P5), measured on the Mac only): git leaves records whose bytes are the same on both sides byte-identical for merge, rebase, cherry-pick, checkout, stash and conflict resolution. It does rewrite an existing record under its name when a line-ending or filter setting converts it, when a committed or hand edit is carried, reverted or discarded, and when a same-name collision is resolved by taking one side. A delete-and-recreate with identical bytes leaves the decoded value unchanged but changes the inode, which today's cache signature sees. So the guard is:

```text
warm read:   trust a history file by its name           (no per-file call)
diagnostics: full verification of every history file    (today's walk, on demand)
on any git operation seen (HEAD or index change): one full verification of history, then resume
a record that fails verification: reported as a diagnostic naming the file
```

This keeps the rule for line-ending changes (values unchanged) and detects value-changing rewrites at the next git operation or diagnostics, not at the next read. That is a bounded staleness for history files only, which is the narrowing of I10 that needs Eliott's agreement (section 10, question 1).

**The fallback the notification test (P6) requires for B.** Linux's notification service sometimes never reports files that `git checkout` writes into a directory it has just created (worst repeat 31 of 250 files at 1 000 and 158 of 4 000 at 16 000 in the P6 report, quoted by the findings report's "P5 to P7"), and the loss is silent: the consumer cannot tell. macOS was complete in all 18 repeats; Windows missed nothing but it is not provable from the library's source or the probe (never provoked an overflow). The contract: a new directory is watched and then listed once after the watch exists (a known technique, a design reference and not a measurement), and the fallback is a run of A's check after any burst of events and at a fixed interval; whichever the leaf measures must show zero missing files before B is exact on Linux.

## 6. Windows: the hardest host

Windows reads one 16 000-node warm read in about 43 s (sourced: run_bicmsi finding 3) and its stat costs about 173 us per file (derived), against about 1 us on Linux. A mix has to remove, on Windows, the per-file call itself: `P1-bicmsi-warm_read_nochange-1600x10` puts it at 94%, and A's own stat of node files still costs 277 ms at 1 600 nodes (`P3-bicmsi-list_stat_nodes-1600x10`), about 2.8 s at 16 000 (derived), which is 15 times better than today and about 2.8 s too slow for 300 reads/s.

Read through the two lenses:

- **By the study's lines,** only B (or E over B) can be flat on Windows. A on listing metadata (about 0.46 s at 16 000, derived) is a cheap exact fallback, not a flat read.
- **By the gain per OS,** the gain reached on the Mac and on Linux sets the range the Windows store must reach: if the mix reaches G times on those two, Windows must reach G times too, which on its 43 s baseline means a read of 43 / G seconds. A alone gives about 15x (stat by path) or about 90x (listing metadata) at 1 600 nodes; Windows' large baseline makes this lens easy there and the flat-cost line hard. The two lenses disagree on A for Windows, which is why neither replaces the other.
- bic-msi measured 5 cells with a slowest run 3 to 12 times the fastest (`S-bicmsi-snr-1600x1`, observation O06), so a Windows gain is read with its spread, not as one number.

## 7. Recommendation

Each line cites the rows its ceiling rests on. A stage under 10% of a path at 16 000 is not named as a target.

| # | Recommendation | Rows it rests on | Status |
|:--|:--|:--|:--|
| 1 | **Adopt A**: stat of node files plus listing of the three directories, history files trusted by name with the guard of section 5; on Windows, listing metadata with a one-stat confirmation | `P3-mac-list_only-16000x10`, `P3-mac-list_stat_nodes-16000x10`, `P3-dlb2-list_only-16000x10`, `P3-dlb2-list_stat_nodes-16000x10`, `P3-bicmsi-list_with_meta-1600x10`, `P1-mac-warm_read_nochange-16000x10` | Ceiling 5.4x to 90x, above the rule; does not meet the flat-cost line alone |
| 2 | **Adopt B on top of A, conditionally**: after a ceiling cell times a read without the check, and after Linux's missing files are fixed and re-measured | `P1-mac-warm_read_nochange-16000x10`, `P1-dlb2-warm_read_nochange-16000x10`, `P1-bicmsi-warm_read_nochange-1600x10`; ceiling cell defective (`P3-mac-read_no_revalidate-16000x10`) | Bound 17x to 33x, ceiling not measured |
| 3 | **Bound E with a probe, then decide**: the shared snapshot is the only way to remove the 1 GB per handle and the one-handle lock | `SQ3-mac-procs_p30_w0`, `SQ3-dlb2-procs_p30_w0`, `P4-dlb2-threads_t30_w0-16000x10`, `P4-dlb2-procs_p30_w0-16000x10` | No ceiling by design; see section 3 |
| 4 | **Do not adopt D yet**: decoding clears no path at 2x; reconsider when the P1 rerun after A and B shows decode at 10% or more of a path | `P3-dlb2-decode_typed-16000x10`, `P3-dlb2-decode_value-16000x10`, `P1-dlb2-cold_open-16000x10` | Below the rule (1.3x at most) |
| 5 | **Bound the uncovered stages**: a ceiling for an incremental reverse index (read after a change) and for plan application in batch writes | `P1-mac-warm_read_after_change-16000x10`, `P1-dlb2-warm_read_after_change-16000x10`, `P2-dlb2-write_batch_10_process-16000x10` | No option's ceiling covers them |

Every row id above, and in the rest of this report, is checked to exist in the findings report by the Step 2 check of the leaf (69 distinct ids, none missing); the report was fixed, not the findings.

The coordinator's reading before this report was "B with A as its fallback, D for decoding, E for memory and fleet throughput, E bounded first". The numbers agree on B with A, and on E bounded first; they disagree on D, whose gain is under 2x on every path.

## 8. Closing evidence and the redesign leaves

**The battery is rerun on the redesigned store on the same data contract**, so the redesign's datasets can be swapped for the baseline's: the same dictionaries, the same ids `runs`, `stages` and `throughput` in each manifest, `study_contract.py check` printing `RESULT=OK` for each, and `compare` showing the datasets swappable. Four fixes the rerun needs:

| Fix | Why | Care |
|:--|:--|:--|
| `late_reads` recorded in `runs.csv` | bic-msi's SQ3 cell yielded no rate because reads finished after the window (`SQ3-bicmsi-procs_p30_w0`, finding F8) | A new column changes the dictionary, which goes through the coordinator; the baseline's column is empty, so the datasets stay swappable |
| SQ3 window longer than one read | One read took 43 s against a 30 s window; the measured window was 167 to 192 s | The window is the larger of 30 s and a multiple of the longest read seen, written in the manifest, so a window is stated and not implied |
| The Mac's 30-process cell sized | The baseline's 30 handles need about 30 GB of 36 GB (`SQ3-mac-procs_p30_w0` has no run) | The baseline has no P = 30 on the Mac, so a gain for that cell cannot be computed: the Mac's gain at 16 processes is compared (`P4-mac-procs_p16_w0-16000x10`) and the 30-process cell is a redesign-only reading |
| CI power | The all-hosts support pattern is reached in 0.262 of simulations at the pilot's spread (K13) | Left as Eliott's open question (section 10, question 5): more replicates per OS, or per-OS ratios outside the pattern |

**Two lenses.** The study's lines are read as before on the rerun's rows. The gain per OS is baseline over redesign for each path and size, computed from the same cells (battery cells: warm read, warm read with no change, one-node replace, the 30-reader cell). The findings report states that the battery has no estimator for a ratio of two datasets, so the lens needs one, with its coverage measured by the known-truth run (leaf `analysis_gain_lens`). The gain reached on one OS sets the range to reach on the others; a mix is not read as passing on the lines or on the gain alone.

**How the evidence is read** (designing-tests): the study's lines and the I10 oracle stay as guards (they must be able to fail, and the baseline shows the lines fail today, 0 of 33 cells support). The probes' answers are recorded and their code deleted. A green rerun is a confirmatory reading with its lines fixed in advance, and an inconclusive CI cell is expected at about a quarter power (K13) and is never a pass.

**Redesign leaves, for the amendment** (a leaf's goal, its gates in one line, its order; no roadmap file is authored here):

| Order | Leaf | Goal | Gates in one line |
|:--|:--|:--|:--|
| 1a | `ceiling_b_real_read` | A ceiling cell that times a read without the walk, so B has a measured ceiling | Ratio against today's path per OS at 16 000 x 10x with its interval; the cell asserts its system-call signature is empty of stats |
| 1b | `snapshot_probe` | Bound E: a read-only mapped snapshot of a 16 000 x 10x campaign with pages a multiple of the OS page size, 30 reader processes with no lock, one page-by-page writer | Reads/s at 30 readers against the 300 line; total memory of 30 readers against about 30 GB today; zero torn reads over a stated count; Windows mapping tried at the 64 KiB granularity; run on the three hosts |
| 1c | `probe_notifications_linux_fix` | Rerun P6 with the new-directory watch-then-list fix on Linux, and provoke a Windows overflow | Zero missing files over at least the baseline's number of repeats at 16 000 files; Windows overflow behaviour stated |
| 1d | `ceiling_uncovered_stages` | Ceilings for an incremental reverse index and for plan application in a batch | Each as a P3 row with today's path beside it |
| 2 | `store_a_check` | A in the store: name-only history with the guard, node stats (listing metadata on Windows with the one-stat confirmation) | I10's oracle for every change class a real actor makes passes; a same-name rewrite is detected by the next git operation or diagnostics; `cargo test --workspace --locked` |
| 3 | `store_b_notifications` | B over A, with the Linux fix | Exact on three OS against the cold read through the oracle; fallback measured; the redesign's SQ1 and SQ2 slopes read against 0.1 |
| 4 | `store_e_snapshot` (only if 1b passes) | E as a reader handle over the snapshot | Reads/s and memory as in 1b on the real store; no mutex on the reader path |
| 5 | `p1_rerun_after_ab` | The P1 profile on the store after leaves 2 and 3 | Decode named or not as 10% or more of a path; decides `store_d_typed_decode` |
| 6 | `store_d_typed_decode` (only if 5 names it) | D: typed decode, one `rev` encode | Drift and jq-hex oracles pass; the stage's gain on its path is 2x or more or the leaf is removed |
| 7 | `analysis_gain_lens` | A ratio estimator for baseline over redesign, with measured coverage | Known-truth run covers its nominal level; the gain table is generated |
| 8 | `rerun_battery` | The battery on the redesigned store with the four fixes of this section | Datasets swappable with the baseline's; every line and the gain per OS reported; CI cells as ratios if power is not raised |
| 9 | `findings_redesign` | The redesign's findings report | Generated tables equal a fresh run; every row id cited exists |

Order: 1a to 1d in parallel (no store change), then 2, then 3, then 4 if it is kept; 5 after 3; 6 if kept; 7 beside 2 to 6; 8 after all stores are final; 9 last.

## 9. Risk register

| # | Risk | Likelihood | Cost | How it would be detected | Mitigation |
|:--|:--|:--|:--|:--|:--|
| R1 | A's name-only check misses a value-changing same-name rewrite (the same-name rewrite test, P5) | Medium: git does rewrite records on filter and edit cases | A stale cached read until the next git operation or diagnostics; a wrong answer to an agent | The I10 oracle over the change classes; a planted same-name rewrite in the rerun | The guard of section 5; question 1 |
| R2 | Linux notifications miss files (the notification test, P6) and B reads stale silently | High as measured (31 of 250, 158 of 4 000 in worst repeats) | B is inexact on Linux | The oracle after a `git checkout` burst; leaf 1c | Watch-then-list; A as a fallback after bursts; B stays off on Linux until 1c shows zero missing |
| R3 | Windows notifications drop events and nothing shows it (not provable) | Low to medium | B inexact on Windows | A provoked overflow (leaf 1c); the oracle on bic-msi | Periodic A check as fallback; listing metadata as the cheap check |
| R4 | B's ceiling is poor once measured on a real read | Low: the shares bound it at 17x to 33x | A mix without B has no flat line | Leaf 1a | Then A plus E on the line only if E passes; else the flat-cost line is reported unmet, not tuned |
| R5 | E's snapshot costs more than it saves: build time, page faults or Windows mapping rules | Unknown: nothing bounds it | Weeks of work on a design that fails | Leaf 1b before any store change | The probe gates leaf 4; E is not committed before it |
| R6 | A snapshot reader sees a torn page while a page is updated | Low with copy-on-write pages and one writer, unproven here | Wrong reads, silently | A torn-read counter in 1b, run under load | A reader validates a version stamp before and after a page; reference: LMDB's design |
| R7 | Windows listing metadata is out of date after a rename-published file | Medium (the standard library says so in its own source comment) | Stale Windows read | A guard test for a rename-published file | The one-stat confirmation of section 5 |
| R8 | The profile's 5% overhead biases the shares and ceilings used here | Certain, small | A ratio near 2x could flip; none of the recommendations rest on a ratio below 5x | `C2-mac`, `C2-dlb2` and K1 | Accepted (2026-12-09); stated above; the recommendations clear 2x by a wide margin |
| R9 | The ceilings and shares are 3-run cells with coverage far below 0.95 (K8, K11) | Certain | A wrong ratio | Intervals in the rows | Only wide margins are used; the rerun has the battery's n |
| R10 | bic-msi's noise (two groups of runs, a split antivirus cache, O06) hides a Windows gain | High | An unreadable Windows gain | Spread in the rerun | Report the spread table; n for 16 000 aged stays open for Eliott |
| R11 | A new `late_reads` column breaks the swap of baseline and redesign datasets | Medium | The gain lens cannot be computed | `study_contract.py compare` | Change the dictionary once, through the coordinator, with an empty baseline value |
| R12 | Stages not covered (reverse index, plan application) become the floor after A and B | High: they are 35 to 49% of two paths | The flat-cost line unmet on writes and changed reads | The P1 rerun (leaf 5) | Leaf 1d bounds them; a further option is weighed after |
| R13 | The redesign touches a path other than the warm read and breaks a guarantee (I3, I4, I12) | Low | A regression in the store | The existing test suite and oracles on each leaf | No leaf changes the stored format; every leaf passes `cargo test --workspace --locked` |

## 10. Steering questions

Each reads on its own.

1. **Narrowing the store's promise.** The store promises that a cached read equals a cold read for every change from outside. Option A cannot keep that for history files without a stat of each, so it would trust them by name and verify them in full at the next git operation or on a diagnostics call. Do you accept the promise for history files becoming "every change a real actor makes, seen at the next git operation or diagnostics call"?
2. **How B stays exact on Linux.** Linux notifications missed files that `git checkout` wrote into new directories. Choose: (a) trust a fix (watch each new directory, then list it once) and prove it by a rerun; (b) run option A's check on every read on Linux, which is exact and gains about 6x; (c) run A's check after a burst of events and at a fixed interval, which allows a short stale window.
3. **How far to take the shared snapshot.** The snapshot is the only way to remove 1 GB per handle and the one-handle lock, and nothing yet bounds it. Run the probe (leaf 1b) before any store change, and stop at the probe if 30 readers do not reach the 300 reads/s line or memory does not fall?
4. **Whether to drop the typed decode for now.** Decoding typed is 4.5x faster on the Mac, yet decode is 10% or more of one path only and gains 1.3x at most. Hold it until the profile after A and B, or build it now because it is cheap and carries no guarantee change?
5. **CI power.** With the pilot's spread the three-OS support pattern is reached in only about 26% of simulations (0.262), so an inconclusive CI cell is expected even if the redesign works. For the rerun: raise the replicates per OS (costs runner time), or read the CI cells as per-OS ratios outside the pattern?
6. **Windows, when the two lenses disagree.** The gain per OS is read beside the study's lines (your ruling of 2026-12-09). On Windows, option A alone on the listing's metadata gains about 90x at 1 600 nodes, more than any mix reaches on the Mac or Linux, yet no Windows read is flat while option B is not exact there. Is reaching the Mac and Linux gain range on Windows enough to ship A there before B, with the flat-cost line reported as unmet on Windows until B lands?
7. **The Windows 16 000-node cell.** The probes do not run at 16 000 nodes there; the Windows shares and ceilings are at 1 600. Spend about an hour of that host on one 16 000-node probe run of the new store, or keep Windows to 1 600 for probes?

## 11. Numbers used that are not findings rows

| Number | Source |
|:--|:--|
| About 1 GB per handle (29 787 MB for 30; 33 620 MB for 30 with a writer) | `leaves/run_mac/01-report.md`, "Attrition" and finding 1; findings K3 |
| Windows warm read at 16 000 nodes 10x: 42.9 s | `leaves/run_bicmsi/01-report.md`, finding 3 |
| `list_stat_nodes` lists only the node directory; `read_no_revalidate` reports a time per lookup; `sync_kind` is the listing plus the walk | Source of `crates/rdm-bench/src/cells/ceilings.rs` and `crates/rdm-engine/src/cache.rs`, read in this leaf |
| P5 and P6 answers | Quoted in the findings report's "P5 to P7" from `leaves/probe_amendment_rewrites/01-report.md` and `leaves/probe_notifications/01-report.md` |
| Sums, ratios, extrapolations and Amdahl bounds | Derived in place from the cited rows, with the formula shown |
