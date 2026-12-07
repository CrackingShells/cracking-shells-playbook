# Harness redesign

## Context
Level 3 of the `rdm-read-path` campaign, added by amendment A2 (2026-12-07). The pilot measured what the harness costs: one store call per generated record (about 12 h on dlb2 and 76 h on bic-msi for one 16k × 10× master), a copy of the whole master per run, and a load gate that spent about 2 h 10 of a 2 h 20 Mac matrix waiting. This level rebuilds the harness to a wall-clock budget per host before any baseline run, so that the pilot's tag freezes the redesigned harness. It needs the level-2 leaves; its consumer is `joined/`, then the pilot and the runs. The campaign's option C stays dropped (Eliott, 2026-12-07: git merges and append-only integrity get worse, and cheap stats through the other lanes should be enough); nothing here reopens it.

## Reference Documents
- [R01 Measurement plan](../../../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — Part 2 (guards, measurement fidelity), Part 3 (leaf conditions)
- [R02 Windows file cost findings](../../../../../__reports__/rdm_read_path_efficiency/02-findings_windows_file_cost_v0.md) — the probe, the CrowdStrike observation, and Eliott's decisions of 2026-12-07
- [R03 Harness budget design](../../../../../__reports__/rdm_read_path_efficiency/03-design_harness_budget_v0.md) — every number of this level; to be committed from the scratchpad note `budget/00-design.md` with its `summary.md`, `runtime_table.md` and `sweep.md`

## Goal
The generator, the cost model, the gate-free seams and analysis, and the wide P3 ceilings exist in their final form, each with its guard seen red before green, so that `joined/` can build the sessions matrix on them.

## Pre-conditions
- [x] [M] Every level-2 leaf is merged and the pilot's data exist (the model's measured rows)
- [ ] [M] `cargo test --workspace --locked` passes on the tip, and `df -h /System/Volumes/Data` was checked before the sessions started

## Success Gates
- ⬜ `uv run crates/rdm-bench/study/hygiene.py <leaf>` passes for each of the five leaves, rerun by the coordinator at each merge, and `hygiene.py --check-ownership` passes with the new entries
- ⬜ `cargo test --workspace --locked` and `cargo test -p rdm-engine --features profile --locked` pass on the merged level
- ⬜ `uv run --with pytest pytest crates/rdm-bench/study/test_budget.py` passes on the merged tree: it pins the design's totals (Mac 32m28, dlb2 28m00, bic-msi 7h16) on the 45 cell names of the design, and prices every `ceiling_` row of the live `cells_expected.csv`. With the six wide ceilings on every host the projection becomes Mac 33m27, dlb2 28m51, bic-msi 7h18 (cost_model report, finding 3; coordinator, 2026-12-07)
- ⬜ The leaf reports under `__reports__/rdm_read_path_efficiency/leaves/` hold the mutant tables of G5 (merged master), the wide ceilings and the load sensitivity

## Gotchas
- **Rulings (Eliott, 2026-12-07), not to be reopened by an implementer:** the load gate is removed everywhere; load (and CPU share on Windows) is a covariate recorded per run, the cell order is randomized, and only our own heavy jobs (builds, generations) are kept off a host during its matrix; a starved run is a sensitivity analysis, never a silent exclusion. No gain is dismissed as small: the P3 ceilings are measured on every OS. Role-based n: battery 10, probes 3. Masters are generated once and shipped; nothing is regenerated per host.
- **The wall-clock budget is part of the design.** Every leaf here states its hot loop at 16k × 10× (208 000 files). The budget is the runtime table in the campaign README; a leaf whose measured cost exceeds its row reports it, it does not argue it away.
- **Disjoint files.** The five leaves own disjoint files (`owned_paths.toml`). `cells_ceilings_wide` owns `cells/mod.rs`'s `PATHS` rows and `bench_sessions` (one level deeper) owns the rest of `cells/`, `matrix.rs`, `main.rs`, `csv.rs` and `check_coverage.py`, so `bench_sessions` starts from the merged rows.
- **Cargo.toml belongs to no leaf.** `cells_ceilings_wide` needs `mimalloc`, `io-uring` and `windows-sys` features added by the coordinator first.
- **The `session_pos` column** reaches `dictionary.json`, `csv.rs`, the sample and the simulated datasets, and is added once, by `bench_sessions`; `analysis_load_sensitivity` makes the loader and simulator ready for it. Until `bench_sessions` merges, the contract is unchanged.
- The old `bench_generator`, `bench_cells` and `seams` leaves are done and keep their text; where this level supersedes a line of theirs (the load gate, "no sharded campaigns"), the new leaf says so.

## Status
```mermaid
graph TD
    joined[Joined harness]:::amendment
    bench_generator_shards[Bench generator: sharded generation]:::inprogress
    cells_ceilings_wide[Cells: the wide P3 ceilings]:::inprogress
    analysis_load_sensitivity[Analysis: load as a covariate]:::inprogress
    seams_gate_free[Seams: no load gate]:::inprogress
    cost_model[Cost model: the per-cell cost table]:::done
    classDef done       fill:#166534,color:#bbf7d0
    classDef inprogress fill:#854d0e,color:#fef08a
    classDef planned    fill:#374151,color:#e5e7eb
    classDef amendment  fill:#1e3a5f,color:#bfdbfe
    classDef blocked    fill:#7f1d1d,color:#fecaca
```

## Nodes
| Node | Type | Status |
|:-----|:-----|:-------|
| `joined/` | 📁 Directory | 🔵 Amendment |
| `bench_generator_shards.md` | 📄 Leaf Task | 🔄 In Progress |
| `cells_ceilings_wide.md` | 📄 Leaf Task | 🔄 In Progress |
| `analysis_load_sensitivity.md` | 📄 Leaf Task | 🔄 In Progress |
| `seams_gate_free.md` | 📄 Leaf Task | 🔄 In Progress |
| `cost_model.md` | 📄 Leaf Task | ✅ Done |

## Amendment Log
| ID | Date | Source | Nodes Added | Rationale |
|:---|:-----|:-------|:------------|:----------|

## Progress
| Node | Branch | Commits | Notes |
|:-----|:-------|:--------|:------|
