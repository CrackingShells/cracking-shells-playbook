"""The estimators of SQ1 to SQ3 and the stage shares, on one vectorised cluster bootstrap.

Owner: analysis_battery. `cluster_bootstrap` is the only place that draws random numbers: every
estimator hands it per-run values, the cluster each run belongs to and a statistic written as
array operations over all resamples at once. Nothing loops over resamples.
"""

from __future__ import annotations

import argparse
import csv
import enum
import json
import re
import zlib
from dataclasses import dataclass, field
from pathlib import Path
from typing import Callable, Literal, Mapping, Sequence

import numpy as np
from scipy.special import ndtr, ndtri

from rdm_analysis import load
from rdm_analysis.load import Dataset

# The lines of R01's battery: SQ1 and SQ2 read a slope against b = 0.1 (lower is better), SQ3 reads
# reads/s against 300 (higher is better).
LINES = {"SQ1": 0.1, "SQ2": 0.1, "SQ3": 300.0}
SQ_PATHS = {"SQ1": ("single_node_read",), "SQ2": ("warm_read_nochange", "write_replace_process")}
EXPLORATORY_PATHS = ("cold_open", "warm_read_after_change", "diagnostics", "tree_rev")
SQ3_PATHS = ("conc_threads_t30_w0", "conc_threads_t30_w1", "conc_procs_p30_w0", "conc_procs_p30_w1")
SHARE_NODES = 16000  # P1 reads the stage shares at 16k
MIN_CLUSTERS = 3  # K = 2 has three distinct resamples: an interval on fewer clusters never reads as a result
LOW_K = 5  # fewer clusters than this is flagged `low_k` (visible, and classified all the same)
LOAD_TRIM_Q = 0.90  # the sensitivity estimate drops runs that started above this quantile of their host's load
LOAD_REF_Q = 0.10  # the regression estimate reads a run as if it had started at this quantile (a quiet host)
CLOSURE_TOLERANCE = 0.05  # R01's closure control: exclusive times sum to the wall time within 5%

Direction = Literal["below", "above"]


class Outcome(enum.Enum):
    """A cell read against its line (R01's pattern table, one cell at a time)."""

    SUPPORT = "support"
    EVIDENCE_AGAINST = "evidence_against"
    INCONCLUSIVE = "inconclusive"


class Pattern(enum.Enum):
    """The combined reading of a set of cells (R01's pattern-of-outcomes table)."""

    SUPPORT = "support"
    EVIDENCE_AGAINST = "evidence_against"
    INCONCLUSIVE = "inconclusive"
    FLEET_LIMITED_BY_HANDLE = "fleet_limited_by_handle"  # SQ1 and SQ2 support, SQ3 fails



@dataclass(frozen=True)
class Estimate:
    """A point estimate and its bootstrap interval (`level` is the two-sided coverage)."""

    point: "float | np.ndarray"
    lo: "float | np.ndarray"
    hi: "float | np.ndarray"
    level: float
    n_clusters: int  # for a slope, the smallest per-size count
    n_rows: int
    labels: tuple | None = None
    detail: dict = field(default_factory=dict)

    @property
    def low_k(self) -> bool:
        """Whether the interval rests on fewer than `LOW_K` clusters (for a slope, the smallest per-size count)."""
        return self.n_clusters < LOW_K


def cluster_bootstrap(
    values: np.ndarray,
    cluster_index: np.ndarray,
    statistic: Callable[[np.ndarray], np.ndarray],
    B: int,
    rng: "np.random.Generator | int | Sequence[int]",
    *,
    stratum: np.ndarray | None = None,
    counts: bool = False,
    max_bytes: int = 64_000_000,
) -> np.ndarray:
    """B resamples of clusters, `statistic` applied to all of them at once; returns `(B, ...)`.

    `values` is `(n,)` or `(n, d)`, `cluster_index` the cluster of each row. One `B x K` index
    matrix is drawn per call. With `stratum`, each slot draws from the clusters of its own
    stratum (a cluster belongs to one stratum), and slots are ordered by stratum ascending.

    `statistic(G)` receives `G` of shape `(b, K, m_max[, d])`, the drawn clusters padded with NaN to
    the largest cluster, and returns `(b, ...)`. With `counts=True` it receives instead
    `counts @ cluster_totals`, shape `(b, d)`, for statistics linear in the cluster sums (ratios of
    sums): the draws are turned into a count matrix and nothing is gathered. The resamples are cut
    into chunks of at most `max_bytes` of working memory; the loop is over chunks, not resamples.
    """
    gen = rng if isinstance(rng, np.random.Generator) else np.random.default_rng(rng)
    vals = np.asarray(values, dtype=np.float64)
    ids = np.asarray(cluster_index)
    if vals.shape[0] == 0 or vals.shape[0] != ids.shape[0]:
        raise ValueError("values and cluster_index must be non-empty and the same length")
    if B < 1:
        raise ValueError("B must be at least 1")
    if np.isnan(vals).any():
        raise ValueError("values contain NaN (the engine pads with it); drop or reject missing values first")
    strat = np.zeros(ids.shape[0], dtype=np.int64) if stratum is None else np.asarray(stratum)

    _, first, inverse = np.unique(ids, return_index=True, return_inverse=True)
    n_clusters = first.size
    of_cluster = strat[first]
    if np.any(strat != of_cluster[inverse]):
        raise ValueError("a cluster spans two strata")
    perm = np.lexsort((np.arange(n_clusters), of_cluster))  # clusters by stratum, then sorted id
    rank = np.empty(n_clusters, dtype=np.int64)
    rank[perm] = np.arange(n_clusters)
    slot = rank[inverse]  # slot of each row
    _, size = np.unique(of_cluster[perm], return_counts=True)
    begin = np.cumsum(size) - size
    stratum_of_slot = np.repeat(np.arange(size.size), size)
    span = size[stratum_of_slot].astype(np.float64)
    offset = begin[stratum_of_slot]

    flat = vals.reshape(vals.shape[0], -1)
    d = flat.shape[1]
    sizes = np.bincount(slot, minlength=n_clusters)
    m = int(sizes.max())
    order = np.argsort(slot, kind="stable")
    position = np.arange(order.size) - (np.cumsum(sizes) - sizes)[slot[order]]
    table = np.full((n_clusters, m, d), np.nan)
    table[slot[order], position] = flat[order]
    totals = np.nansum(table, axis=1)  # (K, d), used by the counts kernel

    per_resample = (2 * n_clusters + d) * 8 if counts else (n_clusters * m * d + n_clusters) * 8
    chunk = max(1, int(max_bytes // per_resample))
    out = []
    for start in range(0, B, chunk):
        b = min(chunk, B - start)
        drawn = offset + (gen.random((b, n_clusters)) * span).astype(np.int64)
        if counts:
            tally = np.bincount((drawn + n_clusters * np.arange(b)[:, None]).ravel(), minlength=b * n_clusters)
            result = statistic(tally.reshape(b, n_clusters).astype(np.float64) @ totals)
        else:
            result = statistic(table[drawn].reshape((b, n_clusters, m) + vals.shape[1:]))
        result = np.asarray(result)
        if result.shape[:1] != (b,):
            raise ValueError("the statistic must return one row per resample")
        out.append(result)
    return np.concatenate(out, axis=0)


def _row_median(x: np.ndarray) -> np.ndarray:
    """Median of each row of `x` `(b, n)`, NaN padding ignored (sort puts it last)."""
    ordered = np.sort(x, axis=1)
    valid = (~np.isnan(x)).sum(axis=1)
    rows = np.arange(x.shape[0])
    return 0.5 * (ordered[rows, (valid - 1) // 2] + ordered[rows, valid // 2])


def _median_statistic(g: np.ndarray) -> np.ndarray:
    return _row_median(g.reshape(g.shape[0], -1))


def _ols_slope(y: np.ndarray, xc: np.ndarray, den: float) -> np.ndarray:
    """Closed-form OLS slope of each row of `y` `(b, S)` on the centred `xc`, `den = xc . xc`."""
    return (y - y.mean(axis=1, keepdims=True)) @ xc / den


def _interval(draws: np.ndarray, lo: float, hi: float) -> tuple[np.ndarray, np.ndarray]:
    q = np.quantile(draws, [lo, hi], axis=0)
    return q[0], q[1]


def _bca_interval(draws: np.ndarray, point: float, jackknife: np.ndarray, lo: float, hi: float) -> tuple[float, float]:
    """BCa bounds at the probabilities `lo` and `hi` from bootstrap `draws` of one statistic.

    `point` is the statistic on the data and `jackknife` its value with each cluster left out in turn
    (the unit of the bootstrap, so the acceleration is that of the cluster resampling, not of the runs).
    The bias correction `z0` is the normal score of the share of draws below `point` (ties count half,
    and the share is kept off 0 and 1 by half a draw); the acceleration `a` is the skewness of the
    jackknife. With no spread in the jackknife `a` is 0, and with no bias `z0` is 0: the interval is then
    the percentile one.
    """
    b = draws.size
    below = (np.sum(draws < point) + 0.5 * np.sum(draws == point)) / b
    z0 = float(ndtri(np.clip(below, 0.5 / b, 1.0 - 0.5 / b)))
    dev = jackknife.mean() - jackknife
    spread = float(np.sum(dev**2))
    a = float(np.sum(dev**3)) / (6.0 * spread**1.5) if spread > 0.0 else 0.0
    out = []
    for p in (lo, hi):
        z = z0 + float(ndtri(p))
        denom = 1.0 - a * z
        adjusted = float(ndtr(z0 + z / denom)) if denom > 0.0 else (1.0 if a * z > 0 else 0.0)
        out.append(float(np.quantile(draws, adjusted)))
    return out[0], out[1]


def _leave_one_cluster_out_medians(vals: np.ndarray, cluster_index: np.ndarray) -> np.ndarray:
    """The median of the values with each cluster removed in turn: one row of a `(K, n)` NaN-padded matrix per cluster."""
    clusters = np.unique(cluster_index)
    return _row_median(np.where(cluster_index[None, :] == clusters[:, None], np.nan, vals[None, :]))


def median_ci(
    values: np.ndarray,
    cluster_index: np.ndarray,
    *,
    level: float = 0.95,
    B: int = 10_000,
    rng: "np.random.Generator | int | Sequence[int]",
) -> Estimate:
    """SQ latency: the median of the per-run medians, with a percentile interval resampling clusters."""
    vals = np.asarray(values, dtype=np.float64)
    draws = cluster_bootstrap(vals, cluster_index, _median_statistic, B, rng)
    lo, hi = _interval(draws, (1 - level) / 2, 1 - (1 - level) / 2)
    return Estimate(float(np.median(vals)), float(lo), float(hi), level, int(np.unique(cluster_index).size), vals.size)


def slope_ci(
    values: np.ndarray,
    cluster_index: np.ndarray,
    stratum: np.ndarray,
    x: np.ndarray,
    *,
    level: float = 0.90,
    B: int = 10_000,
    rng: "np.random.Generator | int | Sequence[int]",
) -> Estimate:
    """SQ1, SQ2: OLS slope of log(median per size) on `x` (log files, one per stratum, ascending).

    `values` are per-run medians (positive), `stratum` the size of each run. Clusters are resampled
    within each size and the slope is recomputed in closed form for every resample.
    """
    vals = np.asarray(values, dtype=np.float64)
    strat = np.asarray(stratum)
    ids = np.asarray(cluster_index)
    if np.any(vals <= 0):
        raise ValueError("slope_ci takes the log of the values: they must be positive")
    levels = np.unique(strat)
    x = np.asarray(x, dtype=np.float64)
    if x.shape != levels.shape or levels.size < 2:
        raise ValueError("x needs one value per stratum, and at least two strata")
    xc = x - x.mean()
    den = float(xc @ xc)
    if den == 0.0:
        raise ValueError("x has no spread")
    medians = np.array([np.median(vals[strat == s]) for s in levels])
    per_size = np.array([np.unique(ids[strat == s]).size for s in levels])
    ends = np.cumsum(per_size)
    starts = ends - per_size

    def statistic(g: np.ndarray) -> np.ndarray:
        b = g.shape[0]
        cell = np.stack([_row_median(g[:, a:e].reshape(b, -1)) for a, e in zip(starts, ends)], axis=1)
        return _ols_slope(np.log(cell), xc, den)

    draws = cluster_bootstrap(vals, ids, statistic, B, rng, stratum=strat)
    lo, hi = _interval(draws, (1 - level) / 2, 1 - (1 - level) / 2)
    point = float(_ols_slope(np.log(medians)[None, :], xc, den)[0])
    detail = {"medians": medians, "x": x, "strata": levels, "clusters_per_stratum": per_size}
    return Estimate(point, float(lo), float(hi), level, int(per_size.min()), vals.size, detail=detail)


def throughput_bound(
    values: np.ndarray,
    cluster_index: np.ndarray,
    *,
    alpha: float = 0.05,
    B: int = 10_000,
    rng: "np.random.Generator | int | Sequence[int]",
) -> Estimate:
    """SQ3: median of the per-run reads/s with its lower (`lo`) and upper (`hi`) one-sided 1-alpha bounds, BCa.

    The percentile bounds covered 0.86 to 0.96 per side at the study's shape (G7), so the bounds are BCa on
    clusters (R01's pre-specified fallback below 93%).
    """
    vals = np.asarray(values, dtype=np.float64)
    draws = cluster_bootstrap(vals, cluster_index, _median_statistic, B, rng)
    point = float(np.median(vals))
    ids = np.asarray(cluster_index)
    jack = _leave_one_cluster_out_medians(vals, ids) if np.unique(ids).size > 1 else np.full(1, point)
    lo, hi = _bca_interval(draws, point, jack, alpha, 1 - alpha)
    return Estimate(point, lo, hi, 1 - 2 * alpha, int(np.unique(cluster_index).size), vals.size)


def _share_statistic(sums: np.ndarray) -> np.ndarray:
    return sums[:, :-1] / sums[:, -1:]


def stage_shares(
    excl: np.ndarray,
    wall: np.ndarray,
    cluster_index: np.ndarray,
    labels: Sequence[str],
    *,
    level: float = 0.95,
    B: int = 10_000,
    rng: "np.random.Generator | int | Sequence[int]",
) -> Estimate:
    """P1: exclusive share of each stage over the wall time, ratio of sums over resampled clusters.

    `excl` is `(n, S)` exclusive span time per run, `wall` the run's wall time. The unattributed share
    is derived here as `wall - sum(excl)` and is the last row (label `unattributed`); the shares sum to
    1. `detail["closure_gap"]` is the largest per-run `|sum(excl) / wall - 1|`, `closure_ok` whether it
    is within 5%: when it is not, the unattributed row is the finding (R01's fallback).
    """
    excl = np.asarray(excl, dtype=np.float64)
    wall = np.asarray(wall, dtype=np.float64)
    if excl.ndim != 2 or excl.shape[0] != wall.shape[0] or excl.shape[1] != len(labels):
        raise ValueError("excl must be (n, S) with one label per column, and wall (n,)")
    if np.any(wall <= 0):
        raise ValueError("wall time must be positive")
    covered = excl.sum(axis=1)
    table = np.column_stack([excl, wall - covered, wall])
    draws = cluster_bootstrap(table, cluster_index, _share_statistic, B, rng, counts=True)
    lo, hi = _interval(draws, (1 - level) / 2, 1 - (1 - level) / 2)
    total = table.sum(axis=0)
    gap = float(np.max(np.abs(covered / wall - 1.0)))
    return Estimate(
        total[:-1] / total[-1],
        lo,
        hi,
        level,
        int(np.unique(cluster_index).size),
        wall.size,
        labels=(*labels, "unattributed"),
        detail={"closure_gap": gap, "closure_ok": gap <= CLOSURE_TOLERANCE},
    )


def _load_regression_columns(values: np.ndarray, load: np.ndarray, stratum: np.ndarray):
    """Per-run `(x*y, x*x)` of log(value) and load, each centred within its stratum (fixed effects of
    size), over the runs that have a load; and those runs' mask. The centring is done once on the
    sample, so the pooled slope of a resample is a ratio of cluster sums."""
    ok = np.isfinite(load)
    y = np.log(values)
    cx, cy = np.zeros_like(load), np.zeros_like(load)
    for s in np.unique(stratum[ok]):
        rows = ok & (stratum == s)
        cx[rows] = load[rows] - load[rows].mean()
        cy[rows] = y[rows] - y[rows].mean()
    return ok, np.column_stack([cx * cy, cx * cx])[ok]


def load_slope_ci(
    values: np.ndarray,
    cluster_index: np.ndarray,
    load: np.ndarray,
    stratum: np.ndarray | None = None,
    *,
    level: float = 0.95,
    B: int = 10_000,
    rng: "np.random.Generator | int | Sequence[int]",
) -> Estimate:
    """OLS of log(per-run value) on start load, size fixed effects (`stratum`) taken out, with a
    percentile interval resampling clusters (within a stratum). `point` is the change of log(value)
    per unit of load; the load is the host's own scale (load average on Unix, CPU busy percent on
    Windows). Runs with no load are left out of the fit. `nan` (with `n_rows` of the runs used) when
    the load has no spread in any stratum. One call of the one engine, on its counts kernel."""
    vals = np.asarray(values, dtype=np.float64)
    ids = np.asarray(cluster_index)
    strat = np.zeros(vals.shape, dtype=np.int64) if stratum is None else np.asarray(stratum)
    if np.any(vals <= 0):
        raise ValueError("load_slope_ci takes the log of the values: they must be positive")
    ok, table = _load_regression_columns(vals, np.asarray(load, dtype=np.float64), strat)
    n_clusters = int(np.unique(ids[ok]).size)
    total = table.sum(axis=0) if table.size else np.zeros(2)
    if total[1] <= 0.0 or n_clusters < 2:
        nan = float("nan")
        return Estimate(nan, nan, nan, level, n_clusters, int(ok.sum()))

    def statistic(sums: np.ndarray) -> np.ndarray:
        with np.errstate(divide="ignore", invalid="ignore"):
            return sums[:, 0] / sums[:, 1]

    draws = cluster_bootstrap(table, ids[ok], statistic, B, rng, stratum=strat[ok], counts=True)
    lo, hi = _interval(draws[np.isfinite(draws)], (1 - level) / 2, 1 - (1 - level) / 2)
    return Estimate(float(total[0] / total[1]), float(lo), float(hi), level, n_clusters, int(ok.sum()))


def load_trimmed_ci(
    estimate: Callable[[np.ndarray, np.ndarray, np.ndarray], Estimate],
    values: np.ndarray,
    cluster_index: np.ndarray,
    stratum: np.ndarray,
    load: np.ndarray,
    cut: float,
    primary: Estimate,
) -> tuple[Estimate, int] | None:
    """The cell's estimate again without the runs that started above `cut` (the host's 90th
    percentile of start load), and how many that is. `estimate(values, clusters, stratum)` is the
    cell's own estimator. A run with no load is kept. With nothing above `cut` the answer is
    `primary` itself, so resampling noise alone never separates the two. `None` when a size loses
    every run: a slope over fewer sizes would answer another question."""
    drop = np.asarray(load) > cut
    if not drop.any():
        return primary, 0
    keep = ~drop
    if keep.sum() == 0 or np.unique(stratum[keep]).size < np.unique(stratum).size:
        return None
    return estimate(values[keep], cluster_index[keep], stratum[keep]), int(drop.sum())


def _adjusted_to_load(values: np.ndarray, load: np.ndarray, beta: float, ref: float) -> np.ndarray:
    """`values` as if every run had started at load `ref`, under the fitted `beta` (a run with no load stays)."""
    return np.where(np.isfinite(load), values * np.exp(-beta * (load - ref)), values)


def _verdict_differs(primary_outcome: Outcome | None, primary: Estimate, other: Estimate | None, other_outcome: Outcome | None) -> bool:
    """Whether a sensitivity estimate reads differently from the primary one.

    A verdict that becomes decisive, or decisive the other way, always differs. A decisive verdict that
    only becomes inconclusive differs when the primary point is outside the sensitivity interval: when it
    is inside, the two estimates agree and the wider interval is the cost of fewer runs, not of load."""
    if other is None or other_outcome is None or primary_outcome is None or other_outcome is primary_outcome:
        return False
    if other_outcome is Outcome.INCONCLUSIVE:
        return not (other.lo <= primary.point <= other.hi)
    return True


def _load_fields(
    fit: Callable[..., Estimate],
    values: np.ndarray,
    clusters: np.ndarray,
    stratum: np.ndarray,
    load: np.ndarray,
    cut: float,
    ref: float,
    primary: Estimate,
    outcome: Outcome | None,
    line: float,
    direction: Direction,
    B: int,
    rng: list,
) -> dict:
    """The `load_*` fields of one cell: trimmed, regression and adjusted estimates, and the flag.
    `fit(values, clusters, stratum, rng)` is the cell's estimator with its draws seeded by `rng`.
    Three extra engine calls at most; the primary estimate is not touched."""
    out: dict = {}
    notes = []
    read = outcome is not None
    trim_est = adj_est = None

    def read_outcome(est: Estimate) -> Outcome | None:
        return classify(est, line, direction) if read and est.n_clusters >= MIN_CLUSTERS else None

    trimmed = load_trimmed_ci(lambda v, c, s: fit(v, c, s, [*rng, 1]), values, clusters, stratum, load, cut, primary)
    if trimmed is None:
        notes.append("trimmed estimate not made: a size has no run at or below the 90th percentile of load")
    else:
        trim_est, dropped = trimmed
        out.update(load_trim_point=float(trim_est.point), load_trim_lo=float(trim_est.lo), load_trim_hi=float(trim_est.hi),
                   load_trim_outcome=read_outcome(trim_est), load_n_trimmed=dropped)
    if not (np.all(values > 0) and np.isfinite(load).any()):
        notes.append("load slope not made: a non-positive value or no start load")
    else:
        beta = load_slope_ci(values, clusters, load, stratum, B=B, rng=[*rng, 2])
        out.update(load_slope=beta.point, load_slope_lo=beta.lo, load_slope_hi=beta.hi)
        if np.isfinite(beta.point):
            adj = adj_est = fit(_adjusted_to_load(values, load, beta.point, ref), clusters, stratum, [*rng, 3])
            out.update(load_adj_point=float(adj.point), load_adj_lo=float(adj.lo), load_adj_hi=float(adj.hi),
                       load_adj_outcome=read_outcome(adj))
        else:
            notes.append("load has no spread")
    changed = [
        _verdict_differs(outcome, primary, est, o)
        for est, o in ((trim_est, out.get("load_trim_outcome")), (adj_est, out.get("load_adj_outcome")))
    ]
    out.update(load_sensitive=read and any(changed), load_note="; ".join(notes))
    return out


def classify(est: Estimate, line: float, direction: Direction) -> Outcome:
    """One cell against its line. `below`: SQ1, SQ2 (support when the interval is wholly under it);
    `above`: SQ3 (support when the lower bound reaches it). An interval that straddles, or that rests
    on fewer than `MIN_CLUSTERS` clusters, is inconclusive and never a pass."""
    if direction not in ("below", "above"):
        raise ValueError("direction is 'below' or 'above'")
    lo, hi = float(est.lo), float(est.hi)
    if est.n_clusters < MIN_CLUSTERS or not (np.isfinite(lo) and np.isfinite(hi)):
        return Outcome.INCONCLUSIVE
    if direction == "below":
        if hi < line:
            return Outcome.SUPPORT
        if lo > line:
            return Outcome.EVIDENCE_AGAINST
    else:
        if lo >= line:
            return Outcome.SUPPORT
        if hi < line:
            return Outcome.EVIDENCE_AGAINST
    return Outcome.INCONCLUSIVE


@dataclass(frozen=True)
class CellRow:
    """One pre-specified cell with its estimate, interval, line and outcome. `nodes` is 0 for a slope."""

    kind: str  # slope, throughput or median
    sq: str  # SQ1, SQ2, SQ3 or explore
    outcome: Outcome | None  # None when the cell has no line (a median)
    host: str = ""
    os: str = ""
    path: str = ""
    history: int = 0
    nodes: int = 0
    run_location: str = "default"
    point: float = float("nan")
    lo: float = float("nan")
    hi: float = float("nan")
    line: float = float("nan")
    level: float = float("nan")  # two-sided coverage of [lo, hi]
    intercept: float = float("nan")  # a slope's OLS intercept: ln(latency in ns) at ln(files) = 0, the fitted line of A5
    n_clusters: int = 0  # for a slope, the smallest per-size count
    n_rows: int = 0
    low_k: bool = True  # fewer than `LOW_K` clusters
    exploratory: bool = False
    note: str = ""
    # Load as a covariate (R01 amended 2026-12-07: no run is dropped for its load, so each estimate is
    # shown beside how much it depends on it). `trim`: the estimate without the runs above the host's
    # 90th percentile of start load. `slope`: OLS of log(per-run value) on start load, with its
    # interval. `adj`: the estimate with every run read at the host's 10th-percentile load. The
    # outcomes are None where a cell has no line or the estimate cannot be made (see `load_note`).
    load_trim_point: float = float("nan")
    load_trim_lo: float = float("nan")
    load_trim_hi: float = float("nan")
    load_trim_outcome: Outcome | None = None
    load_n_trimmed: int = 0
    load_slope: float = float("nan")  # change of log(value) per unit of start load
    load_slope_lo: float = float("nan")
    load_slope_hi: float = float("nan")
    load_adj_point: float = float("nan")
    load_adj_lo: float = float("nan")
    load_adj_hi: float = float("nan")
    load_adj_outcome: Outcome | None = None
    load_sensitive: bool = False  # the verdict against the line differs under `trim` or `adj`; the row stays
    load_note: str = ""


@dataclass(frozen=True)
class ShareRow:
    """The stage shares of one cell; `labels` ends with `unattributed`, arrays are one per label."""

    host: str
    os: str
    path: str
    history: int
    nodes: int
    run_location: str
    labels: tuple
    point: np.ndarray
    lo: np.ndarray
    hi: np.ndarray
    n_clusters: int
    n_rows: int
    closure_gap: float
    closure_ok: bool
    level: float = 0.95


@dataclass(frozen=True)
class BatteryResult:
    rows: list[CellRow]
    shares: list[ShareRow]
    pattern: dict[str, Pattern]  # per host, and "all"
    attrition: dict[str, np.ndarray]
    absent_hosts: tuple  # hosts of the expected cells that the dataset does not contain
    dataset_id: str = "runs"
    origin: str = ""
    seed: int = 0
    B: int = 0

    def to_columns(self) -> dict[str, np.ndarray]:
        """The cell rows as one numpy column per `CellRow` field, then `dataset_id`; `outcome` is its value or ""."""
        out = {}
        for name in CellRow.__dataclass_fields__:
            col = [getattr(r, name) for r in self.rows]
            out[name] = np.array([c.value if isinstance(c, Outcome) else ("" if c is None else c) for c in col])
        out["dataset_id"] = np.array([self.dataset_id] * len(self.rows))
        return out

    def shares_to_columns(self) -> dict[str, np.ndarray]:
        """The stage shares in long form, one row per cell and stage (a cell with no data is one row, stage "")."""
        names = ("dataset_id", "host", "os", "path", "history", "nodes", "run_location", "stage", "share", "lo", "hi",
                 "level", "n_clusters", "n_rows", "low_k", "closure_gap", "closure_ok")
        out = {name: [] for name in names}
        for r in self.shares:
            labels = r.labels or ("",)
            point, lo, hi = (r.point, r.lo, r.hi) if r.labels else (np.full(1, np.nan),) * 3
            for i, label in enumerate(labels):
                values = (self.dataset_id, r.host, r.os, r.path, r.history, r.nodes, r.run_location, label,
                          point[i], lo[i], hi[i], r.level, r.n_clusters, r.n_rows, r.n_clusters < LOW_K,
                          r.closure_gap, r.closure_ok)
                for name, value in zip(names, values):
                    out[name].append(value)
        return {name: np.array(values) for name, values in out.items()}


def pattern_of(rows: Sequence[CellRow]) -> Pattern:
    """R01's pattern table over a set of cells (exploratory cells and cells without a line are not read)."""
    read = [r for r in rows if not r.exploratory and r.outcome is not None]
    if not read:
        return Pattern.INCONCLUSIVE
    if all(r.outcome is Outcome.SUPPORT for r in read):
        return Pattern.SUPPORT
    slopes = [r for r in read if r.sq in ("SQ1", "SQ2")]
    sq3 = [r for r in read if r.sq == "SQ3"]
    if slopes and all(r.outcome is Outcome.SUPPORT for r in slopes) and any(
        r.outcome is Outcome.EVIDENCE_AGAINST for r in sq3
    ):
        return Pattern.FLEET_LIMITED_BY_HANDLE
    if any(r.outcome is Outcome.EVIDENCE_AGAINST for r in read):
        return Pattern.EVIDENCE_AGAINST
    return Pattern.INCONCLUSIVE


def _expected(expected: "Sequence[Mapping[str, str]] | str | Path | None") -> set[tuple]:
    rows = load.read_expected(expected) if expected is None or isinstance(expected, (str, Path)) else list(expected)
    return {
        (str(r["host"]), str(r["path"]), int(r["nodes"]), int(r["history"]), str(r["build_profile"])) for r in rows
    }


HARNESS_COUNT_STAGES = frozenset(
    {
        "harness.writes_accepted",
        "harness.writes_refused_lock_timeout",
        "harness.write_slots_missed",
        "harness.open_lock_retries",
    }
)
"""The `harness.*` stages that count something: the count is in `hits` and `inclusive_ns` is 0."""

HARNESS_TIME_STAGES = frozenset(
    {
        "harness.over_coverage",
        "harness.writer_lock_wait",
        "harness.write_latency_p50",
        "harness.write_latency_p99",
        "harness.write_latency_max",
        "harness.window_overrun",
        "harness.warmup_first_read_max",
    }
)
"""The `harness.*` stages that are a time, in `inclusive_ns`. A `harness.*` stage in neither set is an error
in `_span_matrix(harness=True)`: it would read as a count of 0 or a time of 0 and no one would be told."""


def _span_matrix(ds: Dataset, *, harness: bool = False) -> tuple[np.ndarray, np.ndarray]:
    """Stage names and a `(runs, stages)` matrix of the exclusive span time of each kept run.

    By default the engine's spans only: a `harness.*` row is the harness's own count or timing of a
    window (the lock wait of its writer, the writes its writer processes got), a measurement beside the
    engine's time, and summed in it would count as engine time in a share. With `harness=True` the
    matrix is of those rows only, one value per run: the count in `hits` for a count stage (see
    `HARNESS_COUNT_STAGES`), else the time in `inclusive_ns`. Those are reported as rows of their own,
    never as a share.
    """
    stages = ds.stages
    is_harness = np.char.startswith(stages["stage"].astype(str), "harness.")
    spans = (stages["kind"] == "span") & (is_harness if harness else ~is_harness)
    names, which = np.unique(stages["stage"][spans], return_inverse=True)
    if harness:
        unknown = sorted(set(names.astype(str)) - HARNESS_COUNT_STAGES - HARNESS_TIME_STAGES)
        if unknown:
            raise ValueError(
                f"stages: {unknown} is a harness.* stage that is neither a count nor a time "
                "(add it to HARNESS_COUNT_STAGES or HARNESS_TIME_STAGES in battery.py)"
            )
        counts = np.isin(stages["stage"][spans].astype(str), sorted(HARNESS_COUNT_STAGES))
        value = np.where(counts, stages["hits"][spans].astype(float), stages["inclusive_ns"][spans])
    else:
        value = stages["exclusive_ns"][spans]
    if np.isnan(value).any():
        raise ValueError("stages: a span row has no " + ("value" if harness else "exclusive_ns"))
    matrix = np.zeros((ds.runs["run_id"].size, names.size))
    np.add.at(matrix, (ds.stage_run[spans], which), value)
    return names, matrix


def run_battery(
    ds: Dataset,
    *,
    lines: Mapping[str, float] = LINES,
    B: int = 10_000,
    seed: int = 0,
    expected: "Sequence[Mapping[str, str]] | str | Path | None" = None,
) -> BatteryResult:
    """Every pre-specified cell of the hosts in `ds`, estimated by the one engine and read against its line.

    `expected` is `cells_expected.csv` (a path, rows as dicts, or None for the study's file). A cell with
    no kept run is still a row (`n_clusters = 0`, inconclusive); a host absent from `ds` has no rows and
    is named in `absent_hosts`. Each cell draws from `[seed, crc32 of its key]`, so a result depends on
    neither the order cells are visited nor which other cells exist. Stage shares need `ds.stages`.
    """
    wanted = _expected(expected)
    attrition = ds.attrition
    hosts = {str(h) for h in np.unique(attrition["host"])}
    absent = tuple(sorted({e[0] for e in wanted} - hosts))
    wanted = {e for e in wanted if e[0] in hosts}
    locations = {
        h: sorted({str(v) for v in np.unique(attrition["run_location"][attrition["host"] == h])}) for h in hosts
    }
    os_of = {h: str(ds.runs["os"][ds.runs["host"] == h][0]) if np.any(ds.runs["host"] == h) else "" for h in hosts}

    sizes: dict[tuple, set[int]] = {}
    throughput, shares = set(), set()
    for host, path, nodes, history, build in wanted:
        if build == "off" and (path in EXPLORATORY_PATHS or any(path in p for p in SQ_PATHS.values())):
            sizes.setdefault((host, path, history), set()).add(nodes)
        elif build == "off" and path in SQ3_PATHS:
            throughput.add((host, path, nodes, history))
        elif build == "on" and nodes == SHARE_NODES and not path.startswith(("control", "ceiling")):
            shares.add((host, path, nodes, history))

    jobs = []
    for (host, path, history), levels in sizes.items():
        for loc in locations[host] or ["default"]:
            jobs.append((("1slope", host, path, history, loc), tuple(sorted(levels))))
            jobs.extend((("2median", host, path, history, n, loc), None) for n in sorted(levels))
    for host, path, nodes, history in throughput:
        jobs.extend((("3throughput", host, path, nodes, history, loc), None) for loc in locations[host] or ["default"])
    if ds.stages is not None:
        for host, path, nodes, history in shares:
            jobs.extend((("4shares", host, path, nodes, history, loc), None) for loc in locations[host] or ["default"])
        names, matrix = _span_matrix(ds)
    jobs.sort(key=lambda job: job[0])

    index = ds.cells()
    lc = _load_context(ds)
    rows, share_rows = [], []
    for key, levels in jobs:
        rng = [seed, zlib.crc32("|".join(map(str, key)).encode())]  # a stable function of the cell, not of the job list
        kind, host = key[0], key[1]
        common = {"host": host, "os": os_of[host], "path": key[2]}
        if kind == "1slope":
            rows.append(_slope_row(ds, index, key, levels, common, lines, B, rng, lc))
        elif kind == "2median":
            rows.append(_median_row(ds, index, key, common, B, rng, lc))
        elif kind == "3throughput":
            rows.append(_throughput_row(ds, index, key, common, lines, B, rng, lc))
        else:
            share_rows.append(_share_row(ds, index, key, common, names, matrix, B, rng))
    pattern = {h: pattern_of([r for r in rows if r.host == h]) for h in sorted(hosts)}
    pattern["all"] = pattern_of(rows)
    holed = any(r.n_clusters == 0 and not r.exploratory for r in rows)
    if (absent or holed) and pattern["all"] is Pattern.SUPPORT:
        pattern["all"] = Pattern.INCONCLUSIVE  # R01 needs every cell on every OS: a missing one is no support
    return BatteryResult(rows, share_rows, pattern, attrition, absent, ds.dataset_id, ds.origin, seed, B)


@dataclass(frozen=True)
class _LoadContext:
    """Start load of every kept run, and each (host, build)'s cut and reference quantiles of it."""

    load: np.ndarray  # one per kept run, `nan` where a run has none
    cuts: dict  # (host, build_profile) -> (90th percentile, 10th percentile)

    def of(self, host: str, build: str) -> tuple[float, float]:
        return self.cuts.get((host, build), (float("inf"), float("nan")))


def _load_context(ds: Dataset) -> _LoadContext:
    """Load is read here only to be shown beside the estimates: nothing is filtered by it."""
    load_all = load.start_load(ds.runs)
    cuts = {}
    for host in np.unique(ds.runs["host"]):
        for build in np.unique(ds.runs["build_profile"]):
            seen = load_all[(ds.runs["host"] == host) & (ds.runs["build_profile"] == build)]
            seen = seen[np.isfinite(seen)]
            if seen.size:
                cuts[(str(host), str(build))] = tuple(float(q) for q in np.quantile(seen, [LOAD_TRIM_Q, LOAD_REF_Q]))
    return _LoadContext(load_all, cuts)


def _sq_of(path: str) -> str:
    return next((sq for sq, paths in SQ_PATHS.items() if path in paths), "explore")


def _clusters(ds, rows: np.ndarray) -> int:
    return int(np.unique(ds.cluster[rows]).size)


def _slope_row(ds, index, key, levels, common, lines, B, rng, lc) -> CellRow:
    _, host, path, history, loc = key
    sq = _sq_of(path)
    base = {**common, "kind": "slope", "sq": sq, "history": history, "run_location": loc, "exploratory": sq == "explore"}
    base["line"] = lines.get(sq, lines["SQ1"])
    base["level"] = 0.90
    parts = [index.get((host, path, n, history, "off", loc)) for n in levels]
    if any(p is None for p in parts):
        absent = [n for n, p in zip(levels, parts) if p is None]
        return CellRow(**base, outcome=Outcome.INCONCLUSIVE, note=f"no kept run at nodes {absent}")
    rows = np.concatenate(parts)
    values = _finite(ds.runs["median_ns"][rows], key)
    if np.any(values <= 0):  # the slope is on the log scale; the timer's floor is an open pilot question
        return CellRow(
            **base, outcome=Outcome.INCONCLUSIVE, n_clusters=min(_clusters(ds, p) for p in parts), n_rows=rows.size,
            low_k=True, note=f"non-positive median_ns in {int(np.sum(values <= 0))} run(s)",
        )
    nodes = ds.runs["nodes"][rows].astype(np.int64)
    files = ds.runs["files"][rows]
    x = []
    for n in levels:
        distinct = np.unique(files[nodes == n])
        if distinct.size != 1:
            raise ValueError(f"{key}: files is not one value at nodes {n}")
        x.append(np.log(distinct[0]))
    est = slope_ci(values, ds.cluster[rows], nodes, np.array(x), B=B, rng=rng)
    outcome = classify(est, base["line"], "below")

    def fit(v, c, s, seed):
        return slope_ci(v, c, s, np.array(x), B=B, rng=seed)

    cut, ref = lc.of(host, "off")
    extra = _load_fields(fit, values, ds.cluster[rows], nodes, lc.load[rows], cut, ref, est, outcome, base["line"], "below", B, rng)
    # The fitted line of the slope, from the same per-size medians the slope used: no second fit.
    intercept = float(np.mean(np.log(est.detail["medians"])) - est.point * np.mean(est.detail["x"]))
    return CellRow(
        **base, outcome=outcome, point=est.point, lo=est.lo, hi=est.hi, intercept=intercept,
        n_clusters=est.n_clusters, n_rows=est.n_rows, low_k=est.low_k, **extra,
    )


def _median_row(ds, index, key, common, B, rng, lc) -> CellRow:
    _, host, path, history, nodes, loc = key
    sq = _sq_of(path)
    base = {**common, "kind": "median", "sq": sq, "history": history, "nodes": nodes, "run_location": loc, "exploratory": sq == "explore", "level": 0.95}
    rows = index.get((host, path, nodes, history, "off", loc))
    if rows is None:
        return CellRow(**base, outcome=None, note="no kept run")
    values = _finite(ds.runs["median_ns"][rows], key)
    if np.any(values <= 0):
        return CellRow(
            **base, outcome=Outcome.INCONCLUSIVE, n_clusters=_clusters(ds, rows), n_rows=rows.size, low_k=True,
            note=f"non-positive median_ns in {int(np.sum(values <= 0))} run(s)",
        )
    est = median_ci(values, ds.cluster[rows], B=B, rng=rng)

    def fit(v, c, s, seed):
        return median_ci(v, c, B=B, rng=seed)

    cut, ref = lc.of(host, "off")
    extra = _load_fields(fit, values, ds.cluster[rows], np.zeros(rows.size, np.int64), lc.load[rows], cut, ref, est, None, float("nan"), "below", B, rng)
    return CellRow(
        **base, outcome=None, point=est.point, lo=est.lo, hi=est.hi, n_clusters=est.n_clusters, n_rows=est.n_rows, low_k=est.low_k, **extra
    )


def _throughput_row(ds, index, key, common, lines, B, rng, lc) -> CellRow:
    _, host, path, nodes, history, loc = key
    base = {**common, "kind": "throughput", "sq": "SQ3", "history": history, "nodes": nodes, "run_location": loc, "line": lines["SQ3"], "level": 0.90}
    rows = index.get((host, path, nodes, history, "off", loc))
    if rows is None:
        return CellRow(**base, outcome=Outcome.INCONCLUSIVE, note="no kept run")
    values = _finite(ds.runs["reads_per_s"][rows], key)
    if np.any(values < 0):  # zero reads/s is a measurement (a stalled fleet) and is read; a negative rate is a defect
        return CellRow(
            **base, outcome=Outcome.INCONCLUSIVE, n_clusters=_clusters(ds, rows), n_rows=rows.size, low_k=True,
            note=f"negative reads_per_s in {int(np.sum(values < 0))} run(s)",
        )
    est = throughput_bound(values, ds.cluster[rows], B=B, rng=rng)
    outcome = classify(est, lines["SQ3"], "above")

    def fit(v, c, s, seed):
        return throughput_bound(v, c, B=B, rng=seed)

    cut, ref = lc.of(host, "off")
    extra = _load_fields(fit, values, ds.cluster[rows], np.zeros(rows.size, np.int64), lc.load[rows], cut, ref, est, outcome, lines["SQ3"], "above", B, rng)
    return CellRow(
        **base, outcome=outcome, point=est.point, lo=est.lo, hi=est.hi,
        n_clusters=est.n_clusters, n_rows=est.n_rows, low_k=est.low_k, **extra,
    )


def _share_row(ds, index, key, common, names, matrix, B, rng) -> ShareRow:
    _, host, path, nodes, history, loc = key
    base = {**common, "history": history, "nodes": nodes, "run_location": loc}
    rows = index.get((host, path, nodes, history, "on", loc))
    if rows is None:
        empty = np.zeros(0)
        return ShareRow(**base, labels=(), point=empty, lo=empty, hi=empty, n_clusters=0, n_rows=0, closure_gap=float("nan"), closure_ok=False)
    excl = matrix[rows]
    used = excl.sum(axis=0) > 0
    est = stage_shares(excl[:, used], _finite(ds.runs["wall_ns"][rows], key), ds.cluster[rows], tuple(names[used]), B=B, rng=rng)
    return ShareRow(
        **base, labels=est.labels, point=est.point, lo=est.lo, hi=est.hi, n_clusters=est.n_clusters, n_rows=est.n_rows,
        closure_gap=est.detail["closure_gap"], closure_ok=est.detail["closure_ok"], level=est.level,
    )


def share_row(ds: Dataset, index: Mapping, names: np.ndarray, matrix: np.ndarray, host: str, path: str, nodes: int,
              history: int, run_location: str = "default", *, B: int = 10_000, seed: int = 0) -> ShareRow:
    """The stage shares of one profile-on cell, seeded exactly as `run_battery` seeds it, for a caller whose cell the
    battery does not read (it reads shares at `SHARE_NODES` only). `names` and `matrix` are `_span_matrix(ds)`."""
    key = ("4shares", host, path, nodes, history, run_location)
    rng = [seed, zlib.crc32("|".join(map(str, key)).encode())]
    mine = ds.runs["host"] == host
    os_ = str(ds.runs["os"][mine][0]) if mine.any() else ""
    return _share_row(ds, index, key, {"host": host, "os": os_, "path": path}, names, matrix, B, rng)


def _finite(values: np.ndarray, key: tuple) -> np.ndarray:
    if not np.isfinite(values).all():
        raise ValueError(f"{key}: a kept run has no value (NA) for the estimator")
    return values


# ---------------------------------------------------------------------------------------------
# The write path: C1, C2 and C6 of R01 section 9. Owner: analysis_truth.
# ---------------------------------------------------------------------------------------------
#
# Each contract is judged against its own line, per host and cell, and the claim is "every contract holds on
# every host": an intersection-union test (Berger 1982), so no cell is corrected and every outcome is a row.
# A bound is one-sided at 5 %, i.e. the end of a two-sided 90 % interval (`WRITE_LEVEL`), the level the SQ2 slope
# already uses. The two ratio contracts work on the log scale, on the median of each arm's runs, resampling the
# clusters of each arm on its own (as `gain_table.gain_ci` does: pairing the arms would shrink the interval).

C1_LINE = 0.1  # slope of log write cost on log files
C2A_LINE = 1.0  # slope of log batch cost on log op count
C2B_DELTA = 0.10  # a refusal or a dry run may cost at most (1 + delta) x an accepted batch (agreed 2026-12-17)
C6A_LINE_NS = {"linux": 5e6, "macos": 5e6, "windows": 50e6}  # D4: projection median, per OS
C6B_EPSILON = 0.10  # history 10 and history 1 projection cost within +-10 % (agreed 2026-12-17)
WRITE_LEVEL = 0.90  # two-sided; its two ends are the two one-sided 95 % bounds (and the TOST at 5 %)
CONTRACTS = ("C1", "C2a", "C2b", "C6a", "C6b")

C1_EXCLUDED = ("write_refused_", "write_dryrun_")  # not write costs: their own contract (C2b)
BATCH_ACCEPTED = "write_batch_10_process"
BATCH_ARMS = ("write_refused_batch_10_process", "write_dryrun_batch_10_process")
PROJECTION = "project_outline"
EXPECTED_HOSTS = ("mac", "dlb2", "bicmsi")  # the lab hosts of the grid; a judgement over fewer is not the contract
_BATCH_K = re.compile(r"^write_batch_(\d+)_process$")


@dataclass(frozen=True)
class RatioTest:
    """A ratio of medians (test arm over reference arm), its interval and what it says about the margins.

    `ratio`, `lo` and `hi` are on the ratio scale (the interval is exp of the log-scale percentile interval).
    """

    ratio: float
    lo: float
    hi: float
    lower_margin: float  # ratio lines: 1 / (1 + eps) for a TOST, 0 for a non-inferiority test
    upper_margin: float  # 1 + delta or 1 + eps
    outcome: Outcome
    n_clusters: int  # the smaller arm's
    level: float


def log_ratio_ci(
    test: np.ndarray, test_cluster: np.ndarray, ref: np.ndarray, ref_cluster: np.ndarray,
    *, level: float = WRITE_LEVEL, B: int = 10_000, rng: Sequence[int],
) -> Estimate:
    """Log of the ratio of the two arms' medians, with the percentile interval of the log ratio of their draws.

    `rng` is a seed sequence: the test arm takes the stream `[*rng, 0]` and the reference `[*rng, 1]`.
    """
    a, b = np.asarray(test, dtype=np.float64), np.asarray(ref, dtype=np.float64)
    if np.median(a) <= 0 or np.median(b) <= 0:
        raise ValueError("a median is not positive: the log ratio is undefined")
    da = cluster_bootstrap(a, test_cluster, _median_statistic, B, [*rng, 0])
    db = cluster_bootstrap(b, ref_cluster, _median_statistic, B, [*rng, 1])
    lo, hi = _interval(np.log(da) - np.log(db), (1 - level) / 2, 1 - (1 - level) / 2)
    clusters = min(int(np.unique(test_cluster).size), int(np.unique(ref_cluster).size))
    return Estimate(float(np.log(np.median(a) / np.median(b))), float(lo), float(hi), level, clusters, a.size + b.size)


def _ratio_test(est: Estimate, lower: float, upper: float, *, lower_bounded: bool) -> RatioTest:
    """Read a log-ratio interval against the margins `lower` and `upper` (ratios).

    Support needs the interval strictly inside the margins that apply (`upper` always, `lower` when
    `lower_bounded`); an interval wholly beyond a margin is evidence against; anything else, or too few
    clusters, is inconclusive and never a pass.
    """
    lo, hi = float(est.lo), float(est.hi)
    log_lower, log_upper = (np.log(lower) if lower_bounded else -np.inf), np.log(upper)
    if est.n_clusters < MIN_CLUSTERS or not (np.isfinite(lo) and np.isfinite(hi)):
        outcome = Outcome.INCONCLUSIVE
    elif hi < log_upper and lo > log_lower:
        outcome = Outcome.SUPPORT
    elif lo > log_upper or (lower_bounded and hi < log_lower):
        outcome = Outcome.EVIDENCE_AGAINST
    else:
        outcome = Outcome.INCONCLUSIVE
    return RatioTest(float(np.exp(est.point)), float(np.exp(lo)), float(np.exp(hi)),
                     lower if lower_bounded else 0.0, upper, outcome, est.n_clusters, est.level)


def noninferiority_log_ratio(
    test: np.ndarray, test_cluster: np.ndarray, ref: np.ndarray, ref_cluster: np.ndarray,
    *, delta: float = C2B_DELTA, level: float = WRITE_LEVEL, B: int = 10_000, rng: Sequence[int],
) -> RatioTest:
    """C2(b): H0 `test` costs more than (1 + delta) x `ref`; support when the upper bound of the log ratio is below log(1 + delta).

    One-sided: a test arm that is cheaper than the reference is the good outcome, not a failure to match it.
    """
    est = log_ratio_ci(test, test_cluster, ref, ref_cluster, level=level, B=B, rng=rng)
    return _ratio_test(est, 1.0, 1.0 + delta, lower_bounded=False)


def tost_log_ratio(
    a: np.ndarray, a_cluster: np.ndarray, b: np.ndarray, b_cluster: np.ndarray,
    *, epsilon: float = C6B_EPSILON, level: float = WRITE_LEVEL, B: int = 10_000, rng: Sequence[int],
) -> RatioTest:
    """C6(b): H0 the log ratio of `a` over `b` lies outside +-log(1 + epsilon); support when both one-sided tests reject.

    Two one-sided tests at 5 % each are the 90 % interval of the log ratio lying inside the margins
    (Schuirmann), so `level` stays at 0.90; a 95 % interval would be a test at 2.5 %.
    """
    est = log_ratio_ci(a, a_cluster, b, b_cluster, level=level, B=B, rng=rng)
    return _ratio_test(est, 1.0 / (1.0 + epsilon), 1.0 + epsilon, lower_bounded=True)


@dataclass(frozen=True)
class ContractRow:
    """One cell of one contract with its estimate, interval, line and outcome.

    `point`, `lo`, `hi` are a slope (C1, C2a), a ratio of medians (C2b, C6b) or a median in ns (C6a). `line` is
    the bound the interval is read against (for C6b the upper one; `line_lo` the lower one, else NaN).
    `nodes` is 0 where the row spans sizes (C1) and `history` is 0 where it spans histories (C6b).
    """

    contract: str
    host: str
    os: str
    cell: str  # the path, or "test_path vs reference_path" for a ratio
    nodes: int
    history: int
    run_location: str
    kind: str  # slope, ratio, median
    point: float
    lo: float
    hi: float
    line: float
    line_lo: float
    level: float
    outcome: Outcome
    n_clusters: int
    note: str = ""


@dataclass(frozen=True)
class WritePathResult:
    rows: list[ContractRow]
    dataset_id: str
    origin: str
    seed: int
    B: int

    def verdicts(self) -> dict[str, Outcome]:
        """Per contract, the intersection-union reading of its rows (see `iut_outcome`)."""
        return {c: iut_outcome([r.outcome for r in self.rows if r.contract == c]) for c in CONTRACTS}


def iut_outcome(outcomes: Sequence[Outcome]) -> Outcome:
    """Every cell must support: support only if all do, evidence against if any one is, inconclusive otherwise (also for no cell)."""
    outcomes = list(outcomes)
    if outcomes and all(o is Outcome.SUPPORT for o in outcomes):
        return Outcome.SUPPORT
    if any(o is Outcome.EVIDENCE_AGAINST for o in outcomes):
        return Outcome.EVIDENCE_AGAINST
    return Outcome.INCONCLUSIVE


def _stream(*key) -> list:
    return [zlib.crc32("|".join(map(str, key)).encode())]


def _is_write_cell(path: str) -> bool:
    return path.startswith("write_") and not path.startswith(C1_EXCLUDED)


def _slope_of(ds: Dataset, parts: Sequence[np.ndarray], strata: Sequence[float], x: Sequence[float], B: int, rng) -> Estimate | None:
    """`slope_ci` over cell row-groups `parts`, one per stratum, with the stratum labels and the abscissa `x`; None when a median is not positive."""
    rows = np.concatenate(parts)
    values = _finite(ds.runs["median_ns"][rows], ("slope",))
    if np.any(values <= 0):  # the slope is on the log scale: the timer's floor makes the cell unreadable, never an error
        return None
    stratum = np.concatenate([np.full(p.size, s) for p, s in zip(parts, strata)])
    return slope_ci(values, ds.cluster[rows], stratum, np.asarray(x, dtype=np.float64), level=WRITE_LEVEL, B=B, rng=rng)


def judge_write_path(ds: Dataset, *, B: int = 10_000, seed: int = 0) -> WritePathResult:
    """Every C1, C2, C6 cell that `ds` holds (profile off), each read against its line.

    The cells come from the data: a cell the contract needs and the data lacks is a row only where one of its
    arms is present (inconclusive, with a note); a contract with no cell at all is inconclusive in `verdicts()`.
    Each cell draws from `[seed, crc32 of its key]`, so a result depends on neither the order cells are
    visited nor which other cells exist.
    """
    index = {k: v for k, v in ds.cells().items() if k[4] == "off"}
    os_of = {str(h): str(ds.runs["os"][ds.runs["host"] == h][0]) for h in np.unique(ds.runs["host"])}
    rows: list[ContractRow] = []

    def add(contract, key, cell, nodes, history, loc, kind, line, outcome, n_clusters, line_lo=float("nan"), **est):
        host = key[0]
        rows.append(ContractRow(contract, host, os_of[host], cell, nodes, history, loc, kind,
                                est.get("point", float("nan")), est.get("lo", float("nan")), est.get("hi", float("nan")),
                                line, line_lo, est.get("level", WRITE_LEVEL), outcome, n_clusters, est.get("note", "")))

    def rng_of(*key):
        return [seed, *_stream(*key)]

    # C1: slope of write cost on log files, per host, write cell, history and location
    groups: dict[tuple, dict[int, np.ndarray]] = {}
    for (host, path, nodes, history, _, loc), sel in index.items():
        if (_is_write_cell(path) and not _BATCH_K.match(path)) or path == BATCH_ACCEPTED:
            groups.setdefault((host, path, history, loc), {})[nodes] = sel
    for (host, path, history, loc), by_nodes in sorted(groups.items()):
        levels = sorted(by_nodes)
        key = (host, path, history, loc)
        if len(levels) < 2:
            add("C1", key, path, 0, history, loc, "slope", C1_LINE, Outcome.INCONCLUSIVE, 0, note=f"one size only: {levels}")
            continue
        x = []
        for n in levels:
            files = np.unique(ds.runs["files"][by_nodes[n]])
            if files.size != 1:
                raise ValueError(f"{key}: files is not one value at nodes {n}")
            x.append(np.log(files[0]))
        est = _slope_of(ds, [by_nodes[n] for n in levels], levels, x, B, rng_of("C1", *key))
        if est is None:
            add("C1", key, path, 0, history, loc, "slope", C1_LINE, Outcome.INCONCLUSIVE, 0, note="non-positive median_ns: no slope")
            continue
        add("C1", key, path, 0, history, loc, "slope", C1_LINE, classify(est, C1_LINE, "below"), est.n_clusters,
            point=est.point, lo=est.lo, hi=est.hi)

    # C2(a): slope of batch cost on log op count, at each size and history
    sweeps: dict[tuple, dict[int, np.ndarray]] = {}
    for (host, path, nodes, history, _, loc), sel in index.items():
        m = _BATCH_K.match(path)
        if m:
            sweeps.setdefault((host, nodes, history, loc), {})[int(m.group(1))] = sel
    for (host, nodes, history, loc), by_k in sorted(sweeps.items()):
        ks = sorted(by_k)
        key = (host, nodes, history, loc)
        if len(ks) < 2:
            continue  # a batch of one op count is a C1 cell, not a sweep
        est = _slope_of(ds, [by_k[k] for k in ks], ks, np.log(ks), B, rng_of("C2a", *key))
        if est is None:
            add("C2a", key, "write_batch_k_process", nodes, history, loc, "slope", C2A_LINE, Outcome.INCONCLUSIVE, 0, note="non-positive median_ns: no slope")
            continue
        add("C2a", key, "write_batch_k_process", nodes, history, loc, "slope", C2A_LINE, classify(est, C2A_LINE, "below"), est.n_clusters,
            point=est.point, lo=est.lo, hi=est.hi)

    def arm(host, path, nodes, history, loc):
        sel = index.get((host, path, nodes, history, "off", loc))
        if sel is None:
            return None
        values, cluster = ds.runs["median_ns"][sel], ds.cluster[sel]
        finite = np.isfinite(values)
        return (values[finite], cluster[finite]) if finite.any() else None

    def ratio_row(contract, key, name, nodes, history, loc, a, b, line_fn, lower, upper):
        if a is None or b is None:
            add(contract, key, name, nodes, history, loc, "ratio", upper, Outcome.INCONCLUSIVE, 0, line_lo=lower, note="an arm has no kept run")
        elif np.median(a[0]) <= 0 or np.median(b[0]) <= 0:
            add(contract, key, name, nodes, history, loc, "ratio", upper, Outcome.INCONCLUSIVE, 0, line_lo=lower, note="a median is not positive: no ratio")
        else:
            t = line_fn(a[0], a[1], b[0], b[1], B=B, rng=rng_of(contract, *key))
            add(contract, key, name, nodes, history, loc, "ratio", upper, t.outcome, t.n_clusters, line_lo=lower,
                point=t.ratio, lo=t.lo, hi=t.hi, level=t.level)

    # C2(b): refusal and dry run against the accepted batch of the same ops, per host, size, history
    cells_b = {(h, n, hist, loc) for (h, p, n, hist, _, loc) in index if p in BATCH_ARMS}
    for host, nodes, history, loc in sorted(cells_b):
        for test_path in BATCH_ARMS:
            ratio_row("C2b", (host, test_path, nodes, history, loc), f"{test_path} vs {BATCH_ACCEPTED}", nodes, history, loc,
                      arm(host, test_path, nodes, history, loc), arm(host, BATCH_ACCEPTED, nodes, history, loc),
                      noninferiority_log_ratio, 0.0, 1.0 + C2B_DELTA)

    # C6: projection cost, per host, size and location
    cells_p = {(h, n, loc) for (h, p, n, _, _, loc) in index if p == PROJECTION}
    for host, nodes, loc in sorted(cells_p):
        for history in sorted({k[3] for k in index if k[:3] == (host, PROJECTION, nodes) and k[5] == loc}):
            sel = index[(host, PROJECTION, nodes, history, "off", loc)]
            values, cluster = _finite(ds.runs["median_ns"][sel], (host, nodes, history)), ds.cluster[sel]
            line = C6A_LINE_NS[os_of[host]]
            est = median_ci(values, cluster, level=WRITE_LEVEL, B=B, rng=rng_of("C6a", host, nodes, history, loc))
            add("C6a", (host,), PROJECTION, nodes, history, loc, "median", line, classify(est, line, "below"), est.n_clusters,
                point=est.point, lo=est.lo, hi=est.hi)
        ratio_row("C6b", (host, nodes, loc), f"{PROJECTION} history 10 vs 1", nodes, 0, loc,
                  arm(host, PROJECTION, nodes, 10, loc), arm(host, PROJECTION, nodes, 1, loc),
                  tost_log_ratio, 1.0 / (1.0 + C6B_EPSILON), 1.0 + C6B_EPSILON)
    return WritePathResult(rows, ds.dataset_id, str(ds.runs["origin"][0]) if ds.runs["origin"].size else "", seed, B)


def require_complete(result: WritePathResult, hosts: Sequence[str] = EXPECTED_HOSTS) -> WritePathResult:
    """Add an inconclusive row, naming what is missing, for every expected cell a host lacks.

    The expected grid is every (contract, cell, size, history, location) any host holds, on every host in
    `hosts`: an intersection-union over a subset of the hosts or cells would pass on what it saw. A host
    with no row at all is missing everywhere. Hosts beyond `hosts` keep their rows and are not required.
    """
    grid = {(r.contract, r.cell, r.nodes, r.history, r.run_location, r.kind, r.line, r.line_lo, r.level) for r in result.rows}
    have = {(r.host, r.contract, r.cell, r.nodes, r.history, r.run_location) for r in result.rows}
    os_of = {r.host: r.os for r in result.rows}
    extra = [ContractRow(c, h, os_of.get(h, ""), cell, nodes, hist, loc, kind, float("nan"), float("nan"), float("nan"), line, line_lo, level,
                         Outcome.INCONCLUSIVE, 0, f"missing: host {h} has no {cell} at nodes {nodes} history {hist}" + ("" if h in os_of else " (host absent)"))
             for h in hosts for (c, cell, nodes, hist, loc, kind, line, line_lo, level) in sorted(grid, key=repr)
             if (h, c, cell, nodes, hist, loc) not in have]
    return WritePathResult([*result.rows, *extra], result.dataset_id, result.origin, result.seed, result.B)


def _manifests(target: Path) -> list[Path]:
    """The manifest of a dataset directory: its own `manifest.json`, else one per host in its subdirectories."""
    if target.is_file():
        return [target]
    own = sorted(target.glob("manifest*.json"))
    return own or sorted(target.glob("*/manifest*.json"))


def judge_directory(target: str | Path, *, B: int = 10_000, seed: int = 0, hosts: Sequence[str] = EXPECTED_HOSTS) -> WritePathResult:
    """Judge a dataset directory: one result over the manifests found (a host per subdirectory is the shape of `data/write_path/<version>/`)."""
    target = Path(target)
    manifests = _manifests(target)
    if not manifests:
        raise FileNotFoundError(f"{target}: no manifest*.json here or one level down")
    rows, origin, ids = [], "", []
    for manifest in manifests:
        part = judge_write_path(load.load_dataset(manifest), B=B, seed=seed)
        rows += part.rows
        origin, ids = part.origin, ids + [part.dataset_id]
    return require_complete(WritePathResult(rows, "+".join(sorted(set(ids))), origin, seed, B), hosts)


def _fmt(value: float) -> str:
    return "" if np.isnan(value) else f"{value:.4g}"


def format_write_path(result: WritePathResult) -> str:
    """Every row, then the verdict of each contract: nothing is left out, nulls included."""
    head = f"{'contract':<9}{'host':<8}{'cell':<62}{'nodes':>6}{'hist':>5}  {'point':>9} {'lo':>9} {'hi':>9}  {'line':>9}  outcome"
    lines = [head]
    for r in result.rows:
        bounds = f"{_fmt(r.line_lo)}..{_fmt(r.line)}" if not np.isnan(r.line_lo) else _fmt(r.line)
        lines.append(f"{r.contract:<9}{r.host:<8}{r.cell:<62}{r.nodes:>6}{r.history:>5}  {_fmt(r.point):>9} {_fmt(r.lo):>9} {_fmt(r.hi):>9}  "
                     f"{bounds:>9}  {r.outcome.value}{('  ' + r.note) if r.note else ''}")
    lines.append("")
    lines.append(f"dataset {result.dataset_id} ({result.origin}), seed {result.seed}, B {result.B}; a bound is one-sided at 5 % (90 % two-sided interval); every cell must support (intersection-union)")
    for contract, outcome in result.verdicts().items():
        count = sum(r.contract == contract for r in result.rows)
        lines.append(f"{contract:<5}{outcome.value:<18}{count} cells")
    return "\n".join(lines)


# ---------------------------------------------------------------------------------------------
# C9 to C12: the writer lock's hold, the capacity at the agreed rate, readers under writers
# ---------------------------------------------------------------------------------------------
#
# The unit of replication is the run. C9 to C12 read one number per run (the median hold of its accepted writes, or
# its reads/s) except the capacity cell, whose 99th percentile needs every write. A write's hold is the sum over its
# lock takes (`hold_ns` of `writes.csv`); a refused write holds nothing and is counted, not timed.

C9_LINE = 0.1  # slope of log hold on log files: the C1 line
C10_CEILING = 0.25  # the ceiling of C10's margin (E3): a margin above it goes to Eliott, priced
C12_CEILING = 0.10  # the ceiling of C12's margin
CAPACITY_RATE = 30.0  # E2: writes per second at peak
CAPACITY_HOLD_LINE_NS = {"linux": 17e6, "macos": 17e6, "windows": 170e6}  # rho_max / lambda; Windows is D4's ten times
HOLD_ARM = "conc_procs_p30_w4"  # four writer processes among 26 readers
REFERENCE_ARM = "conc_procs_p30_wp1"  # one writer process among 29 readers
CAPACITY_CELL = "conc_procs_c11_r30"
RATIO_SIZES = (1600, 16000)
CAPACITY_NODES = 16000
CONCURRENCY_CONTRACTS = ("C9", "C10", "C11", "C12")
MIN_RUNS = 3  # runs of an arm below which a ratio never reads as a result
_MARGIN_ENTRY = re.compile(r"^margin:(C10|C12):(\w+)=([0-9.]+)")
_WRITES_NUMBERS = ("writer", "seq", "at_ns", "ask_ns", "wait_ns", "hold_ns", "hold_max_ns", "takes", "exact", "writer_procs")


def read_writes(path: str | Path) -> dict[str, np.ndarray]:
    """`writes.csv` as columns: the numbers as floats (`NA` is nan), `run_id`, `outcome` and `kind` as strings."""
    with open(path, newline="") as handle:
        rows = list(csv.DictReader(handle))
    names = list(rows[0]) if rows else []
    out: dict[str, np.ndarray] = {}
    for name in names:
        col = [r[name] for r in rows]
        out[name] = np.array([float("nan") if c == "NA" else float(c) for c in col]) if name in _WRITES_NUMBERS else np.array(col, dtype=str)
    return out


def writes_of(manifest: str | Path) -> dict[str, np.ndarray] | None:
    """The `writes` dataset a manifest declares, or None when it declares none."""
    manifest = Path(manifest)
    declared = {d["id"]: d for d in json.loads(manifest.read_text())["datasets"]}
    return read_writes(manifest.parent / declared["writes"]["path"]) if "writes" in declared else None


def margins_from_manifest(manifest: str | Path) -> dict[tuple[str, str], float]:
    """The margins the evolution log records, as `{(contract, host): delta}`: entries `margin:C10:<host>=<delta> ...` (E3).

    A margin is read from the log and never from a constant: a missing one leaves its rows inconclusive.
    """
    entries = [str(e.get("change", "")) for e in json.loads(Path(manifest).read_text())["evolution_log"]]
    return {(m[1], m[2]): float(m[3]) for e in entries if (m := _MARGIN_ENTRY.match(e))}


@dataclass(frozen=True)
class ArmRuns:
    """What one cell's kept runs say, one value each: the median hold of the run's accepted writes and its reads/s."""

    hold_ns: np.ndarray
    reads_per_s: np.ndarray
    cluster: np.ndarray
    files: float


def arm_runs(ds: Dataset, writes: Mapping[str, np.ndarray]) -> dict[tuple, ArmRuns]:
    """The conc cells of `ds` (profile off) by `(host, path, nodes, history)`, with each run's median hold from `writes`.

    A run with no accepted write has no hold and is left out of the hold (it stays in reads/s).
    """
    accepted = writes["outcome"] == "accepted"
    order = np.argsort(writes["run_id"][accepted], kind="stable")
    ids = writes["run_id"][accepted][order]
    holds = writes["hold_ns"][accepted][order]
    cuts = np.flatnonzero(ids[1:] != ids[:-1]) + 1
    held = {str(g[0]): float(np.median(h)) for g, h in zip(np.split(ids, cuts), np.split(holds, cuts))} if ids.size else {}
    out = {}
    for (host, path, nodes, history, build, loc), rows in ds.cells().items():
        if build != "off" or not path.startswith("conc_procs_") or loc not in ("default", "workspace"):
            continue
        run_ids = ds.runs["run_id"][rows]
        has = np.array([r in held for r in run_ids])
        out[(host, path, nodes, history)] = ArmRuns(
            np.array([held[r] for r in run_ids[has]]), ds.runs["reads_per_s"][rows], ds.cluster[rows][has],
            float(np.unique(ds.runs["files"][rows])[0]))
    return out


def mean_log_ratio(test: np.ndarray, ref: np.ndarray, *, level: float = WRITE_LEVEL) -> tuple[float, float, float, float]:
    """Mean log of `test` less mean log of `ref` over runs, its two one-sided `(1 + level) / 2` bounds, and Welch's degrees of freedom.

    Unpaired: the arms are separate runs. `level` is two-sided, so its ends are the two one-sided 95 % bounds of the tests.
    """
    from scipy.stats import t

    a, b = np.log(np.asarray(test, dtype=np.float64)), np.log(np.asarray(ref, dtype=np.float64))
    va, vb = a.var(ddof=1) / a.size, b.var(ddof=1) / b.size
    se = float(np.sqrt(va + vb))
    df = float((va + vb) ** 2 / (va**2 / (a.size - 1) + vb**2 / (b.size - 1))) if se > 0 else float(a.size + b.size - 2)
    half = float(t.ppf((1 + level) / 2, df)) * se
    d = float(a.mean() - b.mean())
    return d, d - half, d + half, df


def ratio_of_runs(test: np.ndarray, ref: np.ndarray, delta: float, *, direction: Direction, level: float = WRITE_LEVEL) -> RatioTest:
    """The non-inferiority test of C10 (`below`: ratio <= 1 + delta) or C12 (`above`: ratio >= 1 - delta) on the mean log ratio over runs.

    Support needs the one-sided 95 % bound on the safe side of the margin; evidence against, the other bound beyond it.
    """
    if min(test.size, ref.size) < MIN_RUNS or np.any(test <= 0) or np.any(ref <= 0):
        return RatioTest(float("nan"), float("nan"), float("nan"), 1 - delta if direction == "above" else 0.0, 1 + delta if direction == "below" else 0.0,
                         Outcome.INCONCLUSIVE, int(min(test.size, ref.size)), level)
    d, lo, hi, _ = mean_log_ratio(test, ref, level=level)
    edge = np.log(1 + delta) if direction == "below" else np.log(1 - delta)
    if direction == "below":
        outcome = Outcome.SUPPORT if hi < edge else Outcome.EVIDENCE_AGAINST if lo > edge else Outcome.INCONCLUSIVE
    else:
        outcome = Outcome.SUPPORT if lo > edge else Outcome.EVIDENCE_AGAINST if hi < edge else Outcome.INCONCLUSIVE
    return RatioTest(float(np.exp(d)), float(np.exp(lo)), float(np.exp(hi)), 1 - delta if direction == "above" else 0.0,
                     1 + delta if direction == "below" else 0.0, outcome, int(min(test.size, ref.size)), level)


def p99_order_bound(values: np.ndarray, level: float) -> float:
    """The distribution-free one-sided upper bound on the p99 of `values` at `level`: the smallest order statistic x(k) with P(Bin(n, 0.99) < k) >= level.

    Exact for independent writes whatever their distribution; the cluster bootstrap is what carries the runs' own spread.
    """
    from scipy.stats import binom

    x = np.sort(np.asarray(values, dtype=np.float64))
    k = int(binom.ppf(level, x.size, 0.99)) + 1  # P(Bin < k) = P(Bin <= k - 1) >= level
    return float(x[min(k, x.size) - 1])


def saturation_share(rate: float, hold_s: float, exact_hold_s: float) -> float:
    """The share s of writes presenting `expected_tree_rev` at which the lock saturates: s* = (1 - rate*h) / (rate*(he - h)).

    `h` is the mean hold of the other writes and `he` that of the exact class, both in seconds, `rate` writes a second;
    the lock's utilisation is rate * ((1 - s) h + s he), which reaches 1 at s*. Above 1 the lock holds even if every write
    presents one; at 0 it is saturated before any does. An exact class that holds no longer than the rest never saturates it.
    """
    if exact_hold_s <= hold_s:
        return float("inf")
    return float(max((1.0 - rate * hold_s) / (rate * (exact_hold_s - hold_s)), 0.0))


@dataclass(frozen=True)
class ClassRow:
    """What the capacity cell says of the writes that present `expected_tree_rev`, reported beside the others (E5), on no line."""

    host: str
    nodes: int
    writes: int
    exact_writes: int
    stale: int
    hold_mean_ns: float  # the writes that present no tree rev
    exact_hold_mean_ns: float
    exact_hold_p90_ns: float
    exact_hold_max_ns: float
    exact_wait_mean_ns: float
    wait_mean_ns: float
    share: float  # the share the cell tested
    saturation_share: float  # s*: the share at which the lock saturates at the agreed rate
    writer_procs: int
    missed_note: str = ""


@dataclass(frozen=True)
class ConcurrencyResult:
    rows: list[ContractRow]
    classes: list[ClassRow]
    dataset_id: str
    origin: str
    seed: int
    B: int

    def verdicts(self) -> dict[str, Outcome]:
        return {c: iut_outcome([r.outcome for r in self.rows if r.contract == c]) for c in CONCURRENCY_CONTRACTS}


def _p99_statistic(g: np.ndarray) -> np.ndarray:
    return np.nanpercentile(g.reshape(g.shape[0], -1), 99, axis=1)


def judge_concurrency(ds: Dataset, writes: Mapping[str, np.ndarray], *, margins: Mapping[tuple[str, str], float] | None = None,
                      B: int = 10_000, seed: int = 0) -> ConcurrencyResult:
    """C9 to C12 of every host `ds` holds: the rows of each, the capacity cell's exact class, and nothing left out.

    `margins` maps `(contract, host)` to the delta of C10 and C12 (`margins_from_manifest`); a host without one has
    inconclusive C10 and C12 rows saying so, and so has a margin above its ceiling (it goes to Eliott).
    """
    margins = dict(margins or {})
    arms = arm_runs(ds, writes)
    os_of = {str(h): str(ds.runs["os"][ds.runs["host"] == h][0]) for h in np.unique(ds.runs["host"])}
    hosts = sorted({k[0] for k in arms})
    rows: list[ContractRow] = []
    classes: list[ClassRow] = []

    def add(contract, host, cell, nodes, kind, line, outcome, n, line_lo=float("nan"), **est):
        rows.append(ContractRow(contract, host, os_of[host], cell, nodes, 10, "default", kind, est.get("point", float("nan")),
                                est.get("lo", float("nan")), est.get("hi", float("nan")), line, line_lo, est.get("level", WRITE_LEVEL),
                                outcome, n, est.get("note", "")))

    def rng_of(*key):
        return [seed, *_stream(*key)]

    for host in hosts:
        # C9: the slope of the median hold on log files, four writers
        sized = {k[2]: v for k, v in arms.items() if k[0] == host and k[1] == HOLD_ARM and k[3] == 10 and v.hold_ns.size}
        if len(sized) < 2:
            add("C9", host, HOLD_ARM, 0, "slope", C9_LINE, Outcome.INCONCLUSIVE, 0, note=f"sizes with writes: {sorted(sized)}")
        else:
            levels = sorted(sized)
            values = np.concatenate([sized[n].hold_ns for n in levels])
            if np.any(values <= 0):
                add("C9", host, HOLD_ARM, 0, "slope", C9_LINE, Outcome.INCONCLUSIVE, 0, note="a hold of 0 ns: no slope")
            else:
                est = slope_ci(values, np.concatenate([sized[n].cluster for n in levels]), np.concatenate([np.full(sized[n].hold_ns.size, n) for n in levels]),
                               np.log([sized[n].files for n in levels]), level=WRITE_LEVEL, B=B, rng=rng_of("C9", host))
                add("C9", host, HOLD_ARM, 0, "slope", C9_LINE, classify(est, C9_LINE, "below"), est.n_clusters, point=est.point, lo=est.lo, hi=est.hi)
        # C10 and C12: four writers against one, per size
        for contract, ceiling, direction in (("C10", C10_CEILING, "below"), ("C12", C12_CEILING, "above")):
            for nodes in RATIO_SIZES:
                four, one = arms.get((host, HOLD_ARM, nodes, 10)), arms.get((host, REFERENCE_ARM, nodes, 10))
                name = f"{HOLD_ARM} vs {REFERENCE_ARM}"
                line = (1 + margins.get((contract, host), np.nan)) if direction == "below" else (1 - margins.get((contract, host), np.nan))
                if four is None or one is None:
                    add(contract, host, name, nodes, "ratio", line, Outcome.INCONCLUSIVE, 0, note="an arm has no kept run")
                    continue
                delta = margins.get((contract, host))
                if delta is None:
                    add(contract, host, name, nodes, "ratio", float("nan"), Outcome.INCONCLUSIVE, 0, note="no margin in the evolution log (E3)")
                    continue
                if delta > ceiling:
                    add(contract, host, name, nodes, "ratio", line, Outcome.INCONCLUSIVE, 0, note=f"margin {delta:g} is above the ceiling {ceiling:g}: it goes to Eliott")
                    continue
                a, b = (four.hold_ns, one.hold_ns) if contract == "C10" else (four.reads_per_s, one.reads_per_s)
                a, b = a[np.isfinite(a)], b[np.isfinite(b)]
                t = ratio_of_runs(a, b, delta, direction=direction)
                add(contract, host, name, nodes, "ratio", line, t.outcome, t.n_clusters, point=t.ratio, lo=t.lo, hi=t.hi, level=t.level)
        # C11: refusals over every write, and the upper bound of the hold p99 of the writes that present no tree rev
        cell_rows = ds.cells().get((host, CAPACITY_CELL, CAPACITY_NODES, 10, "off", "default"))
        if cell_rows is None:
            add("C11", host, CAPACITY_CELL, CAPACITY_NODES, "count", 0.0, Outcome.INCONCLUSIVE, 0, note="no kept run of the capacity cell")
            continue
        run_ids = ds.runs["run_id"][cell_rows]
        of_run = {r: i for i, r in enumerate(run_ids)}
        keep = np.array([r in of_run for r in writes["run_id"]])
        w = {k: v[keep] for k, v in writes.items()}
        index = np.array([of_run[r] for r in w["run_id"]], dtype=np.int64)
        refused = int(np.sum(w["outcome"] == "refused"))
        n_writes = int(w["run_id"].size)
        add("C11", host, f"{CAPACITY_CELL} refused writes", CAPACITY_NODES, "count", 0.0,
            Outcome.INCONCLUSIVE if n_writes == 0 else Outcome.EVIDENCE_AGAINST if refused else Outcome.SUPPORT, int(np.unique(index).size),
            point=float(refused), note=f"{refused} of {n_writes} writes refused (the lock's timeout; stale revisions are not refusals)")
        plain = (w["exact"] == 0) & (w["outcome"] == "accepted")
        line = CAPACITY_HOLD_LINE_NS[os_of[host]]
        if plain.sum() < 2 or np.unique(index[plain]).size < MIN_CLUSTERS:
            add("C11", host, f"{CAPACITY_CELL} hold p99", CAPACITY_NODES, "p99", line, Outcome.INCONCLUSIVE, 0, note="too few writes or runs for a p99")
        else:
            draws = cluster_bootstrap(w["hold_ns"][plain], index[plain], _p99_statistic, B, rng_of("C11", host))
            lo, hi = _interval(draws, (1 - WRITE_LEVEL) / 2, 1 - (1 - WRITE_LEVEL) / 2)
            # a percentile bootstrap of a p99 covers about 91 % (known truth), not 95: the bound is never below the order-statistic one
            hi = max(float(hi), p99_order_bound(w["hold_ns"][plain], 1 - (1 - WRITE_LEVEL) / 2))
            est = Estimate(float(np.percentile(w["hold_ns"][plain], 99)), float(lo), float(hi), WRITE_LEVEL, int(np.unique(index[plain]).size), int(plain.sum()))
            add("C11", host, f"{CAPACITY_CELL} hold p99", CAPACITY_NODES, "p99", line, classify(est, line, "below"), est.n_clusters,
                point=est.point, lo=est.lo, hi=est.hi)
        # the class that presents a tree rev: described, on no line
        ex = w["exact"] == 1
        done = w["outcome"] == "accepted"
        mean = lambda v: float(np.mean(v)) if v.size else float("nan")
        h, he = mean(w["hold_ns"][plain]), mean(w["hold_ns"][ex & done])
        classes.append(ClassRow(
            host, CAPACITY_NODES, n_writes, int(ex.sum()), int(np.sum(w["outcome"] == "stale")), h, he,
            float(np.percentile(w["hold_ns"][ex & done], 90)) if (ex & done).any() else float("nan"),
            float(np.max(w["hold_ns"][ex & done])) if (ex & done).any() else float("nan"), mean(w["wait_ns"][ex]), mean(w["wait_ns"][~ex]),
            float(ex.sum() / n_writes) if n_writes else float("nan"),
            saturation_share(CAPACITY_RATE, h * 1e-9, he * 1e-9) if np.isfinite(h) and np.isfinite(he) else float("nan"),
            int(np.max(w["writer_procs"])) if n_writes else 0))
    return ConcurrencyResult(rows, classes, ds.dataset_id, str(ds.runs["origin"][0]) if ds.runs["origin"].size else "", seed, B)


def format_concurrency(result: ConcurrencyResult) -> str:
    """Every row, the exact class of the capacity cell, then the verdict of each contract."""
    lines = [f"{'contract':<9}{'host':<8}{'cell':<52}{'nodes':>6}  {'point':>9} {'lo':>9} {'hi':>9}  {'line':>9}  outcome"]
    for r in result.rows:
        bounds = f"{_fmt(r.line_lo)}..{_fmt(r.line)}" if not np.isnan(r.line_lo) else _fmt(r.line)
        lines.append(f"{r.contract:<9}{r.host:<8}{r.cell:<52}{r.nodes:>6}  {_fmt(r.point):>9} {_fmt(r.lo):>9} {_fmt(r.hi):>9}  {bounds:>9}  {r.outcome.value}{('  ' + r.note) if r.note else ''}")
    lines += ["", "writes that present expected_tree_rev (capacity cell), on no line:"]
    for c in result.classes:
        lines.append(f"  {c.host:<7} {c.exact_writes} of {c.writes} writes ({c.share:.3f}), {c.stale} stale; hold mean {c.exact_hold_mean_ns / 1e6:.2f} ms, p90 {c.exact_hold_p90_ns / 1e6:.2f} ms, "
                     f"max {c.exact_hold_max_ns / 1e6:.2f} ms vs {c.hold_mean_ns / 1e6:.2f} ms for the rest; wait mean {c.exact_wait_mean_ns / 1e6:.2f} vs {c.wait_mean_ns / 1e6:.2f} ms; "
                     f"the lock saturates at a share of {c.saturation_share:.3f} ({c.writer_procs} writer processes)")
    lines.append("")
    lines.append(f"dataset {result.dataset_id} ({result.origin}), seed {result.seed}, B {result.B}; a bound is one-sided at 5 %; every cell must support (intersection-union)")
    for contract, outcome in result.verdicts().items():
        lines.append(f"{contract:<5}{outcome.value:<18}{sum(r.contract == contract for r in result.rows)} rows")
    return "\n".join(lines)


def main(argv=None) -> int:
    """Judge C1, C2 and C6 of a write-path dataset directory against their lines; exit 0 only when all five contracts support on every expected host and cell."""
    parser = argparse.ArgumentParser(prog="python -m rdm_analysis.battery", description=main.__doc__)
    parser.add_argument("--judge", type=Path, required=True, metavar="DIR", help="a dataset directory: a manifest*.json, or one directory per host that holds one")
    parser.add_argument("--B", type=int, default=10_000)
    parser.add_argument("--seed", type=int, default=0)
    parser.add_argument("--hosts", default=",".join(EXPECTED_HOSTS), help="the hosts every cell is required on (default: %(default)s)")
    args = parser.parse_args(argv)
    result = judge_directory(args.judge, B=args.B, seed=args.seed, hosts=[h for h in args.hosts.split(",") if h])
    print(format_write_path(result))
    return 0 if all(o is Outcome.SUPPORT for o in result.verdicts().values()) else 1


if __name__ == "__main__":
    raise SystemExit(main())
