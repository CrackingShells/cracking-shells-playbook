# Option A in the store

## Context
Level 10 of the redesign: option A built behind the read setting, the bench and analysis made ready for the rerun, and B's real ceiling measured. It depends on `store_read_setting`; it produces A's verdict and B's gate.

## Goal
A is built and read against its gate, and the harness, the gain estimator and B's ceiling are ready

## Pre-conditions
- [ ] `store_read_setting` is merged

## Success Gates
- ⬜ Every leaf of this level is done or blocked against R08 section 3

## Status
```mermaid
graph TD
    store_a_check[Option A in the store]:::amendment
    harness_rerun_fixes[Harness fixes for the rerun]:::amendment
    analysis_gain_lens[Gain per OS estimator]:::amendment
    store_b[Option B in the store]:::amendment
    ceilings_redesign[Ceilings for B and the uncovered stages]:::amendment
    classDef done       fill:#166534,color:#bbf7d0
    classDef inprogress fill:#854d0e,color:#fef08a
    classDef planned    fill:#374151,color:#e5e7eb
    classDef amendment  fill:#1e3a5f,color:#bfdbfe
    classDef blocked    fill:#7f1d1d,color:#fecaca
```

## Nodes
| Node | Type | Status |
|:-----|:-----|:-------|
| `store_a_check.md` | 📄 Leaf Task | 🔵 Amendment |
| `harness_rerun_fixes.md` | 📄 Leaf Task | 🔵 Amendment |
| `analysis_gain_lens.md` | 📄 Leaf Task | 🔵 Amendment |
| `store_b/` | 📁 Directory | 🔵 Amendment |
| `ceilings_redesign.md` | 📄 Leaf Task | 🔵 Amendment |

## Amendment Log
| ID | Date | Source | Nodes Added | Rationale |
|:---|:-----|:-------|:------------|:----------|

## Progress
| Node | Branch | Commits | Notes |
|:-----|:-------|:--------|:------|
