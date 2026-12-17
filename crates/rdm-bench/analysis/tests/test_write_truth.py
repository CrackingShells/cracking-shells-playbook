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


def _effect(seed=3):
    from rdm_analysis import write_figures

    ds = write_figures._simulated("sim_write_effect", seed, 0.0944)
    return battery.judge_write_path(ds, B=300, seed=seed)


def test_one_host_alone_is_not_the_contract():
    """Guard: a single host of the effect scenario supports every line it holds; judged as the contract it must not."""
    full = _effect()
    one = replace(full, rows=[r for r in full.rows if r.host == "bicmsi"])
    assert one.verdicts()["C1"] is battery.Outcome.SUPPORT  # what the old code returned for a lone host
    checked = battery.require_complete(one)
    assert all(o is not battery.Outcome.SUPPORT for o in checked.verdicts().values())
    missing = [r for r in checked.rows if r.note.startswith("missing")]
    assert {r.host for r in missing} == {"mac", "dlb2"} and all("host" in r.note for r in missing)


def test_a_missing_cell_on_one_host_makes_its_contract_inconclusive():
    full = _effect()
    dropped = next(r for r in full.rows if r.contract == "C2b" and r.host == "mac")
    rows = [r for r in full.rows if r is not dropped]
    checked = battery.require_complete(replace(full, rows=rows))
    assert checked.verdicts()["C2b"] is not battery.Outcome.SUPPORT
    assert sum(r.note.startswith("missing") for r in checked.rows) == 1


def test_a_complete_grid_gains_no_row_and_a_contract_with_no_row_is_inconclusive():
    full = _effect()
    assert battery.require_complete(full).rows == full.rows
    bare = replace(full, rows=[r for r in full.rows if r.contract != "C6b"])
    assert battery.require_complete(bare).verdicts()["C6b"] is battery.Outcome.INCONCLUSIVE


def test_the_command_fails_when_an_expected_host_is_absent(tmp_path):
    """The simulated directory holds three hosts: requiring a fourth makes the command exit non-zero."""
    src = tmp_path / "src"
    simulate.main(["--out", str(src), "--runs-per-cell", "16", "--dispatches", "2"])
    manifest = json.loads((load.STUDY / "manifest.sim_write_effect.json").read_text())
    here = tmp_path / "one"
    here.mkdir()
    for entry in manifest["datasets"]:
        (here / f"{entry['id']}.csv").write_bytes((src / "sim_write_effect" / f"{entry['id']}.csv").read_bytes())
        entry["path"], entry["dictionary"] = f"{entry['id']}.csv", str(load.STUDY / entry["dictionary"])
    (here / "manifest.json").write_text(json.dumps(manifest))
    assert battery.main(["--judge", str(here), "--B", "300", "--hosts", "mac,dlb2,bicmsi,ghost"]) == 1


def _rate(contract, lo):
    return truth.WriteRate(contract, 1, lo + 0.01, lo, lo + 0.02, 0.0, 0.0, 0.01, 10)


def _report(scenario, *rates):
    return truth.WriteReport(scenario, 0.1, 10, 16, 100, list(rates), [], 0.0)


def test_the_command_is_itself_a_guard_on_the_false_pass_rate():
    """Guard: a null whose Wilson lower bound is over 0.05 is a breach; the power-only C6a and the effect scenario never are."""
    bad = _report("sim_write_null", _rate("C1", 0.06), _rate("C2b", 0.04), _rate("C6a", 0.9))
    assert [r.contract for r in truth.false_pass_breaches(bad)] == ["C1"]
    assert truth.false_pass_breaches(_report("sim_write_effect", _rate("C1", 0.9))) == []


def test_write_main_exits_non_zero_on_a_breach(monkeypatch, tmp_path):
    import argparse

    monkeypatch.setattr(truth, "run_write_truth", lambda scenario, *a, **k: _report(scenario, _rate("C1", 0.2)))
    args = argparse.Namespace(spreads="0.1", sims=1, seed=1, runs=16, B=100, jobs=1, write_json=None)
    assert truth.write_main(args) == 1
    monkeypatch.setattr(truth, "run_write_truth", lambda scenario, *a, **k: _report(scenario, _rate("C1", 0.01)))
    assert truth.write_main(args) == 0
