# grid_ci_rows: report

`budget.py --emit-grid` now writes the CI runners' rows (ubuntu 188, macos 186, windows 186; role `ci`, runs from `--ci-runs`, default 10) after the three lab hosts. `uv run crates/rdm-bench/study/budget.py --emit-grid "$OUT" && cmp "$OUT" crates/rdm-bench/study/cells_expected.csv` passes (896 rows). `cells_expected.csv` and every `.rs` file are untouched.

## What it does

- `CI_HOSTS` is separate from `HOSTS`, so no cost sum, sweep or cost table sees a CI runner.
- `ci_cells(rows)` reads each runner's cell names from the cells file (the same rows `read_cells` returns).
- `ci_grid(host, names, runs)` gives each name its sizes, histories and builds by family (reads, the battery write, the other writes, `conc_*`, the core and wide ceilings, the controls). A name no family places raises, so a new cell cannot be dropped silently.

## Reused

`read_cells` rows (`args.expected`), `PROBE_READ`, `BATTERY`, `SIZES`, `GRID_COLUMNS`, the existing `--emit-grid` writer and `parse_args`. New: only the family shapes, which the file kept only as rows.

## Mutants of `test_emit_grid_reproduces_cells_expected`

| mutant | diff | failing output (pytest) |
|:--|:--|:--|
| no CI rows (today's `emit_grid`) | `for name in CI_HOSTS:` replaced by `for name in []:` | `AssertionError: assert 'host,nodes,h...n,control,3\n' == 'host,nodes,h...d,off,ci,10\n'` |
| CI rows with runs 3 | `ci_grid(name, ci[name], args.ci_runs)` replaced by `ci_grid(name, ci[name], 3)` | `AssertionError: assert 'host,nodes,h...ad,off,ci,3\n' == 'host,nodes,h...d,off,ci,10\n'` |

Both ran as uncommitted edits to the finished `budget.py`, then were reverted. Both fail, and the finished code passes: `8 passed`.

## Finding

The family shapes in `ci_grid` follow the present file; a new CI cell family needs a line there (it raises until it has one). The Rust test `the_grid_has_its_cells_per_host_and_build` still carries the "keep them by hand" message in its failure text (not mine to edit).
