# What grows inside `run.commit`

## So what
- **Function:** `Table::put` in `cache.rs`, line `self.rows.insert(i, (name, entry))`, called from `Entries::wrote_amendment` in `commit`. It is the whole growth: 6.53 ms of the 6.62 ms of `run.commit` at 16k x 10.
- **Cause:** a memmove of the sorted amendments `Vec`, not a capacity regrowth. The new amendment's ULID lands at row 44160 of 160000, so each insert shifts 115840 rows of 568 B (66 MB). The bench's masters carry future-dated ULIDs, so a ULID minted at the host's real "now" does not sort last. The capacity hypothesis is refuted (cap 262144 > len 160000, no regrowth). The verifier is right that a tail insert shifts nothing, but wrong that this write is a tail insert here.
- **Owner:** the code is `derived_views`' `cache.rs` (not `write.rs` or `store.rs`; the rest of `commit` is flat). But the O(n) is a fixture artifact: the generator's clock runs ahead of wall time. In production a fresh ULID is the largest and the shift is 0. Fixing `Table::put` is not needed; the generator (`rdm-bench` `generator.rs`, `CLOCK_START_SECS`, +1 s per reading) is what makes the cell measure a shift real campaigns never pay.

## Method
- Code: 5fdc1d5f (not an ancestor of the task branch head, which was rebased; the diff to b27ab83f is one study file). Sent with `git archive`, because a bundle of 5fdc1d5f was impossible without creating a ref in the other agent's worktree.
- Host: dlb2 (Linux, 28 cores), release build `--features profile`, private target dir. Masters `n1600-h10` and `n16000-h10` linked read-only from `~/wp-home/masters`, never modified.
- Cell `write_replace_process`, `rdm-bench cell --nodes N --history 10`, 5 runs per size, 10 timed writes per run (hits = 10). Sizes alternated; load average at each run 0.57 to 0.82 (1 min), recorded in the job log.
- Temporary spans (scratch copy only) on every step of `commit`, in `wrote_node`, `wrote_amendment`, and inside `Table::put` (`find` and `insert`), plus a probe printing `len`, `capacity`, insert index and row size.

## Per-size table (mean over 5 runs, microseconds per call; range in brackets)
| span | 1.6k x 10 | 16k x 10 | ratio | exponent (log10 ratio) |
|---|---|---|---|---|
| write median (cell) | 1179 [1157-1204] | 7585 [7513-7642] | 6.4 | 0.81 |
| `run.commit` | 336.9 [327-349] | 6618.7 [6541-6664] | 19.7 | 1.29 |
| `w.vec_insert` (the `Vec::insert` in `Table::put`, amendments) | 264.5 [256-277] | 6527.4 [6455-6570] | 24.7 | 1.39 |
| `run.commit` minus `w.vec_insert` | 72.4 | 91.3 | 1.26 | 0.10 |
| `w.find` (binary search, per call) | 0.9 | 2.0 | 2.2 | 0.35 |
| `c.decode_node` | 21.9 | 23.2 | 1.06 | 0.03 |
| `c.reverse_amend` | 7.9 | 14.5 | 1.8 | 0.26 |
| `c.reverse_node` | 3.1 | 5.2 | 1.7 | 0.23 |
| `c.rev` + `c.rev_set` | 16.7 | 19.4 | 1.2 | 0.06 |
| `c.st_amend_insert` (state amendments map) | 1.4 | 3.3 | 2.3 | 0.36 |
| stats (`w.stat_Node`, `w.stat_Amendment`) | 1.8, 1.3 | 2.4, 1.4 | 1.1 to 1.3 | 0.03 to 0.12 |
| encode, restructure, ops, settle, entry build | under 3 each | under 3 each | about 1 | about 0 |

Capacity and shift at the first inserts (`PUTPROBE`):

| size | amendments len | cap | insert index | rows shifted | row size | bytes moved | grows? |
|---|---|---|---|---|---|---|---|
| 1.6k x 10 | 16000 | 16384 | 4580 | 11420 | 568 B | 6.5 MB | no |
| 16k x 10 | 160000 | 262144 | 44160 | 115840 | 568 B | 65.8 MB | no |

The index rises by one per write, as a real clock does. Throughput of the move: 6.5 MB in 0.26 ms (about 25 GB/s, cache resident) and 65.8 MB in 6.5 ms (about 10 GB/s, past cache). That is why the exponent is above 1: bytes moved grow 10x, time 25x.

## Why the ULID sorts mid-table
Master ULIDs (`LC_ALL=C` sorted, from the amendment file names) run from 2026-12-04 to 2027-02-02, because the generator's clock starts 2026-12-04 and advances one second per reading. Against the host clock on the run day (2026-12-21), 71.4 % (1.6k) and 72.4 % (16k) of the amendments are future-dated; the write mints at real now, so its index (4580, 44160) is exactly the count of past-dated ones. On a real campaign `now` exceeds every earlier ULID, so `Err(i)` has `i == len` and the shift is 0.

## What was not done
- No counterfactual run with a master of past-dated ULIDs (masters are not to be regenerated). The index arithmetic above predicts the shift goes to 0 and `run.commit` to about 70 to 90 us at both sizes; this is a prediction, not a measurement.
- Linux only; the Mac's 1.32 ms at 16k fits the same cause (a smaller memmove at higher bandwidth) but was not re-profiled.
- The `n=0` PUTPROBE line (a node-table insert before the timed writes, at index 2721 of 16000) is setup, outside the 10 timed writes.

## Cleanup
`~/cprobe` on dlb2 (source copy, private target dir, run copies, outputs) deleted. No process of mine left (`pgrep rdm-bench` empty). `~/wp-home` untouched (masters only read through symlinks). Mac scratch source copy deleted. Nothing committed or pushed; the engine_write worktree was only read via `git archive`.

## Coordinator ruling (2026-12-21)

**What this means for the next step.** The commit step's O(n) is the sorted amendments table's insert, so it is `derived_views`' to fix. The bench, though, measures it on a skew that production rarely sees, and the size of that skew depends on the calendar date. `derived_views` therefore takes two things: an insert whose cost does not depend on where the row lands, and a bench that mints ULIDs from a clock the bench sets.

- **Not only a fixture artifact.** In production a fresh ULID usually sorts last, and its shift is 0. Rows still land mid-table when clocks disagree: a host whose clock is ahead, or amendments merged from another worktree or machine. A sorted `Vec` turns each such insert into an O(n) memmove under the lock: 6.5 ms at 160 000 amendments on dlb2. The masters' future-dated ULIDs exercise exactly that case. `derived_views` makes the insert's cost independent of its position, with a structure of known tradeoffs, for example a sorted base with a small sorted delta merged in bulk, or a B-tree. It keeps the read path's lookup cost measured against today's.
- **The bench depends on the date.** The masters run to 2027-02-02, and a write mints at the real now. So today 72 % of the amendments sort after a new row, and by February none will: the same cell gets cheaper with the calendar, and runs taken on different days do not compare. The masters stay as they are, since regenerating them breaks every baseline. Instead the bench sets the clock that writes mint from: one cell after the master's last ULID (the production case, tail insert) and one cell mid-range (the skew case, today's numbers).
- **Baselines already taken** carry the skew at their own date. Read them as the skew case, not as typical writes.
- engine_write's item S1 closes: no code of that leaf grows with n in `run.commit` (the rest of it measured 72 µs at 1.6k and 91 µs at 16k, exponent 0.10).

## Which structure (coordinator, 2026-12-21, after Eliott's question)

**What this means for `derived_views`.** Replace `Table`'s sorted `Vec` with std's `BTreeMap<String, Entry<T, A>>`, unless its measured read cost regresses beyond the noise. Only if it does, fall back to a sorted base with a sorted delta.

What `Table` must do (`cache.rs:91-140`, `sync_kind` at :333): look up a row by name; insert or remove at any position; iterate in name order; and run a merge-join of the sorted directory listing against the table in one ordered pass. It is private to `cache.rs`, with one field and six methods, so the swap stays inside one file.

| Option | Insert anywhere | Lookup | Ordered walk (`sync_kind`) | Fit |
|:--|:--|:--|:--|:--|
| Sorted `Vec` (today) | O(n) memmove of 568 B rows | O(log n), with a heap `String` compare per probe | contiguous | the asymptotic defect |
| Sorted `Vec` with an append fast path | O(1) at the tail, O(n) elsewhere | same | same | fixes the typical case only; skew and merges keep the O(n) |
| Narrower rows (keys plus an index into a slab) | O(n) at about 1/18 of the bytes | same plus one indirection | same | a constant factor, not scaling |
| Sorted base plus a sorted delta, merged in bulk (two-level LSM) | O(√n) or amortized O(log n) | two searches | a three-way merge in `sync_kind` | bespoke code to maintain; the fallback only |
| **`BTreeMap` (B-tree, Bayer and McCreight)** | **O(log n); a node shift is at most 11 rows** | **O(log n), the same heap-key compares** | **in order, with `range` for the walk's cursor** | **std, no dependency; the codebase's ordered map already (`BTreeMap` in 14 files of rdm-engine and rdm-schema, `HashMap` in 2); `from_iter` of the sorted listing builds it in O(n)** |
| `HashMap`, sorted on demand | O(1) | O(1) | O(n log n) per validation | breaks the merge-join |

- **The B-tree is the textbook answer to this access pattern:** ordered, any-position updates, cache-friendly nodes. It keeps `Table`'s contract, sorted by file name as the listing is, so readers and `sync_kind` keep their one ordered pass. `sync_kind`'s index arithmetic (`partition_point`, `drain(i..)`) becomes a `range` walk plus removals of the gone names, each O(log n). `extract_if` needs Rust 1.91, above the MSRV of 1.88, so it stays out.
- **Its tradeoff is the read path's, so it is measured, not argued.** A lookup chases about 4 node pointers at 160 000 rows, where today it searches one contiguous array. Both compare heap `String` keys on every probe, so the difference should be small. Iteration hops between nodes of 11 rows. `derived_views` measures get, iterate and build at 1.6k and 16k × 10 against today's `Vec`, under the read-path cells. It adopts the B-tree if those stay within the noise margin (`margins-are-the-noise-floor`). If not, it falls back to the two-level layout and reports both.
- **The `VisitKind::Shift` sites follow the structure.** A B-tree insert shifts at most one node, so the op-cost rows' Shift turns constant. That is the Green the rows await from `derived_views`.
