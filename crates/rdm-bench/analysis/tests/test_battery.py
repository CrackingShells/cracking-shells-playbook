"""Guards of the analysis battery: the loader, the one bootstrap engine, the estimators, the
classification and the sizing. Every expected value below is derived by hand or from a closed
form, never by calling the code under test. Owner: analysis_battery."""

import ast
import csv
import dataclasses
from pathlib import Path

import numpy as np
import pytest

from rdm_analysis import battery, load, sizing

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
        "session_pos": "NA", "warmup": 3, "k": 10, "excluded": 0, "exclusion_reason": "NA", "signature_ok": 1,
        "median_ns": 1e6, "p95_ns": 2e6, "wall_ns": 1e7, "page_faults": 10,
        "reads_completed": "NA", "window_ns": "NA", "reads_per_s": "NA",
        "origin": "simulated-null", "late_reads": "NA", "read_setting": "full", "peak_rss_bytes": "NA",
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
    latency = ds.runs["path"] == "warm_read_nochange"  # the sample's latency row; its other row is a conc_procs_p4_w0 window
    assert np.isnan(ds.runs["reads_per_s"][latency]).all()
    assert ds.runs["reads_per_s"][~latency].tolist() == [900.0] and np.isnan(ds.runs["late_reads"][latency]).all()
    assert ds.runs["median_ns"][latency].tolist() == [52000.0]  # a real number is kept as a number
    assert ds.runs["master_hash"].tolist() == ["0000000000000000"] * 2  # not a missing-coded value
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
    # Three clusters, 100, 200, 300: the median is 100 or 300 with probability 7/27 = 0.26 each, so the
    # bounds are 100 and 300; a minimum would put the upper bound at 200 (P(min <= 200) = 0.96).
    three = battery.throughput_bound(np.array([100.0, 200.0, 300.0]), np.arange(3), rng=rng)
    assert (three.lo, three.point, three.hi) == (100.0, 200.0, 300.0)


def test_bca_acceleration_leaves_out_whole_clusters():
    """The jackknife behind BCa's acceleration removes a cluster at a time, the unit the bootstrap resamples:
    a jackknife over runs would return six values here, not three."""
    values = np.array([1.0, 2.0, 3.0, 4.0, 5.0, 6.0])
    clusters = np.array([0, 0, 1, 1, 2, 2])
    # without cluster 0: 3 4 5 6 -> 4.5; without 1: 1 2 5 6 -> 3.5; without 2: 1 2 3 4 -> 2.5
    assert battery._leave_one_cluster_out_medians(values, clusters).tolist() == [4.5, 3.5, 2.5]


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
        source = (PACKAGE / name).read_text()
        assert draw_sites(source) == [], f"{name} draws outside cluster_bootstrap: {draw_sites(source)}"
    assert draw_sites((PACKAGE / "battery.py").read_text(), allowed_function="no_such_function"), "the scan must see the engine's own draws"


# --- Step 4: stage shares and the outcome classification -----------------------------------------

SIZES = [160, 500, 1600, 5000, 16000]
SQ_PATH_LIST = ["single_node_read", "warm_read_nochange", "write_replace_process"]
JITTER = [-0.01, 0.01, -0.005, 0.005]


def stage_row(run_id, kind, stage, exclusive, inclusive=None):
    return {
        "run_id": run_id, "kind": kind, "stage": stage, "track": 1, "file": "f.rs", "line": 1, "hits": 1,
        "inclusive_ns": exclusive if inclusive is None else inclusive, "exclusive_ns": exclusive,
        "min_ns": 1, "max_ns": 1, "bytes": "NA", "mb_per_s": "NA",
    }


def test_a_harness_row_is_not_engine_time_in_a_share():
    """The writes of a window and the wait of its writer are the harness's, said in span rows beside the
    engine's. Known truth: a run of 10 ms engine time (decode 4 ms, stat 6 ms) and a harness row of
    9 s is made of those two stages, not three."""
    rows = [run_row(i, path="conc_procs_p30_w4", nodes=16000, history=10, build_profile="on") for i in range(2)]
    stage_rows = []
    for r in rows:
        stage_rows += [
            stage_row(r["run_id"], "span", "decode", 4e6), stage_row(r["run_id"], "span", "load_file.stat", 6e6),
            stage_row(r["run_id"], "span", "harness.write_latency_p99", 9e9),
            stage_row(r["run_id"], "span", "harness.writer_lock_wait", 3e9),
        ]
    names, matrix = battery._span_matrix(dataset_of(rows, stage_rows))
    assert names.tolist() == ["decode", "load_file.stat"]
    np.testing.assert_allclose(matrix.sum(axis=1), [10e6, 10e6])


def test_the_gain_table_reports_the_harness_rows_as_rows_of_their_own_apart_from_the_shares():
    """Known truth: a window cell whose writer waits 3 s for the lock before and 1.5 s after, with 30 writes
    accepted before and 60 after and 140 slots missed on both sides. The per-stage table has a row for each
    of those, with the medians of the runs (a count from `hits`, a time from `inclusive_ns`) and the ratio
    before over after, while the shares see none of them."""
    from rdm_analysis import gain_table

    def side(lock_wait, accepted):
        rows, stage_rows = [], []
        for i in range(4):
            r = run_row(i, path="conc_procs_p30_w4", nodes=16000, history=10, build_profile="off", processes=30, concurrent_writer=1)
            rows.append(r)
            rid = r["run_id"]
            stage_rows += [
                stage_row(rid, "span", "harness.writer_lock_wait", lock_wait),
                dict(stage_row(rid, "span", "harness.writes_accepted", 0.0), hits=accepted),
                dict(stage_row(rid, "span", "harness.write_slots_missed", 0.0), hits=140),
                stage_row(rid, "span", "harness.window_overrun", 0.0),
            ]
        return dataset_of(rows, stage_rows)

    before, after = side(3e9, 30), side(1.5e9, 60)
    # the shares never see them
    assert battery._span_matrix(before)[0].size == 0
    by = {r.stage: r for r in gain_table.stage_gain_rows(before, after, B=200, seed=1)}
    assert by["harness.writer_lock_wait"].median_baseline_ns == 3e9 and by["harness.writer_lock_wait"].median_redesign_ns == 1.5e9
    assert by["harness.writer_lock_wait"].ratio == pytest.approx(2.0)
    assert (by["harness.writes_accepted"].median_baseline_ns, by["harness.writes_accepted"].median_redesign_ns) == (30, 60)
    assert by["harness.write_slots_missed"].ratio == pytest.approx(1.0)
    assert "harness.window_overrun" not in by, "a stage that is 0 on both sides is on neither"


def test_a_harness_stage_that_is_neither_a_count_nor_a_time_is_an_error_not_a_zero():
    """A stage the harness gains and the lists do not know must not read as 0: it stops the table."""
    rows = [run_row(i, path="conc_procs_p30_w4", nodes=16000, history=10, build_profile="off") for i in range(2)]
    stage_rows = [stage_row(r["run_id"], "span", "harness.some_new_count", 0.0) for r in rows]
    with pytest.raises(ValueError, match="harness.some_new_count"):
        battery._span_matrix(dataset_of(rows, stage_rows), harness=True)
    # every stage the lists name is a stage of the harness, and no stage is in both
    assert not battery.HARNESS_COUNT_STAGES & battery.HARNESS_TIME_STAGES
    assert all(n.startswith("harness.") for n in battery.HARNESS_COUNT_STAGES | battery.HARNESS_TIME_STAGES)


def test_each_harness_stage_is_read_as_what_it_means_a_count_from_hits_a_time_from_inclusive_ns():
    """The lists are held to the meaning of each stage, not only to each other: a count read as a time (or
    the reverse) is a 0 that nobody is told about. The harness writes a count in `hits` with
    `inclusive_ns` at 0, and a time in `inclusive_ns`; this fixture gives every stage both, so the
    value that comes out says which one the lists read."""
    counts = {
        "harness.writes_accepted",
        "harness.writes_refused_lock_timeout",
        "harness.write_slots_missed",
        "harness.open_lock_retries",
    }
    times = {
        "harness.over_coverage",
        "harness.writer_lock_wait",
        "harness.write_latency_p50",
        "harness.write_latency_p99",
        "harness.write_latency_max",
        "harness.window_overrun",
        "harness.warmup_first_read_max",
    }
    assert battery.HARNESS_COUNT_STAGES == counts
    assert battery.HARNESS_TIME_STAGES == times
    rows = [run_row(0, path="conc_procs_p30_w4", nodes=16000, history=10, build_profile="off")]
    stage_rows = [
        dict(stage_row(rows[0]["run_id"], "span", name, 7e6), hits=3) for name in sorted(counts | times)
    ]
    names, matrix = battery._span_matrix(dataset_of(rows, stage_rows), harness=True)
    read = dict(zip(names.astype(str), matrix[0]))
    assert {n: read[n] for n in counts} == {n: 3.0 for n in counts}
    assert {n: read[n] for n in times} == {n: 7e6 for n in times}


def expected_cells(hosts):
    """cells_expected rows of the toy world: the SQ paths at five sizes, one SQ3 cell, one share cell."""
    rows = [{"host": h, "nodes": n, "history": 1, "path": p, "build_profile": "off"} for h in hosts for p in SQ_PATH_LIST for n in SIZES]
    rows += [{"host": h, "nodes": 16000, "history": 10, "path": "conc_threads_t30_w0", "build_profile": "off"} for h in hosts]
    rows += [{"host": h, "nodes": 16000, "history": 1, "path": "warm_read_nochange", "build_profile": "on"} for h in hosts]
    return rows


def world(hosts=("mac", "dlb2"), slope=0.05, rps=500.0, dispatches=None, tweak=lambda row: row, stages=True, extra_stage_rows=()):
    """A contract-shaped dataset in which latency follows files**slope exactly up to a 1% jitter.

    `dispatches=(d, per)` makes each cell d clusters of `per` runs (CI-shaped); otherwise four runs,
    one cluster each. `tweak` edits each run row before it is loaded.
    """
    runs_per_cell = 4 if dispatches is None else dispatches[0] * dispatches[1]
    rows, stage_rows, i = [], [], 0

    def add(**kw):
        nonlocal i
        j = kw.pop("j")
        if dispatches is not None:
            kw["cluster_id"] = f"d{j // dispatches[1]}"
        rows.append(tweak(run_row(i, host=kw.pop("host"), **kw)))
        i += 1
        return rows[-1]["run_id"]

    for host in hosts:
        for path in SQ_PATH_LIST:
            for nodes in SIZES:
                for j in range(runs_per_cell):
                    value = 1e5 * (nodes * 2) ** slope * (1 + JITTER[j % 4])
                    add(host=host, j=j, path=path, nodes=nodes, median_ns=value, p95_ns=value * 2)
        for j in range(runs_per_cell):
            rate = rps * (1 + JITTER[j % 4])
            add(host=host, j=j, path="conc_threads_t30_w0", nodes=16000, history=10, median_ns="NA", p95_ns="NA",
                reads_completed=rate * 10, window_ns=1e10, reads_per_s=rate)
        for j in range(runs_per_cell):
            rid = add(host=host, j=j, path="warm_read_nochange", nodes=16000, build_profile="on", wall_ns=1e7)
            stage_rows += [stage_row(rid, "span", "load_file.stat", 6e6), stage_row(rid, "span", "decode", 3.7e6)]
            stage_rows += [stage_row(rid, k, n, v) for k, n, v in extra_stage_rows]
    return dataset_of(rows, stage_rows if stages else None)


def by_key(result):
    return {(r.host, r.path, r.nodes, r.kind): r for r in result.rows}


def test_stage_shares_close_within_5_percent():
    rng = np.random.default_rng(10)
    clusters = np.arange(4)
    wall = np.full(4, 1000.0)
    closed = battery.stage_shares(np.tile([600.0, 370.0], (4, 1)), wall, clusters, ("list", "stat"), B=500, rng=rng)
    assert closed.labels == ("list", "stat", "unattributed")
    np.testing.assert_allclose(closed.point, [0.6, 0.37, 0.03])
    assert closed.point.sum() == pytest.approx(1.0)
    assert closed.detail["closure_gap"] == pytest.approx(0.03) and closed.detail["closure_ok"]
    np.testing.assert_allclose(closed.lo, closed.point)  # identical runs: a degenerate interval
    # A decomposition that leaves 10% unaccounted fails closure, and the gap is its own row.
    open_ = battery.stage_shares(np.tile([600.0, 300.0], (4, 1)), wall, clusters, ("list", "stat"), B=500, rng=rng)
    np.testing.assert_allclose(open_.point, [0.6, 0.3, 0.1])
    assert not open_.detail["closure_ok"]
    # Ratio of sums, not mean of ratios: 2000 / 3000, where the mean of 0.5 and 0.75 would be 0.625.
    mixed = battery.stage_shares(np.array([[500.0], [1500.0]]), np.array([1000.0, 2000.0]), np.array([0, 1]), ("list",), B=500, rng=rng)
    np.testing.assert_allclose(mixed.point, [2000 / 3000, 1000 / 3000])
    assert np.all(mixed.lo <= mixed.point) and np.all(mixed.point <= mixed.hi)


def test_stage_shares_derive_the_unattributed_share_and_ignore_any_unattributed_row():
    plain = battery.run_battery(world(), B=300, seed=1, expected=expected_cells(("mac", "dlb2")))
    lying = battery.run_battery(
        world(extra_stage_rows=[("unattributed", "unattributed", 9.9e9), ("syscall", "stat", 5e6)]),
        B=300, seed=1, expected=expected_cells(("mac", "dlb2")),
    )
    assert len(plain.shares) == len(lying.shares) == 2
    for a, b in zip(plain.shares, lying.shares):
        assert a.labels == ("decode", "load_file.stat", "unattributed")
        np.testing.assert_allclose(a.point, [0.37, 0.6, 0.03])
        np.testing.assert_array_equal(a.point, b.point)
        np.testing.assert_array_equal(a.lo, b.lo)
        assert a.closure_ok and b.closure_ok


def est(lo, hi, n=10):
    return battery.Estimate(point=(lo + hi) / 2, lo=lo, hi=hi, level=0.9, n_clusters=n, n_rows=n)


def test_classify_follows_the_pattern_table():
    O = battery.Outcome
    # SQ1 and SQ2: wholly below 0.1 supports, wholly above is evidence against, a straddle is inconclusive.
    assert battery.classify(est(0.02, 0.08), 0.1, "below") is O.SUPPORT
    assert battery.classify(est(0.12, 0.30), 0.1, "below") is O.EVIDENCE_AGAINST
    assert battery.classify(est(0.05, 0.15), 0.1, "below") is O.INCONCLUSIVE
    assert battery.classify(est(0.02, 0.10), 0.1, "below") is O.INCONCLUSIVE  # touching the line is not below it
    assert battery.classify(est(0.10, 0.30), 0.1, "below") is O.INCONCLUSIVE
    # SQ3: the lower one-sided bound reaching 300 supports; the upper bound under 300 is evidence against.
    assert battery.classify(est(320.0, 400.0), 300.0, "above") is O.SUPPORT
    assert battery.classify(est(300.0, 400.0), 300.0, "above") is O.SUPPORT  # H1 is "at least 300"
    assert battery.classify(est(200.0, 299.0), 300.0, "above") is O.EVIDENCE_AGAINST
    assert battery.classify(est(200.0, 300.0), 300.0, "above") is O.INCONCLUSIVE
    assert battery.classify(est(250.0, 350.0), 300.0, "above") is O.INCONCLUSIVE
    # An interval resting on fewer than three clusters (two have three distinct resamples) is never a pass.
    assert battery.classify(est(0.01, 0.01, n=1), 0.1, "below") is O.INCONCLUSIVE
    assert battery.classify(est(0.01, 0.02, n=2), 0.1, "below") is O.INCONCLUSIVE
    assert battery.classify(est(0.01, 0.02, n=3), 0.1, "below") is O.SUPPORT  # three is read, and flagged low_k below
    assert battery.classify(est(float("nan"), float("nan")), 0.1, "below") is O.INCONCLUSIVE

    def row(sq, outcome, exploratory=False):
        return battery.CellRow(kind="slope", sq=sq, outcome=outcome, exploratory=exploratory)

    P = battery.Pattern
    S, A, I = O.SUPPORT, O.EVIDENCE_AGAINST, O.INCONCLUSIVE
    assert battery.pattern_of([row("SQ1", S), row("SQ2", S), row("SQ3", S)]) is P.SUPPORT
    assert battery.pattern_of([row("SQ1", S), row("SQ2", S), row("SQ3", A)]) is P.FLEET_LIMITED_BY_HANDLE
    assert battery.pattern_of([row("SQ1", A), row("SQ2", S), row("SQ3", A)]) is P.EVIDENCE_AGAINST
    assert battery.pattern_of([row("SQ1", S), row("SQ2", I), row("SQ3", S)]) is P.INCONCLUSIVE  # never read as a pass
    assert battery.pattern_of([row("SQ1", S), row("SQ2", S), row("SQ3", I)]) is P.INCONCLUSIVE
    assert battery.pattern_of([row("SQ1", I), row("SQ2", A)]) is P.EVIDENCE_AGAINST
    assert battery.pattern_of([row("SQ1", S), row("explore", A, exploratory=True)]) is P.SUPPORT
    assert battery.pattern_of([]) is P.INCONCLUSIVE


def test_run_battery_returns_every_cell():
    result = battery.run_battery(world(), B=300, seed=1, expected=expected_cells(("mac", "dlb2", "bicmsi")))
    assert len(result.rows) == 38  # per host: 3 slopes, 15 medians, 1 throughput
    assert result.absent_hosts == ("bicmsi",)
    assert result.pattern["all"] is battery.Pattern.INCONCLUSIVE  # R01 needs every OS: a missing host is no support
    assert {r.host for r in result.rows} == {"mac", "dlb2"}
    slopes = [r for r in result.rows if r.kind == "slope"]
    assert len(slopes) == 6 and all(0.04 < r.point < 0.06 and r.hi < 0.1 for r in slopes)
    assert all(r.outcome is battery.Outcome.SUPPORT for r in result.rows if r.kind != "median")
    throughput = [r for r in result.rows if r.kind == "throughput"]
    assert len(throughput) == 2 and all(r.lo >= 300 and r.line == 300.0 for r in throughput)
    assert result.pattern["mac"] is battery.Pattern.SUPPORT and result.pattern["dlb2"] is battery.Pattern.SUPPORT
    complete = battery.run_battery(world(), B=300, seed=1, expected=expected_cells(("mac", "dlb2")))
    assert complete.absent_hosts == () and complete.pattern["all"] is battery.Pattern.SUPPORT


def test_run_battery_returns_every_cell_even_when_all_its_runs_were_excluded():
    def drop(row):
        if row["host"] == "mac" and row["path"] == "single_node_read" and row["nodes"] == 500:
            row.update(excluded=1, exclusion_reason="load_gate", signature_ok="NA", median_ns="NA", p95_ns="NA")
        return row

    result = battery.run_battery(world(tweak=drop), B=300, seed=1, expected=expected_cells(("mac", "dlb2")))
    assert len(result.rows) == 38  # the cell is still a row
    cell = by_key(result)[("mac", "single_node_read", 500, "median")]
    assert (cell.n_clusters, cell.outcome) == (0, None)
    slope = by_key(result)[("mac", "single_node_read", 0, "slope")]
    assert (slope.n_clusters, slope.outcome) == (0, battery.Outcome.INCONCLUSIVE) and "500" in slope.note
    assert result.pattern["mac"] is battery.Pattern.INCONCLUSIVE  # a dropped cell never reads as a pass
    assert result.pattern["dlb2"] is battery.Pattern.SUPPORT
    assert result.pattern["all"] is battery.Pattern.INCONCLUSIVE  # a cell with no clusters blocks the overall support
    attrition = dict(zip(result.attrition["reason"].tolist(), result.attrition["n_runs"].tolist()))
    assert attrition["load_gate"] == 4


def test_run_battery_names_the_pattern_of_a_handle_limited_fleet():
    result = battery.run_battery(world(hosts=("mac",), rps=250.0), B=300, seed=1, expected=expected_cells(("mac",)))
    assert result.pattern["mac"] is battery.Pattern.FLEET_LIMITED_BY_HANDLE
    steep = battery.run_battery(world(hosts=("mac",), slope=1.0), B=300, seed=1, expected=expected_cells(("mac",)))
    assert steep.pattern["mac"] is battery.Pattern.EVIDENCE_AGAINST
    assert all(r.outcome is battery.Outcome.EVIDENCE_AGAINST for r in steep.rows if r.kind == "slope")


def test_run_battery_does_not_depend_on_the_order_cells_are_visited():
    ds = world()
    forward = expected_cells(("mac", "dlb2"))
    a = battery.run_battery(ds, B=300, seed=7, expected=forward)
    b = battery.run_battery(ds, B=300, seed=7, expected=forward[::-1])
    assert [(r.lo, r.hi) for r in a.rows] == [(r.lo, r.hi) for r in b.rows]
    c = battery.run_battery(ds, B=300, seed=8, expected=forward)
    assert [(r.lo, r.hi) for r in a.rows] != [(r.lo, r.hi) for r in c.rows]


# The four mutants of G7 (a flipped sign, resampling the wrong unit, a dropped cell, excluded runs
# left in), each applied from outside without editing the battery. The honest result is pinned first.


def test_mutant_a_flipped_slope_sign_changes_a_pinned_outcome(monkeypatch):
    expected = expected_cells(("mac",))
    ds = world(hosts=("mac",), slope=1.0)
    honest = by_key(battery.run_battery(ds, B=300, seed=1, expected=expected))[("mac", "single_node_read", 0, "slope")]
    assert honest.point == pytest.approx(1.0, abs=0.02) and honest.outcome is battery.Outcome.EVIDENCE_AGAINST
    real = battery._ols_slope
    monkeypatch.setattr(battery, "_ols_slope", lambda y, xc, den: -real(y, xc, den))
    mutant = by_key(battery.run_battery(ds, B=300, seed=1, expected=expected))[("mac", "single_node_read", 0, "slope")]
    assert mutant.point < 0 and mutant.outcome is battery.Outcome.SUPPORT


def test_mutant_resampling_rows_instead_of_clusters_changes_the_cluster_count():
    expected = expected_cells(("ubuntu",))
    ds = world(hosts=("ubuntu",), dispatches=(3, 3))  # CI-shaped: 3 dispatches of 3 runs per cell
    honest = by_key(battery.run_battery(ds, B=300, seed=1, expected=expected))
    assert honest[("ubuntu", "single_node_read", 0, "slope")].n_clusters == 3
    assert honest[("ubuntu", "single_node_read", 500, "median")].n_rows == 9
    rows_as_clusters = dataclasses.replace(ds, cluster=np.arange(ds.cluster.size))
    mutant = by_key(battery.run_battery(rows_as_clusters, B=300, seed=1, expected=expected))
    assert mutant[("ubuntu", "single_node_read", 0, "slope")].n_clusters == 9
    assert mutant[("ubuntu", "single_node_read", 500, "median")].n_clusters == 9


def test_mutant_a_dropped_cell_changes_the_row_set():
    ds = world(hosts=("mac",))
    full = expected_cells(("mac",))
    honest = by_key(battery.run_battery(ds, B=300, seed=1, expected=full))
    assert len(honest) == 19 and ("mac", "single_node_read", 500, "median") in honest
    short = [e for e in full if not (e["path"] == "single_node_read" and e["nodes"] == 500)]
    mutant = by_key(battery.run_battery(ds, B=300, seed=1, expected=short))
    assert ("mac", "single_node_read", 500, "median") not in mutant and len(mutant) == 18


def test_mutant_excluded_runs_left_in_changes_the_estimate(monkeypatch):
    def outlier(row):
        if row["host"] == "mac" and row["path"] == "single_node_read" and row["nodes"] == 16000 and row["order_index"] % 4 == 3:
            row.update(excluded=1, exclusion_reason="load_gate", median_ns=1e12)  # an excluded run that kept its value
        return row

    expected = expected_cells(("mac",))
    ds = world(hosts=("mac",), tweak=outlier)
    key = ("mac", "single_node_read", 16000, "median")
    honest = by_key(battery.run_battery(ds, B=300, seed=1, expected=expected))[key]
    assert honest.n_rows == 3 and honest.point < 1e8  # the excluded run is out of the estimate
    monkeypatch.setattr(load, "_kept_mask", lambda excluded, signature_ok: np.ones(excluded.shape, dtype=bool))
    mutant = by_key(battery.run_battery(world(hosts=("mac",), tweak=outlier), B=300, seed=1, expected=expected))[key]
    assert mutant.n_rows == 4 and mutant.hi == 1e12


# --- Step 5: sizing from the upper spread limit ----------------------------------------------------

Z90, Z95, Z80 = 1.6448536269514722, 1.959963984540054, 0.8416212335729143  # normal quantiles 0.95, 0.975, 0.80
EFF = 1.2533141373155003  # sqrt(pi / 2)
LOG_FILES = np.arange(5.0)  # Sxx = 10


def test_size_runs_uses_the_upper_limit_not_the_observed_spread():
    # Half-width at n runs per size: EFF * Z90 * s / sqrt(Sxx * n), EFF = sqrt(pi / 2) = 1.2533141 (the
    # median's asymptotic efficiency under normal noise), Sxx = 10, so hw = 0.6184 * (s / 0.3) / sqrt(10 n).
    # The pilot saw sd 0.15 on 9 degrees of freedom; its 95% upper limit is 0.15 * sqrt(9 / 3.3251) = 0.2468.
    ucl = sizing.spread_upper_limit(0.15, 9)
    assert ucl == pytest.approx(0.15 * (9 / 3.3251) ** 0.5, rel=1e-4) and ucl > 0.15
    hw = lambda n, s: EFF * Z90 * s / (10 * n) ** 0.5  # noqa: E731
    # Target 10% of |1.0 - 0.1| = 0.09. At the limit: (1.2533 * 1.6449 * 0.2468 / 0.09)^2 / 10 = 3.195, so 4
    # runs per size (hw(3) = 0.0929 > 0.09 >= hw(4) = 0.0804); at the observed 0.15 it is 1.18, so the floor of 2.
    n_ucl = sizing.size_runs(ucl, 1.0, 0.1, x=LOG_FILES)
    n_observed = sizing.size_runs(0.15, 1.0, 0.1, x=LOG_FILES)
    assert (n_ucl, n_observed) == (4, 2)
    assert hw(4, ucl) <= 0.09 < hw(3, ucl)
    # s = 0.3: (1.2533 * 1.6449 * 0.3 / 0.09)^2 / 10 = 4.722, so 5 (hw(4) = 0.0978 > 0.09 >= hw(5) = 0.0875).
    assert sizing.size_runs(0.3, 1.0, 0.1, x=LOG_FILES) == 5
    assert hw(4, 0.3) > 0.09 >= hw(5, 0.3)
    assert sizing.size_runs(0.3, 0.1 + 0.9 * 2, 0.1, x=LOG_FILES) == 2  # distance 1.8, target 0.18: hw(2) = 0.138
    assert sizing.size_runs(0.3, -0.8, 0.1, x=LOG_FILES) == 5  # the distance to the line is 0.9 from below too
    # A median of values has no sqrt(Sxx): 1.2533 * 1.6449 * 100 / sqrt(n) <= 0.1 * 500 needs n >= 16.998, so 17.
    assert sizing.size_runs(100.0, 800.0, 300.0, kind="throughput") == 17


def test_the_default_sizes_are_the_contract_nodes():
    explicit = np.log([160.0, 500.0, 1600.0, 5000.0, 16000.0])
    assert sizing.size_runs(0.3, 1.0, 0.1) == sizing.size_runs(0.3, 1.0, 0.1, x=explicit)
    assert sizing.min_detectable_slope(10, 0.3) == sizing.min_detectable_slope(10, 0.3, x=explicit)


def test_min_detectable_slope_and_the_sensitivity_curve():
    # SE = EFF * 0.3 / sqrt(10 * 10) = 0.037599; the slope cleared with 80% power sits (Z90 + Z80) * SE = 0.0935
    # under 0.1, i.e. at 0.0065.
    se = EFF * 0.3 / 10.0
    assert sizing.min_detectable_slope(10, 0.3, x=LOG_FILES) == pytest.approx(0.1 - (Z90 + Z80) * se)
    assert sizing.min_detectable_slope(10, 0.3, x=LOG_FILES) == pytest.approx(0.0065, abs=1e-4)
    curve = sizing.sensitivity_curve([0.2, 0.3], [5, 10, 20], x=LOG_FILES)
    assert curve["half_width"].shape == curve["min_detectable_slope"].shape == (2, 3)
    assert curve["half_width"][1, 1] == pytest.approx(Z90 * se)
    assert curve["min_detectable_slope"][1, 1] == pytest.approx(sizing.min_detectable_slope(10, 0.3, x=LOG_FILES))
    assert np.all(np.diff(curve["min_detectable_slope"], axis=1) > 0)  # more runs, a closer slope is detectable
    assert np.all(np.diff(curve["half_width"], axis=0) > 0)  # more spread, a wider interval
    assert sizing.half_width(10, 0.3, x=LOG_FILES, level=0.95) == pytest.approx(Z95 * se)


# --- The verifier's fixes ------------------------------------------------------------------------


def test_the_overall_pattern_is_never_support_while_a_host_or_a_cell_is_missing():
    # A mac-only dataset against the cells of all three hosts: mac itself supports, the whole does not.
    mac_only = battery.run_battery(world(hosts=("mac",)), B=300, seed=1, expected=expected_cells(("mac", "dlb2", "bicmsi")))
    assert mac_only.absent_hosts == ("bicmsi", "dlb2")
    assert mac_only.pattern["mac"] is battery.Pattern.SUPPORT
    assert mac_only.pattern["all"] is battery.Pattern.INCONCLUSIVE

    def drop(row):
        if row["host"] == "mac" and row["path"] == "write_replace_process" and row["nodes"] == 160:
            row.update(excluded=1, exclusion_reason="load_gate", signature_ok="NA", median_ns="NA", p95_ns="NA")
        return row

    holed = battery.run_battery(world(hosts=("mac",), tweak=drop), B=300, seed=1, expected=expected_cells(("mac",)))
    assert holed.absent_hosts == () and holed.pattern["all"] is battery.Pattern.INCONCLUSIVE


def test_non_positive_latency_is_an_inconclusive_row_with_a_note_not_a_crash():
    def zero_one(row):
        if row["host"] == "mac" and row["path"] == "single_node_read" and row["nodes"] == 500 and row["order_index"] % 4 == 1:
            row.update(median_ns=0.0)  # contract-legal: the range is [0, 1e13]
        return row

    result = battery.run_battery(world(hosts=("mac",), tweak=zero_one), B=300, seed=1, expected=expected_cells(("mac",)))
    rows = by_key(result)
    slope, median = rows[("mac", "single_node_read", 0, "slope")], rows[("mac", "single_node_read", 500, "median")]
    for row in (slope, median):
        assert row.outcome is battery.Outcome.INCONCLUSIVE and "non-positive" in row.note
        assert row.n_clusters == 4 and np.isnan(row.lo)  # counted as found, no interval
    assert rows[("mac", "single_node_read", 1600, "median")].note == ""  # the other cells are untouched
    assert rows[("mac", "warm_read_nochange", 0, "slope")].outcome is battery.Outcome.SUPPORT
    assert result.pattern["mac"] is battery.Pattern.INCONCLUSIVE
    assert result.to_columns()["note"].tolist().count("") == len(result.rows) - 2
    # A kept NA is a loader bug, not data: it still raises.
    na = lambda row: dict(row, median_ns="NA") if row["path"] == "single_node_read" and row["nodes"] == 500 else row  # noqa: E731
    with pytest.raises(ValueError, match="NA"):
        battery.run_battery(world(hosts=("mac",), tweak=na), B=300, seed=1, expected=expected_cells(("mac",)))
    # Zero reads/s is a measurement (a stalled fleet), not a defect: it is evidence against.
    stalled = lambda row: dict(row, reads_completed=0.0, reads_per_s=0.0) if row["path"] == "conc_threads_t30_w0" else row  # noqa: E731
    fleet = by_key(battery.run_battery(world(hosts=("mac",), tweak=stalled), B=300, seed=1, expected=expected_cells(("mac",))))
    assert fleet[("mac", "conc_threads_t30_w0", 16000, "throughput")].outcome is battery.Outcome.EVIDENCE_AGAINST


def test_few_clusters_are_flagged_without_changing_the_classification():
    assert est(0.01, 0.02, n=4).low_k and not est(0.01, 0.02, n=5).low_k and battery.LOW_K == 5
    ci = battery.run_battery(world(hosts=("ubuntu",), dispatches=(3, 3)), B=300, seed=1, expected=expected_cells(("ubuntu",)))
    host = battery.run_battery(world(hosts=("mac",)), B=300, seed=1, expected=expected_cells(("mac",)))
    assert all(r.low_k for r in ci.rows)  # K = 3 per size
    assert all(r.low_k for r in host.rows)  # the toy hosts have 4 runs; a real host cell has 10
    assert all(r.outcome is battery.Outcome.SUPPORT for r in ci.rows if r.kind != "median")  # K = 3 is still read
    assert ci.to_columns()["low_k"].dtype == bool


def same_row(a, b):
    """Two cell rows equal field by field, a missing number (nan) equal to a missing number."""
    return all(
        (isinstance(x, float) and isinstance(y, float) and x != x and y != y) or x == y
        for x, y in zip(dataclasses.astuple(a), dataclasses.astuple(b))
    )


def test_a_cells_draws_do_not_depend_on_which_other_cells_exist():
    ds = world()
    full = expected_cells(("mac", "dlb2"))
    short = [e for e in full if not (e["host"] == "mac" and e["path"] == "single_node_read" and e["nodes"] == 500)]
    a = by_key(battery.run_battery(ds, B=300, seed=3, expected=full))
    b = by_key(battery.run_battery(ds, B=300, seed=3, expected=short))
    gone = ("mac", "single_node_read", 500, "median")
    assert gone in a and gone not in b
    same = [k for k in b if k != ("mac", "single_node_read", 0, "slope")]  # that slope lost a size, so it changes
    assert len(same) == len(b) - 1 and all(same_row(a[k], b[k]) for k in same)
    assert not same_row(a[("mac", "single_node_read", 0, "slope")], b[("mac", "single_node_read", 0, "slope")])


LOAD_COLUMNS = [
    "load_trim_point", "load_trim_lo", "load_trim_hi", "load_trim_outcome", "load_n_trimmed", "load_slope",
    "load_slope_lo", "load_slope_hi", "load_adj_point", "load_adj_lo", "load_adj_hi", "load_adj_outcome",
    "load_sensitive", "load_note",
]


def test_result_columns_are_the_documented_set():
    ds = world()
    result = battery.run_battery(ds, B=300, seed=5, expected=expected_cells(("mac", "dlb2")))
    assert (result.dataset_id, result.origin, result.seed, result.B) == ("runs", "simulated-null", 5, 300)
    cols = result.to_columns()
    assert list(cols) == [
        "kind", "sq", "outcome", "host", "os", "path", "history", "nodes", "run_location", "point", "lo", "hi",
        "line", "level", "intercept", "n_clusters", "n_rows", "low_k", "exploratory", "note", *LOAD_COLUMNS, "dataset_id",
    ]
    assert {len(v) for v in cols.values()} == {len(result.rows)}
    levels = {(k, round(lv, 9)) for k, lv in zip(cols["kind"].tolist(), cols["level"].tolist())}
    assert levels == {("slope", 0.9), ("median", 0.95), ("throughput", 0.9)}
    assert set(cols["dataset_id"].tolist()) == {"runs"}
    shares = result.shares_to_columns()
    assert list(shares) == [
        "dataset_id", "host", "os", "path", "history", "nodes", "run_location", "stage", "share", "lo", "hi",
        "level", "n_clusters", "n_rows", "low_k", "closure_gap", "closure_ok",
    ]
    assert shares["stage"].tolist() == ["decode", "load_file.stat", "unattributed"] * 2  # one row per cell and stage
    np.testing.assert_allclose(shares["share"][:3], [0.37, 0.6, 0.03])
    names, matrix = battery._span_matrix(ds)
    again = battery.share_row(ds, ds.cells(), names, matrix, result.shares[0].host, result.shares[0].path, result.shares[0].nodes,
                              result.shares[0].history, result.shares[0].run_location, B=300, seed=5)
    np.testing.assert_array_equal(again.point, result.shares[0].point)  # the public entry seeds as the battery does
    np.testing.assert_array_equal(again.lo, result.shares[0].lo)
    assert shares["closure_ok"].dtype == bool and set(shares["level"].tolist()) == {0.95}
    # A cell that failed closure keeps its flag, and a cell with no data is still one row.
    failed = dataclasses.replace(result.shares[0], closure_ok=False, closure_gap=0.4)
    nothing = battery.ShareRow(
        host="mac", os="macos", path="diagnostics", history=1, nodes=16000, run_location="default", labels=(),
        point=np.zeros(0), lo=np.zeros(0), hi=np.zeros(0), n_clusters=0, n_rows=0, closure_gap=float("nan"), closure_ok=False,
    )
    custom = dataclasses.replace(result, shares=[failed, nothing]).shares_to_columns()
    assert custom["closure_ok"].tolist() == [False] * 4 and custom["closure_gap"][:3].tolist() == [0.4] * 3
    assert custom["stage"].tolist()[-1] == "" and custom["n_clusters"][-1] == 0 and np.isnan(custom["share"][-1])
    assert custom["low_k"].tolist() == [True] * 4  # 4 runs per cell in the toy world, and none at all


# --- Load as a covariate (amendment A2): every run is read, load is shown beside each estimate ----
# Eliott, 2026-12-07: a benchmark never waits for an idle machine. Load is recorded per run, and a run
# that started on a busy host is a sensitivity analysis, never a silent exclusion.


def ten_runs(tweak=lambda row: row, hosts=("mac",), **kw):
    """The toy world with ten runs per cell, one cluster each (`cluster_id` is `d0` to `d9`)."""
    return world(hosts=hosts, dispatches=(10, 1), tweak=tweak, **kw)


def run_of(tweak=lambda row: row, hosts=("mac",), **kw):
    return battery.run_battery(ten_runs(tweak, hosts, **kw), B=300, seed=1, expected=expected_cells(hosts))


def run_index(row):
    return int(row["cluster_id"][1:])


def test_high_load_run_is_kept():
    """A run that started at load 99 is read: it stays in the data, moves the primary estimate, and is not
    filtered by `load_avg_1m` (the old `check_coverage.py` rule of a kept row below the gate is not mirrored)."""

    def hot(row):
        if row["path"] == "single_node_read" and row["nodes"] == 500 and run_index(row) == 0:
            row.update(load_avg_1m=99, median_ns=row["median_ns"] * 3, p95_ns=row["p95_ns"] * 3)
        return row

    calm_ds, hot_ds = ten_runs(), ten_runs(hot)
    assert hot_ds.runs["run_id"].size == calm_ds.runs["run_id"].size and 99.0 in hot_ds.runs["load_avg_1m"]
    calm = by_key(run_of())[("mac", "single_node_read", 500, "median")]
    cell = by_key(run_of(hot))[("mac", "single_node_read", 500, "median")]
    level = 1e5 * 1000**0.05  # the toy world's median at 500 nodes, files = 2 * nodes
    assert (calm.n_rows, cell.n_rows) == (10, 10)
    assert calm.point == pytest.approx(level) and cell.point == pytest.approx(level * 1.005)  # the 99 run moved the median
    assert cell.load_n_trimmed == 1  # and the sensitivity estimate is where it is set aside, beside the primary


def test_load_trimmed_interval():
    values = np.array([10, 11, 12, 13, 14, 15, 16, 17, 18, 100.0])
    ids, strata = np.arange(10), np.zeros(10, dtype=np.int64)
    load = np.array([0.1] * 9 + [5.0])

    def estimate(v, c, s):
        return battery.median_ci(v, c, B=200, rng=3)

    primary = estimate(values, ids, strata)
    trimmed, dropped = battery.load_trimmed_ci(estimate, values, ids, strata, load, 1.0, primary)
    assert (primary.point, trimmed.point, dropped, trimmed.n_rows) == (14.5, 14.0, 1, 9)  # the run above the cut is gone
    assert trimmed.lo <= trimmed.point <= trimmed.hi
    same, none = battery.load_trimmed_ci(estimate, values, ids, strata, np.full(10, 0.1), 1.0, primary)
    assert same is primary and none == 0  # nothing above the cut: the primary itself, so resampling noise never separates them
    unknown, dropped = battery.load_trimmed_ci(estimate, values, ids, strata, np.where(load > 1, np.nan, load), 1.0, primary)
    assert dropped == 0  # a run with no load is not above anything
    both = np.repeat([0, 1], 5)
    assert battery.load_trimmed_ci(estimate, values, ids, both, np.where(both == 1, 5.0, 0.1), 1.0, primary) is None  # a size emptied
    # in the battery: the cut is the host's 90th percentile of start load, per build
    def hot(row):
        if row["path"] == "single_node_read" and row["nodes"] == 500 and run_index(row) == 9:
            row.update(load_avg_1m=99, median_ns=row["median_ns"] * 3, p95_ns=row["p95_ns"] * 3)
        return row

    cell = by_key(run_of(hot))[("mac", "single_node_read", 500, "median")]
    level = 1e5 * 1000**0.05
    assert cell.load_n_trimmed == 1 and cell.load_trim_point == pytest.approx(level * 0.995)
    assert cell.point == pytest.approx(level) and cell.load_trim_lo <= cell.load_trim_point <= cell.load_trim_hi


def test_load_regression():
    load = np.arange(10, dtype=float)
    ids = np.arange(10)
    exact = battery.load_slope_ci(100 * np.exp(0.1 * load), ids, load, B=200, rng=2)
    assert (exact.point, exact.lo, exact.hi) == (pytest.approx(0.1),) * 3 and exact.n_rows == 10
    # a size with a higher level and a higher load would fake a slope: sizes are fixed effects
    strata = np.repeat([0, 1], 5)
    values = np.where(strata == 0, 100.0, 1000.0) * np.exp(0.1 * load)
    pooled = np.polyfit(load, np.log(values), 1)[0]
    assert pooled > 0.3  # the naive pooled fit, which a missing fixed effect would report
    fixed = battery.load_slope_ci(values, ids, load, strata, B=200, rng=2)
    assert fixed.point == pytest.approx(0.1) and fixed.lo == pytest.approx(0.1) and fixed.hi == pytest.approx(0.1)
    # with noise the interval has a width and covers the truth; runs with no load are left out of the fit
    gen = np.random.default_rng(5)
    x = gen.uniform(0, 4, 40)
    noisy = 50 * np.exp(0.2 * x + 0.1 * gen.standard_normal(40))
    noisy_x = np.where(np.arange(40) == 7, np.nan, x)
    est = battery.load_slope_ci(noisy, np.arange(40), noisy_x, B=1000, rng=4)
    assert est.n_rows == 39 and est.lo < est.point < est.hi and est.lo < 0.2 < est.hi and est.hi - est.lo < 0.2
    flat = battery.load_slope_ci(noisy, np.arange(40), np.full(40, 0.3), B=100, rng=4)
    assert np.isnan(flat.point) and np.isnan(flat.lo)  # a load that never moved says nothing
    with pytest.raises(ValueError, match="positive"):
        battery.load_slope_ci(np.array([1.0, -1.0, 2.0]), np.arange(3), np.arange(3.0), rng=1)
    # the rows carry it: reads/s falls by exp(-0.3) per unit of load in the starved throughput world
    starved = by_key(run_of(starve_throughput))[("mac", "conc_threads_t30_w0", 16000, "throughput")]
    assert starved.load_slope == pytest.approx(-0.3) and starved.load_slope_lo <= starved.load_slope <= starved.load_slope_hi


def starve_throughput(row):
    """Reads/s of mac's SQ3 cell falls with start load as 400 * exp(-0.3 * load); load climbs with the run."""
    if row["path"] == "conc_threads_t30_w0":
        load = 0.1 + 0.2 * run_index(row)
        rate = 400.0 * float(np.exp(-0.3 * load))
        row.update(load_avg_1m=load, reads_per_s=rate, reads_completed=rate * 10)
    return row


def test_load_sensitive_flag():
    calm = run_of()
    starved = run_of(starve_throughput)
    assert len(starved.rows) == len(calm.rows) == 19  # no row is removed
    assert not any(r.load_sensitive for r in calm.rows)  # a host whose load never moved flags nothing
    cell = by_key(starved)[("mac", "conc_threads_t30_w0", 16000, "throughput")]
    # primary: runs that started loaded read 226 to 388 reads/s, the median 296: not above 300
    assert cell.outcome is not battery.Outcome.SUPPORT
    # at the host's quiet load every run reads 388: above 300
    assert cell.load_adj_outcome is battery.Outcome.SUPPORT and cell.load_adj_lo > 300
    assert cell.load_sensitive
    assert [(r.host, r.path, r.kind) for r in starved.rows if r.load_sensitive] == [("mac", "conc_threads_t30_w0", "throughput")]
    assert starved.to_columns()["load_sensitive"].dtype == bool
    # the primary estimate is the same one with or without the load analysis: it reads every run
    assert (cell.point, cell.lo, cell.hi) == (pytest.approx(296.4, abs=0.1), cell.lo, cell.hi)


def test_loader_tolerates_session_pos():
    """The runs dictionary declares `session_pos`; data from before the sessions harness have no such column."""
    declared = DICTS["runs"]
    undeclared = {**declared, "variables": [v for v in declared["variables"] if v["name"] != "session_pos"]}
    names = [n for n in RUN_COLUMNS if n != "session_pos"]
    rows = [run_row(i) for i in range(3)]
    old = columns_of(rows, names)
    absent = load.from_columns({"runs": old}, DICTS)
    assert np.isnan(absent.runs["session_pos"]).all() and absent.runs["run_id"].size == 3
    na = load.from_columns({"runs": {**old, "session_pos": ["NA"] * 3}}, DICTS)
    assert np.isnan(na.runs["session_pos"]).all()
    given = load.from_columns({"runs": {**old, "session_pos": [0, 1, "NA"]}}, DICTS)
    assert given.runs["session_pos"][:2].tolist() == [0.0, 1.0] and np.isnan(given.runs["session_pos"][2])
    plain = load.from_columns({"runs": old}, {**DICTS, "runs": undeclared})
    assert "session_pos" not in plain.runs  # not declared: not invented
    with pytest.raises(ValueError, match="session_pos"):
        load.from_columns({"runs": {**old, "session_pos": [0, 1, 2]}}, {**DICTS, "runs": undeclared})  # a column the dictionary does not list is still an error
    with pytest.raises(ValueError, match="load_avg_1m"):  # and only the optional column may be absent
        load.from_columns({"runs": {k: v for k, v in old.items() if k != "load_avg_1m"}}, DICTS)


def test_start_load_is_the_unix_load_or_the_windows_cpu_share():
    rows = [run_row(0), run_row(1, load_avg_1m="NA", cpu_busy_pct=37.5), run_row(2, load_avg_1m="NA")]
    ds = dataset_of(rows)
    got = load.start_load(ds.runs)
    assert got[:2].tolist() == [0.1, 37.5] and np.isnan(got[2])


def test_load_sensitive_ignores_a_decisive_verdict_that_only_lost_power():
    """Dropping the busiest runs leaves fewer runs: a support that turns inconclusive with a wider interval
    that still holds the primary point is the cost of fewer runs, not load. A support that turns inconclusive
    with the primary point outside the new interval, or any verdict that becomes decisive, is load."""
    S, I, A = battery.Outcome.SUPPORT, battery.Outcome.INCONCLUSIVE, battery.Outcome.EVIDENCE_AGAINST
    primary = est(0.01, 0.07)  # support against 0.1, point 0.04
    differs = battery._verdict_differs
    assert not differs(S, primary, est(0.00, 0.16), I)  # wider, and the primary point is inside it
    assert differs(S, primary, est(0.06, 0.16), I)  # the primary point is outside the new interval
    assert differs(S, primary, est(0.12, 0.20), A)  # decisive the other way
    assert differs(I, est(0.0, 0.2), est(0.01, 0.07), S)  # inconclusive that becomes decisive
    assert not differs(S, primary, est(0.02, 0.08), S) and not differs(None, primary, est(0.02, 0.08), S)
    assert not differs(S, primary, None, None)  # an estimate that could not be made flags nothing


def test_load_cut_and_reference_are_the_hosts_90th_and_10th_percentiles():
    """Start load cycles 0 to 9 along the host's runs (17 runs at each load on mac): the cut is the 90th
    percentile (8.1) so the one run of a cell at load 9 is set aside, and the regression reads every run
    at the 10th percentile (0.9). The cell's medians follow 1e5 * exp(0.1 * load) exactly."""

    def cycling(row):
        load = int(row["run_id"][1:]) % 10
        row["load_avg_1m"] = load
        if row["path"] == "single_node_read" and row["nodes"] == 500:
            row.update(median_ns=1e5 * float(np.exp(0.1 * load)), p95_ns=3e5)
        return row

    result = run_of(cycling)
    cell = by_key(result)[("mac", "single_node_read", 500, "median")]
    assert cell.load_n_trimmed == 1
    assert cell.load_slope == pytest.approx(0.1)
    assert cell.load_adj_point == pytest.approx(1e5 * np.exp(0.1 * 0.9))
    assert by_key(result)[("mac", "single_node_read", 1600, "median")].load_n_trimmed == 1


# ---------------------------------------------------------------------------------------------
# The write path: C1, C2, C6 (R01 section 9). Owner: analysis_truth.
# Noise-free arms make the bootstrap interval a point, so each expected outcome is read off the line
# by hand: the guard is that a margin is on the right side and the right scale, not the bootstrap.
# ---------------------------------------------------------------------------------------------

K_RUNS = 6


def arm_of(value, n=K_RUNS):
    """`n` identical runs, one cluster each."""
    return np.full(n, float(value)), np.arange(n)


def ni(test, ref, **kw):
    return battery.noninferiority_log_ratio(*arm_of(test), *arm_of(ref), B=200, rng=[1], **kw)


def tost(a, b, **kw):
    return battery.tost_log_ratio(*arm_of(a), *arm_of(b), B=200, rng=[1], **kw)


@pytest.mark.parametrize("ratio,outcome", [
    (1.00, "support"), (1.05, "support"), (0.50, "support"),  # a cheaper arm is the good outcome: one-sided
    (1.12, "evidence_against"), (3.0, "evidence_against"),
])
def test_noninferiority_is_one_sided_on_the_margin(ratio, outcome):
    got = ni(1e6 * ratio, 1e6)
    assert got.outcome.value == outcome, got
    assert got.ratio == pytest.approx(ratio)
    assert got.upper_margin == pytest.approx(1.10)


def test_a_ratio_on_the_line_with_noise_is_inconclusive():
    rng = np.random.default_rng(8)
    a = 1.1e6 * np.exp(0.1 * rng.standard_normal(40))
    b = 1e6 * np.exp(0.1 * rng.standard_normal(40))
    got = battery.noninferiority_log_ratio(a, np.arange(40), b, np.arange(40), B=500, rng=[2])
    assert got.lo < 1.10 < got.hi and got.outcome is battery.Outcome.INCONCLUSIVE


def test_noninferiority_margin_is_delta_on_the_ratio():
    assert ni(1.15e6, 1e6, delta=0.20).outcome is battery.Outcome.SUPPORT
    assert ni(1.15e6, 1e6, delta=0.10).outcome is battery.Outcome.EVIDENCE_AGAINST


@pytest.mark.parametrize("ratio,outcome", [
    (1.00, "support"), (1.05, "support"), (0.95, "support"), (0.92, "support"),  # inside 1/1.1 .. 1.1
    (0.905, "evidence_against"),  # below 1/1.1 = 0.9091: the margin is symmetric on the log scale, not 0.9
    (1.12, "evidence_against"), (0.50, "evidence_against"),  # a much cheaper arm is not equivalent
])
def test_tost_needs_both_sides_inside_the_log_margin(ratio, outcome):
    got = tost(1e6 * ratio, 1e6)
    assert got.outcome.value == outcome, got
    assert got.lower_margin == pytest.approx(1 / 1.10)


def test_a_ratio_of_nan_or_too_few_clusters_is_never_a_pass():
    few = battery.tost_log_ratio(*arm_of(1e6, 2), *arm_of(1e6, 2), B=200, rng=[1])
    assert few.outcome is battery.Outcome.INCONCLUSIVE and few.n_clusters == 2


def test_the_interval_of_a_ratio_holds_the_planted_one_across_noise():
    rng = np.random.default_rng(5)
    a = 1e6 * np.exp(0.1 * rng.standard_normal(40))
    b = 1e6 * np.exp(0.1 * rng.standard_normal(40))
    est = battery.log_ratio_ci(a, np.arange(40), b, np.arange(40), B=2000, rng=[3])
    assert est.lo < 0.0 < est.hi and est.hi - est.lo < 0.2  # the arms share one median; 90 % half-width ~ 1.645 * 0.1 * 1.25 * sqrt(2/40)


def write_cell(path, nodes, history, value_fn, host="mac", os="macos", n=K_RUNS, start=0):
    """`n` runs of one cell, `value_fn(files)` ns each."""
    files = nodes * FILES_PER_NODE[history]
    return [run_row(start + i, path=path, nodes=nodes, history=history, host=host, os=os, median_ns=value_fn(files)) for i in range(n)]


def judged(rows):
    return battery.judge_write_path(dataset_of(rows), B=300, seed=1)


def of(result, contract):
    return [r for r in result.rows if r.contract == contract]


def test_c1_reads_the_slope_against_one_tenth():
    rows, i = [], 0
    for exponent in (0.05, 0.2):
        for nodes in (160, 500, 1600, 5000, 16000):
            path = "write_replace_process" if exponent == 0.05 else "write_create_process"
            rows += write_cell(path, nodes, 10, lambda f, e=exponent: 1e6 * (f / 1000.0) ** e, start=i)
            i += K_RUNS
    got = {r.cell: r for r in of(judged(rows), "C1")}
    assert got["write_replace_process"].point == pytest.approx(0.05)
    assert got["write_replace_process"].outcome is battery.Outcome.SUPPORT
    assert got["write_create_process"].point == pytest.approx(0.2)
    assert got["write_create_process"].outcome is battery.Outcome.EVIDENCE_AGAINST


def test_c1_on_the_line_is_not_a_pass():
    rows, i = [], 0
    for nodes in (160, 500, 1600, 5000, 16000):
        rows += write_cell("write_replace_process", nodes, 1, lambda f: 1e6 * (f / 1000.0) ** 0.1, start=i)
        i += K_RUNS
    (row,) = of(judged(rows), "C1")
    assert row.point == pytest.approx(0.1) and row.outcome is not battery.Outcome.SUPPORT


def test_c2a_reads_the_slope_over_op_count_against_one():
    rows, i = [], 0
    for exponent, host, os in ((0.6, "mac", "macos"), (1.3, "dlb2", "linux")):
        for k in (1, 10, 100):
            rows += write_cell(f"write_batch_{k}_process", 16000, 10, lambda f, k=k, e=exponent: 1e6 * k ** e, host=host, os=os, start=i)
            i += K_RUNS
    got = {r.host: r for r in of(judged(rows), "C2a")}
    assert got["mac"].point == pytest.approx(0.6) and got["mac"].outcome is battery.Outcome.SUPPORT
    assert got["dlb2"].point == pytest.approx(1.3) and got["dlb2"].outcome is battery.Outcome.EVIDENCE_AGAINST
    assert got["mac"].line == 1.0


def test_c2b_compares_refusal_and_dry_run_with_the_accepted_batch():
    rows = []
    for i, (path, ns) in enumerate((("write_batch_10_process", 1e6), ("write_refused_batch_10_process", 1.05e6), ("write_dryrun_batch_10_process", 1.3e6))):
        rows += write_cell(path, 16000, 10, lambda f, ns=ns: ns, start=i * K_RUNS)
    got = {r.cell.split(" ")[0]: r for r in of(judged(rows), "C2b")}
    assert got["write_refused_batch_10_process"].outcome is battery.Outcome.SUPPORT
    assert got["write_dryrun_batch_10_process"].outcome is battery.Outcome.EVIDENCE_AGAINST
    assert got["write_dryrun_batch_10_process"].point == pytest.approx(1.3)


def test_c2b_a_missing_arm_is_a_row_not_a_silence():
    rows = write_cell("write_refused_batch_10_process", 16000, 10, lambda f: 1e6)
    got = {r.cell.split(" ")[0]: r for r in of(judged(rows), "C2b")}
    assert got["write_refused_batch_10_process"].outcome is battery.Outcome.INCONCLUSIVE
    assert "no kept run" in got["write_refused_batch_10_process"].note


def test_c6_projection_median_and_history_equivalence():
    rows, i = [], 0
    for history, ns in ((1, 2e6), (10, 2.1e6)):  # 5 % apart, inside 10 %; 2 ms under the 5 ms line
        rows += write_cell("project_outline", 16000, history, lambda f, ns=ns: ns, start=i)
        i += K_RUNS
    result = judged(rows)
    assert [r.outcome for r in of(result, "C6a")] == [battery.Outcome.SUPPORT] * 2
    (b,) = of(result, "C6b")
    assert b.point == pytest.approx(1.05) and b.outcome is battery.Outcome.SUPPORT
    assert b.line == pytest.approx(1.10) and b.line_lo == pytest.approx(1 / 1.10)


def test_c6a_line_depends_on_the_os():
    rows = write_cell("project_outline", 16000, 1, lambda f: 20e6, host="bicmsi", os="windows")
    rows += write_cell("project_outline", 16000, 1, lambda f: 20e6, host="mac", os="macos", start=K_RUNS)
    got = {r.host: r for r in of(judged(rows), "C6a")}
    assert got["bicmsi"].outcome is battery.Outcome.SUPPORT and got["bicmsi"].line == 50e6
    assert got["mac"].outcome is battery.Outcome.EVIDENCE_AGAINST and got["mac"].line == 5e6


def test_intersection_union_over_cells():
    S, A, I = battery.Outcome.SUPPORT, battery.Outcome.EVIDENCE_AGAINST, battery.Outcome.INCONCLUSIVE
    assert battery.iut_outcome([S, S, S]) is S
    assert battery.iut_outcome([S, I, S]) is I
    assert battery.iut_outcome([S, I, A]) is A
    assert battery.iut_outcome([]) is I  # no cell is no support


def test_a_contract_without_cells_is_inconclusive_in_the_verdicts():
    result = judged(write_cell("project_outline", 160, 1, lambda f: 1e6))
    assert result.verdicts()["C1"] is battery.Outcome.INCONCLUSIVE


def test_the_judgement_does_not_depend_on_which_other_cells_exist():
    one = write_cell("write_batch_10_process", 16000, 10, lambda f: 1e6)
    one += write_cell("write_dryrun_batch_10_process", 16000, 10, lambda f: 1.3e6, start=K_RUNS)
    extra = one + write_cell("project_outline", 1600, 1, lambda f: 1e6, start=2 * K_RUNS)
    def pick(result):
        return [r for r in of(result, "C2b") if "dryrun" in r.cell]

    (a,), (b,) = pick(judged(one)), pick(judged(extra))
    assert (a.lo, a.hi) == (b.lo, b.hi)


def test_a_zero_median_is_an_inconclusive_row_with_a_note_not_a_crash():
    rows, i = [], 0
    for nodes in (160, 500, 1600, 5000, 16000):
        rows += write_cell("write_replace_process", nodes, 1, lambda f: 1e6, start=i)
        i += K_RUNS
    rows[0] = {**rows[0], "median_ns": 0.0}
    (row,) = of(judged(rows), "C1")
    assert row.outcome is battery.Outcome.INCONCLUSIVE and "non-positive" in row.note


# --- C9 to C12: the lock hold, the capacity and the readers under writers -------------------------
# A confirm is marked `# confirm` and culled before the commit; the guards below each name the bug they were seen red against.

import numpy as np  # noqa: E402
from rdm_analysis import simulate  # noqa: E402

CONC_MARGINS = {(c, h): d for h in simulate.WRITE_HOSTS for c, d in (("C10", 0.20), ("C12", 0.08))}


def conc_dataset(name, seed=3, runs=12, hosts=("mac",)):
    spec = simulate.default_concurrency_planted()[name]
    tables = simulate.simulate_concurrency(spec, seed, runs=runs, hosts=hosts)
    return dataset_of_columns(tables["runs"], tables["writes"]), tables["writes"]


def dataset_of_columns(runs, writes):
    return load.from_columns({"runs": runs, "writes": writes}, {"runs": DICTS["runs"], "writes": load.read_dictionary(STUDY / "data" / "dictionary.writes.json")})


def outcomes_of(result, contract):
    return {r.outcome for r in result.rows if r.contract == contract}


def test_the_lock_saturates_at_the_share_the_hand_formula_gives():
    # lambda = 30/s, h = 5 ms, he = 150 ms: s* = (1 - 0.15) / (30 * 0.145) = 0.195402...
    assert battery.saturation_share(30, 0.005, 0.150) == pytest.approx(0.19540, abs=1e-5)
    # an exact class no slower than the rest never saturates the lock; one that saturates it before any write is exact gives 0
    assert battery.saturation_share(30, 0.005, 0.005) == float("inf")
    assert battery.saturation_share(30, 0.05, 0.150) == 0.0


def test_a_ratio_of_runs_supports_below_the_margin_and_is_against_it_above():
    ref = np.array([1.0, 1.02, 0.98, 1.01, 0.99])
    assert battery.ratio_of_runs(ref * 1.0, ref, 0.25, direction="below").outcome is battery.Outcome.SUPPORT
    assert battery.ratio_of_runs(ref * 1.6, ref, 0.25, direction="below").outcome is battery.Outcome.EVIDENCE_AGAINST
    # C12 reads the same arms the other way: reads/s must not fall more than the margin
    assert battery.ratio_of_runs(ref * 1.0, ref, 0.10, direction="above").outcome is battery.Outcome.SUPPORT
    assert battery.ratio_of_runs(ref * 0.5, ref, 0.10, direction="above").outcome is battery.Outcome.EVIDENCE_AGAINST


def test_a_ratio_with_fewer_than_three_runs_an_arm_is_inconclusive():
    two = np.array([1.0, 1.0])
    assert battery.ratio_of_runs(two, two, 0.25, direction="below").outcome is battery.Outcome.INCONCLUSIVE


def test_a_host_with_no_recorded_margin_has_inconclusive_c10_and_c12_and_c9_and_c11_still_judged():
    ds, writes = conc_dataset("sim_conc_effect")
    result = battery.judge_concurrency(ds, margins={}, B=200)
    assert outcomes_of(result, "C10") == {battery.Outcome.INCONCLUSIVE}
    assert outcomes_of(result, "C12") == {battery.Outcome.INCONCLUSIVE}
    assert outcomes_of(result, "C9") == {battery.Outcome.SUPPORT}
    assert outcomes_of(result, "C11") == {battery.Outcome.SUPPORT}


def test_a_margin_above_its_ceiling_is_not_judged_it_goes_to_the_owner():
    ds, writes = conc_dataset("sim_conc_effect")
    margins = {("C10", "mac"): battery.C10_CEILING + 0.01, ("C12", "mac"): battery.C12_CEILING + 0.01}
    result = battery.judge_concurrency(ds, margins=margins, B=200)
    assert outcomes_of(result, "C10") == {battery.Outcome.INCONCLUSIVE}
    assert outcomes_of(result, "C12") == {battery.Outcome.INCONCLUSIVE}


def test_the_effect_scenario_supports_every_contract():
    ds, writes = conc_dataset("sim_conc_effect")
    result = battery.judge_concurrency(ds, margins=CONC_MARGINS, B=200)
    for contract in battery.CONCURRENCY_CONTRACTS:
        assert outcomes_of(result, contract) == {battery.Outcome.SUPPORT}, contract


def test_one_refused_write_of_the_capacity_cell_is_evidence_against_c11_and_a_stale_one_is_not():
    ds, writes = conc_dataset("sim_conc_refusal")
    result = battery.judge_concurrency(ds, margins=CONC_MARGINS, B=200)
    refusal = [r for r in result.rows if r.contract == "C11" and "refused" in r.cell]
    assert [r.outcome for r in refusal] == [battery.Outcome.EVIDENCE_AGAINST]
    clean_ds, clean = conc_dataset("sim_conc_effect")
    assert int(np.sum(clean["outcome"] == "stale")) > 0  # the clean scenario has stale writes ...
    kept = battery.judge_concurrency(clean_ds, margins=CONC_MARGINS, B=200)
    assert [r.outcome for r in kept.rows if r.contract == "C11" and "refused" in r.cell] == [battery.Outcome.SUPPORT]  # ... and they are no refusal


def test_a_hold_that_grows_with_size_faster_than_the_line_is_against_c9():
    spec = simulate.concurrency_scenario("steep", c9_slope=0.3, c10_ratio=1.0, c12_ratio=1.0, c11_p99_of_line=0.5, c11_refusals=0, margins=simulate.CONC_MARGINS)
    tables = simulate.simulate_concurrency(spec, 5, runs=12, hosts=("mac",))
    result = battery.judge_concurrency(dataset_of_columns(tables["runs"], tables["writes"]), margins=CONC_MARGINS, B=200)
    assert outcomes_of(result, "C9") == {battery.Outcome.EVIDENCE_AGAINST}


def test_a_capacity_hold_p99_over_the_hosts_line_is_against_c11():
    spec = simulate.concurrency_scenario("slow", c9_slope=0.0, c10_ratio=1.0, c12_ratio=1.0, c11_p99_of_line=2.0, c11_refusals=0, margins=simulate.CONC_MARGINS)
    tables = simulate.simulate_concurrency(spec, 5, runs=12, hosts=("mac",))
    result = battery.judge_concurrency(dataset_of_columns(tables["runs"], tables["writes"]), margins=CONC_MARGINS, B=200)
    assert [r.outcome for r in result.rows if r.contract == "C11" and "p99" in r.cell] == [battery.Outcome.EVIDENCE_AGAINST]


def test_the_p99_order_bound_is_the_smallest_order_statistic_whose_binomial_tail_reaches_the_level():
    from math import comb

    n, level = 300, 0.95
    x = np.arange(1, n + 1, dtype=float)[::-1]  # shuffled order: the bound sorts
    # P(Bin(300, 0.99) <= j) summed by hand: the bound is x(k) with k - 1 the least j reaching 0.95
    total, k = 0.0, None
    for j in range(n + 1):
        total += comb(n, j) * 0.99**j * 0.01 ** (n - j)
        if total >= level:
            k = j + 1
            break
    assert battery.p99_order_bound(x, level) == float(k)
    assert k == n  # at 300 writes the 95 % bound on a p99 is the largest one: the hand value the formula must give


def test_the_capacity_p99_bound_is_never_below_the_distribution_free_one():
    ds, writes = conc_dataset("sim_conc_effect")
    result = battery.judge_concurrency(ds, margins=CONC_MARGINS, B=200)
    (row,) = [r for r in result.rows if r.contract == "C11" and "p99" in r.cell]
    run_ids = set(ds.runs["run_id"][ds.runs["path"] == battery.CAPACITY_CELL])
    plain = np.isin(writes["run_id"], list(run_ids)) & (writes["exact"] == 0) & (writes["outcome"] == "accepted")
    assert row.hi >= battery.p99_order_bound(writes["hold_ns"][plain], 0.95)


def test_the_loader_reads_the_writes_sibling_of_kept_runs_only():
    spec = simulate.default_concurrency_planted()["sim_conc_effect"]
    tables = simulate.simulate_concurrency(spec, 4, runs=4, hosts=("mac",))
    runs = {k: np.array(v) for k, v in tables["runs"].items()}
    runs["excluded"][0] = 1.0
    runs["signature_ok"] = np.where(runs["excluded"] == 1.0, np.nan, runs["signature_ok"])
    dropped = runs["run_id"][0]
    ds = load.from_columns({"runs": runs, "writes": tables["writes"]},
                           {"runs": DICTS["runs"], "writes": load.read_dictionary(STUDY / "data" / "dictionary.writes.json")})
    assert ds.writes is not None and ds.writes_run is not None
    assert dropped not in set(ds.writes["run_id"]) and len(ds.writes["run_id"]) < len(tables["writes"]["run_id"])
    assert np.all(ds.runs["run_id"][ds.writes_run] == ds.writes["run_id"])
    with pytest.raises(ValueError, match="no writes table"):
        battery.judge_concurrency(load.from_columns({"runs": tables["runs"]}, {"runs": DICTS["runs"]}), margins={})
