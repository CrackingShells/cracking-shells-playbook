# Option B in the store

## Context
Level 11: option B over A. It depends on A's verdict, B's ceiling and the Linux notification fix; it produces B's verdict.

## Goal
B is built over A and kept, or blocked with its numbers

## Pre-conditions
- [ ] Level 10 is done or blocked

## Success Gates
- ⬜ `store_b_notifications` is done or blocked

## Status
```mermaid
graph TD
    store_b_notifications[Option B over A]:::amendment
    after_b[After A and B]:::amendment
    classDef done       fill:#166534,color:#bbf7d0
    classDef inprogress fill:#854d0e,color:#fef08a
    classDef planned    fill:#374151,color:#e5e7eb
    classDef amendment  fill:#1e3a5f,color:#bfdbfe
    classDef blocked    fill:#7f1d1d,color:#fecaca
```

## Nodes
| Node | Type | Status |
|:-----|:-----|:-------|
| `store_b_notifications.md` | 📄 Leaf Task | 🔵 Amendment |
| `after_b/` | 📁 Directory | 🔵 Amendment |

## Amendment Log
| ID | Date | Source | Nodes Added | Rationale |
|:---|:-----|:-------|:------------|:----------|

## Progress
| Node | Branch | Commits | Notes |
|:-----|:-------|:--------|:------|
