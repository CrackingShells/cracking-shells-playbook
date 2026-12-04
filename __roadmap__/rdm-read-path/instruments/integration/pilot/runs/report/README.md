# Report

## Context
Level 5 of the `rdm-read-path` campaign. The findings report is the first reading of the data against the study's lines: SQ1 to SQ3 with their intervals, and P1 to P7 labelled exploratory. It needs every run and G7 merged; its consumer is the architecture report, and it is rerun on the redesign as the closing evidence.

## Reference Documents
- [R01 Measurement plan](../../../../../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — Part 1 (hypotheses, pattern-of-outcomes table), Part 3 (`findings_report` row, verifier table)
- [R02 writing-reports skill](https://github.com/CrackingShells/Pinion) — the findings report type

## Goal
`02-findings_baseline_v0.md` states what the baseline shows, every number regenerable from the datasets with its dataset id.

## Pre-conditions
- [ ] `run_mac`, `run_dlb2`, `run_bicmsi`, `run_ci` and `analysis_truth` are merged
- [ ] G7 passed in CI at the pilot's spread

## Success Gates
- ✅ `uv run crates/rdm-bench/study/regenerate_findings.py --check` regenerates every number in the report from the datasets
- ✅ The report shows SQ1 to SQ3 against their lines with their intervals, an inconclusive cell shown as inconclusive, and P1 to P7 labelled exploratory
- ✅ A fresh verifier has attacked the report and its verdict is recorded

## Gotchas
- The report may not claim more than the data shows: SQ3 is read on its lower one-sided bound, SQ1 and SQ2 on the 90% interval, and a straddling interval is never a pass.

## Status
```mermaid
graph TD
    findings_report[Findings report]:::planned
    design[Design]:::planned
    classDef done       fill:#166534,color:#bbf7d0
    classDef inprogress fill:#854d0e,color:#fef08a
    classDef planned    fill:#374151,color:#e5e7eb
    classDef amendment  fill:#1e3a5f,color:#bfdbfe
    classDef blocked    fill:#7f1d1d,color:#fecaca
```

## Nodes
| Node | Type | Status |
|:-----|:-----|:-------|
| `findings_report.md` | 📄 Leaf Task | ⬜ Planned |
| `design/` | 📁 Directory | ⬜ Planned |

## Amendment Log
| ID | Date | Source | Nodes Added | Rationale |
|:---|:-----|:-------|:------------|:----------|

## Progress
| Node | Branch | Commits | Notes |
|:-----|:-------|:--------|:------|
