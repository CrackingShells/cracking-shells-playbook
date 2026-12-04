# Integration

## Context
Level 2 of the `rdm-read-path` campaign. It joins what level 1 built: `seams` proves the profiler, the engine spans, the harness and the analysis agree at their joints, `analysis_figures` renders the planned figures from the simulated datasets, and `probe_amendment_rewrites` answers P5 on a campaign `rdm-bench generate` writes, which exists only from this level on. Its consumer is `pilot/`, which cannot start without a seam check that has been attacked by a verifier.

## Reference Documents
- [R01 Measurement plan](../../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — Part 2 (G3, the three controls, measurement fidelity), Part 3 (`seams.py` list, verifier table)

## Goal
The level-1 instruments are shown to work together on the Mac, and the figure code the findings report will reuse exists and has been rendered on simulations.

## Pre-conditions
- [ ] Every level-1 leaf is merged into `feat/rdm-read-path`
- [ ] `cargo test --workspace --locked` and `cargo test -p rdm-engine --features profile --locked` pass on the merged tip

## Success Gates
- ✅ `uv run crates/rdm-bench/study/seams.py` passes, run by the `seams` verifier on data it produced itself
- ✅ The three controls (planted `stat` delay, profiler off against on, closure) pass on the Mac
- ✅ The four planned figure files exist under `crates/rdm-bench/study/figures/`, rendered from the simulated datasets
- ✅ P5 is answered in `__reports__/rdm_read_path_efficiency/leaves/probe_amendment_rewrites/01-report.md`, attacked by its verifier, and its code is deleted
- ✅ `uv run crates/rdm-bench/study/hygiene.py <leaf>` passes for `seams`, `analysis_figures` and `probe_amendment_rewrites`

## Gotchas
- The coordinator keeps all three leaves: `seams` and `analysis_figures` are the seams, where judgement across leaves is needed, and P5 needs the merged generator.
- Nothing builds on the Mac while the controls time anything; the controls and the load gate need a quiet machine.

## Status
```mermaid
graph TD
    seams[Seams]:::planned
    analysis_figures[Analysis figures]:::planned
    pilot[Pilot]:::planned
    probe_amendment_rewrites[Probe P5: amendment rewrites]:::planned
    classDef done       fill:#166534,color:#bbf7d0
    classDef inprogress fill:#854d0e,color:#fef08a
    classDef planned    fill:#374151,color:#e5e7eb
    classDef amendment  fill:#1e3a5f,color:#bfdbfe
    classDef blocked    fill:#7f1d1d,color:#fecaca
```

## Nodes
| Node | Type | Status |
|:-----|:-----|:-------|
| `seams.md` | 📄 Leaf Task | ⬜ Planned |
| `analysis_figures.md` | 📄 Leaf Task | ⬜ Planned |
| `pilot/` | 📁 Directory | ⬜ Planned |
| `probe_amendment_rewrites.md` | 📄 Leaf Task | ⬜ Planned |

## Amendment Log
| ID | Date | Source | Nodes Added | Rationale |
|:---|:-----|:-------|:------------|:----------|

## Progress
| Node | Branch | Commits | Notes |
|:-----|:-------|:--------|:------|
