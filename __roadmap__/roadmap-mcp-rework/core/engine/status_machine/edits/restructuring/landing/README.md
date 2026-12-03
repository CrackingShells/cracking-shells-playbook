# Landing

## Context
Depth 6, the end of the M2 chain (amendment A3). Runs after M2d. `m2_graph_engine.md` checks the six M2 gates together and lands M2 on `main` once; `interchange/` (M3 to M8) sits beside it, so every consumer waits for that landing.

## Goal
The graph engine is on `main`, and the milestones that consume it can start.

## Pre-conditions
- [ ] `m2d_graph_restructuring.md` is `done`

## Success Gates
- ⬜ `m2_graph_engine.md` is `done`

## Status
```mermaid
graph TD
    m2_graph_engine[M2 Graph engine]:::planned
    interchange[Interchange]:::planned
    classDef done       fill:#166534,color:#bbf7d0
    classDef inprogress fill:#854d0e,color:#fef08a
    classDef planned    fill:#374151,color:#e5e7eb
    classDef amendment  fill:#1e3a5f,color:#bfdbfe
    classDef blocked    fill:#7f1d1d,color:#fecaca
```

## Nodes
| Node | Type | Status |
|:-----|:-----|:-------|
| `m2_graph_engine.md` | 📄 Leaf Task | ⬜ Planned |
| `interchange/` | 📁 Directory | ⬜ Planned |

## Amendment Log
| ID | Date | Source | Nodes Added | Rationale |
|:---|:-----|:-------|:------------|:----------|

## Progress
| Node | Branch | Commits | Notes |
|:-----|:-------|:--------|:------|
