# Store-free write

## Context
Depth 11. Writes through the snapshot plus an overlay.

## Goal
A consumer writes with no `Store`.

## Pre-conditions
- [ ] `../snapshot_backing.md` is `done`

## Success Gates
- ⬜ `storefree_write.md` is `done`
- ⬜ `rerun_b/` is `done`

## Status
```mermaid
graph TD
    storefree_write[Store-free write]:::planned
    rerun_b[Rerun after B]:::planned
    classDef done       fill:#166534,color:#bbf7d0
    classDef inprogress fill:#854d0e,color:#fef08a
    classDef planned    fill:#374151,color:#e5e7eb
    classDef amendment  fill:#1e3a5f,color:#bfdbfe
    classDef blocked    fill:#7f1d1d,color:#fecaca
```

## Nodes
| Node | Type | Status |
|:-----|:-----|:-------|
| `storefree_write.md` | 📄 Leaf Task | ⬜ Planned |
| `rerun_b/` | 📁 Directory | ⬜ Planned |

## Amendment Log
| ID | Date | Source | Nodes Added | Rationale |
|:---|:-----|:-------|:------------|:----------|

## Progress
| Node | Branch | Commits | Notes |
|:-----|:-------|:--------|:------|
