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

from math import ceil, pi, sqrt
from statistics import NormalDist
from typing import Literal, Sequence

import numpy as np
from scipy.stats import chi2

from rdm_analysis import load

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
