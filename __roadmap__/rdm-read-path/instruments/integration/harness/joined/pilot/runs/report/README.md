# Report

## Context
Level 5 of the `rdm-read-path` campaign. The findings report is the first reading of the data against the study's lines: SQ1 to SQ3 with their intervals, and P1 to P7 labelled exploratory. It needs every run and G7 merged; its consumer is the architecture report, and it is rerun on the redesign as the closing evidence.

## Reference Documents
- [R01 Measurement plan](../../../../../../../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — Part 1 (hypotheses, pattern-of-outcomes table), Part 3 (`findings_report` row, verifier table)
- [R02 writing-reports skill](https://github.com/CrackingShells/Pinion) — the findings report type

## Goal
`06-findings_baseline_v0.md` states what the baseline shows, every number regenerable from the datasets with its dataset id.

## Pre-conditions
- [ ] `run_mac`, `run_dlb2`, `run_bicmsi`, `run_ci` and `analysis_truth` are merged
- [ ] G7 passed in CI at the pilot's spread

## Success Gates
- ✅ `uv run crates/rdm-bench/study/regenerate_findings.py --check` regenerates every number in the report from the datasets
- ✅ The report shows SQ1 to SQ3 against their lines with their intervals, an inconclusive cell shown as inconclusive, and P1 to P7 labelled exploratory
- ✅ A fresh verifier has attacked the report and its verdict is recorded

## Gotchas
- The report may not claim more than the data shows: SQ3 is read on its lower one-sided bound, SQ1 and SQ2 on the 90% interval, and a straddling interval is never a pass.
- **From level 2, `analysis_figures` (report `__reports__/rdm_read_path_efficiency/leaves/analysis_figures/01-report.md`), for `findings_report`:**
  - Real-data figures: `figures.render_all(<manifest>, "crates/rdm-bench/study/figures/real")`, as it is. `load_dataset` reads one manifest and real data is one manifest per host (`data/real/<host>/manifest.json`), so the report either merges the hosts into one dataset or renders once per host; the figures cover every host only in the first case.
  - "Today's cost" beside each P3 ceiling is `figures.TODAY` (at 16k, profile-on build, same history): the list, list+stat and no-revalidate ceilings against `warm_read_nochange`; the decode and digest ceilings against `cold_open`; the two `rev` ceilings against `tree_rev`. Accepted by the coordinator at the merge (a6546ad), to be rechecked against `bench_cells`' ceiling cells at `seams`. On the simulations the ceilings sit above today's paths because the simulator does not tie them; that is not a finding about rdm.
  - `run_battery` reports reads/s at T = 30 and P = 30 only; the throughput figure calls `battery.throughput_bound` per cell for the whole sweep.
  - The unattributed stage share is not clamped: a negative one makes a stack taller than 1, and the figure marks `!` where closure fails. On real data that mark is a closure finding, never a drawing bug.
- **From level 2, `seams`, for `findings_report`:** P1 shares and P3 ceilings are read on the profile-on build and carry the span cost: subtract hits × the host's measured open + close cost (about 37 ns per span on the M3, 2 spans per file on a warm read, +5.04% [4.37, 5.56] on `warm_read_nochange` at 500 aged) per path before reading a share against the 10% line or a ceiling against 2×. Report the whole-build negative control as measured, red where it is, beside the ruling (manifest evolution log, 2026-12-05).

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
