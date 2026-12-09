# After A and B

## Context
Level 12: the shared snapshot over A and B, and the stage profile that decides D.

## Goal
E is built or blocked, and the profile after A and B names D or not

## Pre-conditions
- [ ] Level 11 is done or blocked

## Success Gates
- ⬜ Both leaves are done or blocked

## Status
```mermaid
graph TD
    store_e_snapshot[Snapshot reader]:::amendment
    p1_rerun_after_ab[Stage profile after A and B]:::amendment
    d[Option D]:::amendment
    classDef done       fill:#166534,color:#bbf7d0
    classDef inprogress fill:#854d0e,color:#fef08a
    classDef planned    fill:#374151,color:#e5e7eb
    classDef amendment  fill:#1e3a5f,color:#bfdbfe
    classDef blocked    fill:#7f1d1d,color:#fecaca
```

## Nodes
| Node | Type | Status |
|:-----|:-----|:-------|
| `store_e_snapshot.md` | 📄 Leaf Task | 🔵 Amendment |
| `p1_rerun_after_ab.md` | 📄 Leaf Task | 🔵 Amendment |
| `d/` | 📁 Directory | 🔵 Amendment |

## Amendment Log
| ID | Date | Source | Nodes Added | Rationale |
|:---|:-----|:-------|:------------|:----------|

## Progress
| Node | Branch | Commits | Notes |
|:-----|:-------|:--------|:------|
