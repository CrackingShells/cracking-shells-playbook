"""Guards of the analysis battery: the loader, the one bootstrap engine, the estimators, the
classification and the sizing. Every expected value below is derived by hand or from a closed
form, never by calling the code under test. Owner: analysis_battery."""

import ast
import csv
from pathlib import Path

import numpy as np
import pytest

from rdm_analysis import battery, load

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


# --- Step 3: the engine and the three estimators -------------------------------------------------

PACKAGE = Path(load.__file__).resolve().parent
# Every Generator method draws; `spawn` and `bit_generator` only derive seeds.
DRAW_METHODS = {m for m in dir(np.random.Generator) if not m.startswith("_")} - {"spawn", "bit_generator"}


def draw_sites(source, allowed_function="cluster_bootstrap"):
    """(line, what) of each random draw or numpy.random reference outside `allowed_function`, from the syntax tree."""
    found = []
    inside = []

    class Scan(ast.NodeVisitor):
        def visit_FunctionDef(self, node):
            inside.append(node.name)
            self.generic_visit(node)
            inside.pop()

        visit_AsyncFunctionDef = visit_FunctionDef

        def visit_Attribute(self, node):
            if (node.attr in DRAW_METHODS or node.attr == "random") and allowed_function not in inside:
                found.append((node.lineno, node.attr))
            self.generic_visit(node)

        def visit_Import(self, node):
            for alias in node.names:
                if alias.name == "random" or alias.name.startswith("numpy.random"):
                    found.append((node.lineno, alias.name))

        def visit_ImportFrom(self, node):
            mod = node.module or ""
            drawn = mod == "random" or mod.startswith("numpy.random") or (
                mod == "numpy" and any(a.name == "random" for a in node.names)
            )
            if drawn:
                found.append((node.lineno, mod))

    Scan().visit(ast.parse(source))
    return found


def per_size(medians, runs=3):
    """Values, cluster ids and strata of `runs` identical single-run clusters at each size."""
    values = np.repeat(np.asarray(medians, float), runs)
    return values, np.arange(values.size), np.repeat(np.arange(len(medians)), runs)


def test_median_ci_matches_hand_value():
    rng = np.random.default_rng(1)
    five = battery.median_ci(np.array([5.0, 1.0, 3.0, 9.0, 7.0]), np.arange(5), rng=rng)
    assert five.point == 5.0 and 1.0 <= five.lo <= five.hi <= 9.0
    # Two clusters, one run each: the resampled median is 1, 2, 2 or 3, so 1 and 3 each have
    # probability 1/4, which is above 2.5%: the 95% interval is exactly [1, 3].
    two = battery.median_ci(np.array([1.0, 3.0]), np.array([0, 1]), rng=rng)
    assert (two.point, two.lo, two.hi, two.level) == (2.0, 1.0, 3.0, 0.95)
    same = battery.median_ci(np.full(6, 4.0), np.arange(6), rng=rng)
    assert (same.lo, same.point, same.hi) == (4.0, 4.0, 4.0)


def test_the_resampling_unit_is_the_cluster_not_the_row():
    # Three dispatches of three identical runs: 10, 20, 30. A resample of three dispatches has
    # median 10 when two or more are the first one: 7/27 = 0.26 > 0.15, so the 70% interval (quantiles 0.15 and 0.85) is
    # [10, 30]. Resampling nine rows instead reaches 10 with probability 0.099 < 0.15: [20, 20].
    values = np.repeat([10.0, 20.0, 30.0], 3)
    rng = np.random.default_rng(2)
    by_dispatch = battery.median_ci(values, np.repeat([0, 1, 2], 3), level=0.7, rng=rng)
    by_row = battery.median_ci(values, np.arange(9), level=0.7, rng=rng)
    assert (by_dispatch.lo, by_dispatch.hi) == (10.0, 30.0)
    assert (by_row.lo, by_row.hi) == (20.0, 20.0)
    assert by_dispatch.n_clusters == 3 and by_row.n_clusters == 9


def test_slope_ci_recovers_exact_line():
    files = np.array([320.0, 1000.0, 3200.0, 10000.0, 32000.0])
    values, clusters, strata = per_size(7.0 * files**0.5)
    est = battery.slope_ci(values, clusters, strata, np.log(files), rng=np.random.default_rng(3))
    assert est.point == pytest.approx(0.5, abs=1e-12)
    assert (est.lo, est.hi) == (pytest.approx(0.5, abs=1e-9), pytest.approx(0.5, abs=1e-9))
    assert est.level == 0.90 and est.n_clusters == 3


def test_slope_ci_closed_form_and_sign():
    x = np.arange(5.0)  # medians 1, 2, 4, 8, 16: log2 steps, so the slope is exactly ln 2
    up = battery.slope_ci(*per_size([1, 2, 4, 8, 16]), x, rng=np.random.default_rng(4))
    down = battery.slope_ci(*per_size([16, 8, 4, 2, 1]), x, rng=np.random.default_rng(4))
    assert up.point == pytest.approx(np.log(2.0)) and down.point == pytest.approx(-np.log(2.0))
    assert up.lo > 0 > down.hi
    assert list(up.detail["medians"]) == [1, 2, 4, 8, 16]


def test_throughput_bound_of_constant_series():
    rng = np.random.default_rng(5)
    flat = battery.throughput_bound(np.full(10, 400.0), np.arange(10), rng=rng)
    assert (flat.lo, flat.point, flat.hi) == (400.0, 400.0, 400.0)
    assert flat.level == pytest.approx(0.90)
    # Two clusters, 200 and 400: the median is 200, 300 or 400 with probabilities 1/4, 1/2, 1/4,
    # so the one-sided 95% bounds are 200 below and 400 above.
    two = battery.throughput_bound(np.array([200.0, 400.0]), np.array([0, 1]), rng=rng)
    assert (two.lo, two.hi) == (200.0, 400.0)


def test_counts_kernel_matches_gather_kernel():
    values = np.array([1.0, 2.0, 4.0, 8.0, 16.0, 32.0])
    clusters = np.array([0, 0, 1, 2, 2, 2])  # unequal clusters
    gather = battery.cluster_bootstrap(values, clusters, lambda g: np.nansum(g, axis=(1, 2)), 500, np.random.default_rng(6))
    counts = battery.cluster_bootstrap(values, clusters, lambda s: s[:, 0], 500, np.random.default_rng(6), counts=True)
    np.testing.assert_allclose(gather, counts, rtol=1e-12)


def test_chunking_does_not_change_the_draws():
    values = np.arange(1.0, 13.0)
    clusters = np.repeat(np.arange(4), 3)
    whole = battery.cluster_bootstrap(values, clusters, lambda g: np.nanmean(g, axis=(1, 2)), 1000, np.random.default_rng(7))
    chunked = battery.cluster_bootstrap(
        values, clusters, lambda g: np.nanmean(g, axis=(1, 2)), 1000, np.random.default_rng(7), max_bytes=4 * 3 * 8 * 7
    )
    np.testing.assert_array_equal(whole, chunked)


def test_strata_are_resampled_within_themselves_and_slots_follow_stratum_order():
    values, clusters, strata = per_size([1.0, 100.0], runs=3)
    slots = battery.cluster_bootstrap(values, clusters, lambda g: g[:, :, 0], 200, np.random.default_rng(8), stratum=strata)
    assert (slots[:, :3] == 1.0).all() and (slots[:, 3:] == 100.0).all()


def test_one_engine():
    """Only `cluster_bootstrap` draws random numbers: checked on the syntax tree of the three modules."""
    for name in ("battery.py", "load.py", "sizing.py"):
        if not (PACKAGE / name).exists():
            continue
        source = (PACKAGE / name).read_text()
        assert draw_sites(source) == [], f"{name} draws outside cluster_bootstrap: {draw_sites(source)}"
    assert draw_sites((PACKAGE / "battery.py").read_text(), allowed_function="no_such_function"), "the scan must see the engine's own draws"
