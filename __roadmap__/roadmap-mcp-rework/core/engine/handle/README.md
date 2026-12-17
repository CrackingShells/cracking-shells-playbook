# Consumer handle

## Context
Depth 3, added by amendment A4. Runs after `../m1w_incremental_write_path.md`. M1h gives every consumer process (MCP server, CLI, view) a handle that reads and writes through the snapshot with no in-memory store (H4, the snapshot-served handle). The M2 slices under `graph/` write their projections and rules against that handle's interface, `GraphView`.

## Goal
Consumers read and write a campaign through `GraphView` without opening a `Store`, and M2 is built on that interface.

## Pre-conditions
- [ ] `../m1w_incremental_write_path.md` is `done`

## Success Gates
- ⬜ `m1h_consumer_handle.md` is `done`
- ⬜ `graph/` is `done`

## Status
```mermaid
graph TD
    m1h_consumer_handle[M1h Consumer handle]:::amendment
    graph[Graph engine]:::amendment
    classDef done       fill:#166534,color:#bbf7d0
    classDef inprogress fill:#854d0e,color:#fef08a
    classDef planned    fill:#374151,color:#e5e7eb
    classDef amendment  fill:#1e3a5f,color:#bfdbfe
    classDef blocked    fill:#7f1d1d,color:#fecaca
```

## Nodes
| Node | Type | Status |
|:-----|:-----|:-------|
| `m1h_consumer_handle.md` | 📄 Leaf Task | 🔵 Amendment |
| `graph/` | 📁 Directory | 🔵 Amendment |

## Amendment Log
| ID | Date | Source | Nodes Added | Rationale |
|:---|:-----|:-------|:------------|:----------|

## Progress
| Node | Branch | Commits | Notes |
|:-----|:-------|:--------|:------|
