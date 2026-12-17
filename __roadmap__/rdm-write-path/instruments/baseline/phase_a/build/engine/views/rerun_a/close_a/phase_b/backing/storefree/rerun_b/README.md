# Rerun after B

## Context
Depth 12. The confirmatory battery after phase B on four hosts.

## Goal
The `write_path/after_b` dataset exists on four hosts.

## Pre-conditions
- [ ] `../storefree_write.md` is `done`

## Success Gates
- ⬜ The four `after_b_*` leaves are `done`
- ⬜ `final/` is `done`

## Status
```mermaid
graph TD
    after_b_mac[After B run: Mac]:::planned
    after_b_dlb2[After B run: dlb2]:::planned
    after_b_bicmsi[After B run: bic-msi]:::planned
    after_b_ci[After B run: CI]:::planned
    final[Final]:::planned
    classDef done       fill:#166534,color:#bbf7d0
    classDef inprogress fill:#854d0e,color:#fef08a
    classDef planned    fill:#374151,color:#e5e7eb
    classDef amendment  fill:#1e3a5f,color:#bfdbfe
    classDef blocked    fill:#7f1d1d,color:#fecaca
```

## Nodes
| Node | Type | Status |
|:-----|:-----|:-------|
| `after_b_mac.md` | 📄 Leaf Task | ⬜ Planned |
| `after_b_dlb2.md` | 📄 Leaf Task | ⬜ Planned |
| `after_b_bicmsi.md` | 📄 Leaf Task | ⬜ Planned |
| `after_b_ci.md` | 📄 Leaf Task | ⬜ Planned |
| `final/` | 📁 Directory | ⬜ Planned |

## Amendment Log
| ID | Date | Source | Nodes Added | Rationale |
|:---|:-----|:-------|:------------|:----------|

## Progress
| Node | Branch | Commits | Notes |
|:-----|:-------|:--------|:------|
