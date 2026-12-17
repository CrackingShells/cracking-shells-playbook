"""Guards of the write-path sizing entry point: n per cell from a baseline manifest, at the agreed lines.

The data are two-run cells whose log medians sit at `m -+ d`, so a cell's sample sd is `d sqrt(2)` exactly and
the pooled one is the same: every number below is read off that by hand. Owner: analysis_truth.
"""

from math import log, sqrt
from pathlib import Path

import numpy as np
import pytest
from test_battery import dataset_of, run_row

from rdm_analysis import battery, sizing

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
