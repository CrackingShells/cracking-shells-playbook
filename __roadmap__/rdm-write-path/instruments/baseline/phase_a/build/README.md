# Phase A build

## Context
Depth 4. The three phase A leaves that touch disjoint files thanks to the scaffold's frozen interfaces: `campaign_index` (rdm-schema), `revisions` (`rev.rs`, the publish's writer source) and `change_journal` (`journal.rs`).

## Goal
The campaign, its revisions and the journal are maintained per change.

## Pre-conditions
- [ ] `findings_baseline.md` and `concurrency_probe.md` are `done`

## Success Gates
- ⬜ The three leaves are `done`
- ⬜ `engine/` is `done`

## Status
```mermaid
graph TD
    campaign_index[Campaign index]:::inprogress
    revisions[Revisions]:::inprogress
    change_journal[Change journal]:::inprogress
    engine[Engine write]:::planned
    classDef done       fill:#166534,color:#bbf7d0
    classDef inprogress fill:#854d0e,color:#fef08a
    classDef planned    fill:#374151,color:#e5e7eb
    classDef amendment  fill:#1e3a5f,color:#bfdbfe
    classDef blocked    fill:#7f1d1d,color:#fecaca
```

## Nodes
| Node | Type | Status |
|:-----|:-----|:-------|
| `campaign_index.md` | 📄 Leaf Task | 🔄 In Progress |
| `revisions.md` | 📄 Leaf Task | 🔄 In Progress |
| `change_journal.md` | 📄 Leaf Task | 🔄 In Progress |
| `engine/` | 📁 Directory | ⬜ Planned |

## Amendment Log
| ID | Date | Source | Nodes Added | Rationale |
|:---|:-----|:-------|:------------|:----------|

## Progress
| Node | Branch | Commits | Notes |
|:-----|:-------|:--------|:------|
