# Engine write

## Context
Depth 5. `engine_write` wires phase A's structures into `Store::run`.

## Goal
A write costs O(t + k + d + r + c).

## Pre-conditions
- [ ] The depth-4 leaves are `done`

## Success Gates
- ⬜ `engine_write.md` is `done`
- ⬜ `views/` is `done`

## Status
```mermaid
graph TD
    engine_write[Engine write]:::inprogress
    views[Derived views]:::planned
    classDef done       fill:#166534,color:#bbf7d0
    classDef inprogress fill:#854d0e,color:#fef08a
    classDef planned    fill:#374151,color:#e5e7eb
    classDef amendment  fill:#1e3a5f,color:#bfdbfe
    classDef blocked    fill:#7f1d1d,color:#fecaca
```

## Nodes
| Node | Type | Status |
|:-----|:-----|:-------|
| `engine_write.md` | 📄 Leaf Task | 🔄 In Progress |
| `views/` | 📁 Directory | ⬜ Planned |

## Amendment Log
| ID | Date | Source | Nodes Added | Rationale |
|:---|:-----|:-------|:------------|:----------|

## Progress
| Node | Branch | Commits | Notes |
|:-----|:-------|:--------|:------|
