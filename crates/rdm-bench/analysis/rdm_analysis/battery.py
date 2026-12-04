"""The estimators of SQ1 to SQ3 and the stage shares, on one vectorised cluster bootstrap.

Owner: analysis_battery. `cluster_bootstrap` is the only place that draws random numbers: every
estimator hands it per-run values, the cluster each run belongs to and a statistic written as
array operations over all resamples at once. Nothing loops over resamples.
"""

from __future__ import annotations

from dataclasses import dataclass, field
from typing import Callable, Sequence

import numpy as np

# An int or a sequence of ints seeds a generator inside the engine, so the callers never need numpy.random.
Seed = "np.random.Generator | int | Sequence[int]"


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
    perm = np.lexsort((np.arange(n_clusters), of_cluster))  # clusters by stratum, then first appearance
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
    """SQ3: median of the per-run reads/s with its lower (`lo`) and upper (`hi`) one-sided 1-alpha bounds."""
    vals = np.asarray(values, dtype=np.float64)
    draws = cluster_bootstrap(vals, cluster_index, _median_statistic, B, rng)
    lo, hi = _interval(draws, alpha, 1 - alpha)
    return Estimate(float(np.median(vals)), float(lo), float(hi), 1 - 2 * alpha, int(np.unique(cluster_index).size), vals.size)
