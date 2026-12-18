"""Guards of the four planned figures: what a reader relies on is read off the drawn artists, never
off pixels. Owner: analysis_figures.

Expected values come from `planted.json` (the lines) and `cells_expected.csv` (the cells), read
here with the standard library, and the scope of each figure is written out below rather than
imported from `figures`: a figure that drew its own scope could not be caught dropping a cell.
Every drawn mark carries a `gid` (`cell:`, `nodata:`, `bar:`, `reference_slope`, `reference_300`).
"""

import csv
import json
from pathlib import Path

import numpy as np
import pytest

from rdm_analysis import battery, figures, load, simulate

STUDY = Path(__file__).resolve().parents[2] / "study"
PLANTED = json.loads((STUDY / "planted.json").read_text())
LINES = PLANTED["lines"]
SEED = 2
B = 200

LOGLOG_PATHS = (
    "single_node_read", "warm_read_nochange", "write_replace_process",
    "cold_open", "warm_read_after_change", "diagnostics", "tree_rev",
)
DICTS = {
    "runs": load.read_dictionary(STUDY / "dictionary.json"),
    "stages": load.read_dictionary(STUDY / "dictionary.stages.json"),
    "throughput": load.read_dictionary(STUDY / "dictionary.throughput.json"),
}

# One cell per figure that the "hole" variant empties: its runs are all excluded.
HOLES = {
    "loglog": ("mac", "single_node_read", "1600", "10", "off"),
    "throughput": ("mac", "conc_threads_t4_w0", "16000", "10", "off"),
    "shares": ("mac", "cold_open", "16000", "10", "on"),
    "ceilings": ("mac", "ceiling_list_only", "16000", "10", "on"),
}
ABSENT_HOST = "windows"

WIDE = {
    "ceiling_list_with_meta": "warm_read_nochange",
    "ceiling_stat_by_name": "warm_read_nochange",
    "ceiling_list_bulk_attr": "warm_read_nochange",
    "ceiling_list_statx_loop": "warm_read_nochange",
    "ceiling_list_statx_uring": "warm_read_nochange",
    "ceiling_decode_value_mimalloc": "ceiling_decode_value",
}


def expected_cells():
    with open(STUDY / "cells_expected.csv", newline="") as handle:
        return [(r["host"], r["path"], r["nodes"], r["history"], r["build_profile"]) for r in csv.DictReader(handle)]


def scope(figure):
    """The pre-specified cells a figure must account for, from the file and the study's design alone."""
    out = []
    for cell in expected_cells():
        host, path, nodes, history, build = cell
        if figure == "loglog" and build == "off" and path in LOGLOG_PATHS:
            out.append(cell)
        elif figure == "throughput" and build == "off" and path.startswith("conc_") and path.endswith(("_w0", "_w1")):  # SQ3's windows; the 4-writer one is the write path's
            out.append(cell)
        elif figure == "shares" and build == "on" and nodes == "16000" and not path.startswith(("control", "ceiling")):
            out.append(cell)
        elif figure == "ceilings" and path.startswith("ceiling_"):
            out.append(cell)
    return out


def simulated_tables():
    spec = PLANTED["scenarios"]["sim_effect"]
    # The simulator plants the paths of its own model; the wide ceilings (and the 1.6k baselines they
    # add) have no planted value, so their cells carry no simulated runs and the figures must mark them.
    with open(STUDY / "cells_expected.csv", newline="") as handle:
        rows = [r for r in csv.DictReader(handle) if r["path"] not in WIDE]
    return simulate.simulate_dataset(spec, None, SEED, cells=rows)


def make(variant):
    tables = simulated_tables()
    runs = tables["runs"]
    if variant == "hole":
        runs["exclusion_reason"] = runs["exclusion_reason"].astype("<U16")
        for cell in HOLES.values():
            mask = np.ones(runs["run_id"].size, dtype=bool)
            for name, value in zip(("host", "path", "nodes", "history", "build_profile"), cell):
                column = runs[name]
                mask &= (column == value) if column.dtype.kind in "US" else (column == float(value))
            assert mask.any(), cell
            runs["excluded"][mask] = 1.0
            runs["exclusion_reason"][mask] = "load_gate"
    elif variant == "absent":
        keep = runs["host"] != ABSENT_HOST
        ids = set(runs["run_id"][keep])
        tables = {
            name: {col: values[np.isin(table["run_id"], list(ids))] for col, values in table.items()}
            for name, table in tables.items()
        }
    ds = load.from_columns(tables, DICTS, dataset_id="runs")
    return ds, battery.run_battery(ds, B=B, seed=0)


@pytest.fixture(scope="module", params=["full", "hole", "absent"])
def bundle(request):
    ds, result = make(request.param)
    return request.param, ds, result


@pytest.fixture(scope="module")
def full():
    return ("full", *make("full"))


PLOTS = {
    "loglog": "plot_latency_loglog",
    "throughput": "plot_reads_per_second",
    "shares": "plot_stage_shares",
    "ceilings": "plot_option_ceilings",
}


def draw(figure, ds, result):
    return getattr(figures, PLOTS[figure])(ds, result, label="test dataset")


def marks(fig, prefix):
    """The gids of every artist whose gid starts with `prefix`, across all axes."""
    found = []
    for ax in fig.axes:
        for artist in [*ax.lines, *ax.patches, *ax.collections, *ax.texts]:
            gid = artist.get_gid()
            if gid and gid.startswith(prefix):
                found.append((ax, artist))
    return found


def cell_of(gid):
    """`kind:host|path|nodes|history|build[|location]` as (host, path, nodes, history, build)."""
    return tuple(gid.split(":", 1)[1].split("|")[:5])


def accounted(fig):
    """Cells drawn (with data) and cells marked `no data`, by the cell key."""
    drawn = {cell_of(a.get_gid()) for _, a in [*marks(fig, "cell:"), *marks(fig, "bar:")]}
    nodata = {cell_of(a.get_gid()) for _, a in marks(fig, "nodata:")}
    return drawn, nodata


def test_loglog_draws_the_reference_slope(full):
    _, ds, result = full
    fig = draw("loglog", ds, result)
    panels = {ax for ax, _ in marks(fig, "cell:")}
    assert panels, "no panel has a drawn cell"
    for ax in panels:
        ref = [a for a in ax.lines if a.get_gid() == "reference_slope"]
        assert len(ref) == 1, "each panel with data draws exactly one reference slope"
        assert ax.get_xscale() == "log" and ax.get_yscale() == "log"
        x, y = (np.asarray(v, dtype=float) for v in ref[0].get_data())
        assert x[-1] > x[0] > 0
        slope = (np.log10(y[-1]) - np.log10(y[0])) / (np.log10(x[-1]) - np.log10(x[0]))
        assert slope == pytest.approx(LINES["slope"], abs=1e-9), "the reference line's slope in axes data is b = 0.1"
    # A5: each series is the battery's own fitted line (slope b and intercept of its slope row), not segments joining the points.
    fits = {(r.host, r.path, str(r.history), r.run_location): r for r in result.rows if r.kind == "slope" and np.isfinite(r.point)}
    drawn = [a for ax in fig.axes for a in ax.lines if (a.get_gid() or "").startswith("fit:")]
    assert drawn, "no fitted line is drawn"
    assert not any((a.get_gid() or "").startswith("series:") for ax in fig.axes for a in ax.lines), "points are not joined by segments"
    for line in drawn:
        row = fits[tuple(line.get_gid().split(":", 1)[1].split("|"))]
        x, y = (np.asarray(v, dtype=float) for v in line.get_data())
        assert (np.log(y[-1]) - np.log(y[0])) / (np.log(x[-1]) - np.log(x[0])) == pytest.approx(row.point, abs=1e-9)
        assert np.log(y[0] * 1e6) - row.point * np.log(x[0]) == pytest.approx(row.intercept, abs=1e-9)


def test_throughput_draws_the_300_line(full):
    _, ds, result = full
    fig = draw("throughput", ds, result)
    panels = {ax for ax, _ in marks(fig, "cell:")}
    assert len(panels) == 4, "threads and processes, with and without the concurrent writer"
    for ax in panels:
        ref = [a for a in ax.lines if a.get_gid() == "reference_300"]
        assert len(ref) == 1
        y = np.asarray(ref[0].get_ydata(), dtype=float)
        assert np.all(y == LINES["reads_per_s"])
        assert ax.get_yscale() == "log" or ax.get_ylim()[0] < y[0] < ax.get_ylim()[1]


@pytest.mark.parametrize("figure", sorted(PLOTS))
def test_every_cell_is_shown_in_every_figure(figure, bundle):
    variant, ds, result = bundle
    fig = draw(figure, ds, result)
    drawn, nodata = accounted(fig)
    for cell in scope(figure):
        assert cell in drawn or cell in nodata, f"{variant}: {cell} has neither a drawn series nor a 'no data' marker"
        assert not (cell in drawn and cell in nodata), f"{variant}: {cell} is both drawn and marked no data"
    if variant == "hole":
        assert HOLES[figure] in nodata and HOLES[figure] not in drawn, "an emptied cell is marked, not dropped"
    if variant == "absent":
        gone = [c for c in scope(figure) if c[0] == ABSENT_HOST]
        assert all(c in nodata and c not in drawn for c in gone), "an absent host's cells are marked"
        if not gone:  # the study does not measure this figure on that host (CI has no shares and no throughput): the figure says so
            said = " ".join(t.get_text() for t in fig.texts)
            assert "not measured on" in said and ABSENT_HOST in said.split("not measured on")[1], "a host with no cell here is named, not given an empty panel"


def test_stage_shares_stack_to_one(full):
    _, ds, result = full
    fig = draw("shares", ds, result)
    bars = {}
    for _, patch in marks(fig, "bar:"):
        bars.setdefault(patch.get_gid(), []).append(patch.get_height())
    drawn = {cell_of(g) for g in bars}
    assert len(bars) >= 12, "at least one bar per host and history"
    assert drawn <= set(scope("shares"))
    for gid, heights in bars.items():
        assert sum(heights) == pytest.approx(1.0, abs=1e-6), f"{gid}: the stack is {sum(heights)}"


def test_wide_ceilings_have_a_today_path():
    """The metadata ceilings are drawn against the warm read, the allocator against the Value decode."""
    paths = {path for _, path, *_ in expected_cells()}
    for ceiling, today in WIDE.items():
        assert ceiling in paths, f"{ceiling} is not an expected cell"
        assert figures.TODAY[ceiling] == today, ceiling
        assert today in paths, f"{ceiling}'s today path {today} is not an expected cell"
    # Every ceiling of the grid has one, so a new cell cannot reach the figure without a baseline.
    assert {p for p in paths if p.startswith("ceiling_")} <= set(figures.TODAY)


def test_ceiling_panels_hold_one_size_each(full):
    """The wide ceilings are measured at 1.6k as well: a panel titled with one size draws only that size."""
    _, ds, result = full
    fig = draw("ceilings", ds, result)
    sizes = {(c[2], c[3]) for c in scope("ceilings")}
    titles = sorted(ax.get_title(loc="left") for ax in fig.axes if ax.get_title(loc="left"))
    assert len(titles) == len(sizes), titles
    for ax in fig.axes:
        title = ax.get_title(loc="left")
        for a in [*ax.lines, *ax.collections, *ax.texts]:
            gid = a.get_gid()
            if gid and gid.startswith(("cell:", "nodata:")):
                nodes, history = cell_of(gid)[2:4]
                assert title == f"{history}x history, {int(nodes) / 1000:g}k nodes", (title, gid)
