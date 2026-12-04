# Instruments

## Context
Level 1 of the `rdm-read-path` campaign. It builds every instrument the study needs, in seven leaves that touch disjoint files because `scaffold` froze the shared ones: the profiler crate and its engine spans, the bench generator and cells, the analysis battery and simulator, and the notification probe P6 (P5 waits for the generator, in `integration/`). Its output feeds `integration/` (seams, figures) and then the pilot and the runs; it needs only `scaffold` merged.

## Reference Documents
- [R01 Measurement plan](../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — Part 2 (instruments, guards G1 to G7), Part 3 (leaf conditions, file ownership, "Sane work", execution model)
- [R02 Scaffold](../scaffold.md) — the frozen file names and symbols every leaf here builds on

## Goal
The profiler, the engine spans, the bench harness and the analysis package each exist in their final form, with their guards seen red before green, so that `integration/` can join them and the pilot can measure.

## Pre-conditions
- [x] `scaffold` is merged into `feat/rdm-read-path` and its gates pass
- [x] `df -h /System/Volumes/Data` was checked (171 GiB free, 2026-12-04) before the sessions started, and at most four level-1 sessions build at once on the Mac, each in its own worktree

## Success Gates
- ✅ `uv run crates/rdm-bench/study/hygiene.py <leaf>` passes for each of the eight leaves, rerun by the coordinator at each merge
- ✅ `cargo test --workspace --locked`, `cargo test -p rdm-engine --features profile --locked` and `uv run crates/rdm-bench/study/check_default_build.py` pass on the merged level
- ✅ The leaf reports under `__reports__/rdm_read_path_efficiency/leaves/` hold a mutant table for each of G2, G3 (unit part), G4, G5 and G6, and the P6 answer
- ✅ The coordinator has checked the two seams after the merge: the profiler macro and snapshot between the engine and the harness, and the CSV contract between the harness and the analysis
- ✅ The four sessions' hand-offs exist under `__reports__/rdm_read_path_efficiency/sessions/`

## Gotchas
- The sessions are `rdm-profiler` (`profiler_crate`, `engine_spans`), `rdm-bench` (`bench_generator`, `bench_cells`), `rdm-analysis` (`analysis_battery`, `analysis_simulator`) and `rdm-probes` (P6 alone, supervised over ssh on the three hosts), each detached. Within a session each leaf runs its own implementer. `engine_spans` builds against the stub `stichotrope-rs` until `profiler_crate` merges; it must not depend on the real bodies.
- Ownership is disjoint by file and enforced by `owned_paths.toml`. A defect in a file a leaf does not own is a finding for its sub-coordinator, never an edit.

## Status
```mermaid
graph TD
    profiler_crate[Profiler crate (stichotrope-rs)]:::planned
    engine_spans[Engine spans]:::planned
    bench_generator[Bench generator]:::planned
    bench_cells[Bench cells]:::planned
    analysis_battery[Analysis battery]:::planned
    analysis_simulator[Analysis simulator]:::planned
    probe_notifications[Probe P6: change notifications]:::planned
    integration[Integration]:::planned
    classDef done       fill:#166534,color:#bbf7d0
    classDef inprogress fill:#854d0e,color:#fef08a
    classDef planned    fill:#374151,color:#e5e7eb
    classDef amendment  fill:#1e3a5f,color:#bfdbfe
    classDef blocked    fill:#7f1d1d,color:#fecaca
```

## Nodes
| Node | Type | Status |
|:-----|:-----|:-------|
| `profiler_crate.md` | 📄 Leaf Task | ⬜ Planned |
| `engine_spans.md` | 📄 Leaf Task | ⬜ Planned |
| `bench_generator.md` | 📄 Leaf Task | ⬜ Planned |
| `bench_cells.md` | 📄 Leaf Task | ⬜ Planned |
| `analysis_battery.md` | 📄 Leaf Task | ⬜ Planned |
| `analysis_simulator.md` | 📄 Leaf Task | ⬜ Planned |
| `probe_notifications.md` | 📄 Leaf Task | ⬜ Planned |
| `integration/` | 📁 Directory | ⬜ Planned |

## Amendment Log
| ID | Date | Source | Nodes Added | Rationale |
|:---|:-----|:-------|:------------|:----------|

## Progress
| Node | Branch | Commits | Notes |
|:-----|:-------|:--------|:------|
