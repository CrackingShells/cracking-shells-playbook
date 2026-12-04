"""Guards of the analysis battery: the loader, the one bootstrap engine, the estimators, the
classification and the sizing. Every expected value below is derived by hand or from a closed
form, never by calling the code under test. Owner: analysis_battery."""

import csv
from pathlib import Path

import numpy as np
import pytest

from rdm_analysis import load

STUDY = Path(__file__).resolve().parents[2] / "study"
MANIFEST = STUDY / "manifest.json"
DICTS = {
    "runs": load.read_dictionary(STUDY / "dictionary.json"),
    "stages": load.read_dictionary(STUDY / "dictionary.stages.json"),
    "throughput": load.read_dictionary(STUDY / "dictionary.throughput.json"),
}
RUN_COLUMNS = [v["name"] for v in DICTS["runs"]["variables"]]
STAGE_COLUMNS = [v["name"] for v in DICTS["stages"]["variables"]]
FILES_PER_NODE = {1: 2, 10: 13}  # a node, its amendments and its comments


def run_row(i, **overrides):
    """One contract-shaped run, kept, with a 1 ms median unless overridden."""
    row = {
        "run_id": f"r{i:05d}", "cluster_id": f"r{i:05d}", "host": "mac", "os": "macos",
        "filesystem": "apfs", "cpu": "test", "av_state": "na", "rustc": "rustc 1.99.0",
        "harness_sha": "abc1234", "load_avg_1m": 0.1, "cpu_busy_pct": "NA",
        "path": "single_node_read", "nodes": 160, "files": 320, "history": 1,
        "build_profile": "off", "durability": "na", "threads": 1, "processes": 1,
        "concurrent_writer": 0, "ceiling_mode": "none", "master_hash": "00ff",
        "copy_method": "set_modified", "run_location": "default", "order_index": i,
        "warmup": 3, "k": 10, "excluded": 0, "exclusion_reason": "NA", "signature_ok": 1,
        "median_ns": 1e6, "p95_ns": 2e6, "wall_ns": 1e7, "page_faults": 10,
        "reads_completed": "NA", "window_ns": "NA", "reads_per_s": "NA",
        "origin": "simulated-null",
    }
    row.update(overrides)
    if "files" not in overrides:
        row["files"] = row["nodes"] * FILES_PER_NODE[row["history"]]
    return row


def columns_of(rows, names):
    return {name: [r[name] for r in rows] for name in names}


def tables_of(rows, stage_rows=None):
    tables = {"runs": columns_of(rows, RUN_COLUMNS)}
    if stage_rows is not None:
        tables["stages"] = columns_of(stage_rows, STAGE_COLUMNS)
    return tables


def dataset_of(rows, stage_rows=None):
    return load.from_columns(tables_of(rows, stage_rows), DICTS)


def read_raw_csv(path):
    with open(path, newline="") as handle:
        rows = list(csv.DictReader(handle))
    return {name: [r[name] for r in rows] for name in rows[0]}


# --- Step 2: the loader and the contract ---------------------------------------------------------


def test_load_applies_missing_codes():
    ds = load.load_dataset(MANIFEST)
    assert np.isnan(ds.runs["cpu_busy_pct"]).all()  # 'NA' is a declared missing code
    assert np.isnan(ds.runs["reads_per_s"]).all()
    assert ds.runs["median_ns"].tolist() == [52000.0]  # a real number is kept as a number
    assert ds.runs["master_hash"].tolist() == ["0000000000000000"]  # not a missing-coded value
    rows = [run_row(0, master_hash="NA", exclusion_reason="NA")]
    assert dataset_of(rows).runs["master_hash"].tolist() == [""]  # a string missing code becomes ""
    with pytest.raises(ValueError, match="cpu_busy_pct"):
        dataset_of([run_row(0, cpu_busy_pct="n/a")])  # an undeclared code is an error


def test_load_keeps_excluded_rows_out_of_the_estimators_but_in_attrition():
    rows = [run_row(0), run_row(1)]
    rows.append(run_row(2, excluded=1, exclusion_reason="load_gate", signature_ok="NA", median_ns="NA"))
    rows.append(run_row(3, signature_ok=0))  # a signature that did not hold gates the timing out
    ds = dataset_of(rows)
    assert ds.runs["run_id"].tolist() == ["r00000", "r00001"]
    assert ds.cluster.shape == (2,)
    by_reason = dict(zip(ds.attrition["reason"].tolist(), ds.attrition["n_runs"].tolist()))
    assert by_reason == {"kept": 2, "load_gate": 1, "signature": 1}
    with pytest.raises(ValueError, match="signature_ok"):
        dataset_of([run_row(0, signature_ok="NA")])  # kept but unchecked is not allowed


def test_from_columns_equals_load_dataset():
    ds = load.load_dataset(MANIFEST)
    tables = {
        "runs": read_raw_csv(STUDY / "data/sample/runs.csv"),
        "stages": read_raw_csv(STUDY / "data/sample/stages.csv"),
        "throughput": read_raw_csv(STUDY / "data/sample/throughput.csv"),
    }
    other = load.from_columns(tables, DICTS)
    for part in ("runs", "stages", "series"):
        mine, theirs = getattr(ds, part), getattr(other, part)
        assert mine.keys() == theirs.keys()
        for name in mine:
            np.testing.assert_array_equal(mine[name], theirs[name])
    np.testing.assert_array_equal(ds.cluster, other.cluster)
    assert ds.stage_run.tolist() == other.stage_run.tolist() == [0]
    assert (ds.origin, ds.dataset_id) == (other.origin, other.dataset_id) == ("simulated-null", "runs")
