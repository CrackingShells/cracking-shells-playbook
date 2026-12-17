# Engine

## Context
Depth 2. Runs after M1's store. M2 adds everything that understands the tree: validation, order, the status machine and the operations that change it. Amendment A3 cut it into four slices run one after another; amendment A4 (2026-12-17) puts two milestones ahead of them, so that M2 is built on a write path whose cost does not grow with the campaign and on a consumer handle that holds no store. Depth is their order: M1w, the incremental write path, runs at this level; M1h, the consumer handle, and every M2 slice sit under `handle/`, and M3 to M8 under the last slice, so no consumer starts before M2 is on `main`.

## Goal
`rdm-engine` can validate, order and restructure a campaign, with every edit recorded as an amendment, at a per-write cost independent of the campaign's size.

## Pre-conditions
- [ ] `m1_core_foundation.md` is `done`

## Success Gates
- ⬜ `m1w_incremental_write_path.md` is `done`
- ⬜ `handle/` is `done`

## Status
```mermaid
graph TD
    m1w_incremental_write_path[M1w Incremental write path]:::amendment
    handle[Consumer handle]:::amendment
    classDef done       fill:#166534,color:#bbf7d0
    classDef inprogress fill:#854d0e,color:#fef08a
    classDef planned    fill:#374151,color:#e5e7eb
    classDef amendment  fill:#1e3a5f,color:#bfdbfe
    classDef blocked    fill:#7f1d1d,color:#fecaca
```

## Nodes
| Node | Type | Status |
|:-----|:-----|:-------|
| `m1w_incremental_write_path.md` | 📄 Leaf Task | 🔵 Amendment |
| `handle/` | 📁 Directory | 🔵 Amendment |

## Amendment Log
| ID | Date | Source | Nodes Added | Rationale |
|:---|:-----|:-------|:------------|:----------|

## Progress
| Node | Branch | Commits | Notes |
|:-----|:-------|:--------|:------|
