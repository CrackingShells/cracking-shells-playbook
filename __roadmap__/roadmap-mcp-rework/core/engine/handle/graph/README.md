# Graph engine

## Context
Depth 4. Holds the four M2 slices of amendment A3, moved here by amendment A4 so that they start after the write path (M1w) and the consumer handle (M1h). This level holds M2a, the read side; the later slices and M3 to M8 sit under `status_machine/`.

## Goal
`rdm-engine` validates, orders and projects a campaign over `GraphView`, and the later slices change it through the undo-logged write path.

## Pre-conditions
- [ ] `../m1h_consumer_handle.md` is `done`

## Success Gates
- ⬜ `m2a_graph_read_side.md` is `done`
- ⬜ `status_machine/` is `done`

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
