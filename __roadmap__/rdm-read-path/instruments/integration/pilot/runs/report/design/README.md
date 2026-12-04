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
- **From P6 (`rdm-probes` hand-off, 2026-12-04), for option B:**
  - inotify loses files written into just-created directories, with no overflow flag, so on Linux option B needs a walk of every newly reported directory.
  - `notify` 8 (`notify-types` 2.3.1) needs rustc 1.91 or newer, against the 1.88 MSRV that `cargo +1.88 check` holds. Adopting it in the engine means raising the MSRV, an older `notify`, or another crate. Say which, and why.
  - Overflow on Windows is untested: `notify` 8.2.2 cannot report one, and `git checkout` was too slow to provoke one. If the report needs Windows decided, a small follow-up probe with a faster writer comes first.
  - The store stages a replace in `.rdm/tmp/`, not the target's directory; P6 ran both rename variants and labels them.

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
