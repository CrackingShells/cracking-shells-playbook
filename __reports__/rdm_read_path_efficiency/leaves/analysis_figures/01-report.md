# analysis_figures: the planned figures and their guard

The four planned figures (R01, Part 1) are drawn by `rdm_analysis/figures.py` and rendered on the
`sim_effect` dataset into `crates/rdm-bench/study/figures/`. Four tests in `tests/test_figures.py`
read the drawn artists (never pixels): the b = 0.1 slope, the 300 reads/s line, every pre-specified
cell, and the stage stacks summing to 1.

## Mutant

| Mutant | Commit | Failing test |
|---|---|---|
| A: the log-log panel marks a null cell only when the battery returned a row for it, so the cells of an absent host vanish | 0616434 + temporary patch, reverted | `test_every_cell_is_shown_in_every_figure[absent-loglog]` |
| B: the log-log panel marks a null cell only when there is no row, so a cell whose runs were all excluded (a row with no estimate) vanishes | 0616434 + temporary patch, reverted | `test_every_cell_is_shown_in_every_figure[hole-loglog]` |

Both were applied one at a time to `_loglog_panel`, seen red, and reverted with `git checkout`; the
guard is green again at the committed head (`-k every_cell`: 12 passed). The two mutants are two
ways a null cell is lost: the cell has no row at all, or its row holds no estimate. The guard runs
on three datasets: the full simulation, the simulation with one cell per figure emptied (its runs
excluded), and the simulation without one host.

## Reuse

- `load.load_dataset`, `load.read_expected`, `load.STUDY` and `Dataset.cells()`: the one loader and
  the cell index; `figures.py` has no second reader.
- `battery.run_battery` and its `BatteryResult` (`rows`, `shares`, `seed`, `B`): the latency
  medians, the fitted slopes with their intervals and the stage shares are drawn as the battery
  returns them.
- `battery.throughput_bound` and `battery.median_ci`: the only estimators called outside
  `run_battery`, for cells the battery does not report (see Findings); they share its bootstrap.
- `battery.LINES`, `SHARE_NODES`, `EXPLORATORY_PATHS`: the lines 0.1 and 300 and the 16k size.
- In the tests, `simulate.simulate_dataset` and `load.from_columns` build the datasets in memory,
  so the tests need no written data. `figures.py` imports nothing from `simulate`.
- The dataviz skill's reference palette (slot order fixed, one hue per host for the whole run; the
  stage stack takes slots 1 to 7 and folds the rest into "other stages").

## Findings

- **Settled by the coordinator: real-data figures go to `crates/rdm-bench/study/figures/real/`,
  owned by `findings_report`.** `render_all(origin, out)` takes any `out` and creates it, and
  `origin` is either a name (`simulated`, `simulated-null`, `simulated-robust`, `pilot`) or the path
  of any manifest, so `findings_report` calls `render_all("<manifest>", "crates/rdm-bench/study/figures/real")`
  as it is. Real data has one manifest per host (`data/real/<host>/manifest.json`) and
  `load_dataset` reads one manifest: the findings report must merge the hosts into one dataset (or
  call `render_all` once per host) before the six-host figures read as the simulations do.
- **Spec gap: "today's cost" beside a P3 ceiling is not defined.** I mapped each ceiling to the
  path it targets (`figures.TODAY`: list, list+stat, read-without-revalidation to
  `warm_read_nochange`; typed decode, value decode, digest to `cold_open`; one and two encodes of
  `rev` to `tree_rev`), always at 16k, build on, the same history. The coordinator should confirm or
  change the map; on the simulations the ceilings sit above their "today" paths because the
  simulator does not tie them together, which the real data must.
- **`run_battery` reads only T = 30 and P = 30 of the SQ3 sweep.** The reads/s figure draws the
  whole sweep (T and P in 1, 4, 16, 30, with and without the writer) by calling
  `battery.throughput_bound` per cell with the battery's seeding rule, so the points at T = 30 and
  P = 30 match the battery's rows only in method, not in resample draws (a different key string).
  A battery that returned the whole sweep would remove this second call site.
- **The unattributed share is not clamped:** `unattributed` is the wall time minus the
  exclusive spans, so a negative value would make a stack taller than 1; the figure draws it as it
  is, with a `!` over the bar when the battery's closure check fails. No simulated bar triggers it.
- **Share stacks are dominated by "other stages" on the simulations** (cold_open, diagnostics):
  the seven ranked stages are the largest on average over all paths, so a path's own dominant stage
  may fold. That is a property of one fixed colour map across 18 panels, chosen so a stage keeps
  its colour everywhere.
- The figures take `B = 2000` and seed 0 by default; all four render in about 5 s on a 10.4k-run scenario.
