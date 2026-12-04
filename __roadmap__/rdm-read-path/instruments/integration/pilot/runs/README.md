# Runs

## Context
Level 4 of the `rdm-read-path` campaign. The four run leaves collect the baseline on the Mac, dlb2, bic-msi and GitHub's runners; `analysis_truth` runs the known-truth run (G7) at the pilot's spread; `report/` turns the numbers into the findings and the architecture report. Everything here runs on the code the pilot tag froze.

## Reference Documents
- [R01 Measurement plan](../../../../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — Part 1 (protocol, cohort, load gate, Defender), Part 3 (run leaves, `analysis_truth`, execution model, shared resources)

## Goal
Every pre-specified cell of the matrix is measured on each host and CI OS at n = 10 or more, the analysis is shown to recover known truth, and nothing is yet read against the lines.

## Pre-conditions
- [ ] The pilot tag exists and `git diff --quiet <tag> HEAD -- crates/rdm-bench/src crates/rdm-engine crates/stichotrope-rs Cargo.lock` passes
- [ ] The pilot spread is recorded in `crates/rdm-bench/study/manifest.json`

## Success Gates
- ✅ `uv run crates/rdm-bench/study/check_coverage.py` finds every cell of `cells_expected.csv` for each of the Mac, dlb2, bic-msi and the three CI OS, each exclusion with its reason
- ✅ `uv run <designing-tests>/scripts/study_contract.py check crates/rdm-bench/study/data/real/<host>/manifest.json` prints `RESULT=OK` for each of mac, dlb2, bicmsi and ci
- ✅ G7 is green with its four mutants red, and the coverage of the 90% and 95% intervals is at least 93% with its Monte Carlo error
- ✅ No host build or simulation ran on a host mid-matrix

## Gotchas
- The Mac's load gate means no other session builds while `run_mac` runs; the coordinator schedules it when the machine is quiet. `rdm-run-dlb2` and `rdm-run-bicmsi` are detached sessions that supervise their host over ssh.
- G7 is never run on a host mid-matrix. It runs in CI through `run_ci`'s step, with a reduced simulation count locally for the mutants.

## Status
```mermaid
graph TD
    run_mac[Run: Mac]:::planned
    run_dlb2[Run: dlb2]:::planned
    run_bicmsi[Run: bic-msi]:::planned
    run_ci[Run: CI]:::planned
    analysis_truth[Analysis: known-truth run (G7)]:::planned
    report[Report]:::planned
    classDef done       fill:#166534,color:#bbf7d0
    classDef inprogress fill:#854d0e,color:#fef08a
    classDef planned    fill:#374151,color:#e5e7eb
    classDef amendment  fill:#1e3a5f,color:#bfdbfe
    classDef blocked    fill:#7f1d1d,color:#fecaca
```

## Nodes
| Node | Type | Status |
|:-----|:-----|:-------|
| `run_mac.md` | 📄 Leaf Task | ⬜ Planned |
| `run_dlb2.md` | 📄 Leaf Task | ⬜ Planned |
| `run_bicmsi.md` | 📄 Leaf Task | ⬜ Planned |
| `run_ci.md` | 📄 Leaf Task | ⬜ Planned |
| `analysis_truth.md` | 📄 Leaf Task | ⬜ Planned |
| `report/` | 📁 Directory | ⬜ Planned |

## Amendment Log
| ID | Date | Source | Nodes Added | Rationale |
|:---|:-----|:-------|:------------|:----------|

## Progress
| Node | Branch | Commits | Notes |
|:-----|:-------|:--------|:------|
