"""The figures R01 section 9.3 pre-specifies for the write path, rendered on the simulations first. Owner: analysis_truth.

Four figures, each reading data only through `load` and `battery`, every row drawn (a null, an inconclusive
cell and a failure are marks like the rest, never left out):

- `write_slopes`: the C1 and C2(a) slope intervals against their lines, per host and cell;
- `write_ratios`: the C2(b) non-inferiority and C6(b) equivalence intervals against their margins, and the
  C6(a) medians against D4;
- `stage_stacks_versions`: stacked stages per host for baseline, after A and after B;
- `stage_stacks_progress`: the same stack, one column per leaf merge (the per-leaf progress column).

Until the write path has measured anything, the stage versions are the placeholder blend of
`simulate.write_stage_weights` and the columns are labelled so. `render_all(out)` writes them for the null
and the effect scenario.
"""

from __future__ import annotations

import argparse
from pathlib import Path

import matplotlib as mpl
import matplotlib.ticker
import numpy as np
from matplotlib.figure import Figure
from matplotlib.lines import Line2D

from rdm_analysis import battery, figures, load, simulate
from rdm_analysis.battery import Outcome, WritePathResult

COLORS = {Outcome.SUPPORT: "#00b894", Outcome.EVIDENCE_AGAINST: "#ec4647", Outcome.INCONCLUSIVE: "#f2a600"}
VERSIONS = (("baseline", 0.0), ("after A (placeholder, halfway)", 0.5), ("after B", 1.0))
PROGRESS = tuple((f"merge {i}", i / 4) for i in range(5))
STAGE_CELL = ("write_replace_process", 16000, 10, "on")


def _legend(fig, handles):
    fig.legend(handles=handles, loc="outside lower center", ncol=len(handles), frameon=False, fontsize=7)


def _outcome_handles():
    return [Line2D([], [], marker="o", ls="", color=c, label=o.value.replace("_", " ")) for o, c in COLORS.items()]


def _label(r) -> str:
    where = f"n{r.nodes}" if r.nodes else "all sizes"
    return f"{r.host} {r.cell.split(' ')[0]} h{r.history or '10 vs 1'} {where}"


def _forest(ax, rows, line, line_lo=None, log=False):
    for y, r in enumerate(rows):
        color = COLORS[r.outcome]
        if np.isfinite(r.lo):
            ax.hlines(y, r.lo, r.hi, color=color, lw=1.4, gid=f"cell:{r.contract}:{_label(r)}")
            ax.plot([r.point], [y], "o", ms=3.2, color=color, gid=f"point:{r.contract}:{_label(r)}")
        else:  # a cell with no interval is a cross, not a missing row
            ax.plot([line], [y], "x", ms=5, color=color, gid=f"nodata:{r.contract}:{_label(r)}")
    ax.axvline(line, color=figures.INK, lw=1.0, ls="--", gid="line")
    if line_lo is not None:
        ax.axvline(line_lo, color=figures.INK, lw=1.0, ls="--", gid="line_lo")
    ax.set_yticks(range(len(rows)), [_label(r) for r in rows], fontsize=5)
    ax.invert_yaxis()
    ax.grid(axis="y", visible=False)
    if log:
        ax.set_xscale("log")
        ax.xaxis.set_minor_formatter(mpl.ticker.NullFormatter())


def plot_write_slopes(result: WritePathResult, label: str = "") -> Figure:
    with mpl.rc_context(figures.RC):
        fig = Figure(figsize=(13, 7), layout="constrained")
        for ax, contract, line, name in zip(fig.subplots(1, 2, width_ratios=[3, 1]), ("C1", "C2a"), (battery.C1_LINE, battery.C2A_LINE),
                                            ("C1: slope of write cost on log files (line 0.1)", "C2(a): slope of batch cost on log op count (line 1)")):
            _forest(ax, [r for r in result.rows if r.contract == contract], line)
            ax.set_title(name)
            ax.set_xlabel("slope, 90 % interval (upper end = one-sided 95 % bound)")
        fig.suptitle(label, fontsize=7, color=figures.INK2)
        _legend(fig, _outcome_handles())
    return fig


def plot_write_ratios(result: WritePathResult, label: str = "") -> Figure:
    with mpl.rc_context(figures.RC):
        fig = Figure(figsize=(13, 7), layout="constrained")
        axes = fig.subplots(1, 3, width_ratios=[2, 2, 2])
        specs = (("C2b", "C2(b): refusal or dry run over accepted batch (margin 1.10)", battery.C2B_DELTA + 1.0, None, True),
                 ("C6b", "C6(b): projection, history 10 over 1 (within +-10 %)", 1.0 + battery.C6B_EPSILON, 1.0 / (1.0 + battery.C6B_EPSILON), True),
                 ("C6a", "C6(a): projection median, ns (D4 5 ms Linux and Mac, 50 ms Windows)", None, None, True))
        for ax, (contract, title, line, line_lo, log) in zip(axes, specs):
            rows = [r for r in result.rows if r.contract == contract]
            if contract == "C6a":
                for y, r in enumerate(rows):
                    ax.axvline(r.line, color=figures.INK, lw=0.5, ls=":")
                _forest(ax, rows, rows[0].line if rows else 1.0, log=log)
            else:
                _forest(ax, rows, line, line_lo, log=log)
            ax.set_title(title, fontsize=7)
        fig.suptitle(label, fontsize=7, color=figures.INK2)
        _legend(fig, _outcome_handles())
    return fig


def stage_medians(ds: load.Dataset) -> dict[str, dict[str, float]]:
    """Per host, the median exclusive time of each span in the profiled stage cell (`STAGE_CELL`), in ns."""
    names, matrix = battery._span_matrix(ds)
    host_of = {}
    for (host, path, nodes, history, build, _), rows in ds.cells().items():
        if (path, nodes, history, build) == STAGE_CELL:
            host_of[host] = {str(n): float(np.median(matrix[rows, i])) for i, n in enumerate(names)}
    return host_of


def plot_stage_stacks(versions: dict[str, dict[str, dict[str, float]]], title: str, label: str = "") -> Figure:
    """One panel per host, one stacked bar per version: the median exclusive ns of each stage, largest seven named."""
    hosts = sorted({h for v in versions.values() for h in v})
    totals: dict[str, float] = {}
    for v in versions.values():
        for stages in v.values():
            for stage, ns in stages.items():
                totals[stage] = totals.get(stage, 0.0) + ns
    kept = sorted(totals, key=totals.get, reverse=True)[: figures.STAGE_SLOTS]
    colors = dict(zip(kept, figures.SERIES))
    with mpl.rc_context(figures.RC):
        fig = Figure(figsize=(3.4 * len(hosts) + 1, 5), layout="constrained")
        for ax, host in zip(np.atleast_1d(fig.subplots(1, len(hosts), sharey=False)), hosts):
            for x, (name, per_host) in enumerate(versions.items()):
                stages = per_host.get(host)
                if stages is None:
                    ax.plot([x], [0], "x", color=figures.INK2, gid=f"nodata:{host}:{name}")
                    continue
                bottom = 0.0
                for stage in [*kept, "other stages"]:
                    ns = stages.get(stage, 0.0) if stage != "other stages" else sum(v for k, v in stages.items() if k not in kept)
                    ax.bar(x, ns / 1e6, bottom=bottom, width=0.7, color=colors.get(stage, figures.OTHER), gid=f"bar:{host}:{name}:{stage}")
                    bottom += ns / 1e6
            ax.set_xticks(range(len(versions)), list(versions), rotation=30, ha="right", fontsize=6)
            ax.set_title(host)
            ax.set_ylabel("median exclusive time per write, ms")
        handles = [Line2D([], [], marker="s", ls="", color=colors.get(s, figures.OTHER), label=s) for s in [*kept, "other stages"]]
        fig.suptitle(f"{title}: write_replace_process, 16k nodes x history 10, profile on\n{label}", fontsize=7, color=figures.INK2)
        fig.legend(handles=handles, loc="outside right center", frameon=False, fontsize=6)
    return fig


def _simulated(scenario: str, seed: int, spread: float, stage_t: float | None = None) -> load.Dataset:
    spec = simulate.default_write_planted()[scenario]
    if stage_t is not None:
        spec = {**spec, "stage_shares": simulate.write_scenario(scenario, c1_slope=0, c2a_slope=0.5, c2b_ratio=1, c6b_ratio=1, stage_t=stage_t)["stage_shares"]}
    tables = simulate.simulate_write(spec, spread, seed)
    dictionaries = {"runs": load.read_dictionary(load.STUDY / "dictionary.write_path.json"),
                    "stages": load.read_dictionary(load.STUDY / "dictionary.stages.json")}
    return load.from_columns({"runs": tables["runs"], "stages": tables["stages"]}, dictionaries, dataset_id=scenario)


def render_all(out: str | Path, *, spread: float = 0.0944, B: int = 2000, seed: int = 20261217) -> list[Path]:
    """Write the figures on the simulated scenarios (null and effect) and the placeholder stage versions into `out`."""
    out = Path(out)
    out.mkdir(parents=True, exist_ok=True)
    written = []
    for scenario in simulate.WRITE_SCENARIO_FILES:
        ds = _simulated(scenario, seed, spread)
        result = battery.judge_write_path(ds, B=B, seed=seed)
        label = f"{scenario} (simulated, spread {spread}, 16 runs per cell, B {B}, seed {seed}); one-sided 5 % bounds, every cell shown"
        for name, plot in (("write_slopes", plot_write_slopes), ("write_ratios", plot_write_ratios)):
            target = out / f"{name}.{scenario}.png"
            plot(result, label).savefig(target, dpi=130)
            written.append(target)
    for name, columns, title in (("stage_stacks_versions", VERSIONS, "baseline, after A, after B"), ("stage_stacks_progress", PROGRESS, "progress at each leaf merge")):
        versions = {label: stage_medians(_simulated("sim_write_null", seed, spread, stage_t=t)) for label, t in columns}
        target = out / f"{name}.png"
        plot_stage_stacks(versions, title, "simulated placeholder: stage weights blend today's store into the redesign").savefig(target, dpi=130)
        written.append(target)
    return written


def main(argv=None) -> int:
    """Render the write-path figures on the simulations."""
    parser = argparse.ArgumentParser(prog="python -m rdm_analysis.write_figures", description=main.__doc__)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--spread", type=float, default=0.0944)
    parser.add_argument("--B", type=int, default=2000)
    args = parser.parse_args(argv)
    for path in render_all(args.out, spread=args.spread, B=args.B):
        print(path)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
