# Battery per mix

## Context
Level 14: the battery reruns on every kept mix on the three hosts and CI, the redesign's closing evidence.

## Goal
Every kept mix is measured on every platform with the drift-control set

## Pre-conditions
- [ ] Every store leaf is done or blocked

## Success Gates
- ⬜ Every rerun's datasets pass `check` and `check_coverage.py`

## Status
```mermaid
graph TD
    rerun_mac[Battery per mix on mac]:::inprogress
    rerun_dlb2[Battery per mix on dlb2]:::inprogress
    rerun_bicmsi[Battery per mix on bicmsi]:::inprogress
    rerun_ci[Battery per mix on ci]:::amendment
    report[Redesign findings]:::amendment
    classDef done       fill:#166534,color:#bbf7d0
    classDef inprogress fill:#854d0e,color:#fef08a
    classDef planned    fill:#374151,color:#e5e7eb
    classDef amendment  fill:#1e3a5f,color:#bfdbfe
    classDef blocked    fill:#7f1d1d,color:#fecaca
```

## Nodes
| Node | Type | Status |
|:-----|:-----|:-------|
| `rerun_mac.md` | 📄 Leaf Task | 🔄 In Progress |
| `rerun_dlb2.md` | 📄 Leaf Task | 🔄 In Progress |
| `rerun_bicmsi.md` | 📄 Leaf Task | 🔄 In Progress |
| `rerun_ci.md` | 📄 Leaf Task | 🔵 Amendment |
| `report/` | 📁 Directory | 🔵 Amendment |

## Amendment Log
| ID | Date | Source | Nodes Added | Rationale |
|:---|:-----|:-------|:------------|:----------|

## Progress
| Node | Branch | Commits | Notes |
|:-----|:-------|:--------|:------|
