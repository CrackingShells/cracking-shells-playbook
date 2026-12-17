# Derived views

## Context
Depth 6. `derived_views` extracts `State::apply` from `engine_write`'s `Store::commit` and uses it on the read path; it is one level below `engine_write` because it refactors that function (deviation log, 2026-12-17).

## Goal
A read after an outside change costs the changes.

## Pre-conditions
- [ ] `../engine_write.md` is `done`

## Success Gates
- ⬜ `derived_views.md` is `done`
- ⬜ `rerun_a/` is `done`

## Status
```mermaid
graph TD
    derived_views[Derived views]:::planned
    rerun_a[Rerun after A]:::planned
    classDef done       fill:#166534,color:#bbf7d0
    classDef inprogress fill:#854d0e,color:#fef08a
    classDef planned    fill:#374151,color:#e5e7eb
    classDef amendment  fill:#1e3a5f,color:#bfdbfe
    classDef blocked    fill:#7f1d1d,color:#fecaca
```

## Nodes
| Node | Type | Status |
|:-----|:-----|:-------|
| `derived_views.md` | 📄 Leaf Task | ⬜ Planned |
| `rerun_a/` | 📁 Directory | ⬜ Planned |

## Amendment Log
| ID | Date | Source | Nodes Added | Rationale |
|:---|:-----|:-------|:------------|:----------|

## Progress
| Node | Branch | Commits | Notes |
|:-----|:-------|:--------|:------|
