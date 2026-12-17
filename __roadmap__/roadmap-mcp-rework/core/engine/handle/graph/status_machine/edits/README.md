# Edits

## Context
Depth 4 of the M2 chain (amendment A3). Runs after M2b: edits and batches build on the status rules that decide which edits are corrections.

## Goal
`rdm-engine` applies every create, read, update and delete operation, singly or as an atomic batch, with amendments recorded.

## Pre-conditions
- [ ] `m2b_status_machine.md` is `done`

## Success Gates
- ⬜ `m2c_graph_edits.md` is `done`

## Status
```mermaid
graph TD
    m2c_graph_edits[M2c Graph edits]:::planned
    restructuring[Restructuring]:::planned
    classDef done       fill:#166534,color:#bbf7d0
    classDef inprogress fill:#854d0e,color:#fef08a
    classDef planned    fill:#374151,color:#e5e7eb
    classDef amendment  fill:#1e3a5f,color:#bfdbfe
    classDef blocked    fill:#7f1d1d,color:#fecaca
```

## Nodes
| Node | Type | Status |
|:-----|:-----|:-------|
| `m2c_graph_edits.md` | 📄 Leaf Task | ⬜ Planned |
| `restructuring/` | 📁 Directory | ⬜ Planned |

## Amendment Log
| ID | Date | Source | Nodes Added | Rationale |
|:---|:-----|:-------|:------------|:----------|

## Progress
| Node | Branch | Commits | Notes |
|:-----|:-------|:--------|:------|
