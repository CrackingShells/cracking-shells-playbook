# Phase A

## Context
Depth 3. The coordinator's baseline findings, then the phase A build under `build/`.

## Goal
Phase A starts from measured costs and an agreed n.

## Pre-conditions
- [ ] The four baseline runs are `done`

## Success Gates
- ⬜ `findings_baseline.md` is `done`
- ⬜ `build/` is `done`

## Status
```mermaid
graph TD
    findings_baseline[Findings: baseline]:::planned
    build[Phase A build]:::planned
    classDef done       fill:#166534,color:#bbf7d0
    classDef inprogress fill:#854d0e,color:#fef08a
    classDef planned    fill:#374151,color:#e5e7eb
    classDef amendment  fill:#1e3a5f,color:#bfdbfe
    classDef blocked    fill:#7f1d1d,color:#fecaca
```

## Nodes
| Node | Type | Status |
|:-----|:-----|:-------|
| `findings_baseline.md` | 📄 Leaf Task | ⬜ Planned |
| `build/` | 📁 Directory | ⬜ Planned |

## Amendment Log
| ID | Date | Source | Nodes Added | Rationale |
|:---|:-----|:-------|:------------|:----------|

## Progress
| Node | Branch | Commits | Notes |
|:-----|:-------|:--------|:------|
