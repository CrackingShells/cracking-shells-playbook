# Runs

## Context
Level 4 of the `rdm-read-path` campaign. The four run leaves collect the baseline on the Mac, dlb2, bic-msi and GitHub's runners; `analysis_truth` runs the known-truth run (G7) at the pilot's spread; `report/` turns the numbers into the findings and the architecture report. Everything here runs on the code the pilot tag froze.

## Reference Documents
- [R01 Measurement plan](../../../../../../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — Part 1 (protocol, cohort, Defender; its load gate is removed by amendment A2), Part 3 (run leaves, `analysis_truth`, execution model, shared resources)

## Goal
Every pre-specified cell of the matrix is measured on each host and CI OS at its role's n (battery 10, probes 3; CI by dispatch), the analysis is shown to recover known truth, and nothing is yet read against the lines.

## Pre-conditions
- [ ] The pilot tag exists and `git diff --quiet <tag> HEAD -- crates/rdm-bench/src crates/rdm-engine crates/stichotrope-rs Cargo.lock` passes
- [ ] The pilot spread is recorded in `crates/rdm-bench/study/manifest.json`

## Success Gates
- ✅ `uv run crates/rdm-bench/study/check_coverage.py` finds every cell of `cells_expected.csv` for each of the Mac, dlb2, bic-msi and the three CI OS, each exclusion with its reason
- ✅ `uv run <designing-tests>/scripts/study_contract.py check crates/rdm-bench/study/data/real/<host>/manifest.json` prints `RESULT=OK` for each of mac, dlb2, bicmsi and ci
- ✅ G7 is green with its four mutants red, and the coverage of the 90% and 95% intervals is at least 93% with its Monte Carlo error
- ✅ No host build or simulation ran on a host mid-matrix

## Gotchas
- **No load gate (Eliott, 2026-12-07).** Load is a covariate recorded on every run; the order is randomized; only our own heavy jobs are kept off a host during its matrix, so no session of ours builds or generates while `run_mac` runs. `rdm-run-dlb2` and `rdm-run-bicmsi` are detached sessions that supervise their host over ssh.
- G7 is never run on a host mid-matrix. It runs in CI through `run_ci`'s step, with a reduced simulation count locally for the mutants.
- **From level 1, `rdm-analysis` (hand-off `__reports__/rdm_read_path_efficiency/sessions/rdm-analysis.md`), for `analysis_truth`, `run_ci` and the reports:**
  - **G7's mutants.** With one run per dispatch, resampling runs and resampling clusters are the same operation, so the cluster-unit mutant changes nothing on the default 9 × 1 CI data. `analysis_truth` adds one 3 × 3 CI-shaped dataset (`--dispatches 3 --runs-per-dispatch 3`, in a directory of its own). "Excluded runs left in" shows as a raised error, not a shifted estimate, because excluded rows carry NA by contract. A flipped sign shows only on `sim_null`. The dropped-cell mutant needs G7's own cell list, independent of the battery's reading of `cells_expected.csv`.
  - **B and power (coordinator, 2026-12-04).** B = 2 000 for G7's 1 000 simulations and the mutants (about 8 min on one core; B = 10 000 would take 25 to 33 min); B = 10 000 for the real analysis. `power = 0.80` shapes only the reported minimum detectable slope and the sensitivity curve, because n comes from the half-width rule; Eliott agrees it together with the pilot's n.
  - **Coverage with few clusters** (the verifier's measurements, 90% nominal): host 10 × 1 0.924; CI 3 × 3 0.866; the median CI at K = 10 under t3 noise 0.929 ± 0.008, right at the 93% BCa trigger. G7's robustness case decides on BCa. The battery flags `low_k` below 5 clusters and never reads below 3; the planted Windows 16k × 10× partial exclusion leaves K = 8.
  - SQ3's coverage of the planted host factor was 21/24 (null) and 14/24 (effect) in one draw on 3 × 3 data, which `analysis_truth` measures properly. The simulator's invented spread (0.15, cluster sd 0.08, drift sd 0.15) is rerun at the pilot's spread through `spread=`.
  - **`run_ci`:** 9 dispatches × 1 run per OS (Eliott, 2026-12-04, in the evolution log) costs about three times the fixed job overhead and master generation of 3 × 3, which weighs on whether the 16k × 10× cell stays in CI.
  - SQ3's evidence-against reading uses the one-sided 95% upper bound; R01 names only the lower one.
  - R01's steady-state check on the per-second series is not built, for lack of an agreed threshold. `Dataset.series` carries the data; `findings_report` either agrees a threshold or shows the series.
- **From level 1, `rdm-bench` (hand-off `__reports__/rdm_read_path_efficiency/sessions/rdm-bench.md`), for the run leaves and `run_ci`:**
  - Every matrix call passes `--filesystem` and `--av-state` (`--run-location` on CI), because the defaults are `unknown` and `na`; real runs pass `--origin real` (the default is `pilot`) and set `RDM_BENCH_SHA`, `RDM_BENCH_RUSTC` (a real run refuses `unknown`) and `RDM_BENCH_HOME`.
  - `check_coverage.py --host windows` enforces the two Windows passes (`runner_temp`, `workspace`). The memory gate refuses a process count needing more than 70% of physical RAM (an excluded row `memory`: `p30` at 16k × 10× on the 36 GB Mac); Windows has no memory gate.
  - The wait for the matrix's own load to decay is gone with the gate. Attrition records `signature_mismatch` and `copy_dirty` only; a run starved by external load stays in the data and is read by the sensitivity analysis (`analysis_load_sensitivity`).
  - **Runtime table (A2):** matrix wall-clock per host from the campaign README: Mac about 32 min, dlb2 about 28 min, bic-msi about 7 h 16 (inherent: its per-stat cost is the defect under study). Each run prints its projected duration first and refuses above the host's budget, so a run that exceeds its row reports it. Masters are shipped, never regenerated on a host; the pilot's table rows are assumptions (89% A) until the first full run refits them.
  - CI cannot generate a 5k aged master or larger inside a job; the 16k × 10× cell is dropped from CI with an evolution-log entry, as R01 foresees.
- **From level 1, `rdm-bench`, for `analysis_truth` and the reports:**
  - A `conc_threads_*_w1` row is read with its `writes` and `writer_locks`: with one handle behind a plain `Mutex` the writer starved (0 writes in 6 to 8 s at 4 and 16 readers, 160 aged), so its `reads_per_s` can be a writer-less number. `check_coverage.py` warns on a `_w1` cell whose writer wrote nothing; the writer's wait is the `harness.writer_lock_wait` row.
  - Write cells measure a writer's steady state: later iterations re-read the files the previous 2 s wrote (racy publish), so reads per iteration exceed iteration 0's signature at small sizes (create 16 against 3 at 160 aged). The effect shrinks at 16k, where a write takes about 1 s.

## Status
```mermaid
graph TD
    run_mac[Run: Mac]:::inprogress
    run_dlb2[Run: dlb2]:::inprogress
    run_bicmsi[Run: bic-msi]:::inprogress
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
| `run_mac.md` | 📄 Leaf Task | 🔄 In Progress |
| `run_dlb2.md` | 📄 Leaf Task | 🔄 In Progress |
| `run_bicmsi.md` | 📄 Leaf Task | 🔄 In Progress |
| `run_ci.md` | 📄 Leaf Task | ⬜ Planned |
| `analysis_truth.md` | 📄 Leaf Task | ⬜ Planned |
| `report/` | 📁 Directory | ⬜ Planned |

## Amendment Log
| ID | Date | Source | Nodes Added | Rationale |
|:---|:-----|:-------|:------------|:----------|

## Progress
| Node | Branch | Commits | Notes |
|:-----|:-------|:--------|:------|
