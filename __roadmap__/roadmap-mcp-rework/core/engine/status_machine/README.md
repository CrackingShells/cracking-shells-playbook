# Status machine

## Context
Depth 3 of the M2 chain (amendment A3). Runs after M2a: the status machine moves leaves whose readiness M2a computes.

## Goal
`rdm-engine` enforces the status machine.

## Pre-conditions
- [ ] `m2a_graph_read_side.md` is `done`

## Success Gates
- ⬜ `m2b_status_machine.md` is `done`

## Status
```mermaid
graph TD
    m2b_status_machine[M2b Status machine]:::planned
    edits[Edits]:::planned
    classDef done       fill:#166534,color:#bbf7d0
    classDef inprogress fill:#854d0e,color:#fef08a
    classDef planned    fill:#374151,color:#e5e7eb
    classDef amendment  fill:#1e3a5f,color:#bfdbfe
    classDef blocked    fill:#7f1d1d,color:#fecaca
```

## Nodes
| Node | Type | Status |
|:-----|:-----|:-------|
| `m2b_status_machine.md` | 📄 Leaf Task | ⬜ Planned |
| `edits/` | 📁 Directory | ⬜ Planned |

## Amendment Log
| ID | Date | Source | Nodes Added | Rationale |
|:---|:-----|:-------|:------------|:----------|

## Progress
| Node | Branch | Commits | Notes |
|:-----|:-------|:--------|:------|
