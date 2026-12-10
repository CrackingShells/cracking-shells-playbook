# Option D

## Context
Level 13: option D, built only if the profile after A and B names decode at 10% or more of a path; and, by amendment A7, the in-place snapshot publish that follows option E.

## Goal
D is built and kept, or blocked with its numbers; a structural write under E patches the snapshot in place

## Pre-conditions
- [ ] `p1_rerun_after_ab` is merged
- [ ] `store_e_snapshot` is merged (for `store_e_incremental_publish`)

## Success Gates
- ⬜ `store_d_typed_decode` is done or blocked
- ⬜ `store_e_incremental_publish` is done or blocked

## Status
```mermaid
graph TD
    store_d_typed_decode[Typed decode]:::done
    rerun[Battery per mix]:::amendment
    store_e_incremental_publish[In-place snapshot publish]:::amendment
    classDef done       fill:#166534,color:#bbf7d0
    classDef inprogress fill:#854d0e,color:#fef08a
    classDef planned    fill:#374151,color:#e5e7eb
    classDef amendment  fill:#1e3a5f,color:#bfdbfe
    classDef blocked    fill:#7f1d1d,color:#fecaca
```

## Nodes
| Node | Type | Status |
|:-----|:-----|:-------|
| `store_d_typed_decode.md` | 📄 Leaf Task | ✅ Done |
| `rerun/` | 📁 Directory | 🔵 Amendment |
| `store_e_incremental_publish.md` | 📄 Leaf Task | 🔵 Amendment |

## Amendment Log
| ID | Date | Source | Nodes Added | Rationale |
|:---|:-----|:-------|:------------|:----------|
| A7 | 2026-12-11 | leaves/store_e_snapshot/02-incremental_publish_estimate.md | ["store_e_incremental_publish.md"] | Eliott approved 2026-12-11: a create or delete under E rebuilds the snapshot, +3.2 s per write on Windows, too expensive; patch it in place |

## Progress
| Node | Branch | Commits | Notes |
|:-----|:-------|:--------|:------|
