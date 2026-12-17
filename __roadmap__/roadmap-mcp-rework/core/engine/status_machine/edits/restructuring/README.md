# Restructuring

## Context
Depth 5 of the M2 chain (amendment A3). Runs after M2c: every composite expands to the primitives, impact analysis and batch of M2c.

## Goal
`rdm-engine` applies every restructuring operation.

## Pre-conditions
- [ ] `m2c_graph_edits.md` is `done`

## Success Gates
- ⬜ `m2d_graph_restructuring.md` is `done`

## Status
```mermaid
graph TD
    m2d_graph_restructuring[M2d Graph restructuring]:::planned
    landing[Landing]:::planned
    classDef done       fill:#166534,color:#bbf7d0
    classDef inprogress fill:#854d0e,color:#fef08a
    classDef planned    fill:#374151,color:#e5e7eb
    classDef amendment  fill:#1e3a5f,color:#bfdbfe
    classDef blocked    fill:#7f1d1d,color:#fecaca
```

## Nodes
| Node | Type | Status |
|:-----|:-----|:-------|
| `m2d_graph_restructuring.md` | 📄 Leaf Task | ⬜ Planned |
| `landing/` | 📁 Directory | ⬜ Planned |

## Amendment Log
| ID | Date | Source | Nodes Added | Rationale |
|:---|:-----|:-------|:------------|:----------|

## Progress
| Node | Branch | Commits | Notes |
|:-----|:-------|:--------|:------|
