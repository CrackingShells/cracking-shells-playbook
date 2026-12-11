# Update the derived views after a change instead of rebuilding them — Notice (v0)

Date: 2026-12-11

---
type: notice
title: Update derived views after a change, not rebuild them
tag: improvement
effort: L
reversibility: moderate (a new update path beside today's rebuild)
evidence: verified
spotted-during: closing the read-path redesign (options A, B, D, E and amendment A7)
date: 2026-12-11
status: deferred
---

## TL;DR
- After a change, update the reverse index and other derived views for that node only.
- A read after a change still costs about 1 s; it is the largest read cost left.
- The views feed links and diagnostics; an update that drifts gives silently wrong answers.

## Context
Eliott deferred it on 2026-12-11, with the revision recompute (`09-notice_tree_rev_per_write_v0.md`): the
redesign met its lines, and this does not change what the MCP server will feel today. It is the remaining
"cost of what it touches" gap on the read side. Data accumulate below until a future campaign takes it.

## Evidence (16 000 nodes, 10x history)

| Measurement | Mac | dlb2 (Linux) | bic-msi (Windows) | Source |
|:--|--:|--:|--:|:--|
| Read after one change, whole (option B) | 1 104 ms | 1 413 ms | not run at 16 000 | `leaves/store_b_notifications/01-report.md` |
| Of which the derived-view rebuild (option A) | 767 of 980 ms | — | — | `leaves/store_a_check/01-report.md` |
| Reverse index share of a read after a change (P1 `entries.build.reverse`) | 34% | 38% | — | `leaves/ceilings_redesign/01-report.md` |
| Reverse index: rebuild against an update of one node | 0.5 to 3.9 s against 6 to 44 µs (87 000x to 91 000x, all three hosts) | | | same |
| A reader that detects an outside structural change: cold open under the lock (option E) | about 34 s | about 4 s | 200 to 440 s | `leaves/store_e_snapshot/01-report.md` |

Readers on the shared snapshot (E) do not rebuild views themselves; the cost is paid by the process that holds
a full store (the writer, and any handle on the `notify` or `check_nodes` settings) and by the cold open after
an outside structural change.

## Scope Delta
- `Entries` build of the reverse index (`reverse::reverse_index_equals_brute_force_scan` is its oracle): add an
  update for one node's links beside the full build.
- The other derived views built on a read after a change (names, order, diagnostics) — measure each stage first.
- The E writer's full publish and the outside-change cold open would shrink with the same updates.

## Accept / Decline

| | Accept | Decline |
|---|---|---|
| **Benefit** | A read after a change drops from about 1 s toward the cost of what changed; the outside-change cold open shrinks | One build path for every view, checked against a brute-force scan; no update logic to drift |
| **Cost** | An update path per view, each proven equal to the full build; a measured leaf per view | About 1 s per read after a change on Mac and Linux, and tens to hundreds of seconds for the rare outside structural change |

## If Accepted — Next Step
Rerun the P1 stage profile of a read after a change on the final design, then open one leaf per view, reverse
index first (the measured 87 000x).

## If Declined — Next Step
Revisit when agents report slow reads right after writes, or when outside structural changes become common.

## Observations log
Add dated lines here when a measurement or incident bears on this item.

- 2026-12-11: first recorded (table above).
