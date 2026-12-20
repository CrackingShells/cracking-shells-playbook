"""Guard G7: the real analysis, fed simulated datasets, recovers what the simulator planted.

`truth.run_truth` draws datasets from `simulate`, loads them through `load.from_columns`, runs
`battery.run_battery` and compares every interval with the planted truth. These tests run it at a
reduced simulation count and bootstrap size (the 1 000-simulation run is `truth.main`, in CI) and
ask two questions:

* does it recover the planted slopes, the planted side of the SQ3 line and the planted stage shares;
* does it turn red when the analysis is wrong. Each mutant is a plausible bug patched into
  `rdm_analysis.battery` or `rdm_analysis.load` in process, never a hook in production code.

At a reduced count the 93% gate is noisy (a group's Monte Carlo error is several points), so the
recovery tests run with `threshold=TOLERANT`, far enough below 93% to pass an honest analysis on a
small sample and far above what any mutant here reaches. The mutants are then read against the same
threshold as the baseline: if the baseline passes and the mutant fails, the difference is the bug.
"""

import json

import numpy as np
import pytest

from rdm_analysis import battery, load, truth

SIMS = 8  # per scenario
B = 400  # bootstrap draws per interval
SEED = 20261209
TOLERANT = 0.80
SHARES_FLOOR = 0.5
MIN_DRAWS = 12  # a group of fewer draws is a handful of intervals at this count: reported, not gated
SPREAD = 0.0944  # the largest upper 95% limit of the pilot's spread (manifest evolution log)


@pytest.fixture(scope="module")
def baseline():
    """The unmutated analysis at the default study shape: every host, nine dispatches of one run on CI."""
    return truth.run_truth(SIMS, SPREAD, SEED, B=B, threshold=TOLERANT, min_draws=MIN_DRAWS)


def clustered(**kwargs):
    """The same run at a CI shape where a run is not a cluster: nine dispatches of three runs each.

    The spread is lowered to 0.02 so that the dispatch effect (planted sd 0.08) is most of the
    variance: that is the regime in which treating runs of one dispatch as independent is wrong
    by a wide margin rather than by a few points; the gate is read at 0.90, since the mutant's
    coverage (about 0.7) is far enough below it for the Monte Carlo allowance of 8 simulations.
    """
    return truth.run_truth(SIMS, 0.02, SEED, B=B, threshold=0.90, min_draws=MIN_DRAWS, dispatches=9, runs_per_dispatch=3,
                           gated_hosts=("ubuntu", "macos", "windows"), gated_roles=("ci",),
                           scenarios=("sim_null", "sim_effect"), robustness=False, **kwargs)


def rate_of(report, sq, outcome):
    return report.outcome_rates[(sq, outcome)].rate


# ---------------------------------------------------------------------------------------------
# What the run must recover
# ---------------------------------------------------------------------------------------------


def test_truth_recovers_planted_slopes(baseline):
    """Planted b = 1 reads as evidence against the SQ1 line, b = 0.05 as support, and the SQ1 slope
    intervals cover the planted b."""
    assert baseline.ok, baseline.failures
    assert rate_of(baseline.scenarios["sim_null"], "SQ1", "evidence_against") >= 0.9
    assert rate_of(baseline.scenarios["sim_effect"], "SQ1", "support") >= 0.9
    for name in ("sim_null", "sim_effect"):
        slopes = [c for c in baseline.scenarios[name].coverage if c.gated and c.kind == "slope" and c.sq == "SQ1"]
        assert slopes and all(c.n > 0 for c in slopes), f"{name}: no SQ1 slope interval was compared with its planted value"
        assert all(c.rate >= TOLERANT for c in slopes), [(c.host, c.side, c.rate) for c in slopes if c.rate < TOLERANT]


def test_truth_recovers_the_sq3_side(baseline):
    """SQ3 reads evidence against where the planted rate is below 300 reads/s and support where it is above."""
    assert rate_of(baseline.scenarios["sim_null"], "SQ3", "evidence_against") >= 0.9
    assert rate_of(baseline.scenarios["sim_effect"], "SQ3", "support") >= 0.9
    assert baseline.scenarios["sim_null"].expected_pattern == "evidence_against"
    assert baseline.scenarios["sim_effect"].expected_pattern == "support"
    for name, report in baseline.scenarios.items():
        bounds = [c for c in report.coverage if c.gated and c.kind == "throughput"]
        # the gated SQ3 groups are the lab hosts' 16-run battery cell alone (`conc_procs_p30_w0`), one per host and bound
        assert {c.host for c in bounds} == set(truth.LAB_HOSTS) and all(c.role == "battery" and c.n == SIMS for c in bounds), name


def test_truth_recovers_stage_shares(baseline):
    """The 16k stage shares (P1) are inside their intervals at the planted value, on both scenarios."""
    for name, report in baseline.scenarios.items():
        shares = [c for c in report.coverage if c.kind == "shares"]
        assert shares and all(c.n > 0 for c in shares), f"{name}: no stage share was compared with its planted value"
        # P1 cells have 3 runs on a host: the 95% interval then covers about 0.7 to 0.9 (G7 reports it, see the leaf report),
        # so the guard here is that the planted shares are recovered at all, not that the interval is calibrated
        assert all(c.rate >= SHARES_FLOOR for c in shares), [(c.host, c.rate) for c in shares if c.rate < SHARES_FLOOR]


def test_pattern_rates_carry_their_monte_carlo_error(baseline):
    """Each pattern of each scenario has a rate and an error, and the rates of a scenario sum to one: for the lab hosts
    (the confirmatory battery) and, beside them, for every host."""
    for report in baseline.scenarios.values():
        assert sum(r.rate for r in report.pattern_rates.values()) == pytest.approx(1.0)
        assert sum(r.rate for r in report.all_pattern_rates.values()) == pytest.approx(1.0)
        top = report.pattern_rates[report.expected_pattern]
        assert top.rate >= 0.9 and top.mc_error == pytest.approx(np.sqrt(top.rate * (1 - top.rate) / SIMS))


def test_robustness_case_is_reported_and_not_gated(baseline):
    """The log-normal-with-drift case is run once and reported; it never decides the exit status."""
    robust = baseline.robustness
    assert robust is not None and robust.sims == 1
    assert any(c.n > 0 for c in robust.coverage)
    assert all(not f.startswith("sim_robust") for f in baseline.failures)


def test_coverage_error_is_the_binomial_one():
    rate, error = truth.coverage_with_mc_error(np.array([True] * 95 + [False] * 5))
    assert rate == pytest.approx(0.95)
    assert error == pytest.approx(np.sqrt(0.95 * 0.05 / 100))


def test_pilot_spread_is_read_from_the_manifest():
    """The spread is the largest upper 95% limit the pilot recorded (bicmsi 1600 x 10, 0.0944)."""
    assert truth.pilot_spread() == pytest.approx(0.0944)


# ---------------------------------------------------------------------------------------------
# The mutants: each must turn G7 red while the baseline stays green
# ---------------------------------------------------------------------------------------------


def test_mutant_flipped_sign_turns_g7_red(baseline, monkeypatch):
    """A fitter that returns the negative of the slope: planted b = 1 is read as b = -1."""
    assert baseline.ok
    original = battery._ols_slope
    monkeypatch.setattr(battery, "_ols_slope", lambda *args: -original(*args))
    red = truth.run_truth(SIMS, SPREAD, SEED, B=B, threshold=TOLERANT, min_draws=MIN_DRAWS, scenarios=("sim_null",), robustness=False)
    assert not red.ok
    assert any("slope" in f for f in red.failures), red.failures


def test_mutant_resampling_iterations_turns_g7_red(monkeypatch):
    """A bootstrap that resamples below the cluster (each run its own unit) where runs share a dispatch."""
    assert clustered().ok
    def below_the_cluster(estimator, at):
        """The same estimator told that every run is its own cluster (the unit below the dispatch)."""
        def mutant(*args, **kwargs):
            args = list(args)
            args[at] = np.arange(np.asarray(args[at]).size)
            return estimator(*args, **kwargs)
        return mutant

    for name, at in (("slope_ci", 1), ("median_ci", 1), ("throughput_bound", 1), ("stage_shares", 2)):
        monkeypatch.setattr(battery, name, below_the_cluster(getattr(battery, name), at))
    red = clustered()
    assert not red.ok, "treating runs of one dispatch as independent left coverage above the threshold"


def test_mutant_dropped_cell_turns_g7_red(baseline, monkeypatch):
    """A loader that loses every run of one cell: its intervals are missing, which is a miss."""
    assert baseline.ok
    original = load.from_columns

    def without_cell(tables, dictionaries, **kwargs):
        runs = tables["runs"]
        gone = (np.asarray(runs["host"]) == "mac") & (np.asarray(runs["path"]) == "single_node_read")
        keep = ~gone
        kept_ids = set(np.asarray(runs["run_id"])[keep])
        out = {"runs": {c: np.asarray(v)[keep] for c, v in runs.items()}}
        for name in ("stages", "throughput"):
            if name in tables:
                mask = np.array([r in kept_ids for r in tables[name]["run_id"]])
                out[name] = {c: np.asarray(v)[mask] for c, v in tables[name].items()}
        return original(out, dictionaries, **kwargs)

    monkeypatch.setattr(load, "from_columns", without_cell)
    red = truth.run_truth(SIMS, SPREAD, SEED, B=B, threshold=TOLERANT, min_draws=MIN_DRAWS, scenarios=("sim_null",), robustness=False)
    assert not red.ok
    assert any("mac" in f for f in red.failures), red.failures


def with_excluded_ci_runs(monkeypatch):
    """The harness's exclusions (a failed system-call signature) as the loader receives them: some CI runs are
    marked excluded and carry no value. The simulator excludes nothing since the CI resize, so the test plants them."""
    original = load.from_columns

    def excluding(tables, dictionaries, **kwargs):
        runs = {c: np.array(v) for c, v in tables["runs"].items()}
        hit = np.isin(runs["host"], ["ubuntu", "macos", "windows"]) & (np.arange(runs["run_id"].size) % 5 == 0)
        runs["excluded"][hit] = 1.0
        runs["exclusion_reason"] = runs["exclusion_reason"].astype("<U16")
        runs["exclusion_reason"][hit] = "signature"
        for column in ("signature_ok", "median_ns", "p95_ns", "wall_ns", "reads_completed", "reads_per_s"):
            runs[column][hit] = np.nan
        return original({**tables, "runs": runs}, dictionaries, **kwargs)

    monkeypatch.setattr(load, "from_columns", excluding)


def test_the_loader_keeps_excluded_runs_out_of_the_analysis(monkeypatch):
    """Control of the mutant below: with excluded CI runs in the data the unmutated analysis is still green."""
    with_excluded_ci_runs(monkeypatch)
    assert truth.run_truth(SIMS, SPREAD, SEED, B=B, threshold=TOLERANT, min_draws=MIN_DRAWS, scenarios=("sim_null",), robustness=False).ok


def test_mutant_excluded_runs_in_bootstrap_turns_g7_red(monkeypatch):
    """A loader that keeps the runs the harness excluded: they reach the bootstrap and G7 reports it, by its message."""
    with_excluded_ci_runs(monkeypatch)
    monkeypatch.setattr(load, "_kept_mask", lambda excluded, signature_ok: np.ones(np.asarray(excluded).shape, dtype=bool))
    red = truth.run_truth(SIMS, SPREAD, SEED, B=B, threshold=TOLERANT, min_draws=MIN_DRAWS, scenarios=("sim_null",), robustness=False)
    assert not red.ok
    assert any("a kept run has no value" in f for f in red.failures), red.failures


def test_mutant_dropped_host_turns_g7_red(baseline, monkeypatch):
    """A loader that loses every run of one CI host: the analysis has no data for it, which G7 names."""
    assert baseline.ok
    original = load.from_columns

    def without_host(tables, dictionaries, **kwargs):
        runs = tables["runs"]
        keep = np.asarray(runs["host"]) != "windows"
        kept_ids = set(np.asarray(runs["run_id"])[keep])
        out = {"runs": {c: np.asarray(v)[keep] for c, v in runs.items()}}
        for name in ("stages", "throughput"):
            if name in tables:
                mask = np.array([r in kept_ids for r in tables[name]["run_id"]])
                out[name] = {c: np.asarray(v)[mask] for c, v in tables[name].items()}
        return original(out, dictionaries, **kwargs)

    monkeypatch.setattr(load, "from_columns", without_host)
    red = truth.run_truth(SIMS, SPREAD, SEED, B=B, threshold=TOLERANT, min_draws=MIN_DRAWS, scenarios=("sim_null",), robustness=False)
    assert not red.ok
    assert any("windows" in f and "no data for hosts" in f for f in red.failures), red.failures


def test_pilot_spread_is_the_maximum_over_every_entry(tmp_path):
    """Two `pilot_spread:` entries (a rerun, a correction): the conservative limit is the largest of all of them."""
    manifest = tmp_path / "manifest.json"
    manifest.write_text(json.dumps({"evolution_log": [
        {"change": "pilot_spread: a: sd(ln) 0.01, upper 95% limit 0.05"},
        {"change": "pilot_spread: b: sd(ln) 0.02, upper 95% limit 0.12, c: upper 95% limit 0.07"},
        {"change": "pilot_spread: d: upper 95% limit 0.06"},
    ]}))
    assert truth.pilot_spread(manifest) == pytest.approx(0.12)


# --- C9 to C12: the known truth of the lock-hold battery, small enough to run on every push ------


def test_the_concurrency_effect_scenario_passes_every_contract_and_one_refusal_fails_only_the_capacity():
    effect = truth.run_concurrency_truth("sim_conc_effect", 30, 11, B=200)
    refusal = truth.run_concurrency_truth("sim_conc_refusal", 30, 11, B=200)
    assert not effect.errors and not refusal.errors
    got = {r.contract: r.rates["support"][0] for r in effect.rates}
    assert min(got.values()) >= 0.9, got
    got = {r.contract: r.rates["support"][0] for r in refusal.rates}
    assert got["C11"] == 0.0 and min(v for c, v in got.items() if c != "C11") >= 0.9, got


def test_the_concurrency_null_scenario_rarely_passes_its_boundary_contracts():
    null = truth.run_concurrency_truth("sim_conc_null", 120, 11, B=200)
    assert not null.errors
    for r in null.rates:
        assert r.rates["support"][1] <= 0.12, (r.contract, r.rates["support"])  # the lower Wilson bound of a false pass stays far under 5 % + noise


def test_e3_margin_keeps_the_power_it_was_set_for_and_a_false_pass_near_nominal():
    r = truth.run_e3_truth("C12", 16, 150, 5, pilot_runs=150)
    assert 0.65 <= r.power[0] <= 0.95
    assert r.false_pass[0] <= 0.15
