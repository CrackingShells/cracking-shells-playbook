# Sibling reread under the writer lock: what it costs, what the real data says

## Correction (2026-12-20, after Eliott's review): the recommendation is withdrawn

- **The fan-out data do not predict the redesigned store.** The store is flat and id-addressed (`architecture.md` §Data Model, Eliott 2026-11-25): every node is a file in one `nodes/` directory, and the tree is data (`parent_id`, `order`). The legacy `__roadmap__` trees measured in §2 were authored under depth-is-order, which forces nesting. No contract bounds a parent's number of children, and the study's sizes (1.6k to 16k) are far beyond any campaign measured here. So k is treated as unbounded. The wide-directory rows of `op_cost` are a real guard, not a stress shape to set aside.
- **The Windows prices measure the flat layout, not the reread.** On NTFS every file operation costs 5 to 10 times more past about 1000 entries per directory (`leaves/windows_profile/report.md`, cause 3). The pending directory fan-out amendment would bring a stat from about 250 to about 24 us.
- **What follows.** (A) and (B) are both O(k) under the lock, so neither is an end state. On Linux and Windows the kernel queues each event with the operation, so draining the watcher's names under the lock is exact, and gaps are caught up off the lock. macOS is the open case: the existing `Watch::await_delivery` barrier (feature `delivery`) makes a drain exact at the cost of one FSEvents delivery per write. That cost under load is unmeasured.

## So what
Recommend **(B) stat-gated**: stat every sibling, reread only the ones whose signature moved. On Mac and Linux it is exactly as exact as today's reread, because the signature holds the ctime. It cuts the per-file cost 8x (Mac), 5.6x (Linux) and 3.7x (Windows).
Real campaigns never reach the wide shape. Across 167 distinct campaigns (781 parent nodes) the largest fan-out is 19, p99 is 10, and the generator uses 20 everywhere. At those fan-outs even today's (A) costs 0.33 ms on Mac and 19 ms on Windows. The k = n cell is a stress shape that exists only in `op_cost.rs`, and only (C), O(1), removes it. (C) is unsafe on macOS, whose watcher can be late.
Windows is the one place (B) is not exact: an in-place, same-size edit that restores the old mtime on an aged file. A hybrid (D), reread when k <= 20 and stat-gate above, keeps Windows exact for every real shape at +14 ms per create at the real max. That is the owner's call.

## 1. What a create and a move read (confirmed in code)
- It is **k files, never k names.** A node's name lives inside `nodes/<id>.json`, and file names are ids (`layout.rs` RecordKind, `nodes/<id>.json`). A sibling's name can only come from reading the file.
- `read_set` (`write.rs:655`) builds, for a create: the new node, `place(parent)` and the roots. `place` inserts the parent, **all `campaign.children(parent)`** and the ancestors (`write.rs:656-662`, `:677-681`).
- For a relocate it calls `place` for the old parent and for the new parent (`:683-686`). So a move reads k_src + k_dst files. A rename inside one parent reads k once (the BTreeSet dedupes).
- `validate_reads` (`write.rs:717`) loops `reread_nodes` over the wanted ids (`:786-792`). `reread_nodes` calls `reread_file` -> `load_file(..., force = true)` (`cache.rs:641`, `:462-474`, `:271-305`).
- A forced `load_file` does a stat, a full read and a digest. It decodes only if the digest changed. It never uses the cached signature.
- The name checks themselves (`write.rs:1561` relocate, `:1772` and `:1862` create) scan `children(parent)` in memory. That is O(k) string compares, but no I/O. `diagnostics.rs:227` already has an indexed `tree.named(parent, name)`, so the scan can be O(1) with no semantic change. Not priced here.
- Cost today (A) is k x (stat + read + digest) per create. Table 3 of the leaf report (create 8.5 files at the masters' fan-out, move 23-24, Mac 27 us per file inclusive at batch of 100) agrees.

## 2. Real fan-out
Source: `find /Users/hacker -name __roadmap__` (177 roadmap directories, home outside `Library`, 2026-12-20). Method: a campaign is a subdirectory of `__roadmap__/` with a `README.md`. A node is a directory with a `README.md` or an `.md` leaf (README excluded). Directories without a README are transparent. Fan-out = children of a parent node. The script was a Python script run with `python3 -I`, and has been deleted.
- 953 campaign copies, 217 distinct (name, content), 167 distinct names. Where one name has several versions I kept the largest, so 167 campaigns, 2 440 nodes, 781 parents.
- **No `.rdm/` store exists anywhere under `/Users/hacker`** (`find` found none). The roadmap trees stand in for rdm stores. The rdm tree is the same tree (children of a `parent_id`).

Pooled fan-out per parent (781 parents):

| stat | fan-out |
|:--|--:|
| p50 | 2 |
| p90 | 5 |
| p99 | 10 |
| max | 19 |
| parents with fan-out > 20 | 0 |
| histogram (fan: count) | 1:130, 2:284, 3:165, 4:83, 5:61, 6:26, 7:11, 8:9, 9:3, 10:1, 11:3, 12:3, 19:1 (+ a few 13-19 in single campaigns) |

Per campaign max fan-out: p50 4, p90 7, max 19.

Largest campaigns (nodes, depth, max fan-out):

| campaign | nodes | depth | max fan-out |
|:--|--:|--:|--:|
| sat_mas_experiment | 68 | 16 | 11 |
| rdm-read-path | 65 | 18 | 8 |
| build-protocols-query | 61 | 10 | 12 |
| foundation-rework (Hatch) | 51 | 12 | 13 |
| rdm-write-path | 48 | 14 | 5 |
| p53-mdm2-v2 | 46 | 4 | **19** (the pooled max) |
| working-async-skill | 39 | 5 | 7 |
| windows_install | 31 | 11 | 5 |

Max fan-out against size:

| nodes | campaigns | median max fan-out | largest max fan-out |
|:--|--:|--:|--:|
| 1-9 | 58 | 3 | 8 |
| 10-24 | 95 | 5 | 12 |
| 25-49 | 10 | 5 | 19 |
| 50-99 | 4 | 11.5 | 13 |

Pearson r (nodes, max fan-out) = 0.67. The log-log slope is 0.56. So it grows with size over this range, but it is bounded: no parent has 20 children, and the biggest campaign (68 nodes) has max 11. Depth grows faster than width (depths up to 18).
**Not established:** the range is 1 to 68 nodes. It says nothing about behaviour at 1.6k or 16k nodes. Depth up to 18 here, against 4 in the generator.

## 3. The generator's fan-out
- `crates/rdm-bench/src/generator.rs:50`: `FANOUT = 20`, "Children per directory". The layout is a balanced fill: root, 20 level-1 nodes, then local node m has parent (m-1)/20 (`:727-768`). Unit test: 16 000 nodes give depth counts [1, 20, 400, 8 000, 7 579] (`:2082`).
- So fan-out is **20 at every directory, at 1.6k and at 16k**, max 20, depth 3 to 4. Real campaigns: max 19, p50 2. The generator's fan-out is the real max, so it is a faithful worst case for real shape.
- The k = n "wide directory" is **not in the masters**. It is `crates/rdm-engine/tests/op_cost.rs:8`: "The padding is a wide directory (every pad leaf is a child of one directory)", at 160 against 16 000 nodes. Its rows are "create in a wide directory" and "move into a wide directory" (`:135-136`, `:161-162`, `:192-193`). It is a stress shape, built to prove that an op's cost does not grow with the campaign (I6). No real campaign has one (max 19).
- Consequence for the guard: with (A) or (B) the wide-directory row stays red by construction, because k = n. Only (C), or an indexed design, can turn it green. The owner may prefer to declare that row's shape out of scope, since it is not a real shape.

## 4. Price per create and per move (extra I/O under the lock, on top of the fixed three directory stats and journal position)
Per-file costs (leaf report, Table 4, "inside the engine" and the Python probe):
- Mac: stat 2.0 us, read 15.2 us, digest 0.3 us.
- Windows (bic-msi, engine): stat 275 us, read 734 us, digest 1.5 us.
- Linux (dlb2): **not measured in the engine**. I used the Python probe, stat 1.0 us and reread 4.6 us, plus 0.3 us for the digest taken from the Mac (hence `*`).

(A) = k x (stat + read + digest). (B) = k x stat, plus a reread for the files that moved (none, in the steady state). (C) = 0 extra, since the three directory stats and the poll are already paid. A move is priced as 2k (two parents, each of fan-out k). The first number is a create, the second a move. A move into a wide directory from a narrow one costs about the create figure.

| k | option | Mac | Linux* | Windows |
|--:|:--|:--|:--|:--|
| 2 (p50) | A | 35 us / 70 us | 12 us / 24 us | 2.0 ms / 4.0 ms |
| 2 | B | 4 us / 8 us | 2 us / 4 us | 0.55 ms / 1.1 ms |
| 10 (p99) | A | 175 us / 350 us | 59 us / 118 us | 10.1 ms / 20.2 ms |
| 10 | B | 20 us / 40 us | 10 us / 20 us | 2.8 ms / 5.5 ms |
| 19 (real max) | A | 332 us / 665 us | 112 us / 224 us | 19.2 ms / 38.4 ms |
| 19 | B | 38 us / 76 us | 19 us / 38 us | 5.2 ms / 10.4 ms |
| 20 (generator) | A | 350 us / 700 us | 118 us / 236 us | 20.2 ms / 40.4 ms |
| 20 | B | 40 us / 80 us | 20 us / 40 us | 5.5 ms / 11.0 ms |
| 1 600 (k = n) | A | 28.0 ms / 56.0 ms | 9.4 ms / 18.9 ms | 1.6 s / 3.2 s |
| 1 600 | B | 3.2 ms / 6.4 ms | 1.6 ms / 3.2 ms | 440 ms / 880 ms |
| 16 000 (k = n) | A | 280 ms / 560 ms | 94 ms / 189 ms | 16.2 s / 32.3 s |
| 16 000 | B | 32 ms / 64 ms | 16 ms / 32 ms | 4.4 s / 8.8 s |
| any | C | 0 | 0 | 0 |

Option (D), reread (A) when k <= 20 and stat-gate (B) above: equal to A at k = 2, 10, 19, 20 and to B at 1.6k and 16k. Worst case at the threshold is the A row at k = 20.

Reference sizes (leaf report Table 5, Table 3, Table 7): a create on Windows costs 78.5 ms (run median, 1.6k); a Windows write has a 170 ms hold line. A Mac create is in the 1 to 3 ms range (Table 2 cells 1.0 to 7.9 ms). So:
- At real fan-outs, (A) costs 2.5% (p50) to 24% (max 19) of a Windows create, and about 2% (p50) to 22% (max 19) of a Mac create (0.035 to 0.33 ms against about 1.5 ms; the Mac create figure is read off Table 2's 1.0 to 7.9 ms range, not exact).
- (B) cuts these to 0.7% to 6.6% on Windows.
- At k = n = 16 000, even (B) is 4.4 s on Windows, far past the 170 ms hold line. Only (C) fits.

## 5. What each option misses, and what a miss causes
**(A) exact.** Misses nothing the disk shows: it reads the bytes. It is the only option exact on Windows.

**(B) stat-gated.** It is the cache's own `load_file` with `force = false` (`cache.rs:290-295`, `kept()` at `:50`), so its misses are the cache's documented limits (`store.md:388-415`, S21 at `:646`):
- The signature is identity, mtime, size and (Unix) ctime (`fs.rs:33-45`). A file is also reread whenever its mtime was within `RACY_WINDOW` = 2 s of the read (git's racily-clean rule, `cache.rs:39-48`). That covers every same-size edit inside a timestamp tick, whatever the OS's granularity (APFS and ext4 ns, NTFS 100 ns stored). **The 2 s rule, not the NTFS tick wait, is what protects files.**
- **Mac and Linux: nothing missed.** A same-size, mtime-restored in-place edit still moves the ctime (`store.md:408-410`, "No user-level call sets it").
- **Windows: one miss.** No ctime in the signature. An in-place edit of an aged entry (mtime more than 2 s before the read) that keeps size and restores mtime (`touch -r`, some synchronisers) is not seen until the entry is evicted (`store.md:410-412`; "the Windows case is not tested"). I also know from general NTFS behaviour that directory-entry metadata can lag while a writer holds the file open, so a stat of a file an editor has open may be stale. I did not measure that here.
- **Does the tick wait make (B) exact for files?** No. `settled_dir_stats` / `dir_stats_after_tick` (`store.rs:243-284`) wait up to 8 x 1 ms until the three directories' mtimes are more than 2 ms old, because a directory has no racy flag. It protects the directory stats (a create or delete inside the same tick). A file's residual miss is an edit that restores the mtime. Waiting cannot change that. Only a content digest or a ctime would.

**(C) notification plus directory stats, O(1).** It misses in-place edits of an existing sibling that the watcher did not deliver. When a notification is lost or late:
- **macOS:** FSEvents delivers 12.2 ms at the median and 12.5 ms at the max after the edit, and it is "longer when `fseventsd` is behind" (more than 100 ms seen, within 1 s) (`store.md:430-437`). By the owner's ruling (2026-12-10) I10 holds on macOS only up to that window. An edit inside that window is missed.
- **Linux and Windows:** the kernel queues the event with the operation, so none is missed except through the gaps below.
- **Gaps** (`store.md:417-422`): OS queue or buffer overflow, more than 2 048 distinct names between two reads, a watcher failure, a watched directory going or being renamed, a watcher not armed. `poll_gap` (`cache.rs:591-610`) reports these, plus a git move (`GitStamp::moved`). A gap is **handled**, not missed: `validate_reads` returns `Gap { outside: true }` and the caller runs the node check off the lock.
- **Not covered by `poll_gap`:** an event the OS lost without raising a gap ("seen at `read_verified` only", `store.md:462-464`), and a file system that sends no events (network or FUSE volumes). I did not find a count of either.
- `validate_reads` today calls `poll_gap`, but the names it collects (`self.reported`) are only reread by a read's `revalidate_notified` (`cache.rs:555-575`), not by the write. (C) would have to add a drain of those names (cheap, O(reported)) for the write to see an event.
- `store.md:439-441` says a macOS write runs the node check rather than draining the watcher, so that writes are exact. (C) on macOS contradicts that sentence unless it is changed.

**(D) hybrid.** Exact for k <= T (A), then (B). On Unix (B) is already exact, so the hybrid matters only on Windows. T = 20 covers every real shape and the generator (max 19 and 20); the Windows worst case is then 20.2 ms per create, 40.4 ms per move into a wide directory from one of equal width. Above 20 it inherits (B)'s one Windows miss and its O(k) cost. A cleaner variant: (B) on Unix, (A) up to T on Windows.

### What a miss causes
- The write checks the collision against the stale cache, finds none, and publishes a node whose name equals a sibling's *current* name. The post-write check (`check_scoped`) reads the same stale view, so it does not catch it.
- The result is a **duplicate sibling name**: a `name_collision` diagnostic, not silent corruption. `open` loads the campaign and reports one diagnostic per defect (`store.md:75-84`, S20 `:645`; `contracts.md:214`; `diagnostics.rs:227-246`, "the name `x` is also used by ...").
- The colliding siblings **and their subtrees** become unvalidated: loaded and readable, but with no path. A write that builds on them is refused (`unvalidated_node`). A repair write (rename of a sibling, or delete) is allowed (`store.md:90-96`). No file is lost or damaged.
- This is the same state two git branches produce by design ("The two files differ, so git sees no conflict", `store.md:84`). So the system already treats `name_collision` as loud, readable, repairable damage.
- It becomes visible at the next read that revalidates the edited file. For (C) on macOS that is the next watcher event; for (B) on Unix it cannot happen; for (B) on Windows with an mtime-restoring edit it stays hidden until the entry is evicted or the server restarts.

## 6. What I could not establish
- Linux in-engine stat and read costs. Only the Python probe exists (stat 1.0, reread 4.6 us); dlb2 did not run the matrix. The digest 0.3 us is borrowed from the Mac.
- The number of real fan-out samples above 68 nodes, and any real rdm store: none exists on the machine. The fan-out comes from roadmap markdown trees, used as a proxy.
- The cost of a Windows create at fan-out 20 as measured. Table 5 gives 78.5 ms at 1.6k with the generator's fan-out of 20, which already includes today's 20 forced rereads (about 20 ms by my arithmetic: 21% of the create). I did not separate it by a measurement.
- Whether NTFS shows stale size or mtime for a file held open by an editor (general knowledge only).
- How often a watcher event is lost without a gap. No measurement was found.
