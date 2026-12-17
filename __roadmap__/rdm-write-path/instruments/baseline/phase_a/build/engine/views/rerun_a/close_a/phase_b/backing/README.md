# Snapshot backing

## Context
Depth 10. `GraphView` over the snapshot.

## Goal
A consumer reads with no `Store`.

## Pre-conditions
- [ ] The depth-9 leaves are `done`

## Success Gates
- ⬜ `snapshot_backing.md` is `done`
- ⬜ `storefree/` is `done`

## Status
```mermaid
graph TD
    snapshot_backing[GraphView over the snapshot]:::planned
    storefree[Store-free write]:::planned
    classDef done       fill:#166534,color:#bbf7d0
    classDef inprogress fill:#854d0e,color:#fef08a
    classDef planned    fill:#374151,color:#e5e7eb
    classDef amendment  fill:#1e3a5f,color:#bfdbfe
    classDef blocked    fill:#7f1d1d,color:#fecaca
```

## Nodes
| Node | Type | Status |
|:-----|:-----|:-------|
| `snapshot_backing.md` | 📄 Leaf Task | ⬜ Planned |
| `storefree/` | 📁 Directory | ⬜ Planned |

## Amendment Log
| ID | Date | Source | Nodes Added | Rationale |
|:---|:-----|:-------|:------------|:----------|

## Progress
| Node | Branch | Commits | Notes |
|:-----|:-------|:--------|:------|
