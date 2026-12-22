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
    after_a_mac[After A run: Mac]:::done
    after_a_dlb2[After A run: dlb2]:::done
    after_a_bicmsi[After A run: bic-msi]:::done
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
| `after_a_mac.md` | 📄 Leaf Task | ✅ Done |
| `after_a_dlb2.md` | 📄 Leaf Task | ✅ Done |
| `after_a_bicmsi.md` | 📄 Leaf Task | ✅ Done |
| `after_a_ci.md` | 📄 Leaf Task | ⬜ Planned |
| `close_a/` | 📁 Directory | ⬜ Planned |

## Amendment Log
| ID | Date | Source | Nodes Added | Rationale |
|:---|:-----|:-------|:------------|:----------|

## Progress
| Node | Branch | Commits | Notes |
|:-----|:-------|:--------|:------|
| `after_a_mac.md` | `task/rdm-write-path-after_a_mac` | merge 340cfa4c | n = 13, 2 h 04 under a 2 h 30 cap |
| `after_a_dlb2.md` | `task/rdm-write-path-after_a_dlb2` | merge cc7e5127 | n = 9, 58 min |
| `after_a_bicmsi.md` | `task/rdm-write-path-after_a_bicmsi` | merge f699638b | n = 4, 6 h 30; one C11 run lost a writer (report 13) |
