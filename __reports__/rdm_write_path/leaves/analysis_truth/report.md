# Known truth of the write-path battery

## So what

The write-path battery refuses a planted failure at its stated line, and it supports a planted success. Its power depends on the spread of the machine it runs on.

- The three lines that are one-sided bounds, the cost slope against size (C1), the batch slope against op count (C2a) and refusal or dry run against an accepted batch (C2b), hold their false-pass rate under 5 % on the line: at most 4 % per cell at every spread tried.
- The equivalence test of history 10 against history 1 (C6b) is the weak line. At the read-path pilot spread (0.0944, 16 runs per cell) it supports a planted equal pair in 80 % of cells, and in all six cells at once in only 25 % of simulations. At the spread of the `dlb2` lab host (0.356) it supports almost none, even with 64 runs per cell (7 %).
- So the leaf that measures C6b must size its runs per host from `sizing.py`, or accept that the noisy host reports "inconclusive" for it. The `bicmsi` host (0.9457) cannot judge C2b, C6b or C1 near the line at any run count tried here. Its write cells need a quiet-host protocol before they can count.
- Every host and cell is reported, and the verdict over hosts is an intersection-union (every cell must support, Berger 1982), so a noisy host that cannot support blocks the contract. That is by design, and it is the reason the power column below matters.

## What was run

`python -m rdm_analysis.truth --write-path`, on data from `simulate.simulate_write` (two scenarios, `sim_write_null` and `sim_write_effect`). Both load through `load.from_columns` exactly as real data does, and both manifests pass the study contract check.

- Null: planted exactly on every line (C1 slope 0.1, C2a slope 1.0, C2b ratio 1.10, C6b ratio 1.10). The false-pass rate is the share of cells the battery supports. The nominal bound is 5 %.
- Effect: planted well inside every line (C1 slope 0.0, C2a slope 0.5, C2b ratio 1.0, C6b ratio 1.0). The support rate is the power.
- Per simulation: 3 hosts, 5 sizes, histories 1 and 10, 16 runs per cell unless stated, B = 2000 bootstrap resamples, 500 simulations (200 for 64 runs). Rates carry a 95 % Wilson interval over the pooled cells. Cells in one simulation share a reference batch, so the interval is narrower than the truth for C2b. Read the "every row supports" column as the honest one.
- The interval used by each line: 90 % two-sided, equal to a 95 % one-sided bound for C1, C2a and C2b. C6b is TOST: the 90 % interval must sit inside +-log(1.10).

### Where the placeholder spreads come from

The spread is the sd of the log median of one cell. No write-path run exists yet, so the placeholders are the read-path data in `crates/rdm-bench/study/data/real_redesign/{mac,dlb2,bicmsi}`, using the `*_process` cells of its write paths. Values are the upper 95 % limit of the pooled sd of the log median: `mac` 0.2301, `dlb2` 0.3560, `bicmsi` 0.9457. The read-path pilot spread, 0.0944 (`truth.pilot_spread()`), is the optimistic floor. `p1_after_ab` holds no write cells, so it is not used. Replace these with write-path measurements as soon as `bench_cells` produces them.

## False-pass rate on the line (nominal at most 0.05), 16 runs per cell

Per-cell rate [95 % Wilson]. In brackets: share of simulations in which every cell supports (the intersection-union verdict).

| spread | C1 (slope 0.1) | C2a (slope 1) | C2b (ratio 1.10) | C6b (ratio 1.10) |
|---|---|---|---|---|
| 0.0944 | 0.031 [0.028, 0.035] (0.000) | 0.037 [0.028, 0.047] (0.000) | 0.034 [0.028, 0.041] (0.000) | 0.039 [0.032, 0.046] (0.000) |
| 0.2301 | 0.032 [0.028, 0.035] (0.000) | 0.037 [0.028, 0.047] (0.000) | 0.034 [0.028, 0.041] (0.000) | 0.005 [0.003, 0.008] (0.000) |
| 0.3560 | 0.032 [0.028, 0.035] (0.000) | 0.037 [0.028, 0.047] (0.000) | 0.034 [0.028, 0.041] (0.000) | 0.000 [0.000, 0.002] (0.000) |
| 0.9457 | 0.032 [0.028, 0.035] (0.000) | 0.036 [0.028, 0.047] (0.000) | 0.034 [0.028, 0.041] (0.000) | 0.000 [0.000, 0.001] (0.000) |

Reading: the one-sided lines sit at 3 to 4 % and do not move with the spread, because the planted noise is multiplicative and the bootstrap interval scales with it. C6b is conservative as spread grows (TOST needs both ends inside the margin). The intersection-union false pass is 0 in every simulation, at the Wilson bound 0.008. The planted C1 line is on the bootstrap's percentile boundary, which is the conservative case (0.031 against 0.05).

## Power with the planted truth inside the line

| spread (runs) | C1 (slope 0) | C2a (slope 0.5) | C2b (ratio 1) | C6b (ratio 1) |
|---|---|---|---|---|
| 0.0944 (16) | 1.000 [1.000, 1.000] | 1.000 [0.997, 1.000] | 0.900 [0.889, 0.910] | 0.799 [0.784, 0.813] |
| 0.2301 (16) | 1.000 [1.000, 1.000] | 1.000 [0.997, 1.000] | 0.326 [0.309, 0.343] | 0.017 [0.013, 0.023] |
| 0.2301 (64) | 1.000 [0.999, 1.000] | 1.000 [0.994, 1.000] | 0.792 [0.769, 0.814] | 0.597 [0.569, 0.624] |
| 0.3560 (16) | 0.996 [0.994, 0.997] | 1.000 [0.997, 1.000] | 0.186 [0.172, 0.200] | 0.000 [0.000, 0.001] |
| 0.3560 (64) | 1.000 [0.999, 1.000] | 1.000 [0.994, 1.000] | 0.476 [0.448, 0.504] | 0.072 [0.059, 0.089] |
| 0.9457 (16) | 0.460 [0.450, 0.470] | 1.000 [0.997, 1.000] | 0.076 [0.067, 0.086] | 0.000 [0.000, 0.001] |

Share of simulations in which every cell supports (the verdict the contract uses): at spread 0.0944, C1 1.000, C2a 1.000, C2b 0.592 [0.548, 0.634], C6b 0.254 [0.218, 0.294]. At 0.2301 with 64 runs: C2b 0.325 [0.264, 0.393], C6b 0.045 [0.024, 0.083]. At 0.356 with 64 runs: C2b 0.030, C6b 0.000. At 0.9457 every verdict is 0 except C2a and C6a.

Reading: the slope contracts (C1, C2a) are well powered because they pool five sizes or several op counts. The two ratio contracts compare two single cells, so they pay the full spread twice. Per-contract sizing for them is the actionable output of this leaf (`sizing.py --manifest`).

C6a (projection median under the OS line) is in the tables of the raw output but is a power-only column: both scenarios plant it under the line, since R01 section 9.3 gives it no known-truth line. At the highest spread 2 % of cells already fail to support it (0.979 in the null).

## Figures of R01 section 9.3

Rendered on the simulations by `python -m rdm_analysis.write_figures --out <dir>`. Every row is a mark, nulls and inconclusive cells included.

- `write_slopes.sim_write_null.png`, `write_slopes.sim_write_effect.png`: C1 and C2a slope intervals against their lines, per host and cell.
- `write_ratios.sim_write_null.png`, `write_ratios.sim_write_effect.png`: C2b and C6b intervals against their margins, C6a medians against the OS line.
- `stage_stacks_versions.png`: stacked stages per host for baseline, after A and after B.
- `stage_stacks_progress.png`: the same stack at each of five leaf merges.

The two stage figures are placeholders. The stage weights blend today's store into the redesign geometrically (`simulate.write_stage_weights`), and the "after A" column is an interpolation, not a measurement. Both figures say so in their title.

## Mutation check

Each plausible bug was applied in turn to the code under test and the tests were run.

| bug | caught by |
|---|---|
| C2b read as a two-sided test (TOST) instead of one-sided non-inferiority | `test_noninferiority_is_one_sided_on_the_margin[0.5-support]`, and the known-truth test of the 0.5 times dry run |
| C6b read as one-sided non-inferiority instead of TOST | `test_tost_needs_both_sides_inside_the_log_margin[1.0-support]` |
| C6b margin symmetric around 1 instead of on the log scale (0.9 for 1/1.1) | the same test, and the 0.905 case |
| C1 judged on the point estimate instead of the upper bound | `test_write_truth`: the false-pass rate rises above 0.20 |
| a zero median in a slope cell | `test_a_zero_median_is_an_inconclusive_row...` (found by the Monte Carlo at spread 0.9457, where it crashed the run) |

## Caveats

- C2b arms share the accepted batch of their host, so its Wilson interval is a lower bound on the true Monte Carlo error.
- The simulated spreads are lognormal and equal across cells. The real write cells may have heavier tails, and a heavier tail only lowers the power here.
- Stage figures and the C6a column are placeholders, as stated above.
