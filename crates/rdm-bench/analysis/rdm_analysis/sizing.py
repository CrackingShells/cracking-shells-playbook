"""Sizing of n from the pilot's upper spread limit. Owner: analysis_battery.

R01 sets n so that, at 16k nodes, the interval half-width is at most `fraction` (10%) of the distance
from the expected value to the nearest line, using the *upper* confidence limit of the run-to-run
spread (never the pilot's observed spread or effect). The half-width is the normal approximation
`sqrt(pi / 2) * z * spread / (sqrt(n) * sqrt(Sxx))` for a slope over the sizes (Sxx of the log sizes) and
`sqrt(pi / 2) * z * spread / sqrt(n)` for a median or a throughput, the factor being the median's asymptotic
efficiency; the known-truth run (G7) checks the coverage that approximation hides. `spread` is the standard
deviation of the per-run log latency (slope) or of the per-run value (median, throughput). `n` is runs per
size, i.e. clusters per size.
"""

from __future__ import annotations

import argparse
import re
from dataclasses import dataclass
from math import ceil, exp, log, pi, sqrt
from pathlib import Path
from statistics import NormalDist
from typing import Literal, Sequence

import numpy as np
from scipy.stats import chi2

from rdm_analysis import battery, load

Kind = Literal["slope", "median", "throughput"]

# The estimators are medians (of runs, then of sizes for a slope). A median of normal data has asymptotic
# variance (pi / 2) sigma^2 / n, so the interval is wider than the mean's by sqrt(pi / 2); under heavier
# tails the factor is smaller (about 1.0 under t4) and this sizing is conservative.
MEDIAN_EFFICIENCY = sqrt(pi / 2)


def _z(p: float) -> float:
    return NormalDist().inv_cdf(p)


def _log_sizes(x: np.ndarray | None) -> np.ndarray:
    """`x` as given, or the log of the sizes the contract allows for `nodes`."""
    if x is not None:
        return np.asarray(x, dtype=np.float64)
    spec = next(v for v in load.read_dictionary(load.STUDY / "dictionary.json")["variables"] if v["name"] == "nodes")
    return np.log(np.asarray(spec["allowed_values"], dtype=np.float64))


def _sxx(x: np.ndarray) -> float:
    centred = x - x.mean()
    return float(centred @ centred)


def _standard_error(n: int, spread: float, kind: Kind, x: np.ndarray | None) -> float:
    scale = sqrt(_sxx(_log_sizes(x))) if kind == "slope" else 1.0
    return MEDIAN_EFFICIENCY * spread / (sqrt(n) * scale)


def half_width(n: int, spread: float, *, kind: Kind = "slope", x: np.ndarray | None = None, level: float = 0.90) -> float:
    """Half-width of the two-sided `level` interval at `n` runs per size."""
    return _z(1 - (1 - level) / 2) * _standard_error(n, spread, kind, x)


def spread_upper_limit(sd: float, df: int, *, level: float = 0.95) -> float:
    """Upper one-sided `level` confidence limit of a standard deviation seen on `df` degrees of freedom."""
    return float(sd * sqrt(df / chi2.ppf(1 - level, df)))


def size_runs(
    spread_ucl: float,
    expected: float,
    line: float,
    *,
    kind: Kind = "slope",
    x: np.ndarray | None = None,
    level: float = 0.90,
    fraction: float = 0.10,
) -> int:
    """Smallest runs per size (at least 2) whose half-width is at most `fraction` of |expected - line|.

    `spread_ucl` is the upper confidence limit of the per-run standard deviation: of the log of the latency
    for a slope, of the value itself for a median or a throughput.
    """
    distance = abs(expected - line)
    if distance == 0 or spread_ucl <= 0:
        raise ValueError("expected must differ from the line and the spread must be positive")
    target = fraction * distance

    def width(n: int) -> float:
        return half_width(n, spread_ucl, kind=kind, x=x, level=level)

    n = max(2, ceil((width(1) / target) ** 2))
    while width(n) > target:
        n += 1
    while n > 2 and width(n - 1) <= target:
        n -= 1
    return n


def min_detectable_slope(
    n: int,
    spread_ucl: float,
    *,
    x: np.ndarray | None = None,
    line: float = 0.1,
    level: float = 0.90,
    power: float = 0.80,
) -> float:
    """Largest true slope below `line` that the non-inferiority interval still clears with probability `power`."""
    se = _standard_error(n, spread_ucl, "slope", x)
    return line - (_z(1 - (1 - level) / 2) + _z(power)) * se


def sensitivity_curve(
    spread_ucls: Sequence[float],
    ns: Sequence[int],
    *,
    x: np.ndarray | None = None,
    line: float = 0.1,
    level: float = 0.90,
    power: float = 0.80,
) -> dict[str, np.ndarray]:
    """Half-width and minimum detectable slope for each spread (rows) and n (columns)."""
    spreads = np.asarray(spread_ucls, dtype=np.float64)
    runs = np.asarray(ns, dtype=np.int64)
    width = np.array([[half_width(int(n), s, x=x, level=level) for n in runs] for s in spreads])
    floor = np.array([[min_detectable_slope(int(n), s, x=x, line=line, level=level, power=power) for n in runs] for s in spreads])
    return {"spread_ucl": spreads, "n": runs, "half_width": width, "min_detectable_slope": floor}


# ---------------------------------------------------------------------------------------------
# The write path: n per cell from a baseline manifest (R01 section 9.3). Owner: analysis_truth.
# ---------------------------------------------------------------------------------------------
#
# `findings_baseline` runs the pilot, and this reads each cell's spread from it and prints n at the agreed lines.
# The spread of a contract is the pooled standard deviation of the log per-run median over the cells the contract
# compares (their variance pooled on `runs - cells` degrees of freedom), taken at its upper 95 % limit. A ratio
# of two arms is sized as a median at `sqrt(2)` times that spread (two arms of n runs each). Two sizes are
# printed per expected value: the read-path rule (half-width at most 10 % of the distance to the line) and the
# n that clears the line with 80 % power at 5 % one-sided, which is the same rule at the fraction
# z(0.95) / (z(0.95) + z(0.80)) of the distance.

POWER_FRACTION = _z(0.95) / (_z(0.95) + _z(0.80))
_BATCH = re.compile(r"^write_batch_(\d+)_process$")


@dataclass(frozen=True)
class CellSpread:
    """One cell's spread: runs, clusters and the standard deviation of the log per-run median."""

    host: str
    path: str
    nodes: int
    history: int
    runs: int
    clusters: int
    sd_log: float


@dataclass(frozen=True)
class Sizing:
    """n per cell for one contract of one host: the pooled spread and its upper limit, then n per expected value."""

    contract: str
    host: str
    group: str
    cells: int
    df: int
    sd: float
    ucl: float
    expected: dict[float, tuple[int, int]]  # expected value -> (n at 10 % of the distance, n at 80 % power); a slope, or a log ratio


def cell_spreads(ds: load.Dataset) -> list[CellSpread]:
    """The spread of every profile-off latency cell with at least two kept runs and a positive median."""
    out = []
    for (host, path, nodes, history, build, _), rows in sorted(ds.cells().items()):
        values = ds.runs["median_ns"][rows]
        values = values[np.isfinite(values) & (values > 0)]
        if build != "off" or values.size < 2:
            continue
        out.append(CellSpread(host, path, nodes, history, values.size, int(np.unique(ds.cluster[rows]).size),
                              float(np.std(np.log(values), ddof=1))))
    return out


def _pooled(cells: list[CellSpread]) -> tuple[int, float]:
    df = sum(c.runs - 1 for c in cells)
    return df, sqrt(sum((c.runs - 1) * c.sd_log**2 for c in cells) / df)


def _sized(contract: str, host: str, group: str, cells: list[CellSpread], kind: Kind, expected: dict[float, float], line: float,
           x: np.ndarray | None = None, arms: int = 1) -> Sizing:
    """`expected` maps the value printed to the value sized on (the same, but a ratio's is its log)."""
    df, sd = _pooled(cells)
    ucl = spread_upper_limit(sd, df) * sqrt(arms)
    sizes = {}
    for shown, value in expected.items():
        sizes[shown] = tuple(
            size_runs(ucl, value, line, kind=kind, x=x, fraction=fraction) for fraction in (0.10, POWER_FRACTION)
        )
    return Sizing(contract, host, group, len(cells), df, sd, ucl, sizes)


def size_dataset(ds: load.Dataset, *, c1_expected=(0.0, 0.05), c2a_expected=(0.5, 0.8), ratio_expected=(1.0, 1.05)) -> list[Sizing]:
    """n per cell for each write-path contract the dataset has cells for, per host: C1, C2(a), C2(b), C6(b)."""
    cells = cell_spreads(ds)
    out: list[Sizing] = []
    hosts = sorted({c.host for c in cells})
    for host in hosts:
        mine = [c for c in cells if c.host == host]
        # C1: per write cell and history, over the sizes (x is log files, as the battery's)
        files = {}
        for (h, path, nodes, history, build, _), rows in ds.cells().items():
            if h == host and build == "off":
                files[(path, nodes, history)] = float(np.unique(ds.runs["files"][rows])[0])
        c1 = {}
        for c in mine:
            if battery._is_write_cell(c.path) and (not _BATCH.match(c.path) or c.path == battery.BATCH_ACCEPTED):
                c1.setdefault((c.path, c.history), []).append(c)
        for (path, history), group in sorted(c1.items()):
            if len(group) >= 2:
                x = np.log([files[(path, c.nodes, history)] for c in sorted(group, key=lambda c: c.nodes)])
                out.append(_sized("C1", host, f"{path} h{history}", group, "slope", {e: e for e in c1_expected}, battery.C1_LINE, x))
        # C2(a): per size and history, over the op counts
        sweeps = {}
        for c in mine:
            if _BATCH.match(c.path):
                sweeps.setdefault((c.nodes, c.history), []).append(c)
        for (nodes, history), group in sorted(sweeps.items()):
            if len(group) >= 2:
                x = np.log([int(_BATCH.match(c.path).group(1)) for c in sorted(group, key=lambda c: int(_BATCH.match(c.path).group(1)))])
                out.append(_sized("C2a", host, f"write_batch_k n{nodes} h{history}", group, "slope", {e: e for e in c2a_expected}, battery.C2A_LINE, x))
        # C2(b) and C6(b): the arms of a ratio, per size and history (C2b) or per size over histories (C6b)
        arms = {}
        for c in mine:
            if c.path in (battery.BATCH_ACCEPTED, *battery.BATCH_ARMS):
                arms.setdefault((c.nodes, c.history), []).append(c)
        for (nodes, history), group in sorted(arms.items()):
            if len(group) >= 2:
                logs = {r: log(r) for r in ratio_expected}
                out.append(_sized("C2b", host, f"batch_10 arms n{nodes} h{history}", group, "median", {r: logs[r] for r in ratio_expected}, log(1 + battery.C2B_DELTA), arms=2))
        proj = {}
        for c in mine:
            if c.path == battery.PROJECTION:
                proj.setdefault(c.nodes, []).append(c)
        for nodes, group in sorted(proj.items()):
            if len(group) >= 2:
                out.append(_sized("C6b", host, f"{battery.PROJECTION} n{nodes}", group, "median", {r: log(r) for r in ratio_expected}, log(1 + battery.C6B_EPSILON), arms=2))
    return out


# ---------------------------------------------------------------------------------------------
# E3: the margins of C10 and C12 (R06 section 10)
# ---------------------------------------------------------------------------------------------
#
# The test is one-sided at 5 % on the mean log ratio over runs, the unit of replication. At true ratio 1 it has 80 %
# power when the margin is `exp((t95 + t80) SE) - 1` (C10, a hold) or `1 - exp(-(t95 + t80) SE)` (C12, reads/s), with
# SE = sqrt(s4^2 / n + s1^2 / n) and the t quantiles at Welch's degrees of freedom of those spreads at the confirmatory n.
# That is the smallest margin the data can hold: as strict as the noise allows.

E3_ALPHA, E3_POWER = 0.95, 0.80  # the one-sided test's quantile and the power the margin is set for
E3_CEILING = {"C10": battery.C10_CEILING, "C12": battery.C12_CEILING}


@dataclass(frozen=True)
class Margin:
    """E3's margin for one host, size and contract at n runs per arm."""

    contract: str
    n: int
    s4: float
    s1: float
    se: float
    df: float
    t_alpha: float
    t_power: float
    delta: float
    power_at_upper_spreads: float  # at this delta, with both spreads at their upper 80 % limit
    over_ceiling: bool


def welch_df(s4: float, s1: float, n: int) -> float:
    """Welch-Satterthwaite degrees of freedom of two arms of `n` runs with spreads `s4` and `s1`."""
    a, b = s4**2 / n, s1**2 / n
    return float((a + b) ** 2 / (a**2 / (n - 1) + b**2 / (n - 1)))


def margin_delta(contract: str, s4: float, s1: float, n: int) -> tuple[float, float, float, float]:
    """`(delta, SE, df, t_alpha + t_power)` of E3's rule for `contract` ("C10": hold, "C12": reads/s) from the two arms' spreads at n."""
    from scipy.stats import t

    if contract not in E3_CEILING:
        raise ValueError("E3's rule is for C10 and C12")
    se = sqrt(s4**2 / n + s1**2 / n)
    df = welch_df(s4, s1, n)
    reach = float(t.ppf(E3_ALPHA, df) + t.ppf(E3_POWER, df))
    delta = exp(reach * se) - 1 if contract == "C10" else 1 - exp(-reach * se)
    return float(delta), float(se), df, reach


def power_at(contract: str, delta: float, s4: float, s1: float, n: int) -> float:
    """Power of the one-sided 5 % test with margin `delta` when the true ratio is 1: the chance that its bound clears the margin."""
    from scipy.stats import t

    se = sqrt(s4**2 / n + s1**2 / n)
    df = welch_df(s4, s1, n)
    edge = log(1 + delta) if contract == "C10" else -log(1 - delta)
    return float(t.cdf(edge / se - t.ppf(E3_ALPHA, df), df))


def margin(contract: str, s4: float, s1: float, n: int, *, df_runs: int | None = None) -> Margin:
    """E3's margin from the point estimates of the spreads, with the power it keeps at the spreads' upper 80 % limit.

    The point estimates are the strictest choice: the risk is a power under 80 %, so an inconclusive result and never
    a false pass. `df_runs` is the degrees of freedom of the pilot's spreads (its runs per arm less one); default n - 1.
    """
    from scipy.stats import t

    delta, se, df, reach = margin_delta(contract, s4, s1, n)
    dof = df_runs if df_runs is not None else n - 1
    up4, up1 = spread_upper_limit(s4, dof, level=0.80), spread_upper_limit(s1, dof, level=0.80)
    return Margin(contract, n, s4, s1, se, df, float(t.ppf(E3_ALPHA, df)), float(t.ppf(E3_POWER, df)), delta,
                  power_at(contract, delta, up4, up1, n), delta > E3_CEILING[contract])


def margins_of_dataset(ds: load.Dataset, ns=(5, 8, 10, 16), *, sizes=battery.RATIO_SIZES, build: str = "off") -> list[tuple[str, str, int, Margin]]:
    """`(contract, host, nodes, Margin)` for each host, size and candidate n, from the spreads of the manifest's own runs.

    The spread of an arm is the standard deviation of the log of its per-run values (the median hold, the reads/s);
    an arm with fewer than two runs gives no row. This is the estimate that prices n, never the margin: the margin is
    set per host by the pilot of each `after_a` leaf and recorded in the evolution log. `build` is the profile setting of the runs
    read: "off" for the battery, "on" for probe P1. The one-writer arm is the one the dataset holds (`battery.reference_arm_of`).
    """
    arms = battery.arm_runs(ds, build)
    reference = battery.reference_arm_of(ds)
    out = []
    for host in sorted({k[0] for k in arms}):
        for nodes in sizes:
            four, one = arms.get((host, battery.HOLD_ARM, nodes, 10)), arms.get((host, reference, nodes, 10))
            if four is None or one is None:
                continue
            for contract, a, b in (("C10", four.hold_ns, one.hold_ns), ("C12", four.reads_per_s, one.reads_per_s)):
                a, b = a[np.isfinite(a) & (a > 0)], b[np.isfinite(b) & (b > 0)]
                if a.size < 2 or b.size < 2:
                    continue
                for n in ns:
                    out.append((contract, host, nodes, margin(contract, float(np.std(np.log(a), ddof=1)), float(np.std(np.log(b), ddof=1)), n,
                                                              df_runs=min(a.size, b.size) - 1)))
    return out


def format_sizing(sizings: list[Sizing], spreads_grid=(0.8, 1.0, 1.25, 1.5), ns=(4, 8, 16, 32)) -> str:
    """The table of n per cell, then the C1 sensitivity curve at the worst pooled spread."""
    lines = [f"{'contract':<9}{'host':<8}{'group':<44}{'cells':>6}{'df':>5}{'sd':>8}{'ucl':>8}   n per cell: expected -> n(10 % rule) / n(80 % power)"]
    for s in sizings:
        sized = "; ".join(f"{e:g} -> {a} / {b}" for e, (a, b) in s.expected.items())
        lines.append(f"{s.contract:<9}{s.host:<8}{s.group:<44}{s.cells:>6}{s.df:>5}{s.sd:>8.4f}{s.ucl:>8.4f}   {sized}")
    slopes = [s for s in sizings if s.contract == "C1"]
    if slopes:
        worst = max(s.ucl for s in slopes)
        curve = sensitivity_curve([worst * g for g in spreads_grid], ns)
        lines += ["", f"C1 sensitivity at the worst upper spread {worst:.4f} (x the factor, rows) and n per size (columns):",
                  f"{'factor':>8}{'spread':>9}" + "".join(f"  n={n:<3d} hw/mds" for n in curve["n"])]
        for g, spread, hw, floor in zip(spreads_grid, curve["spread_ucl"], curve["half_width"], curve["min_detectable_slope"]):
            lines.append(f"{g:>8g}{spread:>9.4f}" + "".join(f"  {h:6.3f}/{f:5.3f}" for h, f in zip(hw, floor)))
        lines.append("hw = half-width of the 90 % slope interval, mds = the largest true slope the bound still clears 0.1 with 80 % power")
    return "\n".join(lines)


def main(argv=None) -> int:
    """Print n per cell for the write-path contracts from one or more baseline manifests (one per host), with the sensitivity curve."""
    parser = argparse.ArgumentParser(prog="python -m rdm_analysis.sizing", description=main.__doc__)
    parser.add_argument("--manifest", type=Path, action="append", required=True, help="manifest of a baseline dataset; repeat for each host")
    parser.add_argument("--dataset", default="runs")
    args = parser.parse_args(argv)
    sizings = []
    for manifest in args.manifest:
        sizings += size_dataset(load.load_dataset(manifest, args.dataset))
    print(format_sizing(sizings))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
