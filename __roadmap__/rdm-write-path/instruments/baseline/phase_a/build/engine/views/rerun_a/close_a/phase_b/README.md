# Phase B

## Context
Depth 9. `GraphView` with its `Store` backing, snapshot LAYOUT 4 and the fair lock, on disjoint files.

## Goal
The interface, the format and the lock phase B needs exist.

## Pre-conditions
- [ ] `../findings_a.md` and `../review_a.md` are `done`, and Eliott has read them

## Success Gates
- ⬜ The three leaves are `done`
- ⬜ `backing/` is `done`

## Status
```mermaid
graph TD
    graph_view[GraphView and its Store backing]:::planned
    snapshot_layout4[Snapshot LAYOUT 4]:::planned
    fair_lock[Fair lock]:::planned
    backing[Snapshot backing]:::planned
    classDef done       fill:#166534,color:#bbf7d0
    classDef inprogress fill:#854d0e,color:#fef08a
    classDef planned    fill:#374151,color:#e5e7eb
    classDef amendment  fill:#1e3a5f,color:#bfdbfe
    classDef blocked    fill:#7f1d1d,color:#fecaca
```

## Nodes
| Node | Type | Status |
|:-----|:-----|:-------|
| `graph_view.md` | 📄 Leaf Task | ⬜ Planned |
| `snapshot_layout4.md` | 📄 Leaf Task | ⬜ Planned |
| `fair_lock.md` | 📄 Leaf Task | ⬜ Planned |
| `backing/` | 📁 Directory | ⬜ Planned |

## Amendment Log
| ID | Date | Source | Nodes Added | Rationale |
|:---|:-----|:-------|:------------|:----------|

## Progress
| Node | Branch | Commits | Notes |
|:-----|:-------|:--------|:------|
