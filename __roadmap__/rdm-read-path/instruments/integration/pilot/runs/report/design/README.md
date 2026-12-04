# Design

## Context
Level 6, the last planned level of the `rdm-read-path` campaign. The architecture report chooses among options A, B and D, alone or combined, from the findings' numbers. Eliott's approval is the gate that opens the redesign leaves, which are added by amendment.

## Reference Documents
- [R01 Measurement plan](../../../../../../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — Part 1 (RQ, P1 and P3 definitions), Part 3 (`architecture_report` row)
- [R02 Read-path findings and open question](../../../../../../../../__reports__/rdm_read_path_efficiency/) — options A, B and D as first framed

## Goal
`03-architecture_read_path_v0.md` recommends a design in which each recommendation cites a P1 or P3 row of the findings report, and Eliott has approved it.

## Pre-conditions
- [ ] `findings_report` is merged with its verifier's verdict

## Success Gates
- ✅ Every recommendation in the report cites a P1 or P3 row id of `02-findings_baseline_v0.md`
- ✅ Eliott has approved the report, recorded in its header
- ✅ The redesign leaves and the rerun of the battery as closing evidence are listed for the amendment that follows

## Gotchas
- The redesign itself is not planned here. A rejected report goes back to its author, not to an amendment.

## Status
```mermaid
graph TD
    architecture_report[Architecture report]:::planned
    classDef done       fill:#166534,color:#bbf7d0
    classDef inprogress fill:#854d0e,color:#fef08a
    classDef planned    fill:#374151,color:#e5e7eb
    classDef amendment  fill:#1e3a5f,color:#bfdbfe
    classDef blocked    fill:#7f1d1d,color:#fecaca
```

## Nodes
| Node | Type | Status |
|:-----|:-----|:-------|
| `architecture_report.md` | 📄 Leaf Task | ⬜ Planned |

## Amendment Log
| ID | Date | Source | Nodes Added | Rationale |
|:---|:-----|:-------|:------------|:----------|

## Progress
| Node | Branch | Commits | Notes |
|:-----|:-------|:--------|:------|
