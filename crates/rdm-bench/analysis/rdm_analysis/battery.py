"""The estimators of SQ1 to SQ3 and the stage shares, on one vectorised cluster bootstrap.

Owner: analysis_battery. `cluster_bootstrap` is the only place that draws random numbers: every
estimator hands it per-run values, the cluster each run belongs to and a statistic written as
array operations over all resamples at once. Nothing loops over resamples.
"""

from __future__ import annotations

import enum
import zlib
from dataclasses import dataclass, field
from pathlib import Path
from typing import Callable, Literal, Mapping, Sequence

import numpy as np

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
    n_clusters: int = 0  # for a slope, the smallest per-size count
    n_rows: int = 0
    low_k: bool = True  # fewer than `LOW_K` clusters
    exploratory: bool = False
    note: str = ""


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


def _span_matrix(ds: Dataset) -> tuple[np.ndarray, np.ndarray]:
    """Stage names and a `(runs, stages)` matrix of the exclusive span time of each kept run."""
    stages = ds.stages
    spans = stages["kind"] == "span"
    names, which = np.unique(stages["stage"][spans], return_inverse=True)
    exclusive = stages["exclusive_ns"][spans]
    if np.isnan(exclusive).any():
        raise ValueError("stages: a span row has no exclusive_ns")
    matrix = np.zeros((ds.runs["run_id"].size, names.size))
    np.add.at(matrix, (ds.stage_run[spans], which), exclusive)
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
    rows, share_rows = [], []
    for key, levels in jobs:
        rng = [seed, zlib.crc32("|".join(map(str, key)).encode())]  # a stable function of the cell, not of the job list
        kind, host = key[0], key[1]
        common = {"host": host, "os": os_of[host], "path": key[2]}
        if kind == "1slope":
            rows.append(_slope_row(ds, index, key, levels, common, lines, B, rng))
        elif kind == "2median":
            rows.append(_median_row(ds, index, key, common, B, rng))
        elif kind == "3throughput":
            rows.append(_throughput_row(ds, index, key, common, lines, B, rng))
        else:
            share_rows.append(_share_row(ds, index, key, common, names, matrix, B, rng))
    pattern = {h: pattern_of([r for r in rows if r.host == h]) for h in sorted(hosts)}
    pattern["all"] = pattern_of(rows)
    holed = any(r.n_clusters == 0 and not r.exploratory for r in rows)
    if (absent or holed) and pattern["all"] is Pattern.SUPPORT:
        pattern["all"] = Pattern.INCONCLUSIVE  # R01 needs every cell on every OS: a missing one is no support
    return BatteryResult(rows, share_rows, pattern, attrition, absent, ds.dataset_id, ds.origin, seed, B)


def _sq_of(path: str) -> str:
    return next((sq for sq, paths in SQ_PATHS.items() if path in paths), "explore")


def _clusters(ds, rows: np.ndarray) -> int:
    return int(np.unique(ds.cluster[rows]).size)


def _slope_row(ds, index, key, levels, common, lines, B, rng) -> CellRow:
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
    return CellRow(
        **base, outcome=classify(est, base["line"], "below"), point=est.point, lo=est.lo, hi=est.hi,
        n_clusters=est.n_clusters, n_rows=est.n_rows, low_k=est.low_k,
    )


def _median_row(ds, index, key, common, B, rng) -> CellRow:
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
    return CellRow(
        **base, outcome=None, point=est.point, lo=est.lo, hi=est.hi, n_clusters=est.n_clusters, n_rows=est.n_rows, low_k=est.low_k
    )


def _throughput_row(ds, index, key, common, lines, B, rng) -> CellRow:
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
    return CellRow(
        **base, outcome=classify(est, lines["SQ3"], "above"), point=est.point, lo=est.lo, hi=est.hi,
        n_clusters=est.n_clusters, n_rows=est.n_rows, low_k=est.low_k,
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


def _finite(values: np.ndarray, key: tuple) -> np.ndarray:
    if not np.isfinite(values).all():
        raise ValueError(f"{key}: a kept run has no value (NA) for the estimator")
    return values
