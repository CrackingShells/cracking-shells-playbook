# Gap analysis: rdm-read-path — the cost model misses two costs, and `--emit-grid` drops the CI rows (A3)

Approved by Eliott on 2026-12-08 ("Yes, both"): the pilot re-fits the cost table before its tag, and a small
leaf fixes `--emit-grid`.

## Problem statement

The cost model (`cost_model`, level 3, done) prices each matrix so that `--max-hours` and the wall-clock
budget per host hold. Checking `bench_sessions` showed two gaps that `cost_model` did not cover, and that a
leaf marked done cannot fix without an amendment:

1. **Two missing costs in `cost_table.csv`.** The table has no fixed cost per write run, and no cold open per
   session group. The first is where the first rehearsal missed: profile-on 160×10 projected at 5 s ran
   70.0 s (×13.4), all of it in the 12 write cells. After the `bench_sessions` verifier's fixes the Mac
   rehearsal at 1.6k projects within 2× (54 s against 78 s, ×1.45), but only on the Mac. A cold open is 6.0 s
   on the Mac, 3.1 s on dlb2 and 159 s on bic-msi at 16k × 10×, paid once per session group, and the table
   does not count it.
2. **`budget.py --emit-grid` writes the three lab hosts only.** Regenerating `cells_expected.csv` from it drops
   the ubuntu, macos and windows rows (role `ci`, runs 10: 560 of 896 rows). Today the file in the tree is
   right, and `matrix::tests::the_grid_has_its_cells_per_host_and_build` fails if a regeneration loses them.
   That test is the only thing that says so.

## Evidence

- `__reports__/rdm_read_path_efficiency/leaves/bench_sessions/01-report.md`: the projection tables (rehearsal
  ratios ×13.4, ×3.64, then ×1.45), "A fixed cost per write run is missing from the table", and "`budget.py
  --emit-grid` writes the three lab hosts only".
- `__reports__/rdm_read_path_efficiency/leaves/cost_model/01-report.md`: the hot loop at 16k × 10× (cold
  open 6.0 s, 3.1 s, 159 s) and how writes are modelled (the fixed part taken from the old pilot's 160 fresh
  write).
- `crates/rdm-bench/study/budget.py` (`emit_grid` iterates `HOSTS = ["mac", "dlb2", "bicmsi"]`) against
  `cells_expected.csv` (mac 126, dlb2 128, bicmsi 82, ubuntu 188, macos 186, windows 186 rows).

## Root cause

`cost_model` was fitted on the first pilot round's rows (old harness, cell-per-process). The sessions matrix
of amendment A2 changed where the fixed costs fall (one open per session group, the restore after each write
cell), after `cost_model` closed. `--emit-grid` was written before the CI rows were added to the grid by hand.

## Impact

- **Scope:** the projection and the grid only. No measured value depends on the cost table; it decides whether
  a matrix starts (`--max-hours`, the refusal above the budget) and the wall-clock budget per host.
- **Dependencies:** both must land before the pilot's tag. `cost_table.csv` and `cells_expected.csv` are built
  into the binary (`include_str!`), so a change after the tag starts a new run version. `run_ci` needs the CI
  rows.
- **Risk if not addressed:** a host's matrix refused or cut by a wrong projection, or a wall-clock budget that
  is wrong on bic-msi by the cold opens; a regenerated grid that silently loses the CI cells (caught only by
  one Rust test).

## Proposed solution

- **New leaf `grid_ci_rows`** (level 4, `harness/joined/`): `budget.py --emit-grid` writes the CI runners'
  rows as they are today (role `ci`, runs 10), so that regenerating `cells_expected.csv` reproduces the file
  byte for byte. Its guard lives in `test_budget.py`. It changes neither `cells_expected.csv` nor any `.rs`
  file.
- **Pilot, new Step 2b** (before Step 3): add the fixed cost per write run and the cold open per session
  group to the model in `budget.py`, re-fit `cost_table.csv` from the pilot's own rows on the three hosts,
  and check each pilot matrix's projection against its actual wall time. Its owned paths gain `budget.py`,
  `test_budget.py` and `cost_table.csv` (level 5; `cost_model` owned them at level 3).
- **Pilot, Step 3:** the tag is taken after Step 2b. The binaries are rebuilt from the tag on the three hosts.
  Between the harness the controls ran on (`d5ce18a8`) and the tag, nothing may differ in
  `crates/rdm-bench/src`, `crates/rdm-engine`, `crates/stichotrope-rs` or `Cargo.lock`, so the controls stand
  for the tagged binary.

## Recommendations

1. Merge `grid_ci_rows` before the pilot's Step 2b, which rebases onto it.
2. Judge the re-fit by measurement: projected against actual wall time for every pilot matrix on every host,
   within 1.5× either way, or a finding.
3. The message of `the_grid_has_its_cells_per_host_and_build` ("keep them by hand until budget.py writes
   them") goes stale but stays true as a count guard. `matrix.rs` is not touched, because a change there is a
   change to the binary.
