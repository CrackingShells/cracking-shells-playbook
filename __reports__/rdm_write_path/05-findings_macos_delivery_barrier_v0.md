# Cost of an exact "delivered" barrier on macOS (rdm write path probe)

## So what
- The marker barrier (create a directory in the campaign root, wait for its event) is exact: 0 misses in 7 751 marker trials over all 8 cells. FlushSync is not: it missed 5 169 of 5 169 trials.
- The marker costs about 11 to 13 ms per write at p50 and 12 to 18 ms at p99 (worst cells: burst, 4 handles, and one cell with a stall). Under churn it was faster (2.7 ms p50). The floor is not the stream: notify 8.2.2 already uses latency 0.0 with NoDefer, and it has no setting to lower it.
- Under the lock it adds about 13 ms to every hold. At 30 writes/s that is 0.39 utilisation from the barrier alone (poll) or 0.35 (condvar wake). The barrier's own p99 (12.6 to 17.5 ms) already uses the whole 17 ms p99 hold line before any write work. So under the lock it cannot meet the line.
- Just before the lock it adds the same 13 ms to latency and nothing to the hold. It is exact for every edit completed before the call began. It cannot be exact for an edit between the barrier and the lock; that edit is concurrent with the call (argument below).

## Design (written before building)
Question: per write, what does "everything outside the handle has been delivered" cost, and which variant is exact?
Probe: a scratch crate (not committed, deleted) with one process per cell. It watches one campaign root with several streams at once and, on each trial, picks a variant at random:
- one trial = rewrite one `nodes/<id>.json` in place, same size, no truncate, by raw `std::fs` (pwrite at offset 60); then the barrier (timed); then check that the barrier's own stream has an event for that path newer than before the write. A miss is then followed for 1 s to see when the event arrives.
- files are taken from a shuffled ring, so a file is reused only after 159 (or 15 999) other trials: a stale event cannot fake a hit.
- variants (all interleaved in each cell, same load):
  - V0 no barrier (control: proves the check can fail).
  - V1 poll: engine's `await_delivery`, copied: marker dir, 2 ms poll, on a `notify` 8.2.2 watcher with `Config::default()`, recursive.
  - V1 condvar: same marker, woken by the callback (no poll). Gives the poll's quantization.
  - V2 FlushSync, two ways: stream with its own thread and run loop like notify's (flush from another thread), and stream scheduled on the measuring thread (callbacks run inside the flush).
  - V3 raw stream with the same flags notify uses (latency 0.0, FileEvents, NoDefer) + marker; and (cell a only) latency 0.05 s without NoDefer + marker.
- cells: campaign 160 and 16 000 nodes x load a (none extra), b (4 handles, own threads in a separate process, Poisson, 30 barriers/s combined, same root), c (churn process: 2 000 files/s written and deleted, at most 20 000 live, same volume), d (200 000 empty files created in 200 dirs elsewhere on the volume, then trials for 10 s; twice per size).
- n: 320 trials per variant per cell (a, b, c). Cell d: whatever fits in 10 s, two bursts per size (n 302 to 358 per variant).
- order: cells in random order (the driver's shuffle): 160c, 16000c, 160a, 16000d, 16000a, 160d, 160b, 16000b. Load average (1 min) recorded on every trial.
- caveat on design: 3 or 4 streams watch the same root at once, so each handle's work is slightly more than one handle's. In-process writes, not a child process.

Raw data: `data/macos_barrier/*.csv` (columns: cell, variant, trial, t_ms, load1, lat_us, hit, late_us; late_us is the arrival time of a missed event after the barrier returned, -1 if not within 1 s). Full table: `data/macos_barrier/summary_table.txt`.

## Findings by variant

### V1: the existing marker barrier (notify, marker dir)
Exact: 0 misses out of 2 567 (poll) and 1 920 (condvar) trials. Times in ms:

| cell | load1 | n | misses | p50 | p90 | p99 | max |
|---|---|---|---|---|---|---|---|
| 160 a | 4.1-5.3 | 320 | 0 | 12.85 | 13.34 | 18.27 | 102.26 |
| 160 b | 4.7-5.3 | 320 | 0 | 12.98 | 13.79 | 15.78 | 20.29 |
| 160 c | 4.0-4.2 | 320 | 0 | 2.78 | 5.22 | 11.25 | 14.99 |
| 160 d | 5.7-6.4 | 302 | 0 | 12.94 | 13.45 | 13.79 | 21.96 |
| 16000 a | 5.0-6.7 | 320 | 0 | 12.79 | 13.05 | 13.38 | 13.51 |
| 16000 b | 3.8-5.2 | 320 | 0 | 13.02 | 13.67 | 14.83 | 22.97 |
| 16000 c | 5.1-5.4 | 320 | 0 | 2.79 | 5.21 | 5.26 | 10.75 |
| 16000 d | 4.5-6.4 | 345 | 0 | 12.86 | 13.34 | 17.52 | 20.02 |

Poll quantization: the poll adds 1.4 to 1.7 ms at p50 (12.8 vs 11.1 to 11.6 with a condvar wake) and at most 2 ms by construction. The condvar variant (same marker, 320 per cell; table in summary_table.txt) has p99 of 11.9 to 14.8 ms in cells a, b and 4.4 to 4.6 ms in c.
Why churn is faster: with fseventsd busy, events leave it sooner; the 11 ms is its idle wake-up, not our stream. This is a measured effect, not a promise: a quiet volume gives 11 to 13 ms.
Burst cell: no late delivery seen. Worst marker p99 17.5 ms, max 22 ms. The earlier ">100 ms behind" observation (a 208 000-file working copy, i.e. data written and git metadata) did not reproduce with 200 000 empty files. I could not make fseventsd fall behind with this burst; the earlier case may need written data or a deeper tree.
Stall: in cell 160 a one stall of 0.5 to 1.5 s hit every variant at once (a V1 poll max 102 ms; raw marker max 461 ms; the 50 ms-latency stream 1 465 ms; missed events of V0 and flush arrived 500 ms late). Probably a machine-wide pause. Without it the p99 values stand. It is why max is not a bound: the barrier waits as long as fseventsd does (10 s timeout in the engine).

### V2: FlushSync
Not exact. Misses: 2 583 of 2 583 (own-thread stream) and 2 586 of 2 586 (same-thread stream). V0 (no barrier) also 2 596 of 2 596, so the check could fail and did.
FlushSync returns in 0.04 to 0.4 ms at p50 (p99 0.07 to 1.7 ms) and then the event arrives 10.7 to 11.1 ms later (p50 of late_us; 2.1 to 2.6 ms under churn): exactly when it would without any flush.
Does it cover kernel to fseventsd? No. Evidence: (1) the header says it flushes events "that had already occurred" and runs the run loop until what fseventsd has already sent is reported; (2) in every trial the event was not yet at fseventsd when the flush returned, and it arrived later, equal to the no-barrier delay. It covers only the stream's own latency buffer, which is already 0 with NoDefer. Cross-thread vs same-thread makes no difference.
notify 8.2.2 does not expose the stream or a flush anyway (no `Flush` in `src/fsevent.rs`); a flush would need our own stream, so this variant is also not available through notify.

### V3: stream latency
notify 8.2.2 `fsevent.rs` creates the stream with latency 0.0 and flags `FileEvents | NoDefer`. There is no setting to lower it (a `with_fsevent_latency` setting is documented for notify 9, default 0.0). So V1 is already at the stream's floor.
A raw stream with the same flags equals V1 condvar (p50 11.1 to 11.6, 0 misses of 2 624). Latency 0.05 s without NoDefer is worse: p50 38 to 39 ms, p99 60 to 61 ms (n 320 per size, 0 misses, cell a).

## Barrier under the lock versus before the lock
Utilisation added at 30 writes/s, lambda x mean barrier time h (marker, poll): quiet volume 12.9 ms gives 0.39; condvar wake 11.2 ms gives 0.34; 4 handles 13.0 ms gives 0.39. Under churn 2.8 ms gives 0.08, but do not rely on it. These are on top of the write's own hold. The barrier's p99 alone is 12 to 18 ms in the busy cells, against a p99 hold line of 17 ms: under the lock the line cannot be met, and every other writer waits the 11 to 13 ms (a second writer arriving at the same time queues for the whole barrier). A barrier under the lock also puts a wait on fseventsd inside the lock; the stall seen above (up to 1.5 s) would block the lock for that long.
Before the lock: hold unchanged; the write call takes 11 to 13 ms longer (p99 12 to 18 ms), a latency not a utilisation cost.

Is off-lock placement exact? My argument, for the coordinator to rule on:
- Definition used: an outside edit completed before the write call started must be seen. The barrier starts after the call starts and finishes only after the stream has delivered every event up to the marker's event (streams are ordered per volume; the marker trials show 0 misses in 7 751). Such an edit is older than the marker, so its event is delivered before the barrier returns, and the drain taken after it sees it. This is exact in that sense, on the same terms as the trials (in-place rewrites; the known gap that FSEvents reports no unlink of a hard-linked name still holds).
- An edit made after the barrier's marker and before the lock is taken is concurrent with the call: the call had started, so no order is promised. It will be seen by the next write (and next read), as for any edit that lands while a write is running. In-lock placement does not remove the same race (an edit during the hold); it only shrinks the window to the hold's own length. So the guarantee is the same kind either way: "everything before the call".
- What could break it: (1) the write must drain the watcher after the barrier and use that drain, not a drain taken before the barrier; (2) the barrier must run on the same watcher the write uses (a different handle's stream does not order against this one); (3) if the barrier times out (10 s) or the watcher has a gap or overflow, the write must fall back to the full node check, as today; (4) the write must not derive the parent's children list from a view older than the barrier, i.e. it must take the view at the lock from the drained state, not from a cached copy made before the barrier; (5) other handles' writes in the window are ordered by the lock, and the writer's own `reported()` entries cover its own changes; (6) the marker's creation in the root is itself an event all other handles on that root see (small: one directory create and remove per barrier, 30/s).
- Cost of being wrong: an outside edit in that window to a sibling file of a parent being rewritten could be overwritten by the write's view of the siblings, if the write derives the parent from stale state. That is the same exposure the in-lock variant has for the hold's duration, only wider by the wait for the lock.

## Not measured, and why
- A child process as the outside writer (the writes were in-process std::fs calls; the kernel path is the same, but the OWN_EVENT flag is irrelevant because we do not set IgnoreSelf).
- The engine's own `Handle::await_delivery` end to end: I copied its logic (same notify Config, same marker, 2 ms poll) instead, to keep the probe independent of the other session's worktree and to compare variants on one stream set.
- The real achieved rate of the 4-handle load (designed at 30/s Poisson, not logged) and the hold time of the real write (so utilisation is the barrier's share only).
- Late fseventsd of the earlier 208 000-file working-copy case (not reproduced; see above).
- Three or four streams at once on one root add a little load to fseventsd; a single stream would likely read marginally faster.
- Three OS: macOS only, as asked.

## Coordinator ruling (2026-12-20)

**What this means for the next step.** The O(k) sibling reread goes, on every OS. A write checks its read set by draining its own watcher under the lock and rereads only the files the watcher names, so its cost is O(changes), whatever the width of the parent. On macOS the write first runs the marker barrier on that same watcher, **before** it takes the lock. This is `engine_write`'s round 4.

- **The rule, on all OSes.** Under the lock, the write drains the handle's watcher and rereads the files it names, beside the journal for writes through other handles (R01 §3.3). A gap (overflow, a record directory that came or went, a watcher error, a barrier timeout) sends the write to the catch-up that already runs off the lock (R2), and it then takes the lock again. Linux and Windows need nothing more: the kernel queues the event with the operation (`store.md` §Cache).
- **macOS: barrier off the lock.** The barrier starts after the call starts. FSEvents delivers one stream's events in order: 0 misses in 7 751 marker trials, while the no-barrier control missed all 2 596. So every outside edit completed before the call began is drained before the lock is taken. An edit made after the marker is concurrent with the call, and a linearizable history need not order it before the write. A barrier under the lock admits the same class of edit, during the hold, so it buys no stronger guarantee. The report's conditions become guards: the drain must come after the barrier, on the same watcher; the parent's view must be taken from that drain; and a timeout or gap must fall back to the catch-up.
- **The cost.** The write's latency grows by 11 to 13 ms at p50 and 12 to 18 ms at p99, and its hold grows by nothing. Today macOS pays an O(k) reread under the lock, and 146 ms at 16k for a write that presents `expected_tree_rev`. A stall of fseventsd (0.5 to 1.5 s, seen once) delays only the writer that waits for it. Other writers do not wait.
- **Wake by condition variable, not the 2 ms poll.** The stream's thread already takes `Shared`'s mutex. Pairing it with a `std::sync::Condvar` is the idiomatic wait, and it removes 1.4 to 1.7 ms at p50.
- **The marker.** It is an empty dot-directory in the campaign root that lives about 12 ms. Other handles ignore it, because `Reported::entry` raises a gap only for a record directory's name. Git does not track empty directories. The `delivery` feature becomes product code, and only what is test-only stays behind `test-support`.
- **Rejected:**
  - `FSEventStreamFlushSync`: it missed 5 169 of 5 169 trials, because it flushes the stream's own buffer, not the hop from the kernel to fseventsd.
  - The barrier under the lock: its p99 alone takes up the 17 ms hold line, at 0.34 to 0.39 utilisation at 30 writes/s.
  - kqueue `EVFILT_VNODE` on each file: it needs one descriptor per node (16 000 at 16k), and a directory watch reports only entry changes, not in-place edits.
  - Both sibling-reread variants of report 04: O(k).
- **Not measured, carried into round 4's guards:** an outside writer in a child process (the probe wrote in-process through the same kernel path), and the end-to-end hold and latency of a real write.
- **For Eliott.** His ruling E5 keeps the node check under the lock for a macOS write that presents `expected_tree_rev`. The barrier gives that write the same exactness for about 13 ms of latency off the lock, against 146 ms under it. E5 stays as ruled until he decides.

## Units: what each cost scales with (2026-12-21)

**What this means.** The barrier has no file dimension. It costs a fixed time per write, set by the OS rather than by the campaign. The costs it replaces are a time per file multiplied by a file count. A per-file unit therefore cannot express the barrier; the comparison that holds across runs is the exponent of each cost in n (the campaign's node count) and k (the parent's child count), together with its coefficient.

| Cost (Mac) | Form | Coefficient | Exponent in n, k | Resource |
|:--|:--|:--|:--|:--|
| Node check (E5, `expected_tree_rev`) | c·n | 146 ms ÷ 16 000 = 9.1 µs·file⁻¹ | 1 in n | lock hold |
| Sibling reread (report 04, A) | c·k | 15.2 µs·file⁻¹ | 1 in k | lock hold |
| Sibling stat (report 04, B) | c·k | 2.0 µs·file⁻¹ | 1 in k | lock hold |
| Marker barrier | τ | 11.2 ms·write⁻¹ (condition-variable wake, quiet cell, p50) | 0 in both | latency of the one write |

- **The exponent is measured.** Between 160 and 16 000 nodes, the barrier's p50 went from 11.19 to 11.14 ms (condition-variable wake), from 12.85 to 12.79 ms (poll) and from 11.27 to 11.11 ms (raw stream). The fitted exponents are −0.001, −0.001 and −0.003, which is 0 within noise.
- **τ is a time constant of fseventsd, not of the data.** Under churn, other events flush it sooner (2.7 ms p50), and a stall of fseventsd lengthens it (once, 0.5 to 1.5 s).
- **Break-even sizes:** τ ÷ c is about 740 siblings against the reread, about 5 600 against the stat, and about 1 230 nodes against the node check. These compare only latency. The O(k) and O(n) costs are paid under the lock, where every writer waits for them: utilisation ρ = λ·h, and the queueing delay grows like ρ ÷ (1 − ρ). The barrier is paid by its own writer, outside the lock. It is therefore the cheaper choice for throughput at every size, and for latency as well above the break-even size.

## Eliott's decision on E5 (2026-12-21)

On the comparison above (146 ms under the lock at 16k against about 13 ms before the lock, equally exact), Eliott: "Presented like this, I suppose your solution is much better indeed." E5 is amended: a macOS write that presents `expected_tree_rev` runs the barrier before the lock and drains its watcher under the lock, like every other write. The node check under the lock goes. `engine_write`'s round 4 implements this.
