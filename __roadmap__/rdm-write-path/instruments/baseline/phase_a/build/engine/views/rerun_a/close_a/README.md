# Close phase A

## Context
Depth 8. The phase A verdict and its consolidation review. Phase B sits one level below, so it starts only after both, and after Eliott has read them.

## Goal
Phase A is judged and reviewed as one change.

## Pre-conditions
- [ ] The four after-A runs are `done`

## Success Gates
- ⬜ `findings_a.md` and `review_a.md` are `done`
- ⬜ `phase_b/` is `done`

## Status
```mermaid
graph TD
    findings_a[Findings: after A]:::planned
    review_a[Review: phase A consolidation]:::planned
    phase_b[Phase B]:::planned
    classDef done       fill:#166534,color:#bbf7d0
    classDef inprogress fill:#854d0e,color:#fef08a
    classDef planned    fill:#374151,color:#e5e7eb
    classDef amendment  fill:#1e3a5f,color:#bfdbfe
    classDef blocked    fill:#7f1d1d,color:#fecaca
```

## Nodes
| Node | Type | Status |
|:-----|:-----|:-------|
| `findings_a.md` | 📄 Leaf Task | ⬜ Planned |
| `review_a.md` | 📄 Leaf Task | ⬜ Planned |
| `phase_b/` | 📁 Directory | ⬜ Planned |

## Amendment Log
| ID | Date | Source | Nodes Added | Rationale |
|:---|:-----|:-------|:------------|:----------|

## Progress
| Node | Branch | Commits | Notes |
|:-----|:-------|:--------|:------|
