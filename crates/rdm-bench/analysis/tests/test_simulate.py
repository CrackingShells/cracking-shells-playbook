"""Guards of the simulator (G7, the known-truth half that `analysis_truth` relies on).

Every expected value is derived here from `planted.json` and the contract files with plain numpy
and the standard library. Nothing is imported from `rdm_analysis.load`, `battery`, `sizing` or
`figures`: a test that fitted the data with the battery's own estimator could not tell a simulator
that only recovers what it shares with the fitter.
"""

import ast
import csv
import json
import math
import sys
from pathlib import Path
from statistics import NormalDist

import numpy as np
import pytest

from rdm_analysis import simulate

STUDY = Path(__file__).resolve().parents[2] / "study"
SIMULATE_PY = Path(simulate.__file__)
SQ_PATHS = ("single_node_read", "warm_read_nochange", "write_replace_process")
SCENARIOS = ("sim_null", "sim_effect", "sim_robust")


def read_csv(path):
    """Columns of a CSV file as numpy arrays of strings, by header name."""
    with open(path, newline="") as handle:
        rows = list(csv.reader(handle))
    return {name: np.array(col) for name, col in zip(rows[0], zip(*rows[1:]))}


def numeric(col):
    """A string column as float64, NA as NaN."""
    return np.array([np.nan if v == "NA" else float(v) for v in col])


def ols_slope(x, y):
    """The textbook least-squares slope, written out so no estimator of the battery is involved."""
    xc = x - x.mean()
    return float((xc * (y - y.mean())).sum() / (xc * xc).sum())


@pytest.fixture(scope="module")
def planted():
    return json.loads((STUDY / "planted.json").read_text())


@pytest.fixture(scope="module")
def written(tmp_path_factory, planted):
    """Every scenario at the default run count, written through the public API once."""
    root = tmp_path_factory.mktemp("sim")
    out = {}
    for scenario in SCENARIOS:
        spec = planted["scenarios"][scenario]
        make = simulate.simulate_robustness if spec["generator"] == "robustness" else simulate.simulate_dataset
        tables = make(spec, None, seed=SCENARIOS.index(scenario) + 1)
        paths = {name: root / scenario / f"{name}.csv" for name in tables}
        simulate.write_dataset(tables, paths)
        out[scenario] = {name: read_csv(path) for name, path in paths.items()}
    return out


def kept_latency(runs, profile="off"):
    """Boolean mask of kept runs with a latency outcome in the given build."""
    median = numeric(runs["median_ns"])
    return (runs["excluded"] == "0") & ~np.isnan(median) & (runs["build_profile"] == profile)


def slope_fits(runs, spec):
    """Every latency slope the grid lists, as (label, sizes, OLS slope, its standard error, planted slope).

    The standard error comes from the replicate spread, not from residuals, since a two-size fit has none:
    at each size the variance of the log of the median of its runs is the asymptotic one, (pi / 2) s^2 / n
    with s the sample sd of the log run medians (deterministic, so the test draws nothing of its own; a
    bootstrap of the median of nine runs is discrete and under-reports the spread), and it goes through the
    OLS weights, var(b) = sum w_i^2 var_i with w_i = (x_i - mean x) / sum (x - mean x)^2.
    """
    median = numeric(runs["median_ns"])
    files = numeric(runs["files"])
    keep = kept_latency(runs)
    with open(STUDY / "cells_expected.csv", newline="") as handle:
        grid = list(csv.DictReader(handle))
    fits = []
    for host in np.unique(runs["host"]):
        for history in ("1", "10"):
            for path in SQ_PATHS:
                # the sizes the grid lists for this slope: 5 on a lab host, 3 (history 1) or 2 (history 10) on CI, none where the path is not run
                want_sizes = {r["nodes"] for r in grid if (r["host"], r["history"], r["path"], r["build_profile"]) == (host, history, path, "off")}
                sel = keep & (runs["host"] == host) & (runs["history"] == history) & (runs["path"] == path)
                sizes = np.unique(files[sel])
                assert len(sizes) == len(want_sizes), f"{host} {history} {path}: {len(sizes)} sizes, the grid lists {len(want_sizes)}"
                if len(sizes) < 2:
                    continue
                groups = [np.log(median[sel & (files == s)]) for s in sizes]
                assert all(len(g) >= 2 for g in groups), f"{host} {history} {path}: a size has under two runs, so no spread"
                x = np.log(sizes)
                y = np.array([np.log(np.median(np.exp(g))) for g in groups])
                var = np.array([math.pi / 2 * np.var(g, ddof=1) / len(g) for g in groups])
                xc = x - x.mean()
                w = xc / (xc * xc).sum()
                fits.append((f"{host} h{history} {path} ({len(sizes)} sizes)", len(sizes), ols_slope(x, y),
                             math.sqrt(float((w * w * var).sum())), spec["slope"]["by_path"][path]))
    return fits


def slope_tolerance(m):
    """k: the two-sided normal quantile at 0.01 / m, a 1% family-wise false-failure rate over the m slopes of a scenario."""
    return NormalDist().inv_cdf(1.0 - 0.01 / m / 2.0)


@pytest.mark.parametrize("scenario", ["sim_null", "sim_effect", "sim_robust"])
def test_planted_slope_is_recovered_by_plain_ols(written, planted, scenario):
    fits = slope_fits(written[scenario]["runs"], planted["scenarios"][scenario])
    k = slope_tolerance(len(fits))
    for label, _, b, se, want in fits:
        assert abs(b - want) < k * se, f"{scenario} {label}: OLS {b:.3f}, planted {want}, standard error {se:.3f}, k {k:.2f}"
    assert len(fits) >= 3 * 2 * len(SQ_PATHS)  # the lab hosts' six slopes each, and the CI slopes the grid lists


def test_planted_slopes_sit_on_each_side_of_the_line(planted):
    line = planted["lines"]["slope"]
    for path in SQ_PATHS:
        assert planted["scenarios"]["sim_null"]["slope"]["by_path"][path] >= line
        assert planted["scenarios"]["sim_effect"]["slope"]["by_path"][path] < line
        assert planted["scenarios"]["sim_robust"]["slope"]["by_path"][path] < line


def test_files_follow_the_history_ladder(written, planted):
    runs = written["sim_null"]["runs"]
    per_node = planted["scenarios"]["sim_null"]["files_per_node"]
    assert per_node == {"1": 2, "10": 13}  # the sample row: 160 nodes, history 1, 320 files
    want = np.array([int(n) * per_node[h] for n, h in zip(runs["nodes"], runs["history"])])
    assert (numeric(runs["files"]) == want).all()


@pytest.mark.parametrize("scenario", SCENARIOS)
def test_stage_shares_sum_to_planted_closure(written, planted, scenario):
    spec = planted["scenarios"][scenario]
    closure = spec["closure"]
    for path, shares in spec["stage_shares"].items():
        assert abs(sum(shares.values()) - closure) < 1e-6, f"{scenario} {path}: planted shares do not close"
    runs, stages = written[scenario]["runs"], written[scenario]["stages"]
    wall = dict(zip(runs["run_id"], numeric(runs["wall_ns"])))
    path_of = dict(zip(runs["run_id"], runs["path"]))
    is_span = stages["kind"] == "span"
    excl = numeric(stages["exclusive_ns"])
    run_ids = stages["run_id"]
    # per run: exclusive spans plus the unattributed row cover the wall time, closure near planted
    span_sum, unattributed = {}, {}
    for rid, e in zip(run_ids[is_span], excl[is_span]):
        span_sum[rid] = span_sum.get(rid, 0.0) + e
    is_un = stages["kind"] == "unattributed"
    for rid, inc in zip(run_ids[is_un], numeric(stages["inclusive_ns"])[is_un]):
        unattributed[rid] = inc
    assert span_sum, "no span rows at all"
    assert set(span_sum) == set(unattributed)
    mean_closure = np.mean([span_sum[r] / wall[r] for r in span_sum])
    assert abs(mean_closure - closure) < 0.002, f"{scenario}: mean closure {mean_closure:.4f}, planted {closure}"
    for rid, total in span_sum.items():
        assert abs(total + unattributed[rid] - wall[rid]) <= 30, f"{rid}: rounding to ns cannot cost more than 30 ns"
        assert abs(total / wall[rid] - closure) < 0.02, f"{rid} closes at {total / wall[rid]:.3f}"
    # per path and stage: the mean share is the planted share
    share = np.array([e / wall[r] for r, e in zip(run_ids[is_span], excl[is_span])])
    paths = np.array([path_of[r] for r in run_ids[is_span]])
    names = stages["stage"][is_span]
    for path, shares in spec["stage_shares"].items():
        for stage, want in shares.items():
            sel = (paths == path) & (names == stage)
            if sel.any():
                runs_here = len({r for r in run_ids[is_span][sel]})
                assert abs(share[sel].mean() - want) < (0.02 if runs_here >= 9 else 0.05), f"{scenario} {path} {stage}"  # a probe cell has 3 runs
    assert set(np.unique(paths)) <= set(spec["stage_shares"])


def test_inclusive_covers_exclusive_and_mb_per_s_is_bytes_over_seconds(written):
    stages = written["sim_null"]["stages"]
    span = stages["kind"] == "span"
    inc, exc = numeric(stages["inclusive_ns"]), numeric(stages["exclusive_ns"])
    assert (inc[span] >= exc[span] - 1e-6).all()
    mb, nbytes = numeric(stages["mb_per_s"]), numeric(stages["bytes"])
    has = ~np.isnan(nbytes)
    assert has.any()
    assert np.allclose(mb[has], nbytes[has] / (inc[has] / 1e9) / 1e6, rtol=1e-3)


def test_throughput_on_each_side_of_300(written, planted):
    line = planted["lines"]["reads_per_s"]
    assert line == 300
    for scenario, side in (("sim_null", -1), ("sim_effect", 1), ("sim_robust", 1)):
        runs = written[scenario]["runs"]
        rate = numeric(runs["reads_per_s"])
        kept = runs["excluded"] == "0"
        for path in ("conc_threads_t30_w0", "conc_procs_p30_w0"):
            for host in np.unique(runs["host"]):
                sel = kept & (runs["path"] == path) & (runs["host"] == host)
                if not sel.any():
                    continue  # the grid runs each concurrency cell on some hosts only
                assert sel.sum() >= 3  # 16 or 3 on a host (the grid's `runs`), 9 on CI, 8 where the last dispatch was dropped
                med = float(np.median(rate[sel]))
                assert side * (med - line) > 0, f"{scenario} {host} {path}: {med:.1f} reads/s"
                # the planted value, as seen on this host, is the median of the data
                want = planted["scenarios"][scenario]["reads_per_s"][path] / planted["scenarios"][scenario]["host_factor"][host]
                assert med == pytest.approx(want, rel=0.25 if sel.sum() >= 9 else 0.5)  # the median of 3 runs is a wide estimate


def test_throughput_series_adds_up_to_the_run(written):
    runs, series = written["sim_null"]["runs"], written["sim_null"]["throughput"]
    per_run = {}
    for rid, reads in zip(series["run_id"], numeric(series["reads"])):
        per_run[rid] = per_run.get(rid, 0.0) + reads
    conc = (runs["reads_completed"] != "NA")
    for rid, done, window, rate in zip(runs["run_id"][conc], numeric(runs["reads_completed"][conc]),
                                       numeric(runs["window_ns"][conc]), numeric(runs["reads_per_s"][conc])):
        if rid in per_run:
            assert per_run[rid] == done
            assert rate == pytest.approx(done / (window / 1e9), rel=1e-3)
    assert set(series["run_id"]) <= set(runs["run_id"])


def test_same_seed_same_file(tmp_path, planted):
    spec = planted["scenarios"]["sim_null"]

    def run(name, seed):
        tables = simulate.simulate_dataset(spec, 0.15, seed=seed, runs_per_cell=2, dispatches=2, runs_per_dispatch=1)
        paths = {t: tmp_path / name / f"{t}.csv" for t in tables}
        simulate.write_dataset(tables, paths)
        return {t: p.read_bytes() for t, p in paths.items()}

    a, b, c = run("a", 7), run("b", 7), run("c", 8)
    assert a == b
    assert a["runs"] != c["runs"] and a["stages"] != c["stages"] and a["throughput"] != c["throughput"]
    assert b"\r" not in a["runs"] and a["runs"].endswith(b"\n")


def test_spread_is_the_log_scale_sd_and_the_noise_is_heavy_tailed(written, planted):
    runs = written["sim_null"]["runs"]
    spec = planted["scenarios"]["sim_null"]
    keep = kept_latency(runs) & np.isin(runs["host"], ["mac", "dlb2", "bicmsi"])
    median = numeric(runs["median_ns"])
    resid = np.log(median[keep]) - np.array(
        [math.log(spec["base_ns"][p] * spec["host_factor"][h]) + spec["slope"]["by_path"][p] * math.log(f / spec["ref_files"])
         for p, h, f in zip(runs["path"][keep], runs["host"][keep], numeric(runs["files"])[keep])])
    z = (resid - resid.mean()) / resid.std()
    assert resid.std() == pytest.approx(spec["noise"]["spread"], rel=0.15)
    assert (z ** 4).mean() - 3 > 1.5, "log-scale noise should have excess kurtosis (heavy tails)"
    # a different spread parameter moves the sd in proportion
    wide = simulate.simulate_dataset(spec, 0.30, seed=5, runs_per_cell=3, dispatches=1, runs_per_dispatch=3)
    narrow = simulate.simulate_dataset(spec, 0.05, seed=5, runs_per_cell=3, dispatches=1, runs_per_dispatch=3)

    def sd_of(tables):
        r = tables["runs"]
        m = r["median_ns"]
        ok = (r["excluded"] == 0) & ~np.isnan(m) & (r["build_profile"] == "off") & (r["path"] == "single_node_read") & (r["host"] == "mac")
        y = np.log(m[ok]) - spec["slope"]["by_path"]["single_node_read"] * np.log(r["files"][ok])
        return float(np.std(y - np.array([y[r["files"][ok] == f].mean() for f in r["files"][ok]])))

    assert sd_of(wide) > 3 * sd_of(narrow)




def test_every_expected_cell_is_present_and_nothing_is_excluded(written):
    with open(STUDY / "cells_expected.csv", newline="") as handle:
        want = {(r["host"], r["nodes"], r["history"], r["path"], r["build_profile"]) for r in csv.DictReader(handle)}
    for scenario in SCENARIOS:
        runs = written[scenario]["runs"]
        got = set(zip(runs["host"], runs["nodes"], runs["history"], runs["path"], runs["build_profile"]))
        assert got == want, f"{scenario}: {len(want - got)} cells missing, {len(got - want)} unexpected"
        # nothing is excluded: no load gate since A2, no ci_budget cell since the CI resize
        assert (runs["excluded"] == "0").all() and (runs["exclusion_reason"] == "NA").all()
        # clusters: the run on a host, the dispatch on CI
        host_rows = np.isin(runs["host"], ["mac", "dlb2", "bicmsi"])
        assert (runs["cluster_id"][host_rows] == runs["run_id"][host_rows]).all()
        ci_clusters = np.unique(runs["cluster_id"][~host_rows])
        assert len(ci_clusters) == 9 * 3  # 9 dispatches on each of 3 runners, one run per dispatch and cell
        ci = ~host_rows
        per_cell = {}
        for key, cluster in zip(zip(runs["host"][ci], runs["nodes"][ci], runs["history"][ci], runs["path"][ci],
                                    runs["build_profile"][ci]), runs["cluster_id"][ci]):
            per_cell.setdefault(key, []).append(cluster)
        assert all(len(c) == len(set(c)) == 9 for c in per_cell.values())
        assert len(set(runs["run_id"])) == len(runs["run_id"])


def test_headers_equal_the_dictionaries():
    def names(file):
        return [v["name"] for v in json.loads((STUDY / file).read_text())["variables"]]

    assert simulate.RUNS_HEADER == names("dictionary.json")
    assert simulate.STAGES_HEADER == names("dictionary.stages.json")
    assert simulate.THROUGHPUT_HEADER == names("dictionary.throughput.json")


def test_planted_json_is_what_the_code_plants(planted):
    assert planted == json.loads(json.dumps(simulate.default_planted()))


def test_robustness_case_has_run_level_drift(written, planted):
    def lag1(scenario):
        runs = written[scenario]["runs"]
        spec = planted["scenarios"][scenario]
        out = []
        for host in ("mac", "dlb2", "bicmsi"):
            sel = kept_latency(runs) & (runs["host"] == host)
            order = numeric(runs["order_index"])[sel]
            expected = np.array([math.log(spec["base_ns"][p] * spec["host_factor"][host])
                                 + spec["slope"]["by_path"][p] * math.log(f / spec["ref_files"])
                                 for p, f in zip(runs["path"][sel], numeric(runs["files"])[sel])])
            resid = np.log(numeric(runs["median_ns"])[sel]) - expected
            resid = resid[np.argsort(order)]
            resid = resid - resid.mean()
            out.append(float((resid[:-1] * resid[1:]).sum() / (resid * resid).sum()))
        return min(out)

    robust = planted["scenarios"]["sim_robust"]
    assert robust["generator"] == "robustness"
    assert robust["noise"]["family"] == "lognormal"
    assert robust["drift"]["sd"] > 0
    assert planted["scenarios"]["sim_null"]["drift"]["sd"] == 0
    assert lag1("sim_robust") > 0.3, "the robust case should drift along the run order"
    assert abs(lag1("sim_null")) < 0.15


def test_robustness_noise_is_lognormal_not_heavy_tailed(written, planted):
    spec = planted["scenarios"]["sim_robust"]
    # runs of one cell on one host differ by noise plus drift only: no heavy tail, the fitted case has one
    def excess_kurtosis(scenario):
        r = written[scenario]["runs"]
        sel = kept_latency(r) & (r["host"] == "mac")
        y = np.log(numeric(r["median_ns"])[sel])
        cell = np.char.add(np.char.add(r["path"][sel], r["nodes"][sel]), r["history"][sel])
        _, inverse = np.unique(cell, return_inverse=True)
        resid = y - (np.bincount(inverse, y) / np.bincount(inverse))[inverse]
        z = resid / resid.std()
        return float((z ** 4).mean() - 3)

    assert excess_kurtosis("sim_robust") < 1.5 < excess_kurtosis("sim_null")
    assert spec["noise"]["df"] is None


def test_main_writes_every_dataset_the_manifests_declare(tmp_path):
    out = tmp_path / "data" / "simulated"
    simulate.main(["--out", str(out), "--runs-per-cell", "2", "--dispatches", "2", "--runs-per-dispatch", "1"])
    manifests = [m for m in sorted(STUDY.glob("manifest.sim_*.json")) if not m.name.startswith(("manifest.sim_gain", "manifest.sim_write"))]  # the gain pairs are gain_truth's, the write scenarios test_write_truth's
    assert len(manifests) == 3
    for manifest in manifests:
        declared = json.loads(manifest.read_text())["datasets"]
        scenario = manifest.name.split(".")[1]
        for entry in declared:
            assert (out / scenario / f"{entry['id']}.csv").is_file(), (manifest.name, entry["id"])
        # the seed is the manifest's, not the code's: the same call again gives the same bytes
        first = {e["id"]: (out / scenario / f"{e['id']}.csv").read_bytes() for e in declared}
        simulate.main(["--out", str(out), "--runs-per-cell", "2", "--dispatches", "2", "--runs-per-dispatch", "1"])
        assert first == {e["id"]: (out / scenario / f"{e['id']}.csv").read_bytes() for e in declared}


def imported_modules(source):
    """Every dotted name the source imports, relative imports kept as dots, dynamic imports flagged."""
    found = []
    for node in ast.walk(ast.parse(source)):
        if isinstance(node, ast.Import):
            found += [alias.name for alias in node.names]
        elif isinstance(node, ast.ImportFrom):
            base = "." * node.level + (node.module or "")
            found.append(base)
            found += [f"{base}{alias.name}" if base.endswith(".") or not base else f"{base}.{alias.name}" for alias in node.names]
        elif isinstance(node, ast.Call):
            fn = node.func
            called = fn.id if isinstance(fn, ast.Name) else getattr(fn, "attr", "")
            if called in {"__import__", "import_module"}:
                found.append(f"dynamic.{called}")
    return found


def test_simulate_shares_no_code_with_the_estimators():
    found = imported_modules(SIMULATE_PY.read_text())
    estimators = {"load", "battery", "sizing", "figures"}
    named = [m for m in found if estimators & set(m.split("."))]
    assert not named, f"simulate.py imports estimator code: {named}"
    # stricter: nothing of the package at all, only the standard library and numpy
    allowed = set(sys.stdlib_module_names) | {"numpy"}
    foreign = [m for m in found if m.lstrip(".").split(".")[0] not in allowed or m.startswith(".") or m.startswith("dynamic.")]
    assert not foreign, f"simulate.py imports beyond the standard library and numpy: {foreign}"


def test_defaults_take_host_runs_from_the_grid_and_nine_dispatches_of_one_run():
    import inspect

    for fn in (simulate.simulate_dataset, simulate.simulate_robustness):
        params = inspect.signature(fn).parameters
        assert (params["runs_per_cell"].default, params["dispatches"].default, params["runs_per_dispatch"].default) == (None, 9, 1)
    parser_defaults = {}
    real_parse = simulate.argparse.ArgumentParser.parse_args

    def spy(self, args=None, namespace=None):
        parser_defaults.update({a.dest: a.default for a in self._actions})
        raise SystemExit(0)

    simulate.argparse.ArgumentParser.parse_args = spy
    try:
        with pytest.raises(SystemExit):
            simulate.main([])
    finally:
        simulate.argparse.ArgumentParser.parse_args = real_parse
    assert (parser_defaults["runs_per_cell"], parser_defaults["dispatches"], parser_defaults["runs_per_dispatch"]) == (None, 9, 1)


def test_a_3x3_dataset_is_still_generated_with_clusters_shared_within_a_dispatch(planted):
    spec = planted["scenarios"]["sim_null"]
    runs = simulate.simulate_dataset(spec, None, seed=3, runs_per_cell=2, dispatches=3, runs_per_dispatch=3)["runs"]
    ci = np.isin(runs["host"], ["ubuntu", "macos"]) & (runs["excluded"] == 0)
    cells = {}
    for key, cluster in zip(zip(runs["host"][ci], runs["nodes"][ci], runs["history"][ci], runs["path"][ci],
                                runs["build_profile"][ci]), runs["cluster_id"][ci]):
        cells.setdefault(key, []).append(str(cluster))
    for key, clusters in cells.items():
        assert len(clusters) == 9, key
        assert sorted(set(clusters)) == [f"{key[0]}-d{d}" for d in (1, 2, 3)]
        assert all(clusters.count(c) == 3 for c in set(clusters)), "three runs share each dispatch's cluster"


def test_cluster_effect_acts_only_with_several_runs_per_dispatch(planted):
    spec = planted["scenarios"]["sim_null"]
    loud = json.loads(json.dumps(spec))
    loud["noise"]["cluster_sd"] = 0.5

    def medians(s, dispatches, per):
        r = simulate.simulate_dataset(s, None, seed=4, runs_per_cell=2, dispatches=dispatches, runs_per_dispatch=per)["runs"]
        return r["median_ns"]

    assert np.array_equal(medians(spec, 9, 1), medians(loud, 9, 1), equal_nan=True)
    assert not np.array_equal(medians(spec, 3, 3), medians(loud, 3, 3), equal_nan=True)


# --- Load as a covariate (amendment A2) ------------------------------------------------------------
# Only here is the analysis imported: the question is whether the sensitivity analysis finds what the
# simulator plants. The simulator itself still shares nothing with the estimators (test above).

LOAD_HOSTS = ("mac", "dlb2", "bicmsi")  # a unix host and a windows host carry the effect, one unix host is the control
LOAD_PATHS = (*SQ_PATHS, "conc_threads_t30_w0")


@pytest.fixture(scope="module")
def load_cells():
    with open(STUDY / "cells_expected.csv", newline="") as handle:
        # the battery-role cells (16 runs): the sensitivity flag is read where the study reads it, not at the 3 runs of a probe cell
        return [r for r in csv.DictReader(handle)
                if r["host"] in LOAD_HOSTS and r["build_profile"] == "off" and r["path"] in LOAD_PATHS and r["role"] == "battery"]


def clear_of_the_line(spec):
    """The effect scenario with every path's slope at 0: a cell is then far under the 0.1 line, so a
    verdict that flips is a load effect and not a draw that landed on the line."""
    spec = json.loads(json.dumps(spec))
    spec["slope"]["by_path"] = {path: 0.0 for path in spec["slope"]["by_path"]}
    return spec


def load_battery(spec, seed, cells, load_effect=None, B=300):
    from rdm_analysis import battery, load

    tables = simulate.simulate_dataset(spec, None, seed, cells=cells, load_effect=load_effect)
    dictionary = {"runs": load.read_dictionary(STUDY / "dictionary.json")}
    return battery.run_battery(load.from_columns({"runs": tables["runs"]}, dictionary), B=B, seed=seed, expected=cells)


def test_planted_load_effect_is_flagged(planted, load_cells):
    effect = planted["load_effect"]
    named = {(c["host"], c["path"]) for c in effect["cells"]}
    spec = clear_of_the_line(planted["scenarios"]["sim_effect"])
    for seed in range(4):
        flagged = {(r.host, r.path, r.kind, r.history) for r in load_battery(spec, seed, load_cells, effect).rows if r.load_sensitive}
        # exactly the planted cells: every slope row of a planted (host, path), and nothing else
        expected = {(h, p, "slope", hist) for h, p in named for hist in (1, 10)}
        assert flagged == expected, (seed, flagged ^ expected)
    # the planted runs are what was loaded: they start far above the unplanted runs of their cell
    tables = simulate.simulate_dataset(spec, None, 0, cells=load_cells, load_effect=effect)
    runs = tables["runs"]
    mine = (runs["host"] == "dlb2") & (runs["path"] == "single_node_read") & (runs["nodes"] >= effect["from_nodes"])
    assert (runs["load_avg_1m"][mine] > 2.0).mean() == pytest.approx(effect["share"], abs=0.2)
    kept = runs["excluded"] == 0  # the old gate's excluded rows are recorded at their high load
    assert (runs["load_avg_1m"][kept & ~mine & (runs["host"] == "dlb2")] < 1.0).all()


def test_load_effect_leaves_the_other_cells_alone(planted, load_cells):
    spec = planted["scenarios"]["sim_effect"]
    effect = planted["load_effect"]
    plain = simulate.simulate_dataset(spec, None, 3, cells=load_cells)["runs"]
    loaded = simulate.simulate_dataset(spec, None, 3, cells=load_cells, load_effect=effect)["runs"]
    named = np.isin(np.char.add(np.char.add(plain["host"], "/"), plain["path"]), [f"{c['host']}/{c['path']}" for c in effect["cells"]])
    assert named.any() and not named.all()
    for column, values in plain.items():
        same = values[~named] == loaded[column][~named]
        assert (same | (values[~named] != values[~named])).all(), column  # a draw of the effect never touches another cell
    assert (plain["median_ns"][named] != loaded["median_ns"][named]).any()


def test_no_load_effect_flags_nothing(planted, load_cells):
    """Nothing is planted, so nothing is flagged: 200 draws of the battery at the planted spread (0.15)."""
    spec = clear_of_the_line(planted["scenarios"]["sim_effect"])
    flagged = [(seed, r.host, r.path, r.history) for seed in range(200)
               for r in load_battery(spec, 1000 + seed, load_cells).rows if r.load_sensitive]
    assert flagged == []


def test_cells_without_concurrency_simulate(planted):
    """A cell list with no `conc_` path has no throughput rows and is not an error."""
    cells = [{"host": "mac", "nodes": "160", "history": "1", "path": "cold_open", "build_profile": "off", "runs": "3"}]
    tables = simulate.simulate_dataset(planted["scenarios"]["sim_null"], None, 1, cells=cells, runs_per_cell=3)
    assert len(tables["runs"]["run_id"]) >= 3 and len(tables["throughput"]["run_id"]) == 0
    assert (tables["runs"]["threads"] == 1).all() and (tables["runs"]["processes"] == 1).all()


def test_every_path_of_the_grid_has_a_planted_entry(planted):
    """A path added to `cells_expected.csv` must be planted (base, slope and stage shares, or a rate for a
    concurrency cell) in every scenario, or the simulator cannot build the grid."""
    with open(STUDY / "cells_expected.csv", newline="") as handle:
        grid = {r["path"] for r in csv.DictReader(handle)}
    for scenario, spec in planted["scenarios"].items():
        latency = {p for p in grid if not p.startswith("conc_")}
        assert latency <= set(spec["base_ns"]), (scenario, sorted(latency - set(spec["base_ns"])))
        assert latency <= set(spec["slope"]["by_path"]), (scenario, sorted(latency - set(spec["slope"]["by_path"])))
        assert latency <= set(spec["stage_shares"]), (scenario, sorted(latency - set(spec["stage_shares"])))
        assert {p for p in grid if p.startswith("conc_")} <= set(spec["reads_per_s"]), scenario


def test_concurrency_dictionary_differs_from_the_runs_dictionary_in_two_roles_only():
    """data/dictionary.concurrency.json (baseline_v2: window cells, no per-iteration latency) is dictionary.json with
    median_ns and p95_ns as covariates; any other drift would let the two describe a column differently."""
    runs = json.loads((STUDY / "dictionary.json").read_text())["variables"]
    window = json.loads((STUDY / "data" / "dictionary.concurrency.json").read_text())["variables"]
    assert [v["name"] for v in runs] == [v["name"] for v in window]
    changed = {a["name"] for a, b in zip(runs, window) if a != b}
    assert changed == {"median_ns", "p95_ns"}
    assert all(b["role"] == "covariate" for b in window if b["name"] in changed)


# --- C9 to C12: what the simulator plants in the writes table -------------------------------------


def _conc(name, seed=7, runs=12):
    spec = simulate.default_concurrency_planted()[name]
    return spec, simulate.simulate_concurrency(spec, seed, runs=runs, hosts=("mac",))


def _holds(tables, path, nodes=None):
    runs, writes = tables["runs"], tables["writes"]
    ids = set(runs["run_id"][(runs["path"] == path) & ((runs["nodes"] == nodes) if nodes else True)])
    keep = np.isin(writes["run_id"], list(ids)) & (writes["outcome"] == "accepted")
    return writes["hold_ns"][keep]


def test_the_writes_table_has_the_columns_of_writes_csv_and_a_row_per_write_of_every_kept_run():
    _, tables = _conc("sim_conc_effect")
    assert list(tables["writes"]) == simulate.WRITES_HEADER
    writes = tables["writes"]
    assert set(writes["run_id"]) <= set(tables["runs"]["run_id"])
    assert set(writes["outcome"]) <= {"accepted", "refused", "stale", "error"}
    assert np.all(writes["takes"][writes["outcome"] == "refused"] == 0)


def test_four_writers_hold_the_planted_multiple_of_one_writer_and_the_hold_follows_the_planted_slope():
    spec, null = _conc("sim_conc_null", runs=24)
    four = np.median(_holds(null, "conc_procs_p30_w4", 16000))
    one = np.median(_holds(null, "conc_procs_p30_wp1", 16000))
    assert four / one == pytest.approx(spec["concurrency"]["c10_ratio"], rel=0.06)
    small, large = (np.median(_holds(null, "conc_procs_p30_w4", n)) for n in (160, 16000))
    files = {n: float(null["runs"]["files"][null["runs"]["nodes"] == n][0]) for n in (160, 16000)}
    assert np.log(large / small) / np.log(files[16000] / files[160]) == pytest.approx(spec["concurrency"]["c9_slope"], abs=0.02)


def test_the_capacity_cell_plants_one_in_ten_exact_writes_a_p99_at_its_share_of_the_line_and_the_refusals_it_names():
    spec, refusal = _conc("sim_conc_refusal", runs=6)
    runs, writes = refusal["runs"], refusal["writes"]
    cap = np.isin(writes["run_id"], runs["run_id"][runs["path"] == "conc_procs_c11_r30"])
    exact = writes["exact"][cap]
    assert exact.mean() == pytest.approx(0.1, abs=0.01)
    assert np.all(writes["kind"][cap][exact == 1] == "exact")
    assert int(np.sum(writes["outcome"][cap] == "refused")) == spec["concurrency"]["c11_refusals"] == 1
    keep = cap & (writes["exact"] == 0) & (writes["outcome"] == "accepted")
    assert np.quantile(writes["hold_ns"][keep], 0.99) == pytest.approx(0.5 * 17e6, rel=0.15)
    _, clean = _conc("sim_conc_effect", runs=6)
    assert int(np.sum(clean["writes"]["outcome"] == "refused")) == 0
