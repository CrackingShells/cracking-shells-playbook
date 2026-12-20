# Known truth of the lock-hold battery (hold against size, hold with 4 writers against 1, capacity at 30 writes/s, reads/s under writers)

**So what.** The battery that will judge the multi-writer lock holds does what it says on simulated data with planted truth.
When the claim is false it passes about 5 % of the time or less (hold against size 2.7 %, hold with 4 writers 0.5 %, capacity
4.8 %, reads/s under writers 0.5 %), and when the claim is true and the margin is set by E3 it passes about four times in five
(78 % to 81 %). A single refused write fails the capacity contract every time (1000 of 1000). So `change_journal` and
`engine_write` can read a green or red cell of this battery as it is labelled; nothing here says what the engine's real holds
are: that is probe P1.

Run: `uv run --project crates/rdm-bench/analysis python -m rdm_analysis.truth --concurrency --sims 1000 --B 1000 --runs 16 --jobs 4`
(seed 20261209, 88 s on the Mac). One host, 16 runs per cell, the simulator's spreads are placeholders (about 5 % to 9 % on
the log scale of a run's median hold, 4 % on reads/s) until probe P1 and `baseline_v2` give the engine's own.
Simulated datasets are `sim_conc_null` (every claim at its boundary: slope 0.1, hold ratio 1 + margin, reads ratio 1 - margin,
hold p99 at the line), `sim_conc_effect` (slope 0, ratios 1, p99 at half the line) and `sim_conc_refusal` (the effect and one
refused write). The margins planted are 0.20 (hold) and 0.08 (reads/s), recorded in the manifest's evolution log as the real
run will; the planted values are in `study/planted.json`, section `concurrency`.

## Outcome rates over 1000 simulations (95 % Wilson intervals)

A contract passes when every one of its rows supports (intersection-union).

| scenario | contract | support | evidence against | inconclusive |
|---|---|---|---|---|
| null (H0 true) | hold against size, slope 0.1 | 0.027 [0.019, 0.039] | 0.039 | 0.934 |
| null | hold with 4 writers against 1, ratio 1.2 | 0.005 [0.002, 0.012] | 0.083 | 0.912 |
| null | capacity at 30 writes/s, p99 at the line | 0.048 [0.036, 0.063] | 0.049 | 0.903 |
| null | reads/s with 4 writers against 1, ratio 0.92 | 0.005 [0.002, 0.012] | 0.091 | 0.904 |
| effect (H1 true) | hold against size | 1.000 [0.996, 1.000] | 0 | 0 |
| effect | hold with 4 writers | 1.000 [0.996, 1.000] | 0 | 0 |
| effect | capacity | 1.000 [0.996, 1.000] | 0 | 0 |
| effect | reads/s under writers | 0.994 [0.987, 0.997] | 0 | 0.006 |
| one refusal | capacity | 0.000 [0.000, 0.004] | 1.000 | 0 |

False-pass rate (the null rows) is at or under the nominal 0.05 for every contract (the largest Wilson upper bound is 0.063,
capacity). Power is 0.994 or more at the effect scenario's ratio 1 with these spreads; the margin rule below is what sets
power when the margin is the data's own.

**What was found and fixed.** The first run gave a capacity false-pass rate of 0.092 [0.071, 0.117]: a percentile cluster
bootstrap of a p99 covers about 91 %, not 95 %. The upper bound of the capacity row is now the larger of the bootstrap's and the
distribution-free order-statistic bound (smallest order statistic whose binomial tail reaches 95 %), which gave 0.048. The
order-statistic bound alone has coverage 0.965 on a log-normal at 4600 writes.

## E3, the margin rule

The margin is delta = exp((t0.95 + t0.80) SE) - 1 for the hold, 1 - exp(-(t0.95 + t0.80) SE) for reads/s, with SE and Welch's df
from the two arms' spreads at the confirmatory n (`rdm_analysis.sizing.margin_delta`). Hand-computed case in
`tests/test_sizing.py`: s4 = 0.3, s1 = 0.2, n = 10 gives SE 0.1140175, df 15.6804, delta 0.34710 (hold), 0.25766 (reads/s),
and power exactly 0.80 at that delta. Against simulated arms (spreads measured on a pilot of 400 runs, margin computed at the
confirmatory n, 1000 pairs of arms judged):

| contract | n per arm | spreads s4, s1 | margin | support at ratio 1 (aimed at 0.80) | support at the margin (at most 0.05) |
|---|---|---|---|---|---|
| hold with 4 writers | 8 | 0.056, 0.085 | 0.1005 | 0.781 [0.754, 0.806] | 0.045 [0.034, 0.060] |
| hold with 4 writers | 16 | 0.056, 0.085 | 0.0676 | 0.778 [0.751, 0.803] | 0.051 [0.039, 0.066] |
| reads/s under writers | 8 | 0.040, 0.041 | 0.0515 | 0.807 [0.781, 0.830] | 0.055 [0.042, 0.071] |
| reads/s under writers | 16 | 0.040, 0.041 | 0.0356 | 0.790 [0.764, 0.814] | 0.054 [0.042, 0.070] |

The rule reaches its power to within about 2 points (the interval of the hold at n = 16 stops just under 0.80: the rule is
slightly optimistic when the two spreads differ, because Welch's df is estimated). At the margin the test passes 4.5 % to 5.5 %
of the time; the intervals of reads/s reach 0.071, so over-nominal by a little. Neither changes a decision: a margin is a
ceiling to be reviewed per host, not a constant (the ceilings 0.25 and 0.10 are marked in the sizing output).

## Guards that stand behind it

Each seen red against a named bug (mutant table in the leaf report): the saturation share formula, a stale write counted as a
refusal, the ceiling not applied, the direction of reads/s swapped, the power quantile of E3, E3's reads/s formula, the minimum
runs per arm, the simulator not planting its ratio, slope, refusal, exact share or p99, and the p99 bound's order-statistic
floor. Files: `tests/test_battery.py`, `test_sizing.py`, `test_simulate.py`, `test_truth.py`.
