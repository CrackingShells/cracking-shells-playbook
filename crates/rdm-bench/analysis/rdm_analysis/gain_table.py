"""The gain per OS: baseline over redesign for each path and size, with a bootstrap interval, and the table of it.

Owner: analysis_gain_lens. The gain of a latency cell is `median(baseline median_ns) / median(redesign
median_ns)`, so 6 means the redesign is six times faster; the gain of a throughput cell is the redesign's
`reads_per_s` over the baseline's, so a larger number is a gain everywhere. The two datasets hold different
runs, so each is resampled on its own (`battery.cluster_bootstrap`, the one engine, with its own random
stream), the draws are divided and the interval is the percentile one: pairing the two sides, or giving
both the same resample indices, would shrink it. A cell with too few clusters on a side, or present on one
side only, is a row with a note and no ratio, never a missing row.

The second lens (Eliott's ruling of 2026-12-09) is `vs_best`: within a path, size and kind of host (lab
or CI runner), each OS's ratio read against the best OS's interval. It is read beside the study's lines,
not instead of them. The best OS is picked on its own point estimate, so its interval is optimistic:
that bias pushes the others towards `below`, the safe side for a claim of the same range.
"""

from __future__ import annotations

import argparse
import csv
import sys
import zlib
from dataclasses import dataclass, fields, replace
from pathlib import Path
from typing import Mapping, Sequence

import numpy as np

from rdm_analysis import battery, load
from rdm_analysis.battery import Estimate
from rdm_analysis.load import Dataset

LEVEL = 0.95
LAB_HOSTS = ("mac", "dlb2", "bicmsi")  # the other hosts are CI runners: different hardware, never one range
LATENCY_PATHS = tuple(p for paths in battery.SQ_PATHS.values() for p in paths) + battery.EXPLORATORY_PATHS


def _is_throughput(path: str) -> bool:
    return path.startswith("conc_")


@dataclass(frozen=True)
class GainRow:
    """One cell's gain. `ratio`, `lo` and `hi` are NaN when the cell has no gain (see `note`)."""

    os: str
    host: str
    path: str
    nodes: int
    history: int
    run_location: str
    kind: str  # latency or throughput
    ratio: float
    lo: float
    hi: float
    level: float
    n_clusters_baseline: int
    n_clusters_redesign: int
    low_k: bool
    vs_best: str  # best, within, below, above or unknown
    note: str


HEADER = [f.name for f in fields(GainRow)]


def gain_ci(
    baseline: np.ndarray,
    baseline_cluster: np.ndarray,
    redesign: np.ndarray,
    redesign_cluster: np.ndarray,
    *,
    throughput: bool = False,
    level: float = LEVEL,
    B: int = 10_000,
    rng: Sequence[int],
) -> Estimate:
    """The gain of one cell: ratio of the two medians and the percentile interval of the ratio of their draws.

    `rng` is a seed sequence; the baseline and the redesign take streams `[*rng, 0]` and `[*rng, 1]`.
    Both medians must be positive (a zero median has no ratio).
    """
    base = np.asarray(baseline, dtype=np.float64)
    red = np.asarray(redesign, dtype=np.float64)
    if np.median(base) <= 0 or np.median(red) <= 0:
        raise ValueError("a median is not positive: the ratio is undefined")
    draws_base = battery.cluster_bootstrap(base, baseline_cluster, battery._median_statistic, B, [*rng, 0])
    draws_red = battery.cluster_bootstrap(red, redesign_cluster, battery._median_statistic, B, [*rng, 1])
    if throughput:
        draws, point = draws_red / draws_base, np.median(red) / np.median(base)
    else:
        draws, point = draws_base / draws_red, np.median(base) / np.median(red)
    lo, hi = battery._interval(draws, (1 - level) / 2, 1 - (1 - level) / 2)
    clusters = min(int(np.unique(baseline_cluster).size), int(np.unique(redesign_cluster).size))
    return Estimate(float(point), float(lo), float(hi), level, clusters, base.size + red.size)


def _values(ds: Dataset, rows: np.ndarray, throughput: bool) -> tuple[np.ndarray, np.ndarray]:
    """The finite per-run values of a cell and the cluster of each."""
    values = ds.runs["reads_per_s" if throughput else "median_ns"][rows]
    finite = np.isfinite(values)
    return values[finite], ds.cluster[rows][finite]


def _row(host_os: str, key: tuple, kind: str, **fields_) -> GainRow:
    host, path, nodes, history, _, location = key
    defaults = dict(ratio=np.nan, lo=np.nan, hi=np.nan, level=LEVEL, n_clusters_baseline=0, n_clusters_redesign=0,
                    low_k=True, vs_best="unknown", note="")
    return GainRow(host_os, host, path, nodes, history, location, kind, **{**defaults, **fields_})


def _cell_row(baseline: Dataset, red: Dataset, base_rows, red_rows, key: tuple, host_os: str, B: int, seed: int) -> GainRow:
    host, path, nodes, history, _, location = key
    throughput = _is_throughput(path)
    kind = "throughput" if throughput else "latency"
    if base_rows is None and red_rows is None:
        return _row(host_os, key, kind, note="no kept run on either side")
    if base_rows is None:
        return _row(host_os, key, kind, n_clusters_redesign=int(np.unique(red.cluster[red_rows]).size), note="redesign only: no baseline run")
    if red_rows is None:
        return _row(host_os, key, kind, n_clusters_baseline=int(np.unique(baseline.cluster[base_rows]).size), note="baseline only: no redesign run")
    nb, nr = int(np.unique(baseline.cluster[base_rows]).size), int(np.unique(red.cluster[red_rows]).size)
    counts = dict(n_clusters_baseline=nb, n_clusters_redesign=nr)
    if min(nb, nr) < battery.MIN_CLUSTERS:
        return _row(host_os, key, kind, **counts, note=f"fewer than {battery.MIN_CLUSTERS} clusters on a side")
    vb, cb = _values(baseline, base_rows, throughput)
    vr, cr = _values(red, red_rows, throughput)
    if vb.size == 0 or vr.size == 0:
        return _row(host_os, key, kind, **counts, note="no finite value in the kept runs")
    if np.median(vb) <= 0 or np.median(vr) <= 0:
        return _row(host_os, key, kind, **counts, note="a median is not positive: no ratio")
    # the cell's own stream, a stable function of the cell and the seed, not of the order cells are visited
    stream = [seed, zlib.crc32("|".join(map(str, key)).encode())]
    est = gain_ci(vb, cb, vr, cr, throughput=throughput, B=B, rng=stream)
    return _row(host_os, key, kind, ratio=est.point, lo=est.lo, hi=est.hi, level=est.level, **counts, low_k=min(nb, nr) < battery.LOW_K)


def _gain_cells(ds: Dataset) -> dict[tuple, np.ndarray]:
    """Cells of `ds` the gain is read on: the battery's latency paths and the concurrent cells, profile off."""
    return {k: rows for k, rows in ds.cells().items() if k[4] == "off" and (k[1] in LATENCY_PATHS or _is_throughput(k[1]))}


def gain_cells_expected(expected: "Sequence[Mapping[str, str]] | str | Path | None" = None) -> list[dict[str, str]]:
    """The rows of `cells_expected.csv` the gain is read on (the same filter as `_gain_cells`)."""
    rows = load.read_expected(expected) if isinstance(expected, (str, Path)) or expected is None else list(expected)
    return [r for r in rows if r["build_profile"] == "off" and (r["path"] in LATENCY_PATHS or _is_throughput(r["path"]))]


def for_arm(ds: Dataset, arm: str | None) -> Dataset:
    """The runs of one read setting (`read_setting`, the arm), or `ds` itself for `None`.

    Several settings can share one runs table. The gain reads only the runs and their clusters, so the
    stage and throughput siblings are dropped from the copy. An arm with no kept run is an error that
    names the arms the dataset has, never an empty table.
    """
    if arm is None:
        return ds
    mask = ds.runs["read_setting"] == arm
    if not mask.any():
        raise ValueError(f"{ds.dataset_id}: no kept run under read_setting {arm!r}; it has {sorted({str(a) for a in np.unique(ds.runs['read_setting'])})}")
    return replace(ds, runs={c: v[mask] for c, v in ds.runs.items()}, cluster=ds.cluster[mask],
                   stages=None, stage_run=None, series=None, series_run=None)


def gain_rows(
    baseline: Dataset,
    redesign: Dataset,
    *,
    baseline_arm: str | None = None,
    redesign_arm: str | None = None,
    B: int = 10_000,
    seed: int = 0,
    expected: "Sequence[Mapping[str, str]] | str | Path | None" = None,
) -> list[GainRow]:
    """One row per cell of either dataset, and per expected cell with no run on either side, in a stable order.

    `expected` is `cells_expected.csv` (a path, rows, or None for the study's file): a cell it lists on a
    host of either dataset and that has no kept run on either side is still a row, so a lost cell shows.
    `baseline_arm` and `redesign_arm` pick the `read_setting` of each side (default: every run of it).
    """
    baseline, redesign = for_arm(baseline, baseline_arm), for_arm(redesign, redesign_arm)
    base_cells, red_cells = _gain_cells(baseline), _gain_cells(redesign)
    os_of: dict[str, str] = {}
    for ds in (baseline, redesign):
        for host in np.unique(ds.runs["host"]):
            os_of.setdefault(str(host), str(ds.runs["os"][ds.runs["host"] == host][0]))
    seen = {k[:4] for k in (*base_cells, *red_cells)}
    keys = set(base_cells) | set(red_cells)
    for r in gain_cells_expected(expected):
        ident = (r["host"], r["path"], int(r["nodes"]), int(r["history"]))
        if r["host"] in os_of and ident not in seen:
            keys.add((*ident, "off", ""))
    rows = [_cell_row(baseline, redesign, base_cells.get(k), red_cells.get(k), k, os_of[k[0]], B, seed) for k in sorted(keys)]
    return _read_against_best(rows)


def _read_against_best(rows: list[GainRow]) -> list[GainRow]:
    """Fill `vs_best`: each row against the interval of the best ratio of its group."""
    groups: dict[tuple, list[int]] = {}
    for i, r in enumerate(rows):
        groups.setdefault((r.path, r.nodes, r.history, r.run_location, r.host in LAB_HOSTS), []).append(i)
    out = list(rows)
    for members in groups.values():
        valid = [i for i in members if np.isfinite(rows[i].ratio)]
        if not valid:
            continue
        best = max(valid, key=lambda i: rows[i].ratio)
        for i in valid:
            r = rows[i]
            if i == best:
                verdict = "best"
            elif r.ratio < rows[best].lo:
                verdict = "below"
            elif r.ratio > rows[best].hi:
                verdict = "above"
            else:
                verdict = "within"
            out[i] = GainRow(**{**r.__dict__, "vs_best": verdict})
    return out


def _format(value) -> str:
    if isinstance(value, float):
        return "" if np.isnan(value) else f"{value:.4g}"
    return str(value)


def write_gain_table(rows: Sequence[GainRow], path: str | Path) -> None:
    """One CSV row per `GainRow`, empty fields where a cell has no ratio."""
    with open(path, "w", newline="") as handle:
        writer = csv.writer(handle, lineterminator="\n")
        writer.writerow(HEADER)
        writer.writerows([_format(getattr(r, name)) for name in HEADER] for r in rows)


# ---------------------------------------------------------------------------------------------
# Per stage: the probe of one leaf (analysis_truth)
# ---------------------------------------------------------------------------------------------


@dataclass(frozen=True)
class StageGainRow:
    """One span of one profiled cell: its exclusive time before and after, and the gain with its interval.

    The medians are of the per-run exclusive time of the span (a run's time in a span, summed over its rows);
    they are kept beside the ratio because a span that vanished (median 0 after) has no ratio and is the finding.
    """

    os: str
    host: str
    path: str
    nodes: int
    history: int
    run_location: str
    stage: str
    median_baseline_ns: float
    median_redesign_ns: float
    ratio: float
    lo: float
    hi: float
    level: float
    n_clusters_baseline: int
    n_clusters_redesign: int
    low_k: bool
    note: str


STAGE_HEADER = [f.name for f in fields(StageGainRow)]


def _stage_cells(ds: Dataset) -> dict[tuple, np.ndarray]:
    """Cells of `ds` that carry spans: the profiled (`on`) latency cells."""
    return {k: rows for k, rows in ds.cells().items() if k[4] == "on" and not _is_throughput(k[1])}


def _harness_cells(ds: Dataset) -> dict[tuple, np.ndarray]:
    """Cells of `ds` that carry `harness.*` rows: the windows, in the build without the profiler.

    The harness rows do not depend on the profiler, and a window of the profiled build is a window with
    the profiler's cost in it, so the unprofiled build is the one whose counts and times are read.
    """
    return {k: rows for k, rows in ds.cells().items() if k[4] == "off" and _is_throughput(k[1])}


def stage_gain_rows(baseline: Dataset, redesign: Dataset, *, B: int = 10_000, seed: int = 0) -> list[StageGainRow]:
    """One row per profiled cell and span of either dataset: the bootstrap of `gain_ci`, per span name.

    The two datasets hold different runs, so each side is resampled on its own, exactly as for a whole run.
    A span seen on one side only, or with a median of 0 on either, is a row with a note and no ratio.

    The `harness.*` rows (the writer's lock wait, the write latencies, the writes accepted, refused and
    dropped, the window's overrun, the opening's retries) are rows of their own, one per window cell and
    stage, read from the cells of the unprofiled build. They are not engine time and are in no share.
    """
    for ds in (baseline, redesign):
        if ds.stages is None:
            raise ValueError(f"{ds.dataset_id}: no stages table: the per-stage gain needs profiled runs")
    os_of: dict[str, str] = {}
    for ds in (baseline, redesign):
        for host in np.unique(ds.runs["host"]):
            os_of.setdefault(str(host), str(ds.runs["os"][ds.runs["host"] == host][0]))
    rows: list[StageGainRow] = []
    for harness, cells_of in ((False, _stage_cells), (True, _harness_cells)):
        sides = []
        for ds in (baseline, redesign):
            names, matrix = battery._span_matrix(ds, harness=harness)
            sides.append((ds, {str(n): i for i, n in enumerate(names)}, matrix, cells_of(ds)))
        rows.extend(_stage_rows_of(sides, os_of, B=B, seed=seed))
    return rows


def _stage_rows_of(sides, os_of: dict[str, str], *, B: int, seed: int) -> list[StageGainRow]:
    """The rows of one kind of stage (the engine's spans, or the harness's) of the two sides."""
    (bds, bidx, bmat, bcells), (rds, ridx, rmat, rcells) = sides
    rows = []
    for key in sorted(set(bcells) | set(rcells)):
        host, path, nodes, history, _, location = key
        brows, rrows = bcells.get(key), rcells.get(key)
        for stage in sorted(set(bidx) | set(ridx)):
            # a cell that exists on a side without this span times it at 0 there: the span did not run
            vb = (bmat[brows, bidx[stage]] if stage in bidx else np.zeros(brows.size)) if brows is not None else None
            vr = (rmat[rrows, ridx[stage]] if stage in ridx else np.zeros(rrows.size)) if rrows is not None else None
            if (vb is None or not np.any(vb)) and (vr is None or not np.any(vr)):
                continue  # the span is on neither side of this cell
            nb = int(np.unique(bds.cluster[brows]).size) if brows is not None else 0
            nr = int(np.unique(rds.cluster[rrows]).size) if rrows is not None else 0
            mb = float(np.median(vb)) if vb is not None else float("nan")
            mr = float(np.median(vr)) if vr is not None else float("nan")
            fixed = {"os": os_of[host], "host": host, "path": path, "nodes": nodes, "history": history, "run_location": location,
                     "stage": stage, "median_baseline_ns": mb, "median_redesign_ns": mr, "level": LEVEL,
                     "n_clusters_baseline": nb, "n_clusters_redesign": nr}
            empty = {"ratio": np.nan, "lo": np.nan, "hi": np.nan, "low_k": True}
            if brows is None or rrows is None:
                rows.append(StageGainRow(**fixed, **empty, note="redesign only: no baseline run" if brows is None else "baseline only: no redesign run"))
            elif min(nb, nr) < battery.MIN_CLUSTERS:
                rows.append(StageGainRow(**fixed, **empty, note=f"fewer than {battery.MIN_CLUSTERS} clusters on a side"))
            elif not (mb > 0 and mr > 0):
                which = "baseline" if not mb > 0 else "redesign"
                rows.append(StageGainRow(**fixed, **empty, note=f"median 0 in the {which}: the span does not run there, no ratio"))
            else:
                stream = [seed, zlib.crc32("|".join(map(str, (*key, stage))).encode())]
                est = gain_ci(vb, bds.cluster[brows], vr, rds.cluster[rrows], B=B, rng=stream)
                rows.append(StageGainRow(**fixed, ratio=est.point, lo=est.lo, hi=est.hi, low_k=min(nb, nr) < battery.LOW_K, note=""))
    return rows


def write_stage_table(rows: Sequence[StageGainRow], path: str | Path) -> None:
    """One CSV row per `StageGainRow`, empty fields where a span has no ratio."""
    with open(path, "w", newline="") as handle:
        writer = csv.writer(handle, lineterminator="\n")
        writer.writerow(STAGE_HEADER)
        writer.writerows([_format(getattr(r, name)) for name in STAGE_HEADER] for r in rows)


def main(argv=None) -> int:
    """Write the gain table of a named pair of manifests (baseline first)."""
    parser = argparse.ArgumentParser(prog="python -m rdm_analysis.gain_table", description=main.__doc__)
    parser.add_argument("--baseline", type=Path, required=True, help="manifest of the baseline dataset")
    parser.add_argument("--redesign", type=Path, required=True, help="manifest of the redesign dataset")
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--baseline-arm", default=None, help="read_setting of the baseline runs (default: every run)")
    parser.add_argument("--redesign-arm", default=None, help="read_setting of the redesign runs (default: every run)")
    parser.add_argument("--per-stage", action="store_true", help="the gain of each span's exclusive time in the profiled cells, from the stages tables, instead of each cell's run time")
    parser.add_argument("--dataset", default="runs")
    parser.add_argument("--B", type=int, default=10_000)
    parser.add_argument("--seed", type=int, default=0)
    args = parser.parse_args(argv)
    if args.per_stage:
        base, red = load.load_dataset(args.baseline, args.dataset), load.load_dataset(args.redesign, args.dataset)
        if args.baseline_arm or args.redesign_arm:
            parser.error("--per-stage reads the stages table, which an arm's copy of the runs drops: drop --baseline-arm and --redesign-arm")
        stage_rows = stage_gain_rows(base, red, B=args.B, seed=args.seed)
        write_stage_table(stage_rows, args.out)
        made = [r for r in stage_rows if np.isfinite(r.ratio)]
        print(f"{len(stage_rows)} spans, {len(made)} with a gain, {sum(r.low_k for r in made)} on few clusters -> {args.out}", file=sys.stderr)
        return 0
    rows = gain_rows(load.load_dataset(args.baseline, args.dataset), load.load_dataset(args.redesign, args.dataset), baseline_arm=args.baseline_arm, redesign_arm=args.redesign_arm, B=args.B, seed=args.seed)
    write_gain_table(rows, args.out)
    made = [r for r in rows if np.isfinite(r.ratio)]
    print(f"{len(rows)} cells, {len(made)} with a gain, {sum(r.low_k for r in made)} on few clusters -> {args.out}", file=sys.stderr)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
