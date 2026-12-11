# Analysis figures

**Goal**: `rdm_analysis/figures.py` draws the four planned figures, with every pre-specified cell shown (nulls included), and they are rendered first on the simulated datasets.
**Pre-conditions**:
- [ ] Every level-1 leaf is merged into `feat/rdm-read-path`, so the loader, the battery and the simulator exist
- [ ] The simulated datasets are written: `uv run --project crates/rdm-bench/analysis python -m rdm_analysis.simulate --out crates/rdm-bench/study/data/simulated`
**Success Gates**:
- ✅ [run] `uv run --project crates/rdm-bench/analysis python -m rdm_analysis.figures --origin simulated --out crates/rdm-bench/study/figures` writes `latency_loglog.png`, `reads_per_s.png`, `stage_shares_16k.png` and `option_ceilings.png`, and each exists and is non-empty
- ✅ [run] `uv run --project crates/rdm-bench/analysis --with pytest pytest crates/rdm-bench/analysis/tests/test_figures.py` passes: the log-log figure draws the *b* = 0.1 reference slope (the drawn line's slope in axes data equals 0.1), the throughput figure draws the 300 reads/s line, and every pre-specified cell of `cells_expected.csv` has a drawn series or an explicit "no data" marker, in each figure
- ✅ [run] The "every cell shown" test seen red against a mutant that filters a null cell out of the log-log figure
- ✅ [static] The figures read their data only through `load.load_dataset` and `battery.run_battery` (no second loader), and `figures.py` shares no state with the simulator
- ✅ [run] `uv run crates/rdm-bench/study/hygiene.py analysis_figures` passes
- ✅ [static] Its consumers (`findings_report`) can use the output as it is
**References**: [R01 Part 1, "Study contract, figures and evolution log"](../../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — the four planned figures and the rule that every pre-specified cell is shown, nulls included; [R01 Part 1, SQ1 to SQ3 and P1, P3, P4](../../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — what each figure answers

## Step 1: Figure tests first
**Goal**: The properties a reader relies on are tests that fail before the figures exist.
**Implementation Logic**:
Write `test_figures.py`: `loglog_draws_the_reference_slope`, `throughput_draws_the_300_line`, `every_cell_is_shown_in_every_figure`, `stage_shares_stack_to_one`. Each builds the figure from a simulated dataset and inspects the matplotlib axes (lines, their data, the series count), not a pixel comparison.
**Deliverables**: `crates/rdm-bench/analysis/tests/test_figures.py`: tests `loglog_draws_the_reference_slope`, `throughput_draws_the_300_line`, `every_cell_is_shown_in_every_figure`, `stage_shares_stack_to_one`
**Consistency Checks**: `uv run --project crates/rdm-bench/analysis --with pytest pytest crates/rdm-bench/analysis/tests/test_figures.py` (expected: FAIL)
**Commit**: `test(rdm-analysis): state what the figures must show`

## Step 2: The four figures
**Goal**: The planned figures are drawn from any contract dataset and rendered on the simulations.
**Implementation Logic**:
Implement `figures.py`: `plot_latency_loglog` (log latency against log files per path and OS, with the *b* = 0.1 reference slope), `plot_reads_per_second` (reads/s against T and P, with the 300 reads/s line), `plot_stage_shares` (stacked exclusive stage shares at 16k per path and OS), `plot_option_ceilings` (the P3 ceilings beside today's cost), `render_all(origin, out)` and a `__main__` entry with `--origin` and `--out`. Colours follow the dataviz skill's palette rules, and the figures are labelled with the dataset id. Render them from the simulated datasets into `crates/rdm-bench/study/figures/`, and inspect each PNG.
**Deliverables**: `crates/rdm-bench/analysis/rdm_analysis/figures.py`: fns `plot_latency_loglog`, `plot_reads_per_second`, `plot_stage_shares`, `plot_option_ceilings`, `render_all`, `main`; `crates/rdm-bench/study/figures/latency_loglog.png`, `reads_per_s.png`, `stage_shares_16k.png`, `option_ceilings.png`
**Consistency Checks**: `uv run --project crates/rdm-bench/analysis --with pytest pytest crates/rdm-bench/analysis/tests/test_figures.py` (expected: PASS)
**Commit**: `feat(rdm-analysis): draw the planned figures on the simulations`

## Step 3: Seen red, report
**Goal**: The "every cell is shown" guard is shown to catch a dropped null cell, and the figure code is ready for real data.
**Implementation Logic**:
Apply the mutant (a filter that drops a null cell) as a temporary patch, record the failing test, revert. Write `01-report.md` with the mutant row (mutant, commit, failing test), what was reused, and a finding: the findings report must render the figures from real data, but `study/figures/**` is this leaf's and `findings_report` owns no figure path, so a path for real-data figures needs a map change by the coordinator.
**Deliverables**: `__reports__/rdm_read_path_efficiency/leaves/analysis_figures/01-report.md`: sections "Mutant", "Reuse", "Findings"
**Consistency Checks**: `uv run --project crates/rdm-bench/analysis --with pytest pytest crates/rdm-bench/analysis/tests/test_figures.py -k every_cell` (expected: PASS)
**Commit**: `docs(reports): record the figure guard and its mutant`
