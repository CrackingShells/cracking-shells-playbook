# Prune to the chosen mix

## Context
Level 17: only the chosen mix stays.

## Goal
The branch holds the chosen mix alone, with CI green on the three OS, ready for the one PR

## Pre-conditions
- [ ] Eliott approved v1

## Success Gates
- ⬜ `prune_to_chosen_mix` is done

## Status
```mermaid
graph TD
    prune_to_chosen_mix[Prune to the chosen mix]:::amendment
    classDef done       fill:#166534,color:#bbf7d0
    classDef inprogress fill:#854d0e,color:#fef08a
    classDef planned    fill:#374151,color:#e5e7eb
    classDef amendment  fill:#1e3a5f,color:#bfdbfe
    classDef blocked    fill:#7f1d1d,color:#fecaca
```

## Nodes
| Node | Type | Status |
|:-----|:-----|:-------|
| `prune_to_chosen_mix.md` | 📄 Leaf Task | 🔵 Amendment |

## Amendment Log
| ID | Date | Source | Nodes Added | Rationale |
|:---|:-----|:-------|:------------|:----------|

## Progress
| Node | Branch | Commits | Notes |
|:-----|:-------|:--------|:------|
