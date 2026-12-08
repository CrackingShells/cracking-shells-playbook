# Integration

## Context
Level 2 of the `rdm-read-path` campaign. It joins what level 1 built: `seams` proves the profiler, the engine spans, the harness and the analysis agree at their joints, `analysis_figures` renders the planned figures from the simulated datasets, and `probe_amendment_rewrites` answers P5 on a campaign `rdm-bench generate` writes, which exists only from this level on. Its consumer is `pilot/`, which cannot start without a seam check that has been attacked by a verifier.

## Reference Documents
- [R01 Measurement plan](../../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — Part 2 (G3, the three controls, measurement fidelity), Part 3 (`seams.py` list, verifier table)

## Goal
The level-1 instruments are shown to work together on the Mac, and the figure code the findings report will reuse exists and has been rendered on simulations.

## Pre-conditions
- [x] Every level-1 leaf is merged into `feat/rdm-read-path`
- [x] `cargo test --workspace --locked` and `cargo test -p rdm-engine --features profile --locked` pass on the merged tip (1114416, 2026-12-04)

## Success Gates
- ✅ `uv run crates/rdm-bench/study/seams.py` passes, run by the `seams` verifier on data it produced itself
- ✅ The three controls (planted `stat` delay, profiler off against on, closure) pass on the Mac — the off-against-on control is met as split by the ruling at 9e1c0b6 (build overhead ≤ 3%, span overhead corrected per path); the whole-build comparison stays reported red
- ✅ The four planned figure files exist under `crates/rdm-bench/study/figures/`, rendered from the simulated datasets
- ✅ P5 is answered in `__reports__/rdm_read_path_efficiency/leaves/probe_amendment_rewrites/01-report.md`, attacked by its verifier, and its code is deleted
- ✅ `uv run crates/rdm-bench/study/hygiene.py <leaf>` passes for `seams`, `analysis_figures` and `probe_amendment_rewrites`

## Gotchas
- The coordinator keeps all three leaves: `seams` and `analysis_figures` are the seams, where judgement across leaves is needed, and P5 needs the merged generator.
- Nothing of ours builds on the Mac while the controls time anything. **Superseded by amendment A2 (2026-12-07):** the load gate is removed (load is recorded, order randomized); `seams_gate_free` removes the quiet wait from `seams`, and the pilot now sits under `harness/joined/`, after the redesigned harness.
- **From level 1, `rdm-profiler` (hand-off `__reports__/rdm_read_path_efficiency/sessions/rdm-profiler.md`), for `seams` and `pilot`:**
  - `seams.py` sums by (stage, track): `apply_plan.intent` has two span sites and `run.tree_rev` three. List, fsync and dir sync have no span; they sit in the exclusive time of `sync_kind`, `apply_plan.intent` and `apply_plan.publish`, and `CountingFs` times them at the `Fs` boundary.
  - `take()` is called only after the threads join (a live `take()` over-counts, measured +6.7%), and between waves of threads. It restarts the wall clock, so successive takes are windows. Rows come in registration order; sort them before a diff.
  - Open + close costs about 44 ns on the M3 Pro (clock tick 41.7 ns), so no block should time under about 1 µs: `seams` checks `load_file.rev`, which the spec mandates and which is probably under it. A warm read opens 2 spans per file (about 1.6% at 16k × 10×), a cold read 6; the 3% budget runs out near 650k spans per measured call.
  - The overflow block is one `<overflow>` row per track, with file `""` and line 0, which `bench_cells` maps to `NA`.
  - A `bytes = expr` argument and an `add_bytes(expr)` argument must be pure; `span.rs` does not say so yet.
- **From level 1, `rdm-analysis` (hand-off `__reports__/rdm_read_path_efficiency/sessions/rdm-analysis.md`), for `seams` and `analysis_figures`:**
  - The simulated stage names, files and lines are placeholders, so `seams.py`'s "every stage in `stages.csv` has an engine site" runs on real data only (the small Mac matrix, then the pilot).
  - The simulator writes stage rows for profile-on runs only. Whether profile-off runs carry system-call rows in `stages.csv` is `bench_cells`' answer; `seams` checks that the two agree.
  - `analysis_figures` reads through the one loader (`load.load_dataset`, `load.from_columns`) and draws from `battery.run_battery`'s `BatteryResult` (`rows`, `shares`, `pattern`). The simulated datasets regenerate with the `analysis_simulator` gate's command (about 10.4k runs per scenario); the battery reads one scenario in under 1 s at B = 2 000 on the M3.
- **From level 2, `analysis_figures`, for `seams`:** check `figures.TODAY` (which path is "today's cost" beside each P3 ceiling) against the ceiling cells `bench_cells` defines, and correct it through the coordinator if a ceiling targets another path.
- **From level 1, `rdm-bench` (hand-off `__reports__/rdm_read_path_efficiency/sessions/rdm-bench.md`), for `seams`:**
  - Profile-off runs DO write `kind=syscall` rows (one per `Fs` method, `CountingFs` is armed in both builds); span rows exist on profile-on runs only; `unattributed` is written in both, clamped at 0, with a `harness.over_coverage` span row carrying the clamped amount (the dictionary says so since the merge). `seams.py` checks that the simulator's stage rows and these agree.
  - Signatures: a warm read makes 3 lists (one per record directory) and a cold open 4, not the "1 list" of R01 and the leaf (spec defect S1). `seams.py` checks against the asserted signatures, not R01's text.
  - **Carried from `bench_cells`' cell-coverage gate, decided by the coordinator at the merge (amendment A1):** the racy warm-read cell is ruled out (`warm_read_after_change` and the write cells measure the racy state; manifest evolution log), and the two D ceilings are built by `cells_ceilings`. It merged at 6206ea8: `check_coverage.py` passes without `--allow-unsupported`, and `seams` drops that flag. `ceiling_digest` is measured in profile builds only (every ceiling cell is a `build_profile = on` row).
  - `ceiling_read_no_revalidate` is a quotient loop with 1 ns resolution (about 10% of a 10 ns lookup), because `CachedCampaign` has no public accessor that skips revalidation.
  - The negative control measured +5.4% (3.9 to 6.7% per pair, wall +3.3%) on `warm_read_nochange` at 500 aged, against the 3% line: expect it red on the Mac. It is a finding for the profiler and the spans, not a bench bug; `seams` measures it properly and says which spans cost it.
  - `figures.TODAY` is checked against the ceiling cells now in `crates/rdm-bench/src/cells/`.

## Status
```mermaid
graph TD
    seams[Seams]:::done
    analysis_figures[Analysis figures]:::done
    probe_amendment_rewrites[Probe P5: amendment rewrites]:::done
    cells_ceilings[Cells: the two D ceilings]:::done
    harness[Harness redesign]:::amendment
    classDef done       fill:#166534,color:#bbf7d0
    classDef inprogress fill:#854d0e,color:#fef08a
    classDef planned    fill:#374151,color:#e5e7eb
    classDef amendment  fill:#1e3a5f,color:#bfdbfe
    classDef blocked    fill:#7f1d1d,color:#fecaca
```

## Nodes
| Node | Type | Status |
|:-----|:-----|:-------|
| `seams.md` | 📄 Leaf Task | ✅ Done |
| `analysis_figures.md` | 📄 Leaf Task | ✅ Done |
| `probe_amendment_rewrites.md` | 📄 Leaf Task | ✅ Done |
| `cells_ceilings.md` | 📄 Leaf Task | ✅ Done |
| `harness/` | 📁 Directory | 🔵 Amendment |

## Amendment Log
| ID | Date | Source | Nodes Added | Rationale |
|:---|:-----|:-------|:------------|:----------|
| A1 | 2026-12-04 | `rdm-bench` hand-off, findings 1 and 5 (C2) | `cells_ceilings.md` | The two D ceilings were `Unsupported` inside the frozen files; the coordinator moved `serde_json` to a normal dependency and exposed the cache digest in profile builds, and this leaf builds the cells. The racy warm-read cell is ruled out instead (manifest evolution log) |
| A2 | 2026-12-07 | `__reports__/rdm_read_path_efficiency/03-design_harness_budget_v0.md`; Eliott's rulings of 2026-12-07 (no idle gate, wall-clock budget, no small gains, option C stays dropped) | `harness/`, `harness/joined/`, `bench_generator_shards.md`, `cells_ceilings_wide.md`, `analysis_load_sensitivity.md`, `seams_gate_free.md`, `cost_model.md`, `bench_sessions.md` | The harness is rebuilt to a wall-clock budget per host (Mac 32m28, dlb2 28m00, bic-msi 7h16); the pilot and everything below it move under `harness/joined/`, unchanged in name and status |
| A3 | 2026-12-08 | `__reports__/rdm_read_path_efficiency/04-gap_cost_table_grid_v0.md`; Eliott's ruling of 2026-12-08 ("Yes, both") | `harness/joined/grid_ci_rows.md`; `harness/joined/pilot/pilot.md` Step 2b | The cost table lacks a fixed cost per write run and a cold open per session group, and `--emit-grid` drops the 560 CI rows; both files are built into the binary, so the grid is fixed and the table re-fitted from the pilot's rows before the tag, and the tag's binaries are rebuilt from it |
| A4 | 2026-12-08 | `__reports__/rdm_read_path_efficiency/05-gap_pilot_harness_defects_v0.md`; Eliott's ruling of 2026-12-08 ("Proceed", with no growth of the test catalog) | `harness/joined/pilot/harness_pilot_fixes.md`; `harness/joined/pilot/pilot.md` (precondition of Step 3) | The pilot found that a matrix session never plants the stat delay (so `control_planted_stat` is no control) and that `unpack` fails on Linux on a Mac-made archive; both are in the binary, so they are fixed before the tag, each by strengthening the guard that missed it, and the controls re-run on the tagged binary |
| A5 | 2026-12-08 | Eliott's rulings of 2026-12-08 ("16 runs per cell is okay"; error bars on each data point and the fitted curve) | `harness/joined/pilot/pilot.md` Step 2b; `harness/joined/pilot/runs/report/findings_report.md` | n = 16 is written into the grid before the tag (the grid is built into the binary), and the log-log figure draws the battery's own fitted line through points that each carry their bootstrap interval |

## Progress
| Node | Branch | Commits | Notes |
|:-----|:-------|:--------|:------|
