"""Known truth of the write-path battery: its false-pass rate near nominal at the boundary of each H0, its
power under the effect, and red when a plausible bug is patched in. Owner: analysis_truth.

At this reduced count (the report runs hundreds) a rate is read against generous bounds, far from what the
mutants reach. Every mutant is patched in process (`jobs=1`), never a hook in production code.
"""

import json
from dataclasses import replace

import pytest
from rdm_analysis import battery, load, simulate, truth

SIMS = 40
B = 500
SPREAD = 0.0944  # the read-path pilot's upper 95 % limit (`truth.pilot_spread`), the placeholder the report starts from
SEED = 20261217


def rates(scenario, planted=None, sims=SIMS):
    report = truth.run_write_truth(scenario, sims, SPREAD, SEED, B=B, planted=planted)
    assert not report.errors, report.errors
    return {r.contract: r for r in report.rates}


@pytest.fixture(scope="module")
def null():
    return rates("sim_write_null")


@pytest.fixture(scope="module")
def effect():
    return rates("sim_write_effect")


@pytest.mark.parametrize("contract", ["C1", "C2a", "C2b", "C6b"])
def test_at_the_boundary_of_h0_the_false_pass_rate_is_not_above_nominal(null, contract):
    r = null[contract]
    assert r.row_lo < truth.WRITE_NOMINAL, r  # the interval reaches 5 % from below: no excess
    assert r.row_rate <= 0.10, r
    assert r.iut_rate <= 0.05, r  # every row of a contract supporting under H0 is rarer still


@pytest.mark.parametrize("contract,floor", [("C1", 0.95), ("C2a", 0.95), ("C2b", 0.6), ("C6b", 0.6)])
def test_under_the_effect_the_rows_support(effect, contract, floor):
    assert effect[contract].row_rate >= floor, effect[contract]


def test_the_projection_median_is_planted_under_its_line_in_both(null, effect):
    assert null["C6a"].row_rate == 1.0 and effect["C6a"].row_rate == 1.0


def test_mutant_upper_bound_replaced_by_the_point_estimate_turns_c1_red(monkeypatch):
    """A slope read at its point estimate passes half the time at the boundary: the false-pass rate shows it."""
    original = battery.slope_ci

    def point_only(*args, **kwargs):
        est = original(*args, **kwargs)
        return replace(est, hi=est.point, lo=est.point)

    assert rates("sim_write_null", sims=20)["C1"].row_lo < truth.WRITE_NOMINAL
    monkeypatch.setattr(battery, "slope_ci", point_only)
    assert rates("sim_write_null", sims=20)["C1"].row_lo > 0.20


def cheaper(ratio_c2b=0.5, ratio_c6b=0.5):
    return simulate.write_scenario("sim_write_effect", c1_slope=0.0, c2a_slope=0.5, c2b_ratio=ratio_c2b, c6b_ratio=ratio_c6b)


def test_c2b_passes_a_much_cheaper_dry_run_and_the_two_sided_mutant_does_not(monkeypatch):
    """One-sided is the contract: half the cost is the good outcome. Testing equivalence in both directions refuses it."""
    assert rates("sim_write_effect", cheaper(), sims=20)["C2b"].row_rate >= 0.95
    monkeypatch.setattr(battery, "noninferiority_log_ratio",
                        lambda *a, delta=battery.C2B_DELTA, **k: battery.tost_log_ratio(*a, epsilon=delta, **k))
    assert rates("sim_write_effect", cheaper(), sims=20)["C2b"].row_rate <= 0.05


def test_c6b_refuses_a_much_cheaper_history_10_and_the_one_sided_mutant_passes_it(monkeypatch):
    """Half the cost is not 'within 10 %': equivalence needs both sides. A one-sided test calls it support."""
    assert rates("sim_write_effect", cheaper(1.0, 0.5), sims=20)["C6b"].row_rate <= 0.05
    monkeypatch.setattr(battery, "tost_log_ratio",
                        lambda *a, epsilon=battery.C6B_EPSILON, **k: battery.noninferiority_log_ratio(*a, delta=epsilon, **k))
    assert rates("sim_write_effect", cheaper(1.0, 0.5), sims=20)["C6b"].row_rate >= 0.95


def test_the_wilson_interval_is_the_textbook_one():
    p, lo, hi = truth.wilson(5, 100)
    assert p == 0.05 and lo == pytest.approx(0.0215, abs=5e-4) and hi == pytest.approx(0.1118, abs=5e-4)
    assert truth.wilson(0, 40)[1] == 0.0 and truth.wilson(40, 40)[2] == pytest.approx(1.0)


def test_the_simulated_manifests_load_and_the_command_judges_them(tmp_path, capsys):
    """simulate.main writes the write scenarios the manifests declare; `battery --judge` reads a directory of them."""
    out = tmp_path / "data" / "simulated"
    simulate.main(["--out", str(out), "--runs-per-cell", "8", "--dispatches", "2"])
    study = load.STUDY
    for scenario, expect_support in (("sim_write_effect", True), ("sim_write_null", False)):
        manifest = json.loads((study / f"manifest.{scenario}.json").read_text())
        here = tmp_path / scenario
        here.mkdir()
        for entry in manifest["datasets"]:
            (here / f"{entry['id']}.csv").write_bytes((out / scenario / f"{entry['id']}.csv").read_bytes())
            entry["path"], entry["dictionary"] = f"{entry['id']}.csv", str(study / entry["dictionary"])
        (here / "manifest.json").write_text(json.dumps(manifest))
        code = battery.main(["--judge", str(here), "--B", "300"])
        text = capsys.readouterr().out
        assert "C1" in text and "intersection-union" in text
        if expect_support:  # at 8 runs per cell some effect rows stay inconclusive: only the reading is checked
            assert "C1   support" in text
        else:
            assert code == 1 and "C1   support" not in text and "C2b  support" not in text  # a null never passes
