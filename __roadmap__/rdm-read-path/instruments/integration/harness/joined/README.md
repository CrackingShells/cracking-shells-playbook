# Joined harness

## Context
Level 4 of the `rdm-read-path` campaign, added by amendment A2. `bench_sessions` builds the sessions matrix on the generator, the cost table, the gate-free seams and analysis, and the wide ceilings that level 3 merged; the pilot (now below it) then measures the controls and freezes the redesigned harness under its tag. Its consumer is `pilot/` and through it every run.

## Reference Documents
- [R03 Harness budget design](../../../../../../__reports__/rdm_read_path_efficiency/03-design_harness_budget_v0.md) — the design this level implements

## Goal
The sessions matrix exists, passes its rehearsal on the Mac, and the pilot can freeze it.

## Pre-conditions
- [ ] [M] Every leaf of `harness/` is merged and `cargo test --workspace --locked` passes on the tip

## Success Gates
- ⬜ `uv run crates/rdm-bench/study/hygiene.py bench_sessions` passes, rerun by the coordinator at the merge
- ⬜ The rehearsal in `__reports__/rdm_read_path_efficiency/leaves/bench_sessions/01-report.md` ran on the Mac: generate a 1.6k aged master in shards, pack, unpack, run a small session matrix, contract and coverage checks green, projection within 2× of actual
- ⬜ A verifier has attacked `bench_sessions` and its verdict is in the leaf report

## Gotchas
- The coordinator keeps `bench_sessions` or detaches it as the session `rdm-bench-sessions`, on Sonnet, as for the level-1 sessions; the verifier is a fresh Sonnet.
- **Pilot status:** the pilot (`pilot/`) was in progress when this level was added. The pilot's data (spread, timers, generation time, the controls on the old harness) stay as the cost model's measured rows. Its controls, tag and run copies are redone on the redesigned harness, so nothing taken under the load gate is pooled with the baseline (a change versions runs: the pilot data keep their `harness_sha`).

## Status
```mermaid
graph TD
    pilot[Pilot]:::planned
    bench_sessions[Bench sessions: gate-free sessions matrix]:::done
    grid_ci_rows[Grid CI rows]:::amendment
    classDef done       fill:#166534,color:#bbf7d0
    classDef inprogress fill:#854d0e,color:#fef08a
    classDef planned    fill:#374151,color:#e5e7eb
    classDef amendment  fill:#1e3a5f,color:#bfdbfe
    classDef blocked    fill:#7f1d1d,color:#fecaca
```

## Nodes
| Node | Type | Status |
|:-----|:-----|:-------|
| `pilot/` | 📁 Directory | ⬜ Planned |
| `bench_sessions.md` | 📄 Leaf Task | ✅ Done |
| `grid_ci_rows.md` | 📄 Leaf Task | 🔵 Amendment |

## Amendment Log
| ID | Date | Source | Nodes Added | Rationale |
|:---|:-----|:-------|:------------|:----------|

## Progress
| Node | Branch | Commits | Notes |
|:-----|:-------|:--------|:------|
