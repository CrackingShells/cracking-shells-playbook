"""The one loader of contract datasets. Owner: analysis_battery.

`load_dataset` reads a manifest's CSV files into raw string columns and `from_columns` turns raw
columns (from the CSV reader or from a simulator) into a `Dataset`; there is no other path, so a
dataset is the same object whichever way it arrived. Columns are numpy arrays keyed by the
dictionary's variable names, with the dictionary's missing codes applied (numbers become `nan`,
strings become the empty string).
"""

from __future__ import annotations

import csv
import json
from dataclasses import dataclass
from pathlib import Path
from typing import Mapping, Sequence

import numpy as np

STUDY = Path(__file__).resolve().parents[2] / "study"

# The columns that identify a cell. `run_location` is part of it because the CI Windows
# cells run twice (workspace and runner temp) and are two cells for the estimators.
CELL_KEY = ("host", "path", "nodes", "history", "build_profile", "run_location")

# `load_dataset` reads `dataset_id` as the runs table and these ids as its siblings.
SIBLINGS = ("stages", "throughput", "writes")

# Columns of the runs table that older data do not carry: absent from a table whose dictionary
# declares them, they read as all-missing. `session_pos` (the place of a run inside its session) is
# added to the dictionary by `bench_sessions`; the loader is ready for it before that.
OPTIONAL_RUN_COLUMNS = ("session_pos",)

# Columns that dictionary v2 added to the runs table (`data/dictionary.v1.json` has none of them): a table
# read under v1 gets them with the value every v1 run has, so the baseline and a v2 redesign load into the
# same columns (the union of the two dictionaries). Every v1 run was `full`, the one read setting then;
# late reads and the peak memory were not recorded.
V1_RUN_DEFAULTS = {"read_setting": "full", "late_reads": np.nan, "peak_rss_bytes": np.nan}


@dataclass(frozen=True)
class Dataset:
    """Kept rows of one contract dataset, with what the estimators need and what was left out."""

    runs: dict[str, np.ndarray]  # kept rows of runs.csv, keyed by dictionary name
    stages: dict[str, np.ndarray] | None  # stage rows of kept runs, or None
    stage_run: np.ndarray | None  # index into `runs` of each stage row
    series: dict[str, np.ndarray] | None  # throughput.csv rows of kept runs, or None
    series_run: np.ndarray | None  # index into `runs` of each series row
    cluster: np.ndarray  # dense int id of (cell, cluster_id) for each kept run
    attrition: dict[str, np.ndarray]  # one row per cell and reason, kept runs included
    origin: str
    dataset_id: str
    writes: dict[str, np.ndarray] | None = None  # writes.csv rows of kept runs (one per write of a window of writer processes), or None
    writes_run: np.ndarray | None = None  # index into `runs` of each write row

    def cells(self) -> dict[tuple, np.ndarray]:
        """Kept-row indices of each cell, in `CELL_KEY` order, P3 ceiling rows left out."""
        sel = np.flatnonzero(self.runs["ceiling_mode"] == "none")
        if sel.size == 0:
            return {}
        codes = _codes([self.runs[name][sel] for name in CELL_KEY])
        order = np.argsort(codes, kind="stable")
        cuts = np.flatnonzero(np.diff(codes[order])) + 1
        out = {}
        for group in np.split(order, cuts):
            first = sel[group[0]]
            key = (
                str(self.runs["host"][first]),
                str(self.runs["path"][first]),
                int(self.runs["nodes"][first]),
                int(self.runs["history"][first]),
                str(self.runs["build_profile"][first]),
                str(self.runs["run_location"][first]),
            )
            out[key] = sel[group]
        return out


def start_load(runs: Mapping[str, np.ndarray]) -> np.ndarray:
    """The load each run started under, one number per run: `load_avg_1m` on Unix, `cpu_busy_pct` on
    Windows (the other column is `nan` there), `nan` where a run has neither.

    A covariate and nothing else: no row is kept or dropped by it. The two scales are not comparable,
    so a reading of it is always within one host.
    """
    unix, windows = runs["load_avg_1m"], runs["cpu_busy_pct"]
    return np.where(np.isfinite(unix), unix, windows)


def read_dictionary(path: str | Path) -> dict:
    """Parse one `dictionary*.json`."""
    return json.loads(Path(path).read_text())


def read_expected(path: str | Path | None = None) -> list[dict[str, str]]:
    """The rows of `cells_expected.csv` (host, nodes, history, path, build_profile)."""
    target = Path(path) if path is not None else STUDY / "cells_expected.csv"
    with open(target, newline="") as handle:
        return list(csv.DictReader(handle))


def load_dataset(manifest: str | Path, dataset_id: str = "runs") -> Dataset:
    """Load `dataset_id` of a manifest as the runs table, with its `stages`, `throughput` and `writes` siblings."""
    manifest = Path(manifest)
    declared = {d["id"]: d for d in json.loads(manifest.read_text())["datasets"]}
    if dataset_id not in declared:
        raise KeyError(f"{manifest.name}: no dataset {dataset_id!r}")
    tables, dictionaries = {}, {}
    for role, did in (("runs", dataset_id), *((s, s) for s in SIBLINGS)):
        if did not in declared:
            continue
        entry = declared[did]
        tables[role] = _read_csv(manifest.parent / entry["path"])
        dictionaries[role] = read_dictionary(manifest.parent / entry["dictionary"])
    return from_columns(tables, dictionaries, dataset_id=dataset_id)


def from_columns(
    tables: Mapping[str, Mapping[str, Sequence]],
    dictionaries: Mapping[str, Mapping],
    *,
    dataset_id: str = "runs",
) -> Dataset:
    """Build a `Dataset` from raw columns: keys `runs` (required), `stages`, `throughput` and `writes`."""
    if "runs" not in tables:
        raise KeyError("from_columns needs a 'runs' table")
    runs_all = _typed(tables["runs"], dictionaries["runs"], "runs", optional=OPTIONAL_RUN_COLUMNS)
    if np.unique(runs_all["run_id"]).size != runs_all["run_id"].size:
        raise ValueError("runs: run_id is not unique")
    for column, value in V1_RUN_DEFAULTS.items():
        runs_all.setdefault(column, np.full(runs_all["run_id"].size, value))
    kept = _kept_mask(runs_all["excluded"], runs_all["signature_ok"])
    stages_all = _typed(tables["stages"], dictionaries["stages"], "stages") if "stages" in tables else None
    _check_kept(runs_all, kept, _window_overrun(runs_all["run_id"], stages_all))
    runs = {name: col[kept] for name, col in runs_all.items()}

    stages = stage_run = series = series_run = None
    if stages_all is not None:
        stages, stage_run = _restrict(stages_all, runs_all["run_id"], runs["run_id"], "stages")
    if "throughput" in tables:
        table = _typed(tables["throughput"], dictionaries["throughput"], "throughput")
        series, series_run = _restrict(table, runs_all["run_id"], runs["run_id"], "throughput")

    writes = writes_run = None
    if "writes" in tables:
        table = _typed(tables["writes"], dictionaries["writes"], "writes")
        writes, writes_run = _restrict(table, runs_all["run_id"], runs["run_id"], "writes")

    origins = np.unique(runs_all["origin"])
    origin = "none" if origins.size == 0 else (str(origins[0]) if origins.size == 1 else "mixed")
    cluster = np.zeros(0, np.int64)
    if kept.any():
        cluster = _codes([runs[name] for name in CELL_KEY] + [runs["cluster_id"]])
    return Dataset(
        runs=runs,
        stages=stages,
        stage_run=stage_run,
        series=series,
        series_run=series_run,
        cluster=cluster,
        attrition=_attrition(runs_all, kept),
        origin=origin,
        dataset_id=dataset_id,
        writes=writes,
        writes_run=writes_run,
    )


def _kept_mask(excluded: np.ndarray, signature_ok: np.ndarray) -> np.ndarray:
    """Rows that reach the estimators: not excluded, and whose system-call signature held."""
    if np.any(~np.isin(excluded, (0.0, 1.0))):
        raise ValueError("runs: excluded must be 0 or 1")
    survives = excluded == 0
    if np.any(survives & np.isnan(signature_ok)):
        raise ValueError("runs: a row that is not excluded has no signature_ok (NA is for excluded rows)")
    return survives & (signature_ok != 0)


def _window_overrun(run_id: np.ndarray, stages: dict[str, np.ndarray] | None) -> np.ndarray:
    """Per run, the ns its window ran past the nominal length: the stage row `harness.window_overrun`, 0 where it has none."""
    overrun = np.zeros(run_id.size)
    if stages is not None:
        rows = stages["stage"] == "harness.window_overrun"
        position = {name: i for i, name in enumerate(run_id)}
        for name, ns in zip(stages["run_id"][rows], stages["exclusive_ns"][rows]):
            if name in position and np.isfinite(ns):
                overrun[position[name]] += ns
    return overrun


def _check_kept(runs: dict[str, np.ndarray], kept: np.ndarray, overrun: np.ndarray) -> None:
    """Fail loudly on a kept row whose numbers contradict each other; never drop it.

    A window's rate is the reads completed over its nominal length: `window_ns` as it ran less the stage row
    `harness.window_overrun` (harness eb65fd10 on; a run with no such row ran to its nominal length, as every
    earlier harness's rate says over `window_ns`)."""
    median, k = runs["median_ns"][kept], runs["k"][kept]
    if np.any(np.isfinite(median) & ~(k > 0)):
        raise ValueError("runs: a kept row has a median_ns but k is not positive")
    rps, done, window = (runs[name][kept] for name in ("reads_per_s", "reads_completed", "window_ns"))
    have = np.isfinite(rps) & np.isfinite(done) & np.isfinite(window)
    if np.any(have):
        expect = done[have] / ((window[have] - overrun[kept][have]) / 1e9)
        if np.any(np.abs(rps[have] - expect) > 1e-6 * np.maximum(np.abs(expect), 1e-12)):
            raise ValueError("runs: reads_per_s differs from reads_completed over window_ns")


def _typed(
    table: Mapping[str, Sequence], dictionary: Mapping, name: str, optional: Sequence[str] = ()
) -> dict[str, np.ndarray]:
    specs = {v["name"]: v for v in dictionary["variables"]}
    absent_ok = [c for c in optional if c in specs and c not in table]
    missing = [c for c in specs if c not in table and c not in absent_ok]
    extra = [c for c in table if c not in specs]
    if missing or extra:
        raise ValueError(f"{name}: columns missing {missing}, not in the dictionary {extra}")
    rows = len(next(iter(table.values()))) if table else 0
    typed = {}
    for col, spec in specs.items():
        if col in absent_ok:  # an older table: the column is all missing
            typed[col] = np.full(rows, "") if spec["type"] == "string" else np.full(rows, np.nan)
        elif col in optional:  # an older table may spell the same thing NA without declaring the code
            codes = [*spec.get("missing_codes", []), "NA"]
            typed[col] = _column(table[col], {**spec, "missing_codes": codes}, f"{name}.{col}")
        else:
            typed[col] = _column(table[col], spec, f"{name}.{col}")
    return typed


def _column(raw: Sequence, spec: Mapping, label: str) -> np.ndarray:
    codes = spec.get("missing_codes", [])
    values = np.asarray(raw)
    if spec["type"] == "string":
        values = values.astype(str)
        return np.where(np.isin(values, codes), "", values) if codes else values
    if values.dtype.kind in "biuf":
        return values.astype(np.float64)
    text = values.astype(str)
    try:
        return np.where(np.isin(text, codes), "nan", text).astype(np.float64)
    except ValueError as err:
        raise ValueError(f"{label}: a value is not a number and not a declared missing code") from err


def _restrict(
    table: dict[str, np.ndarray], all_ids: np.ndarray, kept_ids: np.ndarray, name: str
) -> tuple[dict[str, np.ndarray], np.ndarray]:
    """Rows of a sibling table that belong to kept runs, with each row's index into the kept runs."""
    ids = table["run_id"]
    if ids.size and not np.all(np.isin(ids, all_ids)):
        raise ValueError(f"{name}: a row names a run_id that is not in runs")
    order = np.argsort(kept_ids, kind="stable")
    sorted_ids = kept_ids[order]
    if sorted_ids.size == 0:
        found = np.zeros(ids.shape, dtype=bool)
        index = np.zeros(ids.shape, dtype=np.int64)
    else:
        pos = np.clip(np.searchsorted(sorted_ids, ids), 0, sorted_ids.size - 1)
        found = sorted_ids[pos] == ids
        index = order[pos]
    return {col: values[found] for col, values in table.items()}, index[found].astype(np.int64)


def _codes(columns: list[np.ndarray]) -> np.ndarray:
    """Dense integer code of the combination of `columns`, row by row (a lexicographic group id)."""
    codes = np.zeros(columns[0].shape[0], dtype=np.int64)
    for col in columns:
        _, inverse = np.unique(col, return_inverse=True)
        codes = codes * (int(inverse.max()) + 1 if inverse.size else 1) + inverse
        _, codes = np.unique(codes, return_inverse=True)
        codes = codes.astype(np.int64)
    return codes


def _attrition(runs: dict[str, np.ndarray], kept: np.ndarray) -> dict[str, np.ndarray]:
    """One row per cell and reason; the reason is `kept` for the runs that reach the estimators."""
    reason = np.where(kept, "kept", np.where(runs["excluded"] == 1, runs["exclusion_reason"], "signature"))
    reason = np.where(reason == "", "unspecified", reason)
    cols = [runs[c] for c in CELL_KEY] + [reason]
    names = [*CELL_KEY, "reason"]
    if reason.size == 0:
        return {**{c: col[:0] for c, col in zip(names, cols)}, "n_runs": np.zeros(0, np.int64)}
    _, first, counts = np.unique(_codes(cols), return_index=True, return_counts=True)
    table = {c: col[first] for c, col in zip(names, cols)}
    table["n_runs"] = counts.astype(np.int64)
    return table


def _read_csv(path: Path) -> dict[str, np.ndarray]:
    with open(path, newline="") as handle:
        reader = csv.reader(handle)
        header = next(reader)
        rows = list(reader)
    columns = list(zip(*rows)) if rows else [()] * len(header)
    return {name: np.array(col, dtype=str) for name, col in zip(header, columns)}
