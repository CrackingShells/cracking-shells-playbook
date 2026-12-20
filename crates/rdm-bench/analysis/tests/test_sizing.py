"""Guards of the write-path sizing entry point: n per cell from a baseline manifest, at the agreed lines.

The data are two-run cells whose log medians sit at `m -+ d`, so a cell's sample sd is `d sqrt(2)` exactly and
the pooled one is the same: every number below is read off that by hand. Owner: analysis_truth.
"""

from math import log, sqrt
from pathlib import Path

import numpy as np
import pytest
from rdm_analysis import battery, sizing
from test_battery import dataset_of, run_row

STUDY = Path(__file__).resolve().parents[2] / "study"
SD = 0.10  # the planted per-cell sd of the log median


def cell(path, nodes, history, start, host="mac", sd=SD):
    d = sd / sqrt(2)
    return [run_row(start + i, path=path, nodes=nodes, history=history, host=host, median_ns=1e6 * float(np.exp(sign * d)))
            for i, sign in enumerate((-1, 1))]


def baseline():
    rows, i = [], 0
    for nodes in (160, 500, 1600, 5000, 16000):
        rows += cell("write_replace_process", nodes, 10, i)
        i += 2
    for path in ("write_batch_10_process", "write_refused_batch_10_process", "write_dryrun_batch_10_process"):
        rows += cell(path, 16000, 10, i)
        i += 2
    for k in (1, 100):
        rows += cell(f"write_batch_{k}_process", 16000, 10, i)
        i += 2
    return dataset_of(rows)


def by_contract(sizings):
    out = {}
    for s in sizings:
        out.setdefault(s.contract, []).append(s)
    return out


def test_the_pooled_spread_is_the_planted_one_with_one_degree_per_cell():
    got = by_contract(sizing.size_dataset(baseline()))
    (c1,) = got["C1"]
    assert c1.cells == 5 and c1.df == 5 and c1.sd == pytest.approx(SD)
    assert c1.ucl == pytest.approx(SD * sqrt(5 / 1.1455), rel=1e-3)  # chi2(0.05, 5) = 1.1455: the upper 95 % limit, never the observed sd
    assert c1.ucl > c1.sd


def test_n_is_the_smallest_whose_half_width_meets_the_rule():
    (c1,) = by_contract(sizing.size_dataset(baseline(), c1_expected=(0.0,)))["C1"]
    x = np.log([13 * n for n in (160, 500, 1600, 5000, 16000)])  # files: 13 per node at history 10
    n10, n80 = c1.expected[0.0]
    target = 0.10 * 0.1
    assert sizing.half_width(n10, c1.ucl, x=x) <= target < sizing.half_width(n10 - 1, c1.ucl, x=x)
    assert n80 < n10  # clearing the line with 80 % power needs a wider interval than the 10 % rule allows
    assert sizing.half_width(n80, c1.ucl, x=x) <= sizing.POWER_FRACTION * 0.1 < sizing.half_width(n80 - 1, c1.ucl, x=x)


def test_a_ratio_is_sized_as_two_arms_against_the_log_margin():
    (c2b,) = by_contract(sizing.size_dataset(baseline(), ratio_expected=(1.0,)))["C2b"]
    assert c2b.cells == 3 and c2b.sd == pytest.approx(SD)
    n10, _ = c2b.expected[1.0]
    spread = c2b.ucl  # already multiplied by sqrt(2): two arms of n runs
    assert spread == pytest.approx(sqrt(2) * sizing.spread_upper_limit(SD, 3), rel=1e-6)
    target = 0.10 * log(1.10)
    assert sizing.half_width(n10, spread, kind="median") <= target < sizing.half_width(n10 - 1, spread, kind="median")


def test_c2a_x_is_the_log_op_count():
    (c2a,) = by_contract(sizing.size_dataset(baseline(), c2a_expected=(0.5,)))["C2a"]
    assert c2a.cells == 3  # batch 1, 10 and 100
    x = np.log([1, 10, 100])
    n10, _ = c2a.expected[0.5]
    assert sizing.half_width(n10, c2a.ucl, x=x) <= 0.10 * 0.5 < sizing.half_width(n10 - 1, c2a.ucl, x=x)


def test_the_table_ends_with_the_sensitivity_curve():
    text = sizing.format_sizing(sizing.size_dataset(baseline()))
    assert "C1 sensitivity" in text and "C2b" in text and "C2a" in text


def test_command_on_the_sample_prints_a_table_without_write_cells(capsys):
    assert sizing.main(["--manifest", str(STUDY / "manifest.json")]) == 0
    out = capsys.readouterr().out
    assert out.startswith("contract") and "C1" not in out.split("\n", 1)[-1]


def test_the_lines_are_the_batterys():
    assert (battery.C1_LINE, battery.C2A_LINE, battery.C2B_DELTA, battery.C6B_EPSILON) == (0.1, 1.0, 0.10, 0.10)


# --- E3: the margin rule of C10 (hold with 4 writers) and C12 (reads/s under writers) -------------
# Hand case: s4 = 0.3, s1 = 0.2, n = 10 runs per arm.
#   SE = sqrt(0.09 / 10 + 0.04 / 10) = 0.1140175
#   Welch df = (0.013)^2 / ((0.009)^2 / 9 + (0.004)^2 / 9) = 15.6804
#   t(0.95, df) = 1.74807, t(0.80, df) = 0.86515  (tabled), reach = 2.61322
#   C10: delta = exp(reach * SE) - 1 = 0.34710;  C12: delta = 1 - exp(-reach * SE) = 0.25766


def test_e3_margin_is_the_hand_computed_one():
    for contract, expected in (("C10", 0.34710), ("C12", 0.25766)):
        delta, se, df, reach = sizing.margin_delta(contract, 0.3, 0.2, 10)
        assert se == pytest.approx(0.1140175, abs=1e-7)
        assert df == pytest.approx(15.6804, abs=1e-4)
        assert reach == pytest.approx(1.74807 + 0.86515, abs=2e-5)
        assert delta == pytest.approx(expected, abs=2e-5)


def test_e3_margin_gives_80_percent_power_at_the_spreads_it_was_set_from():
    for contract in ("C10", "C12"):
        delta = sizing.margin_delta(contract, 0.3, 0.2, 10)[0]
        assert sizing.power_at(contract, delta, 0.3, 0.2, 10) == pytest.approx(0.80, abs=1e-6)


def test_e3_margin_over_its_ceiling_is_flagged_and_one_under_it_is_not():
    noisy = sizing.margin("C10", 0.3, 0.2, 10)
    assert noisy.over_ceiling and noisy.delta > battery.C10_CEILING
    quiet = sizing.margin("C12", 0.03, 0.03, 16)
    assert not quiet.over_ceiling and quiet.delta < battery.C12_CEILING
    # spreads at their upper 80 % limit leave less power than the point estimates' 0.80: the margin is the strictest, the power is the price
    assert quiet.power_at_upper_spreads < 0.80


def test_e3_rule_is_for_c10_and_c12_only():
    with pytest.raises(ValueError):
        sizing.margin_delta("C9", 0.1, 0.1, 10)


def test_margins_read_the_profile_setting_asked_for_and_nothing_else():
    """Probe P1 runs with the profile on: its margins are read with `build="on"`, and the battery's default does not mix them in."""
    from rdm_analysis import load, simulate

    spec = simulate.default_concurrency_planted()["sim_conc_effect"]
    tables = simulate.simulate_concurrency(spec, 3, runs=12, hosts=("mac",))
    from test_battery import DICTS, STUDY

    runs_on = dict(tables["runs"])
    runs_on["build_profile"] = np.array(["on"] * len(runs_on["run_id"]), dtype=object)
    columns = {"runs": runs_on, "writes": tables["writes"]}
    dicts = {"runs": DICTS["runs"], "writes": load.read_dictionary(STUDY / "data" / "dictionary.writes.json")}
    on = load.from_columns(columns, dicts)
    assert sizing.margins_of_dataset(on, ns=(8,)) == []
    got = sizing.margins_of_dataset(on, ns=(8,), build="on")
    assert {c for c, *_ in got} == {"C10", "C12"} and all(m.n == 8 for *_, m in got)


P1 = STUDY / "data" / "write_path" / "probe_p1"


@pytest.mark.parametrize(
    ("host", "contract", "nodes", "n", "published"),
    [("mac", "C10", 1600, 8, 0.071), ("mac", "C12", 16000, 8, 0.297), ("dlb2", "C12", 16000, 16, 0.098), ("bicmsi", "C12", 16000, 8, 0.069), ("bicmsi", "C10", 1600, 8, 0.056)],
)
def test_a_published_margin_of_probe_p1_is_recomputed_from_its_committed_data(host, contract, nodes, n, published):
    """The report's table of first margin estimates, from the committed runs and writes of the host (harness 2dde6a1c, one-writer arm `conc_procs_p30_wp1`)."""
    from rdm_analysis import load

    ds = load.load_dataset(P1 / host / "manifest.json", "runs")
    assert battery.reference_arm_of(ds) == "conc_procs_p30_wp1"
    got = {(c, h, k, m.n): m.delta for c, h, k, m in sizing.margins_of_dataset(ds, ns=(8, 12, 16), build="on")}
    assert got[(contract, host, nodes, n)] == pytest.approx(published, abs=5e-4)


def test_the_one_writer_arm_is_the_one_the_dataset_holds_so_the_tip_cell_is_found_too():
    from test_battery import conc_dataset

    ds, _ = conc_dataset("sim_conc_effect")
    assert battery.reference_arm_of(ds) == battery.REFERENCE_ARM == "conc_procs_p27_wp1"
