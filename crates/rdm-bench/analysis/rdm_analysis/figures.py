"""The four planned figures of the study (R01, Part 1). Owner: analysis_figures.

Each `plot_*` takes a loaded `Dataset` and the `BatteryResult` of `battery.run_battery` on it, and
returns a matplotlib `Figure`: it reads data only through `load` and `battery`. Every
pre-specified cell of `cells_expected.csv` that a figure covers is drawn or carries an explicit
"no data" marker (a cross), so a null never vanishes. Marks carry a `gid` (`cell:`, `nodata:`,
`bar:`, `reference_slope`, `reference_300`) so tests and readers can find them without pixels.

`render_all(origin, out)` writes the four PNGs of one dataset. `origin` names a dataset
(`simulated`, `simulated-null`, `simulated-robust`, `pilot`) or is the path of any manifest, which
is how the findings report points it at real data and at `study/figures/real/`.
"""

from __future__ import annotations

import argparse
import re
import zlib
from pathlib import Path

import matplotlib as mpl
import numpy as np
from matplotlib.figure import Figure
from matplotlib.lines import Line2D

from rdm_analysis import battery, load

# The palette of the dataviz skill's reference instance (validated, light surface), in its fixed slot order.
SERIES = ["#257de0", "#f47230", "#00b894", "#f2a600", "#ee7fac", "#008a17", "#6a4ce2", "#ec4647"]
INK, INK2, GRID, AXIS = "#191919", "#666666", "#e7e7e7", "#c2c2c2"
OTHER, UNATTRIBUTED = "#9c9c9c", "#e0e0e0"
RC = {
    "font.family": "sans-serif", "font.size": 8, "axes.edgecolor": AXIS, "axes.labelcolor": INK2,
    "xtick.color": INK2, "ytick.color": INK2, "text.color": INK, "axes.titlesize": 8.5,
    "axes.titlecolor": INK, "axes.grid": True, "grid.color": GRID, "grid.linewidth": 0.6,
    "axes.axisbelow": True, "figure.facecolor": "white", "axes.facecolor": "white",
}

LOGLOG_PATHS = (
    "single_node_read", "warm_read_nochange", "write_replace_process",
    "cold_open", "warm_read_after_change", "diagnostics", "tree_rev",
)
FIGURE_FILES = ("latency_loglog.png", "reads_per_s.png", "stage_shares_16k.png", "option_ceilings.png")
# The path each P3 ceiling is an option's most gain on: what "today's cost" means beside it.
TODAY = {
    "ceiling_list_only": "warm_read_nochange",
    "ceiling_list_stat_nodes": "warm_read_nochange",
    "ceiling_read_no_revalidate": "warm_read_nochange",
    "ceiling_decode_typed": "cold_open",
    "ceiling_decode_value": "cold_open",
    "ceiling_digest": "cold_open",
    # The wide ceilings (cells_ceilings_wide): metadata beside the warm read it would revalidate for,
    # the allocator beside the Value decode it changes.
    "ceiling_list_with_meta": "warm_read_nochange",
    "ceiling_stat_by_name": "warm_read_nochange",
    "ceiling_list_bulk_attr": "warm_read_nochange",
    "ceiling_list_statx_loop": "warm_read_nochange",
    "ceiling_list_statx_uring": "warm_read_nochange",
    "ceiling_decode_value_mimalloc": "ceiling_decode_value",
    "ceiling_rev_one_encode": "tree_rev",
    "ceiling_rev_two_encodes": "tree_rev",
    # The redesign's three (ceilings_redesign): B's read against the warm read it would stop revalidating, the reverse
    # index against the read after one change that rebuilds it, the one-pass plan against the 10-op batch that applies it.
    "ceiling_read_unchecked": "warm_read_nochange",
    "ceiling_reverse_index_incremental": "warm_read_after_change",
    "ceiling_plan_batch": "write_batch_10_process",
}
STAGE_SLOTS = 7  # the eighth hue is never generated: the rest fold into "other stages"
DATASETS = {
    "simulated": "manifest.sim_effect.json",
    "simulated-effect": "manifest.sim_effect.json",
    "simulated-null": "manifest.sim_null.json",
    "simulated-robust": "manifest.sim_robust.json",
    "pilot": "data/pilot/manifest.json",
}
# The SQ3 windows: threads or processes, with no writer or one. `conc_procs_p30_w4` is the write path's (C8), not a panel of this figure.
_CONC = re.compile(r"conc_(threads_t|procs_p)(\d+)_w([01])")


class _Hosts:
    """Hosts in the order of the expected cells, one colour each for the whole run; the OS from the data."""

    def __init__(self, ds, expected):
        self.order = list(dict.fromkeys(c[0] for c in expected))
        if len(self.order) > len(SERIES):
            raise ValueError(f"{len(self.order)} hosts: more than the {len(SERIES)} categorical hues")
        host, os_ = ds.runs["host"], ds.runs["os"]
        self.os = {h: (str(os_[host == h][0]) if np.any(host == h) else "?") for h in self.order}

    def color(self, host):
        return SERIES[self.order.index(host)]

    def label(self, host):
        return f"{host} ({self.os[host]})"

    def slot(self, host):
        """Height of the host's `no data` crosses, in axes fractions, so crosses of two hosts never overlap."""
        return 0.03 + 0.045 * self.order.index(host)

    def handles(self, *extra):
        out = [Line2D([], [], color=self.color(h), marker="o", ms=4, lw=1.2, label=self.label(h)) for h in self.order]
        return out + list(extra)


def _expected(expected):
    """Cells as text tuples `(host, path, nodes, history, build_profile)`, as in `cells_expected.csv`."""
    rows = load.read_expected() if expected is None else list(expected)
    return [(r["host"], r["path"], str(r["nodes"]), str(r["history"]), r["build_profile"]) for r in rows]


def _gid(kind, *key):
    return f"{kind}:" + "|".join(str(k) for k in key)


def _locations(ds, host):
    seen = ds.runs["run_location"][ds.runs["host"] == host]
    return sorted({str(v) for v in seen}) or ["default"]


def _unmeasured(hosts, cells):
    """The hosts that have no cell in this figure, as a subtitle clause: a host the study does not measure here is said so, never given an empty panel."""
    present = {c[0] for c in cells}
    missing = [h for h in hosts.order if h not in present]
    return f"; not measured on: {', '.join(missing)}" if missing else ""


def _frame(fig, title, subtitle, label, handles, unmeasured=""):
    fig.suptitle(title, x=0.01, y=0.995, ha="left", fontsize=11, color=INK)
    fig.text(0.01, 0.966, subtitle + unmeasured, ha="left", fontsize=8, color=INK2)
    fig.text(0.01, 0.004, f"dataset: {label}", ha="left", va="bottom", fontsize=7, color=INK2)
    fig.legend(handles=handles, loc="upper left", ncol=min(len(handles), 9), fontsize=7, frameon=False, bbox_to_anchor=(0.005, 0.952))


def _nodata_handle():
    return Line2D([], [], color=INK2, marker="x", ls="", ms=5, label="no data")


def _mark_nodata(ax, transform, x, y, gid):
    (mark,) = ax.plot([x], [y], marker="x", ls="", ms=5, mew=1.4, color=INK2, transform=transform, clip_on=False)
    mark.set_gid(gid)


def _style(ax):
    for side in ("top", "right"):
        ax.spines[side].set_visible(False)
    ax.tick_params(labelsize=6.5, length=2)


def _grid(n, cols):
    """Rows needed for `n` panels in `cols` columns."""
    return -(-n // cols)


# ---------------------------------------------------------------------------------------------
# Figure 1: latency against files, log-log
# ---------------------------------------------------------------------------------------------


def _files_of(ds):
    """`files` of each (nodes, history), with the ratio per history as a fallback for a size no run reached."""
    runs = ds.runs
    table = {(int(a), int(b)): float(c) for a, b, c in zip(runs["nodes"], runs["history"], runs["files"])}
    ratio = {}
    for h in {int(v) for v in runs["history"]}:
        sel = runs["history"] == h
        ratio[h] = float(np.median(runs["files"][sel] / runs["nodes"][sel]))
    return lambda n, h: table.get((int(n), int(h)), int(n) * ratio.get(int(h), 1.0))


def plot_latency_loglog(ds, result, *, expected=None, label="") -> Figure:
    """Median latency against files per path and history, one series per host, the b = 0.1 slope drawn."""
    cells = [c for c in _expected(expected) if c[4] == "off" and c[1] in LOGLOG_PATHS]
    hosts = _Hosts(ds, _expected(expected))
    files = _files_of(ds)
    medians = {(r.host, r.path, str(r.nodes), str(r.history), r.run_location): r for r in result.rows if r.kind == "median"}
    slopes = {(r.host, r.path, str(r.history), r.run_location): r for r in result.rows if r.kind == "slope"}
    panels = [(p, h) for p in LOGLOG_PATHS for h in ("1", "10") if any(c[1] == p and c[3] == h for c in cells)]
    cols = 4
    with mpl.rc_context(RC):
        fig = Figure(figsize=(16, 3.0 * _grid(len(panels), cols) + 0.9), layout="constrained")
        axes = fig.subplots(_grid(len(panels), cols), cols, squeeze=False)
        for ax in axes.flat[len(panels):]:
            ax.set_visible(False)
        for ax, (path, history) in zip(axes.flat, panels):
            mine = [c for c in cells if c[1] == path and c[3] == history]
            _loglog_panel(ax, path, history, mine, hosts, files, medians, slopes)
        fig.get_layout_engine().set(rect=(0, 0.02, 1, 0.9))
        _frame(fig, "Latency against files, log-log (SQ1, SQ2 and the exploratory paths)",
               "a point per cell: median of run medians with its 95% cluster-bootstrap interval; line: the battery's fitted slope; "
               "dashed: the b = 0.1 reference; text: b with its 90% interval", label,
               hosts.handles(Line2D([], [], color=INK2, ls="--", lw=1.2, label="b = 0.1 reference"), _nodata_handle()), unmeasured=_unmeasured(hosts, cells))
    return fig


def _loglog_panel(ax, path, history, cells, hosts, files, medians, slopes):
    ax.set_xscale("log")
    ax.set_yscale("log")
    explore = path in battery.EXPLORATORY_PATHS
    ax.set_title(f"{path}, {history}x history" + (" (exploratory)" if explore else ""), loc="left")
    drawn_x, drawn_y, notes = [], [], []
    for host in hosts.order:
        mine = sorted((c for c in cells if c[0] == host), key=lambda c: int(c[2]))
        if not mine:
            continue
        # A location the study never ran this path at (the Windows RUNNER_TEMP pass covers three paths) is not a pre-specified cell here: no cross for it.
        for loc in sorted({k[4] for k in medians if k[0] == host and k[1] == path and k[3] == history}) or ["default"]:
            xs, ys = [], []
            for _, _, nodes, _, build in mine:
                row = medians.get((host, path, nodes, history, loc))
                x = files(nodes, history)
                if row is not None and np.isfinite(row.point):
                    y, lo, hi = row.point / 1e6, row.lo / 1e6, row.hi / 1e6
                    eb = ax.errorbar([x], [y], yerr=[[y - lo], [hi - y]], fmt="o", ms=3.2, lw=1.0, capsize=0,
                                     color=hosts.color(host), mec="white", mew=0.5)
                    eb.lines[0].set_gid(_gid("cell", host, path, nodes, history, build, loc))
                    xs.append(x)
                    ys.append(y)
                elif loc != "runner_temp":  # the Defender pass runs only the ci_defender cells: its other sizes are not pre-specified, so no cross
                    _mark_nodata(ax, ax.get_xaxis_transform(), x, hosts.slot(host), _gid("nodata", host, path, nodes, history, build, loc))
            fit = slopes.get((host, path, history, loc))
            if xs:
                drawn_x += xs
                drawn_y += ys
                if fit is not None and np.isfinite(fit.point) and np.isfinite(fit.intercept):
                    # A5: the battery's own fitted line (its slope b and intercept), not segments joining the points.
                    fx = np.array([min(xs), max(xs)])
                    (series,) = ax.plot(fx, np.exp(fit.intercept + fit.point * np.log(fx)) / 1e6, lw=1.0,
                                        color=hosts.color(host), ls="-" if loc == "default" else ":")
                    series.set_gid(_gid("fit", host, path, history, loc))
            who = host if loc == "default" else f"{host}/{loc}"
            have = fit is not None and np.isfinite(fit.point)
            notes.append(f"{who}  b = {fit.point:.2f} [{fit.lo:.2f}, {fit.hi:.2f}]" if have else f"{who}  b: no data")
    if drawn_x:
        x0, x1 = min(drawn_x), max(drawn_x)
        y0 = min(y for x, y in zip(drawn_x, drawn_y) if x == x0)
        (ref,) = ax.plot([x0, x1], [y0, y0 * (x1 / x0) ** battery.LINES["SQ1"]], ls="--", lw=1.2, color=INK2)
        ref.set_gid("reference_slope")
    lo, hi = ax.get_ylim()
    ax.set_ylim(lo, hi * (hi / lo) ** 0.5)  # headroom for the fitted slopes, so the text never covers a series
    ax.text(0.02, 0.97, "\n".join(notes), transform=ax.transAxes, va="top", ha="left", fontsize=6, color=INK2)
    ax.set_xlabel("files", fontsize=7)
    ax.set_ylabel("median latency, ms", fontsize=7)
    _style(ax)


# ---------------------------------------------------------------------------------------------
# Figure 2: reads per second against T and P
# ---------------------------------------------------------------------------------------------


def plot_reads_per_second(ds, result, *, expected=None, label="") -> Figure:
    """Median reads/s with its one-sided 95% bounds against threads T and processes P, with the 300 reads/s line."""
    cells = [c for c in _expected(expected) if c[4] == "off" and _CONC.fullmatch(c[1])]
    hosts = _Hosts(ds, _expected(expected))
    index = ds.cells()
    target = battery.LINES["SQ3"]
    with mpl.rc_context(RC):
        fig = Figure(figsize=(11, 8), layout="constrained")
        axes = fig.subplots(2, 2, squeeze=False)
        for r, kind in enumerate(("threads_t", "procs_p")):
            for w in (0, 1):
                mine = [c for c in cells if _CONC.fullmatch(c[1]).group(1) == kind and int(_CONC.fullmatch(c[1]).group(3)) == w]
                _throughput_panel(axes[r][w], kind, w, mine, hosts, ds, result, index, target)
        fig.get_layout_engine().set(rect=(0, 0.02, 1, 0.9))
        _frame(fig, "Reads per second against threads T and processes P (SQ3)",
               "median of run reads/s with its one-sided 95% bounds; a concurrent writer in the right-hand panels", label,
               hosts.handles(Line2D([], [], color=INK2, ls="--", lw=1.2, label=f"{target:g} reads/s"), _nodata_handle()), unmeasured=_unmeasured(hosts, cells))
    return fig


def _throughput_panel(ax, kind, writer, cells, hosts, ds, result, index, target):
    unit = "threads T" if kind == "threads_t" else "processes P"
    ax.set_xscale("log")
    ax.set_yscale("symlog", linthresh=0.1)  # a fleet that completed no read is 0 reads/s: a measurement, so it is drawn, not lost off a log axis
    ax.set_title(f"{unit}, {'with' if writer else 'without'} a concurrent writer", loc="left")
    levels = sorted({int(_CONC.fullmatch(c[1]).group(2)) for c in cells})
    for host in hosts.order:
        shift = 1.0 + 0.05 * (hosts.order.index(host) - (len(hosts.order) - 1) / 2)
        for _, path, nodes, history, build in (c for c in cells if c[0] == host):
            x = int(_CONC.fullmatch(path).group(2))
            for loc in _locations(ds, host):
                rows = index.get((host, path, int(nodes), int(history), build, loc))
                values = None if rows is None else ds.runs["reads_per_s"][rows]
                if values is None or not np.isfinite(values).all():
                    _mark_nodata(ax, ax.get_xaxis_transform(), x * shift, hosts.slot(host), _gid("nodata", host, path, nodes, history, build, loc))
                    continue
                rng = [result.seed, zlib.crc32("|".join((host, path, nodes, history, build, loc)).encode())]
                est = battery.throughput_bound(values, ds.cluster[rows], B=result.B, rng=rng)
                eb = ax.errorbar([x * shift], [est.point], yerr=[[est.point - est.lo], [est.hi - est.point]], fmt="o", ms=3.8,
                                 lw=1.1, capsize=0, color=hosts.color(host), mec="white", mew=0.5)
                eb.lines[0].set_gid(_gid("cell", host, path, nodes, history, build, loc))
    ref = ax.axhline(target, ls="--", lw=1.2, color=INK2)
    ref.set_gid("reference_300")
    ax.set_xticks(levels, [str(v) for v in levels])
    ax.minorticks_off()
    ax.set_xlabel(unit, fontsize=7)
    ax.set_ylabel("reads per second", fontsize=7)
    _style(ax)


# ---------------------------------------------------------------------------------------------
# Figure 3: stacked exclusive stage shares at 16k
# ---------------------------------------------------------------------------------------------


def plot_stage_shares(ds, result, *, expected=None, label="") -> Figure:
    """Stacked exclusive shares of the wall time at 16k nodes, a bar per host and history, a panel per path."""
    cells = [c for c in _expected(expected) if c[4] == "on" and c[2] == str(battery.SHARE_NODES)
             and not c[1].startswith(("control", "ceiling"))]
    hosts = _Hosts(ds, _expected(expected))
    rows = {(r.host, r.path, str(r.nodes), str(r.history), r.run_location): r for r in result.shares if r.labels}
    names, colors = _stage_colors(result.shares)
    paths = list(dict.fromkeys(c[1] for c in cells))
    cols = 6
    with mpl.rc_context(RC):
        fig = Figure(figsize=(18, 3.0 * _grid(len(paths), cols) + 1.4), layout="constrained")
        axes = fig.subplots(_grid(len(paths), cols), cols, squeeze=False)
        for ax in axes.flat[len(paths):]:
            ax.set_visible(False)
        for ax, path in zip(axes.flat, paths):
            _share_panel(ax, path, [c for c in cells if c[1] == path], hosts, rows, names, colors)
        fig.get_layout_engine().set(rect=(0, 0.02, 1, 0.9))
        swatches = [Line2D([], [], marker="s", ls="", ms=6, color=colors[n], label=n) for n in names]
        _frame(fig, "Exclusive stage shares of the wall time at 16k nodes (P1)",
               "a bar per host in each history group (1x, then 10x), a panel per path; segments sum to 1 and the "
               "top one is the unattributed time; ! marks a closure gap above 5%", label,
               swatches + [_nodata_handle()], unmeasured=_unmeasured(hosts, cells))
    return fig


def _stage_colors(share_rows):
    """The stages by mean share, the first `STAGE_SLOTS` each with a fixed hue, the rest folded; one map for every panel."""
    total = {}
    for r in share_rows:
        for name, value in zip(r.labels, r.point):
            if name != "unattributed":
                total[name] = total.get(name, 0.0) + float(value)
    ranked = sorted(total, key=lambda n: (-total[n], n))
    names = ranked[:STAGE_SLOTS]
    colors = {n: SERIES[i] for i, n in enumerate(names)}
    if len(ranked) > STAGE_SLOTS:
        names.append("other stages")
        colors["other stages"] = OTHER
    names.append("unattributed")
    colors["unattributed"] = UNATTRIBUTED
    return names, colors


def _share_panel(ax, path, cells, hosts, rows, names, colors):
    ax.set_title(path, loc="left")
    ax.grid(axis="x", visible=False)
    kept = set(names) - {"other stages"}
    n = len(hosts.order)
    ticks, tick_labels = [], []
    for g, history in enumerate(sorted({c[3] for c in cells}, key=int)):
        for i, host in enumerate(hosts.order):
            x = g * (n + 1) + i
            ticks.append(x)
            tick_labels.append(host)
            mine = [c for c in cells if c[0] == host and c[3] == history]
            if not mine:
                continue
            _, _, nodes, _, build = mine[0]
            locs = sorted({k[4] for k in rows if k[0] == host}) or ["default"]
            for j, loc in enumerate(locs):
                width, at = 0.8 / len(locs), x - 0.4 + 0.8 / len(locs) * (j + 0.5)
                row = rows.get((host, path, nodes, history, loc))
                if row is None:
                    _mark_nodata(ax, ax.transData, at, 0.5, _gid("nodata", host, path, nodes, history, build, loc))
                    continue
                _stack(ax, at, width, row, names, kept, colors, _gid("bar", host, path, nodes, history, build, loc))
        ax.text(g * (n + 1) + (n - 1) / 2, 1.08, f"{history}x history", ha="center", va="bottom", fontsize=6.5, color=INK2)
    ax.set_xticks(ticks, tick_labels, rotation=90, fontsize=5.5)
    ax.set_ylim(0, 1)
    ax.set_ylabel("share of wall time", fontsize=7)
    _style(ax)


def _stack(ax, at, width, row, names, kept, colors, gid):
    values = dict(zip(row.labels, row.point))
    folded = sum(v for k, v in values.items() if k not in kept)
    bottom = 0.0
    for name in names:
        height = folded if name == "other stages" else values.get(name, 0.0)
        if name == "other stages" and not folded:
            continue
        bar = ax.bar([at], [height], width, bottom=bottom, color=colors[name], edgecolor="white", linewidth=0.6)
        bar.patches[0].set_gid(gid)
        bottom += height
    if not row.closure_ok:
        ax.text(at, 1.01, "!", ha="center", va="bottom", fontsize=7, color=INK, clip_on=False)


# ---------------------------------------------------------------------------------------------
# Figure 4: the P3 option ceilings beside today's cost
# ---------------------------------------------------------------------------------------------


def plot_option_ceilings(ds, result, *, expected=None, label="") -> Figure:
    """Latency of each P3 ceiling (filled) beside the path it targets today (open); 2x or more is worth a cost."""
    cells = [c for c in _expected(expected) if c[1].startswith("ceiling_")]
    hosts = _Hosts(ds, _expected(expected))
    modes = list(dict.fromkeys(c[1] for c in cells))
    # One panel per size and history: the wide ceilings are also measured at 1.6k, and a panel titled
    # "16k nodes" must not hold a 1.6k dot.
    sizes = sorted({(c[2], c[3]) for c in cells}, key=lambda s: (int(s[0]), int(s[1])))
    with mpl.rc_context(RC):
        fig = Figure(figsize=(6.5 * len(sizes), 0.62 * len(modes) + 2.6), layout="constrained")
        axes = fig.subplots(1, len(sizes), squeeze=False, sharey=True)
        for ax, (nodes, history) in zip(axes[0], sizes):
            _ceiling_panel(ax, nodes, history, modes, [c for c in cells if (c[2], c[3]) == (nodes, history)], hosts, ds, result)
        fig.get_layout_engine().set(rect=(0, 0.02, 1, 0.9))
        _frame(fig, "Option ceilings (P3) beside today's cost",
               "filled: the ceiling of each option; open: today's path it targets; an option is worth its cost "
               "at 2x or more, a filled dot at or left of half the open one", label,
               hosts.handles(Line2D([], [], color=INK2, marker="o", mfc="white", ls="", ms=4.5, label="today's path"), _nodata_handle()), unmeasured=_unmeasured(hosts, cells))
    return fig


def _ceiling_panel(ax, nodes_label, history, modes, cells, hosts, ds, result):
    index = ds.cells()
    offsets = np.linspace(-0.3, 0.3, len(hosts.order))
    ax.set_xscale("log")
    ax.set_title(f"{history}x history, {int(nodes_label) / 1000:g}k nodes", loc="left")
    for row, mode in enumerate(modes):
        for host in hosts.order:
            y = row + offsets[hosts.order.index(host)]
            for cell in (c for c in cells if c[0] == host and c[1] == mode):
                _, path, nodes, _, build = cell
                for loc in _locations(ds, host):
                    key = (host, path, nodes, history, build)
                    ceiling = _median_of(ds, result, key, loc, None)
                    if ceiling is None:
                        _mark_nodata(ax, ax.get_yaxis_transform(), 0.02, y, _gid("nodata", *cell, loc))
                        continue
                    base = index.get((host, TODAY[mode], int(nodes), int(history), build, loc))
                    today = None if base is None else _median_of(ds, result, (host, TODAY[mode], nodes, history, build), loc, base)
                    color = hosts.color(host)
                    if today is not None:
                        ax.plot([today.point / 1e6, ceiling.point / 1e6], [y, y], color=color, lw=0.8, alpha=0.5)
                        ax.plot([today.point / 1e6], [y], marker="o", ms=4.5, mfc="white", mec=color, mew=1.1, ls="")
                    xerr = [[(ceiling.point - ceiling.lo) / 1e6], [(ceiling.hi - ceiling.point) / 1e6]]
                    eb = ax.errorbar([ceiling.point / 1e6], [y], xerr=xerr, fmt="o", ms=4.2, lw=1.0, capsize=0,
                                     color=color, mec="white", mew=0.5)
                    eb.lines[0].set_gid(_gid("cell", *cell, loc))
    ax.set_yticks(range(len(modes)), [f"{m.removeprefix('ceiling_')}  (vs {TODAY[m]})" for m in modes], fontsize=6.5)
    ax.invert_yaxis()
    ax.grid(axis="y", visible=False)
    ax.set_xlabel("median latency, ms", fontsize=7)
    _style(ax)


def _median_of(ds, result, key, loc, rows):
    """Median of the kept runs' median_ns of one cell with its 95% interval; None when there is nothing to read.

    `rows` are the kept-run indices of a cell of `ds.cells()`; without them the cell is a ceiling cell, which
    `ds.cells()` leaves out, and its rows are selected here.
    """
    host, path, nodes, history, build = key
    runs = ds.runs
    if rows is None:
        mask = ((runs["host"] == host) & (runs["path"] == path) & (runs["nodes"] == int(nodes))
                & (runs["history"] == int(history)) & (runs["build_profile"] == build) & (runs["run_location"] == loc)
                & (runs["ceiling_mode"] != "none"))
        rows = np.flatnonzero(mask)
    values = runs["median_ns"][rows]
    if rows.size == 0 or not np.isfinite(values).all() or np.any(values <= 0):
        return None
    rng = [result.seed, zlib.crc32("|".join((host, path, str(nodes), str(history), build, loc, "median")).encode())]
    return battery.median_ci(values, ds.cluster[rows], B=result.B, rng=rng)


# ---------------------------------------------------------------------------------------------
# The command
# ---------------------------------------------------------------------------------------------


def _manifest(origin: str) -> Path:
    if origin in DATASETS:
        return load.STUDY / DATASETS[origin]
    path = Path(origin)
    if path.is_file():
        return path
    raise SystemExit(f"origin {origin!r} is neither one of {sorted(DATASETS)} nor a manifest file")


def render_all(origin: str, out: str | Path, *, B: int = 2000, seed: int = 0) -> list[Path]:
    """Load one dataset, run the battery once, and write the four figures into `out`; returns their paths."""
    manifest = _manifest(origin)
    ds = load.load_dataset(manifest)
    result = battery.run_battery(ds, B=B, seed=seed)
    label = f"{manifest.parent.name}/{manifest.name}, id {ds.dataset_id}, origin {ds.origin}, B = {B}, seed = {seed}"
    out = Path(out)
    out.mkdir(parents=True, exist_ok=True)
    plots = (plot_latency_loglog, plot_reads_per_second, plot_stage_shares, plot_option_ceilings)
    written = []
    for name, plot in zip(FIGURE_FILES, plots):
        target = out / name
        plot(ds, result, label=label).savefig(target, dpi=130)
        written.append(target)
    return written


def main(argv=None) -> int:
    """Render the four planned figures of one dataset."""
    parser = argparse.ArgumentParser(prog="python -m rdm_analysis.figures", description=main.__doc__)
    parser.add_argument("--origin", default="simulated", help=f"{', '.join(DATASETS)}, or the path of a manifest")
    parser.add_argument("--out", type=Path, default=load.STUDY / "figures")
    parser.add_argument("--B", type=int, default=2000, help="bootstrap resamples")
    parser.add_argument("--seed", type=int, default=0)
    args = parser.parse_args(argv)
    for path in render_all(args.origin, args.out, B=args.B, seed=args.seed):
        print(path)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
