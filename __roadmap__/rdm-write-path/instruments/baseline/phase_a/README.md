# Phase A

## Context
Depth 3. The coordinator's baseline findings and the concurrency probe (amendment A1), then the phase A build under `build/`.

## Goal
Phase A starts from measured costs, an agreed n, and measured causes of today's multi-writer holds with the margins C10 and C12 can resolve.

## Pre-conditions
- [ ] The four baseline runs are `done`

## Success Gates
- ⬜ `findings_baseline.md` is `done`
- ⬜ `concurrency_probe.md` is `done`
- ⬜ `build/` is `done`

## Status
```mermaid
graph TD
    findings_baseline[Findings: baseline]:::planned
    build[Phase A build]:::planned
    concurrency_probe[Concurrency probe: lock hold, C9 to C12, probe P1]:::inprogress
    classDef done       fill:#166534,color:#bbf7d0
    classDef inprogress fill:#854d0e,color:#fef08a
    classDef planned    fill:#374151,color:#e5e7eb
    classDef amendment  fill:#1e3a5f,color:#bfdbfe
    classDef blocked    fill:#7f1d1d,color:#fecaca
```

## Nodes
| Node | Type | Status |
|:-----|:-----|:-------|
| `findings_baseline.md` | 📄 Leaf Task | ⬜ Planned |
| `build/` | 📁 Directory | ⬜ Planned |
| `concurrency_probe.md` | 📄 Leaf Task | 🔄 In Progress |

## Amendment Log
| ID | Date | Source | Nodes Added | Rationale |
|:---|:-----|:-------|:------------|:----------|
| A1 | 2026-12-20 | `__reports__/rdm_write_path/02-architecture_concurrency_model_v0.md` | ["concurrency_probe.md"] | The write path had no concurrency model: no instrument measured lock hold, wait or refusals, and P1 must answer before the journal level; Eliott adopted R1 to R5 and E1 to E5 |

## Progress
| Node | Branch | Commits | Notes |
|:-----|:-------|:--------|:------|
