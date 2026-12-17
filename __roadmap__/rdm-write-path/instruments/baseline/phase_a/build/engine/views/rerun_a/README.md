# Rerun after A

## Context
Depth 7. The confirmatory battery for phase A on four hosts.

## Goal
The `write_path/after_a` dataset exists on four hosts.

## Pre-conditions
- [ ] `../derived_views.md` is `done`, and Eliott agreed n at `findings_baseline`

## Success Gates
- ⬜ The four `after_a_*` leaves are `done`
- ⬜ `close_a/` is `done`

## Status
```mermaid
graph TD
    after_a_mac[After A run: Mac]:::planned
    after_a_dlb2[After A run: dlb2]:::planned
    after_a_bicmsi[After A run: bic-msi]:::planned
    after_a_ci[After A run: CI]:::planned
    close_a[Close phase A]:::planned
    classDef done       fill:#166534,color:#bbf7d0
    classDef inprogress fill:#854d0e,color:#fef08a
    classDef planned    fill:#374151,color:#e5e7eb
    classDef amendment  fill:#1e3a5f,color:#bfdbfe
    classDef blocked    fill:#7f1d1d,color:#fecaca
```

## Nodes
| Node | Type | Status |
|:-----|:-----|:-------|
| `after_a_mac.md` | 📄 Leaf Task | ⬜ Planned |
| `after_a_dlb2.md` | 📄 Leaf Task | ⬜ Planned |
| `after_a_bicmsi.md` | 📄 Leaf Task | ⬜ Planned |
| `after_a_ci.md` | 📄 Leaf Task | ⬜ Planned |
| `close_a/` | 📁 Directory | ⬜ Planned |

## Amendment Log
| ID | Date | Source | Nodes Added | Rationale |
|:---|:-----|:-------|:------------|:----------|

## Progress
| Node | Branch | Commits | Notes |
|:-----|:-------|:--------|:------|
