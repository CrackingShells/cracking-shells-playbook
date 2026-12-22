# Phase A engine: what a write costs now — Findings (v0)

Date: 2026-12-22

---
type: findings
topic: rdm_write_path
date: 2026-12-22
version: v0
prior-version: 03-findings_baseline_v1.md
key-metric: hold after another writer's write, Mac p50: 17 ms (prior: 351 ms, delta: −334 ms)
decision-required: confirm
---

**So what.** Phase A's engine work is merged (`engine_write` a63de027, `derived_views` 1261f580; local tag
`rdm-write-path-after-a`). A write now does only O(touched) work while it holds the lock. The costs that grew
with campaign size are 3 to 700 times smaller, and writers are no longer refused under load. Two defects on the
**reader** side remain, and both are routed to phase B: each reader that rebuilds keeps an 856 MB store until it
exits (report 09), and a rebuild after a change of shape takes 37 to 277 s (reports 10 and 11). Nothing runs this
code before the roadmap ends, and the one PR to main lands after phase B. So the decision is only to confirm that
the after-A battery measures phase A as merged, with its scope kept lean.

## Headline Result

metric: lock hold of a write that follows another writer's write (Mac, 4 writers, under load)
value: p50 17, p99 112
unit: ms
prior: 351 ms (one full rebuild under the lock)
direction: down

## Results Tables

### Write costs, before against after phase A

| Cost | Host | Before | After | Source |
|:--|:--|--:|--:|:--|
| `run.apply` at 16k | Mac | 178 ms | 0.25 ms | engine_write report |
| `run.commit`, replace, at 1.6k / 16k | Mac | 0.13 / 1.32 ms | 41 / 44 µs | derived_views report §2.6, report 06 |
| catching an outside edit on macOS | Mac | ≈146 ms node check, lock held | ≈11 ms marker barrier, before the lock | report 05 |
| lock hold after another writer's write, p50 | Mac | 351 ms | 17 ms (p99 112 ms under load) | engine_write report |
| refused writes, 4 writers under load | Mac | ≈1.6 per writer (round 6) | 0 of 247 | engine_write report, rounds 7 to 8 |
| full builds while the writer lock is held | 3 hosts | every stale retake | 0 in every 4-writer run | derived_views §2.3, `Event::LockedBuild` |
| Windows delivery barrier | bic-msi | assumed needed | not needed: 0 misses in 2,800 trials | report 07 |

### Reader and memory costs that remain

| Cost | Host | Value | Where it goes |
|:--|:--|--:|:--|
| one store at 16k, history 10 | Mac | 856 MB live, 8.12 M allocations (≈53 KB per node) | `storefree_write`, `snapshot_backing` |
| store a rebuilding reader keeps | all | 856 MB per reader, kept until it exits | `snapshot_backing` Step 1b (report 09) |
| reader rebuild after a change of shape, 16k | Mac / dlb2 / bic-msi | 37–46 s / 11.5–13.2 s / 256–287 s | `snapshot_backing` Step 1b (report 11) |
| a reader's first open, 16k, 4 writers | bic-msi | 276.9 s | `snapshot_backing` |

### Checks that did not move

| Choice | Measured | Decision |
|:--|:--|:--|
| cache table as a B-tree, not a sorted `Vec` | cold open at 16k: 6.611 against 6.618 s; reads within noise | B-tree adopted |
| `validate_reads` with a stat instead of a reread | saves at most 1.0 % of a write on the Mac, 1.1–1.4 % on dlb2 | reread kept: a stat misses a same-size edit within a timestamp tick |

## Observations

| Signal | Baseline / Expected | Observed [source] | Interpretation |
|:--|:--|:--|:--|
| work under the lock vs campaign size | O(n): apply, clone, rebuild (report 03) | every R1 op-cost row Green [engine_write op-cost table] | R1 holds: the hold costs what the write touches |
| refusals under load | R2 meant to remove them | 0 of 247 after `MAX_CATCH_UPS = 2` with a locked fallback [engine_write round 8] | the refusals were catch-ups racing other writers, not lock waits |
| builds under the lock | R01 gate: none for a known change set | 0 in every 4-writer run on 3 hosts [lock-trace] | the one fallback (`settle_views_locked`) is counted and stays idle |
| reader memory across the fleet | R10 §5: readers hold no store | up to ≈25.7 GB over 30 agents [derived_views §2.7 and 9] | a regression; report 09 |
| first write of a handle | same as later writes | 232–253 ms under load, 7–15× later writes on the Mac [R01 log, row 6] | open item, compared in `after_a_mac` |

## Charts & Visualizations

![Phase A before and after, log scale](data/phase_a/gains.png)

Each bar is a single run's figure or a median, and its source is in [data/phase_a/gains.csv](data/phase_a/gains.csv).
The two blue bars are phase B's target, not a measurement. Spreads and n per cell come from the after-A battery.
The x labels show the ratio, not an effect size with an interval.

## Contradictions & Surprises

- A reader's first open on bic-msi did not change (276.9 s), even though every write cost dropped. It is a full
  open of 16k files, which phase A never touched.
- The kept store looked like "the same peak" from one process, but at fleet scale it is a leak (report 09).
- A pre-existing bug surfaced: a node and an amendment in one plan each added the node's marks, which doubled
  them in the writer's snapshot patch. It is fixed in derived_views.

## Steering Questions

- [now] Confirm that the after-A battery measures phase A as merged, kept store included, with a lean scope:
  phase A before/after plus phase B's baseline.
- [now] If the pilot shows reader rebuilds dominate `conc_procs_p30_w4` at 16k on bic-msi, fix the rebuild race
  (report 10) before the battery. Otherwise leave it to phase B.
- [next run] Settle runs per cell from the pilots' margins (C10, C12) at n = 8, 12 and 16, priced per host.
- [later] Phase B's gates on fleet memory and patch cost are measured against this report's numbers.

## Pointers

- [leaves/engine_write/report.md](leaves/engine_write/report.md)
- [leaves/derived_views/report.md](leaves/derived_views/report.md)
- [01-design_write_path_v0.md](01-design_write_path_v0.md), deviation log, rows dated 2026-12-22
- [03-findings_baseline_v1.md](03-findings_baseline_v1.md)
- [05-findings_macos_delivery_barrier_v0.md](05-findings_macos_delivery_barrier_v0.md), [06-findings_commit_step_shift_v0.md](06-findings_commit_step_shift_v0.md), [07-findings_windows_delivery_v0.md](07-findings_windows_delivery_v0.md)
- [data/phase_a/gains.csv](data/phase_a/gains.csv)
- Reports 09 to 12 of this folder
