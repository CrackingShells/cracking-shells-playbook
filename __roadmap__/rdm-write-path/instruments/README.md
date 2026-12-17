# Instruments

## Context
Depth 1. Runs after `scaffold.md`. Builds the bench cells, the oracles with the op-cost guard, and the battery's known truth; then the baseline runs and every later level sit under `baseline/`.

## Goal
The instruments measure what R01 says they measure, and are seen failing before they are trusted.

## Pre-conditions
- [ ] `../scaffold.md` is `done`

## Success Gates
- ⬜ `bench_cells.md`, `oracles.md` and `analysis_truth.md` are `done`
- ⬜ `baseline/` is `done`

## Status
```mermaid
graph TD
    bench_cells[Bench cells for the write path]:::planned
    oracles[Oracles and the op-cost guard]:::planned
    analysis_truth[Battery and known truth for C1, C2, C6]:::planned
    baseline[Baseline]:::planned
    watch_removals[Watcher sees every node removal]:::planned
    classDef done       fill:#166534,color:#bbf7d0
    classDef inprogress fill:#854d0e,color:#fef08a
    classDef planned    fill:#374151,color:#e5e7eb
    classDef amendment  fill:#1e3a5f,color:#bfdbfe
    classDef blocked    fill:#7f1d1d,color:#fecaca
```

## Nodes
| Node | Type | Status |
|:-----|:-----|:-------|
| `bench_cells.md` | 📄 Leaf Task | ⬜ Planned |
| `oracles.md` | 📄 Leaf Task | ⬜ Planned |
| `analysis_truth.md` | 📄 Leaf Task | ⬜ Planned |
| `baseline/` | 📁 Directory | ⬜ Planned |
| `watch_removals.md` | 📄 Leaf Task | ⬜ Planned |

## Amendment Log
| ID | Date | Source | Nodes Added | Rationale |
|:---|:-----|:-------|:------------|:----------|

## Progress
| Node | Branch | Commits | Notes |
|:-----|:-------|:--------|:------|
