"""The write-path figures draw every row of a judgement, the stage stacks draw every version, and nothing is dropped. Owner: analysis_truth."""

import numpy as np
from rdm_analysis import battery, write_figures


def gids(fig):
    out = set()
    for ax in fig.axes:
        out |= {a.get_gid() for a in [*ax.lines, *ax.collections, *ax.patches] if a.get_gid()}
    return out


def test_every_row_of_the_judgement_is_a_mark():
    ds = write_figures._simulated("sim_write_null", 1, 0.0944)
    result = battery.judge_write_path(ds, B=200, seed=1)
    drawn = gids(write_figures.plot_write_slopes(result)) | gids(write_figures.plot_write_ratios(result))
    for r in result.rows:
        kind = "cell" if np.isfinite(r.lo) else "nodata"
        assert f"{kind}:{r.contract}:{write_figures._label(r)}" in drawn, r


def test_the_stage_stacks_have_a_bar_per_version_and_host():
    versions = {label: write_figures.stage_medians(write_figures._simulated("sim_write_null", 1, 0.0944, stage_t=t)) for label, t in write_figures.VERSIONS}
    assert all(set(v) == {"mac", "dlb2", "bicmsi"} for v in versions.values())
    fig = write_figures.plot_stage_stacks(versions, "t")
    bars = {g for g in gids(fig) if g.startswith("bar:")}
    assert {(g.split(":")[1], g.split(":")[2]) for g in bars} == {(h, v) for h in ("mac", "dlb2", "bicmsi") for v in versions}
    # the blend moves time out of load_file.stat (0.4 of today's weights, 0.08 after): the first stage shrinks
    first = [v["mac"]["load_file.stat"] for v in versions.values()]
    assert first[0] > first[1] > first[2]
