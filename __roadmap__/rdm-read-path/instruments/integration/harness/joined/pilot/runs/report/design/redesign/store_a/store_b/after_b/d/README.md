# Option D

## Context
Level 13: option D, built only if the profile after A and B names decode at 10% or more of a path.

## Goal
D is built and kept, or blocked with its numbers

## Pre-conditions
- [ ] `p1_rerun_after_ab` is merged

## Success Gates
- ⬜ `store_d_typed_decode` is done or blocked

## Status
```mermaid
graph TD
    store_d_typed_decode[Typed decode]:::amendment
    rerun[Battery per mix]:::amendment
    classDef done       fill:#166534,color:#bbf7d0
    classDef inprogress fill:#854d0e,color:#fef08a
    classDef planned    fill:#374151,color:#e5e7eb
    classDef amendment  fill:#1e3a5f,color:#bfdbfe
    classDef blocked    fill:#7f1d1d,color:#fecaca
```

## Nodes
| Node | Type | Status |
|:-----|:-----|:-------|
| `store_d_typed_decode.md` | 📄 Leaf Task | 🔵 Amendment |
| `rerun/` | 📁 Directory | 🔵 Amendment |

## Amendment Log
| ID | Date | Source | Nodes Added | Rationale |
|:---|:-----|:-------|:------------|:----------|

## Progress
| Node | Branch | Commits | Notes |
|:-----|:-------|:--------|:------|
