# Baseline

## Context
Depth 2. The baseline dataset on four hosts, a probe: exploratory pilot that sizes n and checks R01's leaf order against measured costs.

## Goal
The `write_path/baseline` dataset exists on the Mac, dlb2, bic-msi and CI.

## Pre-conditions
- [ ] The three instrument leaves are `done`

## Success Gates
- ⬜ The four `run_*` leaves are `done`
- ⬜ `phase_a/` is `done`

## Status
```mermaid
graph TD
    run_mac[Baseline run: Mac]:::planned
    run_dlb2[Baseline run: dlb2]:::planned
    run_bicmsi[Baseline run: bic-msi]:::planned
    run_ci[Baseline run: CI]:::planned
    phase_a[Phase A]:::planned
    classDef done       fill:#166534,color:#bbf7d0
    classDef inprogress fill:#854d0e,color:#fef08a
    classDef planned    fill:#374151,color:#e5e7eb
    classDef amendment  fill:#1e3a5f,color:#bfdbfe
    classDef blocked    fill:#7f1d1d,color:#fecaca
```

## Nodes
| Node | Type | Status |
|:-----|:-----|:-------|
| `run_mac.md` | 📄 Leaf Task | ⬜ Planned |
| `run_dlb2.md` | 📄 Leaf Task | ⬜ Planned |
| `run_bicmsi.md` | 📄 Leaf Task | ⬜ Planned |
| `run_ci.md` | 📄 Leaf Task | ⬜ Planned |
| `phase_a/` | 📁 Directory | ⬜ Planned |

## Amendment Log
| ID | Date | Source | Nodes Added | Rationale |
|:---|:-----|:-------|:------------|:----------|

## Progress
| Node | Branch | Commits | Notes |
|:-----|:-------|:--------|:------|
