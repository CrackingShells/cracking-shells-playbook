# Engine

## Context
Depth 2. Runs after M1's store. M2 adds everything that understands the tree: validation, order, the status machine and the operations that change it. Amendment A3 cut it into four slices run one after another, each planned, budgeted and closed by its own session; depth is their order, and M3 to M8 sit under the last of them, so no consumer starts before M2 is on `main`. This level holds M2a, the read side.

## Goal
`rdm-engine` can validate, order and restructure a campaign, with every edit recorded as an amendment.

## Pre-conditions
- [ ] `m1_core_foundation.md` is `done`

## Success Gates
- ⬜ `m2a_graph_read_side.md` is `done`

## Status
```mermaid
graph TD
    m2a_graph_read_side[M2a Graph read side]:::planned
    status_machine[Status machine]:::planned
    classDef done       fill:#166534,color:#bbf7d0
    classDef inprogress fill:#854d0e,color:#fef08a
    classDef planned    fill:#374151,color:#e5e7eb
    classDef amendment  fill:#1e3a5f,color:#bfdbfe
    classDef blocked    fill:#7f1d1d,color:#fecaca
```

## Nodes
| Node | Type | Status |
|:-----|:-----|:-------|
| `m2a_graph_read_side.md` | 📄 Leaf Task | ⬜ Planned |
| `status_machine/` | 📁 Directory | ⬜ Planned |

## Amendment Log
| ID | Date | Source | Nodes Added | Rationale |
|:---|:-----|:-------|:------------|:----------|

## Progress
| Node | Branch | Commits | Notes |
|:-----|:-------|:--------|:------|
