# Windows delivery probe: is a drain without waiting exact on bic-msi? (v0, 2026-12-21)

## Coordinator ruling (2026-12-21)

**What this means for the write path.** On Windows a write validates its read set by draining its watcher under
the lock, with no barrier. `Watch`'s barrier stays a no-op on Windows, as on Linux, and macOS keeps its marker
barrier before the lock (report 05). Nothing changes in the engine_write leaf.

- **Exactness holds by the same definition as on macOS.** Every edit completed before the call is seen at the
  first drain: 0 misses in 2 800 trials over five kinds of writer and two directory widths. An edit is completed
  when its writer flushed, closed its handle or exited.
- **The one miss is not a completed edit.** A writer that is still running, has not flushed and holds its handle
  (cell c2) produces no event, because NTFS reports size and last-write only at flush or close. No barrier or drain
  can see that edit, and a stat would not either, since the size and mtime are not yet updated. It is concurrent
  with the call, the same class as an edit landing after the macOS marker.
- **Linux was not probed and needs no probe.** inotify queues the event inside the system call that made the
  change, so a drain after the edit returned is exact by construction.
- **Open lead.** The engine tests' 500 ms quiet period on Windows (`settle`) may be covering the unflushed-handle
  case. It is not a defect of the write path. Whoever next touches `settle` checks this against cell c2.
- **Not covered:** memory-mapped writes, SMB shares, hosted windows-latest and `git checkout`; load not recorded;
  CrowdStrike runs on bic-msi. The raw data is in `data/windows_delivery/`.


## So what
- **Yes, in every case where the writer has closed its handle or the process has exited.** 0 misses in 2 800 trials for writers (a) to (e) and the in-process control, at 160 and at 4 000 entries. A single non-waiting drain right after the child exited always held the event. So Windows needs no barrier for the read-set validation; the ruling's assumption (kernel queues the event with the operation) holds here.
- **One case misses, and it is the case where the writer is not finished:** a process that wrote, did not flush and still holds the handle (cell c2). 400 of 400 trials had no event in 2 s of draining (one in 400 arrived at 1.4 s). NTFS reports size and last-write only at flush or close. With a flush (cell b2) the event is there at once, 400 of 400. A write by a process that is still running and has not flushed cannot be seen by any drain or barrier; it is outside what a barrier can fix.
- **Root and nodes/ keep their order:** 800 of 800 trials had the node event in hand by the time the root marker was reported, so a root marker would be a valid barrier if one were ever needed.
- **Barrier price, for the record (not needed):** a marker per watched directory costs, at p50 / p99 / max: root only 2.9 / 5.5 / 12.5 ms, nodes/ only 5.5 / 9.9 / 14.3 ms, all four directories 8.8 / 22.3 / 22.9 ms (160 entries); 3.0 / 5.1 / 20.7, 5.9 / 8.8 / 18.8 and 15.2 / 23.2 / 27.8 ms at 4 000. Delivery itself was never the cost: every marker was reported at the first drain (1 drain, 1 200 of 1 200), so the price is only creating the markers.

## Design (written before running)
Probe = scratch copy of `rdm-engine` (never committed) with one extra module `watch/probe.rs` as a child of `watch`, so it drives the engine's own `Watch` (`Watch::arm`, `poll`, `Backend::drain`, the `Reported` marker wait) and nothing else. Driver: example `winprobe` (same binary is the child writer). Source: `/private/tmp/claude-501/s/333355683001/scratchpad/winprobe/src`.
Trial: fresh settle (drain, 30 ms, drain) -> child edits a file in `nodes/` -> child exits -> parent records `t0` -> ONE drain with no waiting -> hit if `(Node, target)` is in the names, lost if a gap is raised, else miss and keep draining (spin) up to 2 s, recording arrival.
Cells: (a) open, write 64 bytes same size in place, close; (b) write + `FlushFileBuffers`, exit with handle open; (c) write, no flush, exit with handle open; (d) write `x.<seq>.tmp` then rename over the file; (e) create a new file. Extra cells: `a_inproc` (parent writes itself, a control), `b2` and `c2` (as b and c, but the child stays ALIVE holding the handle, parent drains when it reads "done", then kills it). Directory: 160 and 4 000 entries (a fresh root per cell). Ordering: write, then create a marker directory in the root, drain until the root reports it, check the node event was already reported (in-process writer and child (a) writer). Barrier: markers per directory (root dir; `zz_marker_*.json` in nodes/, `_comments`, `_amendments`), spin-draining until all are reported; time from first create to last report (removal not counted).

## Results (200 trials per cell, not 300; budget)
| cell (writer) | dir | hit | lost | miss | first-drain cost p50 |
|---|---|---|---|---|---|
| a open, same-size write, close | 160 / 4000 | 200 / 200 | 0 | 0 | 41 / 44 us |
| b write + flush, exit with handle open | 160 / 4000 | 200 / 200 | 0 | 0 | 62 / 65 us |
| c write, no flush, exit with handle open | 160 / 4000 | 200 / 200 | 0 | 0 | 38 / 37 us |
| d temp file + rename over | 160 / 4000 | 200 / 200 | 0 | 0 | 71 / 72 us |
| e create new file | 160 / 4000 | 200 / 200 | 0 | 0 | 64 / 65 us |
| a_inproc (control) | 160 / 4000 | 200 / 200 | 0 | 0 | 76 / 81 us |
| b2 flush, child alive | 160 / 4000 | 200 / 200 | 0 | 0 | 14 / 13 us |
| c2 no flush, child alive | 160 / 4000 | 0 / 0 | 0 | 200 / 200 | miss: 199 + 200 never in 2 s; 1 arrived at 1.44 s |

Cell c (same writer, exits) hits 400 of 400: process exit closes the handle before the parent's wait returns, and the close delivers the event. Arrival delay for hits: none (the event is in the first drain). No cell had a gap (lost = 0).

| ordering (root marker vs node event) | dir | node event present when root marker reported |
|---|---|---|
| in-process writer | 160 / 4000 | 200 / 200 |
| child (a) writer | 160 / 4000 | 200 / 200 |

| barrier variant | dir | p50 | p99 | max (ms) | drains to see all |
|---|---|---|---|---|---|
| root only | 160 | 2.9 | 5.5 | 12.5 | 1 |
| nodes/ only | 160 | 5.5 | 9.9 | 14.3 | 1 |
| root + nodes + _comments + _amendments | 160 | 8.8 | 22.3 | 22.9 | 1 |
| root only | 4000 | 3.0 | 5.1 | 20.7 | 1 |
| nodes/ only | 4000 | 5.9 | 8.8 | 18.8 | 1 |
| all four | 4000 | 15.2 | 23.2 | 27.8 | 1 |
(200 trials each; no timeouts.)

## Not measured / caveats
- 200 trials per cell, not 300: 20 minutes of budget were lost to launching detached jobs (no MSVC environment in a CIM-launched process; an `echo 0>file` exit marker that cmd treats as a handle redirect). Zero misses in 200 puts the true miss rate below about 1.5 % (95 %); pooled over a to e it is below about 0.3 %.
- The earlier verifier observation (500 ms of quiet needed in the engine_write tests) is not reproduced by any finished writer here. It fits cell c2: a writer still holding an unflushed handle (or a writer in another thread of the same test) is seen only at close or flush. I did not read those tests.
- Not tried: memory-mapped writes, writers over SMB, other Windows hosts (hosted windows-latest), `FILE_NOTIFY_CHANGE_ATTRIBUTES`-only changes, git checkout. CrowdStrike Falcon runs on bic-msi (as in the windows_profile report), its effect cannot be separated. The load was not recorded; cell order was fixed (not randomized).
- Barrier costs include creating the marker only; a marker needs removing afterwards too. The spin has no sleep, so the times are the lower bound; the engine's `await_delivery` sleeps 2 ms between drains, which with a 1-drain delivery would add up to 2 ms at most.
- Raw data: `trials.csv`, `barrier.csv`, `order.csv` beside this report.

## Cleanup
bic-msi: scratch `C:\Users\sshuser\scratch-winprobe-r1` deleted (verified absent); every process id I started (38420, 9912, 24692, 31576, 24040, 28600, 25320) is gone, no `winprobe` process remains; nothing else on the host was touched. Mac: only `.../scratchpad/winprobe/`; `src.tgz` and `src/target` removed; the engine worktree was not edited.
