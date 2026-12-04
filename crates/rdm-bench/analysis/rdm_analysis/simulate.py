"""Contract-shaped simulated datasets with planted truth, for the known-truth run (G7).

The simulator imports nothing from the estimators (`load`, `battery`, `sizing`, `figures`): it is a
fresh implementation of the contract's column layout, deliberately duplicated, so that a loader or
fitter bug cannot hide behind a simulator that shares it. It needs only the standard library and
numpy.

What is planted lives in `study/planted.json`. `default_planted()` builds that file's content, and
a test holds the two equal. The model of one run of one cell:

    log median_ns = log(base_ns[path] * host_factor[host] * profile) + b[path] * log(files / ref_files)
                    + cluster effect (CI only) + noise

where `noise` is `spread` times a unit-variance Student-t draw (heavy tails). Throughput cells carry
`reads_per_s[path] / host_factor[host]` times the same noise, and per-second Poisson counts. Stage
times are the planted shares of the run's wall time, summing to the planted closure.
"""

import argparse
import csv
import hashlib
import json
from pathlib import Path

import numpy as np

STUDY_DIR = Path(__file__).resolve().parents[2] / "study"
SIMULATED_PREFIX = Path("data") / "simulated"

RUNS_HEADER = [
    "run_id", "cluster_id", "host", "os", "filesystem", "cpu", "av_state", "rustc", "harness_sha",
    "load_avg_1m", "cpu_busy_pct", "path", "nodes", "files", "history", "build_profile", "durability",
    "threads", "processes", "concurrent_writer", "ceiling_mode", "master_hash", "copy_method",
    "run_location", "order_index", "warmup", "k", "excluded", "exclusion_reason", "signature_ok",
    "median_ns", "p95_ns", "wall_ns", "page_faults", "reads_completed", "window_ns", "reads_per_s",
    "origin",
]
STAGES_HEADER = [
    "run_id", "kind", "stage", "track", "file", "line", "hits", "inclusive_ns", "exclusive_ns",
    "min_ns", "max_ns", "bytes", "mb_per_s",
]
THROUGHPUT_HEADER = ["run_id", "second", "reads", "writes"]
HEADERS = {"runs": RUNS_HEADER, "stages": STAGES_HEADER, "throughput": THROUGHPUT_HEADER}

# Columns that are text; every other column is numeric (float64 in memory, NaN is NA). The decimal
# ones are written with three decimals, the rest as integers.
_STRING_COLUMNS = {
    "run_id", "cluster_id", "host", "os", "filesystem", "cpu", "av_state", "rustc", "harness_sha",
    "path", "build_profile", "durability", "ceiling_mode", "master_hash", "copy_method",
    "run_location", "exclusion_reason", "origin", "kind", "stage", "file",
}
_DECIMAL_COLUMNS = {"load_avg_1m", "cpu_busy_pct", "reads_per_s", "mb_per_s"}

# What R01 says about each machine; the dictionary's allowed values bound these. `gate` is the load
# average (Unix) or CPU busy percentage (Windows) above which a run is excluded.
_HOSTS = {
    "mac": {"os": "macos", "fs": "apfs", "cpu": "Apple M3 Pro", "av": "na", "ci": False, "unix": True, "gate": 1.5},
    "dlb2": {"os": "linux", "fs": "ext4", "cpu": "Intel Core i9-10940X", "av": "na", "ci": False, "unix": True, "gate": 1.0},
    "bicmsi": {"os": "windows", "fs": "ntfs", "cpu": "Intel Core i7-12700H", "av": "off", "ci": False, "unix": False, "gate": 10.0},
    "ubuntu": {"os": "linux", "fs": "ext4", "cpu": "AMD EPYC 7763", "av": "na", "ci": True, "unix": True, "gate": 1.0},
    "macos": {"os": "macos", "fs": "apfs", "cpu": "Apple M1 (virtual)", "av": "na", "ci": True, "unix": True, "gate": 1.5},
    "windows": {"os": "windows", "fs": "ntfs", "cpu": "AMD EPYC 7763", "av": "on", "ci": True, "unix": False, "gate": 10.0},
}
_COPY_METHOD = {"macos": "cp_p", "linux": "cp_p", "windows": "robocopy"}

# The span sites of the stage rows: name, track (0 call surface, 1 I/O, 2 compute), file, line,
# whether the stage's hits follow the number of files read or statted, bytes handled per hit.
_CACHE = "crates/rdm-engine/src/cache.rs"
_WRITE = "crates/rdm-engine/src/write.rs"
_STAGES = (
    ("cached_campaign.read", 0, _CACHE, 1, False, 0),
    ("store.run", 0, _WRITE, 1, False, 0),
    ("entries.revalidate", 0, _CACHE, 2, False, 0),
    ("entries.list", 1, _CACHE, 3, False, 0),
    ("load_file.stat", 1, _CACHE, 4, True, 0),
    ("load_file.read", 1, _CACHE, 5, True, 1200),
    ("load_file.digest", 2, _CACHE, 6, True, 1200),
    ("load_file.decode", 2, _CACHE, 7, True, 1200),
    ("load_file.rev", 2, _CACHE, 8, True, 0),
    ("entries.build", 2, _CACHE, 9, False, 0),
    ("entries.build.reverse_index", 2, _CACHE, 10, False, 0),
    ("entries.build.op_index", 2, _CACHE, 11, False, 0),
    ("diagnostics", 2, "crates/rdm-engine/src/store.rs", 1, False, 0),
    ("rev.tree_rev", 2, "crates/rdm-engine/src/rev.rs", 1, False, 0),
    ("run.clone", 2, _WRITE, 2, False, 0),
    ("run.apply", 2, _WRITE, 3, False, 0),
    ("run.check_whole", 2, _WRITE, 4, False, 0),
    ("run.plan", 2, _WRITE, 5, False, 0),
    ("run.encode", 2, _WRITE, 6, False, 0),
    ("run.write_through", 1, _WRITE, 7, False, 0),
    ("write.fsync", 1, _WRITE, 8, False, 0),
    ("write.dir_sync", 1, _WRITE, 9, False, 0),
    ("lock.acquire", 1, "crates/rdm-engine/src/lock.rs", 1, False, 0),
)
_STAGE_INDEX = {s[0]: i for i, s in enumerate(_STAGES)}
_ROOTS = ("cached_campaign.read", "store.run")
# Spans an enclosing span includes: a root holds every other stage, revalidate holds the per-file
# loading stages and the list, build holds its two indexes.
_CHILDREN = {
    "entries.revalidate": ("entries.list", "load_file.stat", "load_file.read", "load_file.digest",
                           "load_file.decode", "load_file.rev"),
    "entries.build": ("entries.build.reverse_index", "entries.build.op_index"),
}
# A syscall row mirrors the leaf span made of it: Fs method, span.
_SYSCALLS = (
    ("list_dir", "entries.list"),
    ("stat", "load_file.stat"),
    ("read", "load_file.read"),
    ("sync_file", "write.fsync"),
    ("sync_dir", "write.dir_sync"),
)
_SYSCALL_TIME_FRACTION = 0.93


def _descendants():
    """Matrix D with D[p, c] = 1 when stage c runs inside stage p."""
    d = np.zeros((len(_STAGES), len(_STAGES)))
    roots = [_STAGE_INDEX[r] for r in _ROOTS]
    for root in roots:
        d[root, :] = 1.0
        d[root, roots] = 0.0
    for parent, children in _CHILDREN.items():
        d[_STAGE_INDEX[parent], [_STAGE_INDEX[c] for c in children]] = 1.0
    return d


_DESCENDANTS = _descendants()


# ---------------------------------------------------------------------------------------------
# What is planted
# ---------------------------------------------------------------------------------------------

_READ_PATHS = ("cold_open", "warm_read_nochange", "warm_read_after_change", "single_node_read", "diagnostics", "tree_rev")
_WRITE_KINDS = ("create", "replace", "move", "comment", "delete_subtree_10", "batch_10")
_CEILINGS = ("list_only", "list_stat_nodes", "read_no_revalidate", "decode_typed", "decode_value",
             "rev_one_encode", "rev_two_encodes", "digest")
_CONTROLS = ("control_planted_stat", "control_closure", "control_overhead")
_CONC_DEGREES = (1, 4, 16, 30)
_TOUCH_BOUNDED = {"warm_read_nochange", "warm_read_after_change", "single_node_read"}

# Latency at the reference size (3 200 files) on a host with factor 1, in ns: today's store, and the
# redesign's touch-bounded paths. Whole-campaign paths, ceilings and controls cost the same in both.
_BASE_TODAY = {"cold_open": 8.0e7, "warm_read_nochange": 3.5e6, "warm_read_after_change": 4.2e6,
               "single_node_read": 3.6e6, "diagnostics": 8.5e6, "tree_rev": 1.4e6}
_BASE_REDESIGN = {"warm_read_nochange": 9.0e4, "warm_read_after_change": 1.6e5, "single_node_read": 6.0e4}
_WRITE_BASE_TODAY = {"create": 9.0e6, "replace": 8.0e6, "move": 1.0e7, "comment": 7.5e6,
                     "delete_subtree_10": 2.2e7, "batch_10": 3.5e7}
_WRITE_BASE_REDESIGN = {"create": 3.5e5, "replace": 3.0e5, "move": 4.0e5, "comment": 2.8e5,
                        "delete_subtree_10": 9.0e5, "batch_10": 1.4e6}
_FSYNC_FACTOR = {"today": 1.5, "redesign": 3.0}
_CEILING_BASE = {"list_only": 4.0e5, "list_stat_nodes": 2.4e6, "read_no_revalidate": 5.0e4, "decode_typed": 3.0e6,
                 "decode_value": 7.5e6, "rev_one_encode": 2.1e6, "rev_two_encodes": 4.2e6, "digest": 3.4e6}
_CONTROL_BASE = 3.5e6
_HOST_FACTOR = {"mac": 1.0, "dlb2": 0.8, "bicmsi": 1.5, "ubuntu": 1.0, "macos": 1.25, "windows": 1.9}

# Reads per second with 30 readers at 16k nodes and 10x history (and the exponent by which it
# follows the number of readers): one handle's mutex today, scaling with readers after the redesign.
_THROUGHPUT = {
    "today": {"threads": (30.0, 0.15), "procs": (80.0, 0.60)},
    "redesign": {"threads": (900.0, 0.85), "procs": (1400.0, 0.95)},
}
_WRITER_FACTOR = 0.9

# Relative weights of the exclusive time by stage; `_scenario` scales them to the closure.
_WARM_TODAY = {"cached_campaign.read": .03, "entries.revalidate": .04, "entries.list": .13, "load_file.stat": .72}
_READ_WEIGHTS_TODAY = {
    "cold_open": {"cached_campaign.read": .02, "entries.revalidate": .03, "entries.list": .02, "load_file.stat": .05,
                  "load_file.read": .22, "load_file.digest": .12, "load_file.decode": .29, "load_file.rev": .06,
                  "entries.build": .10, "entries.build.reverse_index": .06, "entries.build.op_index": .03},
    "warm_read_nochange": _WARM_TODAY,
    "single_node_read": _WARM_TODAY,
    "warm_read_after_change": {"cached_campaign.read": .03, "entries.revalidate": .04, "entries.list": .12,
                               "load_file.stat": .66, "load_file.read": .04, "load_file.digest": .04,
                               "load_file.decode": .04, "load_file.rev": .02, "entries.build": .01},
    "diagnostics": {"cached_campaign.read": .02, "entries.revalidate": .03, "entries.list": .06,
                    "load_file.stat": .32, "diagnostics": .57},
    "tree_rev": {"cached_campaign.read": .02, "entries.revalidate": .03, "entries.list": .10,
                 "load_file.stat": .55, "rev.tree_rev": .30},
}
_READ_WEIGHTS_REDESIGN = {
    "warm_read_nochange": {"cached_campaign.read": .25, "entries.revalidate": .15, "entries.list": .45, "load_file.stat": .15},
    "single_node_read": {"cached_campaign.read": .30, "entries.revalidate": .10, "entries.list": .30, "load_file.stat": .10,
                         "load_file.read": .08, "load_file.digest": .06, "load_file.decode": .06},
    "warm_read_after_change": {"cached_campaign.read": .20, "entries.revalidate": .10, "entries.list": .35,
                               "load_file.stat": .10, "load_file.read": .08, "load_file.digest": .07,
                               "load_file.decode": .08, "load_file.rev": .02},
}
_WRITE_WEIGHTS_TODAY = {"store.run": .02, "lock.acquire": .02, "entries.revalidate": .03, "entries.list": .08,
                        "load_file.stat": .40, "run.clone": .13, "run.apply": .02, "run.check_whole": .06,
                        "run.plan": .02, "run.encode": .06, "run.write_through": .04, "rev.tree_rev": .08}
_WRITE_WEIGHTS_REDESIGN = {"store.run": .05, "lock.acquire": .05, "entries.revalidate": .03, "entries.list": .10,
                           "load_file.stat": .08, "run.clone": .02, "run.apply": .03, "run.check_whole": .04,
                           "run.plan": .05, "run.encode": .12, "run.write_through": .08, "rev.tree_rev": .10}
_WRITE_KIND_SCALE = {"create": 1.0, "replace": 1.0, "move": 1.5, "comment": 0.8, "delete_subtree_10": 3.0, "batch_10": 4.0}
_CEILING_WEIGHTS = {
    "list_only": {"entries.list": .97, "cached_campaign.read": .03},
    "list_stat_nodes": {"entries.list": .12, "load_file.stat": .85, "cached_campaign.read": .03},
    "read_no_revalidate": {"cached_campaign.read": 1.0},
    "decode_typed": {"load_file.decode": .95, "cached_campaign.read": .05},
    "decode_value": {"load_file.decode": .95, "cached_campaign.read": .05},
    "rev_one_encode": {"load_file.rev": .95, "cached_campaign.read": .05},
    "rev_two_encodes": {"load_file.rev": .95, "cached_campaign.read": .05},
    "digest": {"load_file.digest": .95, "cached_campaign.read": .05},
}
_CONTROL_WEIGHTS = {
    "control_planted_stat": {"cached_campaign.read": .01, "entries.revalidate": .01, "entries.list": .02, "load_file.stat": .96},
    "control_closure": _WARM_TODAY,
    "control_overhead": _WARM_TODAY,
}


def _shares(weights, closure):
    """Scale weights to shares that sum to `closure`, rounded to 6 decimals, the largest absorbing the rest."""
    total = sum(weights.values())
    shares = {stage: round(w / total * closure, 6) for stage, w in weights.items()}
    biggest = max(shares, key=shares.get)
    shares[biggest] = round(shares[biggest] + closure - sum(shares.values()), 6)
    return dict(sorted(shares.items()))


def _scenario(today):
    """The planted content of one scenario: today's store (H0 true) or the redesign (H1 true)."""
    closure = 0.98
    base, slope, weights = {}, {}, {}
    for path in _READ_PATHS:
        touch = (not today) and path in _TOUCH_BOUNDED
        base[path] = _BASE_REDESIGN[path] if touch else _BASE_TODAY[path]
        slope[path] = 0.05 if touch else 1.0
        weights[path] = (_READ_WEIGHTS_REDESIGN if touch else _READ_WEIGHTS_TODAY)[path]
    fsync = _FSYNC_FACTOR["today" if today else "redesign"]
    for write in _WRITE_KINDS:
        stages = dict(_WRITE_WEIGHTS_TODAY if today else _WRITE_WEIGHTS_REDESIGN)
        for name in ("run.apply", "run.plan", "run.encode"):
            stages[name] *= _WRITE_KIND_SCALE[write]
        for tier, factor in (("process", 1.0), ("fsync", fsync)):
            path = f"write_{write}_{tier}"
            base[path] = (_WRITE_BASE_TODAY if today else _WRITE_BASE_REDESIGN)[write] * factor
            slope[path] = 1.0 if today else 0.05
            weights[path] = dict(stages)
            if tier == "fsync":
                weights[path].update({"write.fsync": sum(stages.values()) * 0.45, "write.dir_sync": sum(stages.values()) * 0.15})
    for ceiling in _CEILINGS:
        base[f"ceiling_{ceiling}"] = _CEILING_BASE[ceiling]
        slope[f"ceiling_{ceiling}"] = 0.05 if ceiling == "read_no_revalidate" else 1.0
        weights[f"ceiling_{ceiling}"] = _CEILING_WEIGHTS[ceiling]
    for control in _CONTROLS:
        base[control], slope[control], weights[control] = _CONTROL_BASE, 1.0, _CONTROL_WEIGHTS[control]
    rates = {}
    for degree in _CONC_DEGREES:
        for writer in (0, 1):
            for label, key, (v30, exponent) in (("threads_t", "threads", _THROUGHPUT["today" if today else "redesign"]["threads"]),
                                                ("procs_p", "procs", _THROUGHPUT["today" if today else "redesign"]["procs"])):
                rate = v30 * (degree / 30.0) ** exponent * (_WRITER_FACTOR if writer else 1.0)
                rates[f"conc_{label}{degree}_w{writer}"] = float(f"{rate:.4g}")
    return {
        "origin": "simulated-null" if today else "simulated-effect",
        "generator": "fitted",
        "ref_files": 3200,
        "files_per_node": {"1": 2, "10": 13},
        "truth": {
            "SQ1": "H0 true: b >= 0.1" if today else "H1 true: b < 0.1",
            "SQ2": "H0 true: b >= 0.1" if today else "H1 true: b < 0.1",
            "SQ3": "H0 true: below 300 reads/s" if today else "H1 true: at least 300 reads/s",
        },
        "noise": {"spread": 0.15, "family": "student_t", "df": 4, "cluster_sd": 0.08},
        "drift": {"model": "none", "window": 0, "sd": 0.0},
        "host_factor": dict(_HOST_FACTOR),
        "slope": {"by_path": slope},
        "base_ns": {p: float(f"{v:.6g}") for p, v in base.items()},
        "profile_overhead": 0.01,
        "planted_stat_ns": 50000,
        "closure": closure,
        "closure_sd": 0.004,
        "stage_shares": {p: _shares(w, closure) for p, w in weights.items()},
        "reads_per_s": rates,
        "throughput": {"window_s": 10, "writer_rate_per_s": 5.0},
        "exclusions": {
            "load_gate_rate": {"mac": 0.08, "dlb2": 0.03, "bicmsi": 0.03, "ubuntu": 0.0, "macos": 0.0, "windows": 0.0},
            "ci_budget": [{"host": "windows", "nodes": 16000, "history": 10, "dispatch": 3}],
        },
    }


def default_planted():
    """The content of `study/planted.json`: the truth each simulated dataset carries."""
    return {
        "schema_version": 1,
        "lines": {"slope": 0.1, "reads_per_s": 300},
        "scenarios": {"sim_null": _scenario(True), "sim_effect": _scenario(False)},
    }


# ---------------------------------------------------------------------------------------------
# The generator
# ---------------------------------------------------------------------------------------------


def _read_cells(cells):
    """Cell rows as five string arrays: host, nodes, history, path, build_profile."""
    if cells is None:
        cells = STUDY_DIR / "cells_expected.csv"
    if isinstance(cells, (str, Path)):
        with open(cells, newline="") as handle:
            cells = list(csv.DictReader(handle))
    rows = list(cells)
    return tuple(np.array([str(r[name]) for r in rows]) for name in ("host", "nodes", "history", "path", "build_profile"))


def _lookup(keys, mapping, dtype=float, what="key"):
    """`mapping[key]` for every element of `keys`, evaluated once per distinct key."""
    unique, inverse = np.unique(keys, return_inverse=True)
    missing = [k for k in unique if k not in mapping]
    if missing:
        raise KeyError(f"planted values have no {what} for {missing[:3]}")
    return np.array([mapping[k] for k in unique], dtype=dtype)[inverse]


def _noise(rng, size, family, df):
    """Unit-variance noise: Student-t with `df` degrees of freedom, whose tails are heavy."""
    if family == "student_t":
        return rng.standard_t(df, size) / np.sqrt(df / (df - 2.0))
    raise ValueError(f"unknown noise family {family!r}")


def _master_hash(key):
    return hashlib.sha256(f"master:{key}".encode()).hexdigest()[:16]


def _simulate(planted, spread, seed, cells, runs_per_cell, dispatches, runs_per_dispatch):
    """The runs, stages and throughput tables of one scenario (see the module docstring)."""
    rng = np.random.default_rng(seed)
    noise_spec = planted["noise"]
    spread = float(noise_spec["spread"] if spread is None else spread)
    ref = float(planted["ref_files"])
    window_s = int(planted["throughput"]["window_s"])
    host_c, nodes_c, history_c, path_c, prof_c = _read_cells(cells)
    n_cells = len(host_c)
    per_node = {k: int(v) for k, v in planted["files_per_node"].items()}
    files_c = nodes_c.astype(np.int64) * _lookup(history_c, per_node, np.int64, "files per node")
    ci_c = _lookup(host_c, {h: v["ci"] for h, v in _HOSTS.items()}, bool, "host")
    n_kept = np.where(ci_c, dispatches * runs_per_dispatch, runs_per_cell)

    # rows: the kept runs of every cell, then the runs the load gate excluded before them
    cell = np.repeat(np.arange(n_cells), n_kept)
    pos = np.arange(len(cell)) - np.repeat(np.cumsum(n_kept) - n_kept, n_kept)
    dispatch = np.where(ci_c[cell], pos // runs_per_dispatch, 0)
    reason = np.full(len(cell), "NA", dtype="<U16")
    for entry in planted["exclusions"]["ci_budget"]:
        hit = ((host_c[cell] == entry["host"]) & (nodes_c[cell] == str(entry["nodes"]))
               & (history_c[cell] == str(entry["history"])) & (dispatch == entry["dispatch"] - 1))
        reason[hit] = "ci_budget"
    gate_rate = _lookup(host_c, planted["exclusions"]["load_gate_rate"], float, "load gate rate")
    extra = rng.negative_binomial(n_kept, 1.0 - gate_rate)
    cell = np.concatenate([cell, np.repeat(np.arange(n_cells), extra)])
    dispatch = np.concatenate([dispatch, np.zeros(extra.sum(), dtype=dispatch.dtype)])
    reason = np.concatenate([reason, np.full(extra.sum(), "load_gate", dtype="<U16")])
    order = np.argsort(cell, kind="stable")
    cell, dispatch, reason = cell[order], dispatch[order], reason[order]
    n = len(cell)
    started = reason == "NA"

    host, path, prof = host_c[cell], path_c[cell], prof_c[cell]
    nodes, history, files = nodes_c[cell].astype(np.int64), history_c[cell].astype(np.int64), files_c[cell]
    is_ci = ci_c[cell]
    conc = np.char.startswith(path, "conc_")

    # identity columns: the run's number on its host, and its place in the host's random cell order
    seq = np.zeros(n, dtype=np.int64)
    order_index = np.zeros(n, dtype=np.int64)
    for name in _HOSTS:
        rows = np.flatnonzero(host == name)
        seq[rows] = np.arange(len(rows))
        order_index[rows] = rng.permutation(len(rows))
    run_id = np.char.add(np.char.add(f"s{seed}-", host), np.char.add("-", np.char.zfill(seq.astype(str), 6)))
    cluster_id = np.where(is_ci, np.char.add(np.char.add(host, "-d"), (dispatch + 1).astype(str)), run_id)

    def by_host(key, dtype=object):
        return _lookup(host, {h: v[key] for h, v in _HOSTS.items()}, dtype, "host")

    os_name = by_host("os").astype(str)
    unix = by_host("unix", bool)
    gate = by_host("gate", float)

    # the latency model
    slope, base = np.zeros(n), np.ones(n)  # throughput cells have no latency model
    slope[~conc] = _lookup(path[~conc], planted["slope"]["by_path"], float, "slope")
    base[~conc] = _lookup(path[~conc], planted["base_ns"], float, "base latency")
    factor = _lookup(host, planted["host_factor"], float, "host factor")
    mean = base * factor * np.where(prof == "on", 1.0 + planted["profile_overhead"], 1.0) * (files / ref) ** slope
    mean = mean + np.where(path == "control_planted_stat", planted["planted_stat_ns"] * files, 0.0)
    cluster_key = cell * dispatches + np.minimum(dispatch, dispatches - 1)
    cluster_effect = np.where(is_ci, rng.standard_normal(n_cells * dispatches)[cluster_key], 0.0) * noise_spec["cluster_sd"]
    log_noise = spread * _noise(rng, n, noise_spec["family"], noise_spec["df"]) + cluster_effect
    has_latency = started & ~conc
    median = np.where(has_latency, mean * np.exp(log_noise), np.nan)
    p95 = median * (1.12 + np.exp(np.log(0.25) + 0.4 * rng.standard_normal(n)))
    k = np.where(conc, 0, np.select([mean < 5e6, mean < 1e8, mean < 2e9], [20, 10, 5], 3))
    warmup = np.where(conc, 0, np.select([mean < 5e6, mean < 1e8, mean < 2e9], [5, 3, 2], 1))
    wall = np.where(has_latency, k * median * (1.04 + 0.04 * np.abs(rng.standard_normal(n))), np.nan)

    # throughput cells: a rate per run, then Poisson counts for each second of the window
    rate_run = np.zeros(n)
    rate_run[conc] = _lookup(path[conc], planted["reads_per_s"], float, "reads per second") / factor[conc] * np.exp(log_noise[conc])
    has_rate = started & conc
    writer = np.char.endswith(path, "_w1")
    reads = rng.poisson(np.repeat(rate_run[has_rate], window_s))
    writes = rng.poisson(np.repeat(np.where(writer[has_rate], planted["throughput"]["writer_rate_per_s"], 0.0), window_s))
    reads_completed = np.full(n, np.nan)
    reads_completed[has_rate] = reads.reshape(-1, window_s).sum(axis=1)
    window_ns = np.where(has_rate, window_s * 1e9, np.nan)
    wall = np.rint(np.where(has_rate, window_ns, wall))

    # the starting conditions: load gate, page faults, what was copied and how
    load = np.where(started, rng.uniform(0.2, 0.9, n) * gate, gate + rng.uniform(0.05, 2.0, n))
    load = np.where(reason == "ci_budget", rng.uniform(0.1, 0.5, n), load)
    cpu_busy = np.where(started | (reason == "ci_budget"), rng.uniform(1.0, 8.0, n), rng.uniform(10.5, 30.0, n))
    page_faults = np.where(started, np.maximum(0, np.rint(150 + 0.05 * files + 30 * rng.standard_normal(n))), np.nan)
    keys = np.char.add(np.char.add(nodes.astype(str), ":"), history.astype(str))
    master_hash = np.where(started, _lookup(keys, {key: _master_hash(key) for key in np.unique(keys)}, object, "master"), "NA")
    copy_method = np.where(started, _lookup(os_name, _COPY_METHOD, object, "os"), "NA")

    # what each path is: durability tier, readers, ceiling
    durability = np.select([np.char.startswith(path, "write_") & np.char.endswith(path, "_process"),
                            np.char.startswith(path, "write_") & np.char.endswith(path, "_fsync")], ["process", "fsync"], "na")
    token = np.char.rpartition(np.char.rpartition(path[conc], "_")[:, 0], "_")[:, 2]  # t30 or p4
    degree = np.ones(n, dtype=np.int64)
    degree[conc] = _lookup(token, {t: int(t[1:]) for t in np.unique(token)}, np.int64, "readers")
    threads = np.where(np.char.startswith(path, "conc_threads_"), degree, 1)
    processes = np.where(np.char.startswith(path, "conc_procs_"), degree, 1)
    ceiling_mode = np.where(np.char.startswith(path, "ceiling_"), np.char.partition(path, "_")[:, 2], "none")

    runs = {
        "run_id": run_id,
        "cluster_id": cluster_id,
        "host": host,
        "os": os_name,
        "filesystem": by_host("fs").astype(str),
        "cpu": by_host("cpu").astype(str),
        "av_state": by_host("av").astype(str),
        "rustc": np.full(n, "rustc 1.100.1 (simulated)"),
        "harness_sha": np.full(n, "simulated"),
        "load_avg_1m": np.where(unix, load, np.nan),
        "cpu_busy_pct": np.where(unix, np.nan, cpu_busy),
        "path": path,
        "nodes": nodes.astype(float),
        "files": files.astype(float),
        "history": history.astype(float),
        "build_profile": prof,
        "durability": durability,
        "threads": threads.astype(float),
        "processes": processes.astype(float),
        "concurrent_writer": writer.astype(float),
        "ceiling_mode": ceiling_mode,
        "master_hash": master_hash.astype(str),
        "copy_method": copy_method.astype(str),
        "run_location": np.full(n, "default"),
        "order_index": order_index.astype(float),
        "warmup": warmup.astype(float),
        "k": k.astype(float),
        "excluded": (~started).astype(float),
        "exclusion_reason": reason,
        "signature_ok": np.where(started, 1.0, np.nan),
        "median_ns": np.rint(median),
        "p95_ns": np.rint(p95),
        "wall_ns": wall,
        "page_faults": page_faults,
        "reads_completed": reads_completed,
        "window_ns": window_ns,
        "reads_per_s": reads_completed / window_s,
        "origin": np.full(n, planted["origin"]),
    }
    throughput = {
        "run_id": np.repeat(run_id[has_rate], window_s),
        "second": np.tile(np.arange(window_s), int(has_rate.sum())).astype(float),
        "reads": reads.astype(float),
        "writes": writes.astype(float),
    }
    # stage rows come with the runs that carry spans: started, profiler on, a latency path
    carry = np.flatnonzero(started & ~conc & (prof == "on"))
    stages = _stage_rows(planted, rng, carry, run_id, path, files, slope, k, wall)
    return {"runs": runs, "stages": stages, "throughput": throughput}


def _stage_rows(planted, rng, carry, run_id, path, files, slope, k, wall):
    """Span, syscall and unattributed rows of the runs listed in `carry`."""
    paths_used, inverse = np.unique(path[carry], return_inverse=True)
    weights = np.zeros((len(paths_used), len(_STAGES)))
    for i, p in enumerate(paths_used):
        for stage, share in planted["stage_shares"][p].items():
            weights[i, _STAGE_INDEX[stage]] = share
    present = weights[inverse] > 0
    shares = weights[inverse] * np.exp(0.05 * rng.standard_normal(present.shape))
    run_closure = np.clip(planted["closure"] + planted["closure_sd"] * rng.standard_normal(len(carry)), 0.5, 0.999)
    shares *= (run_closure / shares.sum(axis=1))[:, None]
    wall_c = wall[carry]
    exclusive = shares * wall_c[:, None]
    inclusive = exclusive + exclusive @ _DESCENDANTS.T
    per_file = np.array([s[4] for s in _STAGES])
    calls = np.maximum(1.0, np.rint(files[carry] ** slope[carry]))
    hits = k[carry][:, None] * np.where(per_file[None, :], calls[:, None], 1.0)
    avg = inclusive / hits
    min_ns = avg * rng.uniform(0.4, 0.9, avg.shape)
    max_ns = avg * (1.0 + rng.exponential(1.0, avg.shape))
    nbytes = hits * np.array([s[5] for s in _STAGES], dtype=float)[None, :]
    ids = run_id[carry]

    r, s = np.nonzero(present)
    span = {
        "run_id": ids[r],
        "kind": np.full(len(r), "span"),
        "stage": np.array([x[0] for x in _STAGES])[s],
        "track": np.array([x[1] for x in _STAGES], dtype=float)[s],
        "file": np.array([x[2] for x in _STAGES])[s],
        "line": np.array([x[3] for x in _STAGES], dtype=float)[s],
        "hits": hits[r, s],
        "inclusive_ns": inclusive[r, s],
        "exclusive_ns": exclusive[r, s],
        "min_ns": min_ns[r, s],
        "max_ns": max_ns[r, s],
        "bytes": np.where(nbytes[r, s] > 0, nbytes[r, s], np.nan),
    }
    leaf = np.array([_STAGE_INDEX[stage] for _, stage in _SYSCALLS])
    rr, ss = np.nonzero(present[:, leaf])
    col = leaf[ss]
    no = np.full(len(rr), np.nan)
    syscall = {
        "run_id": ids[rr],
        "kind": np.full(len(rr), "syscall"),
        "stage": np.array([m for m, _ in _SYSCALLS])[ss],
        "track": no,
        "file": np.full(len(rr), "NA"),
        "line": no,
        "hits": hits[rr, col],
        "inclusive_ns": exclusive[rr, col] * _SYSCALL_TIME_FRACTION,
        "exclusive_ns": no,
        "min_ns": no,
        "max_ns": no,
        "bytes": np.where(nbytes[rr, col] > 0, nbytes[rr, col], np.nan),
    }
    m = len(carry)
    nan = np.full(m, np.nan)
    unattributed = {
        "run_id": ids,
        "kind": np.full(m, "unattributed"),
        "stage": np.full(m, "unattributed"),
        "track": nan,
        "file": np.full(m, "NA"),
        "line": nan,
        "hits": np.zeros(m),
        "inclusive_ns": (1.0 - run_closure) * wall_c,
        "exclusive_ns": nan,
        "min_ns": nan,
        "max_ns": nan,
        "bytes": nan,
    }
    sort = np.argsort(np.concatenate([r, rr, np.arange(m)]), kind="stable")
    out = {c: np.concatenate([span[c], syscall[c], unattributed[c]])[sort] for c in span}
    for c in ("inclusive_ns", "exclusive_ns", "min_ns", "max_ns"):
        out[c] = np.rint(out[c])
    out["mb_per_s"] = out["bytes"] / out["inclusive_ns"] * 1e3  # bytes over inclusive seconds, in 10^6 bytes
    return {c: out[c] for c in STAGES_HEADER}


def simulate_dataset(planted, spread, seed, *, cells=None, runs_per_cell=10, dispatches=3, runs_per_dispatch=3):
    """The three contract tables of one scenario, generated by the fitted model.

    `planted` is one scenario of `planted.json`; `spread` the log-scale sd of the run noise (None
    takes the planted one: a parameter, because the pilot has not run); `seed` fixes every byte.
    Hosts get `runs_per_cell` runs per cell, each CI runner `dispatches` x `runs_per_dispatch`.
    `cells` is a path or rows of `cells_expected.csv` (default: the study's own).
    Returns `{"runs", "stages", "throughput"}`, each a dict of numpy columns in header order: text
    as str arrays, numbers as float64 with NaN for NA.
    """
    return _simulate(planted, spread, seed, cells, runs_per_cell, dispatches, runs_per_dispatch)


# ---------------------------------------------------------------------------------------------
# The writer and the command line
# ---------------------------------------------------------------------------------------------


def _format(name, col):
    """A column as a list of CSV cells."""
    if name in _STRING_COLUMNS:
        return col.astype(str).tolist()
    missing = np.isnan(col)
    safe = np.where(missing, 0.0, col)
    text = np.char.mod("%.3f", safe) if name in _DECIMAL_COLUMNS else np.rint(safe).astype(np.int64).astype(str)
    return np.where(missing, "NA", text).tolist()


def write_dataset(tables, paths):
    """Write each table to `paths[table name]` as CSV: a header row, `\\n` line ends, `NA` for missing."""
    for name, table in tables.items():
        path = Path(paths[name])
        path.parent.mkdir(parents=True, exist_ok=True)
        header = HEADERS[name]
        columns = [_format(c, table[c]) for c in header]
        with open(path, "w", newline="") as handle:
            writer = csv.writer(handle, lineterminator="\n")
            writer.writerow(header)
            writer.writerows(zip(*columns))


def _declared(manifest_path):
    """Scenario id, origin, seed and the declared dataset paths of one simulated manifest."""
    manifest = json.loads(manifest_path.read_text())
    scenario = manifest_path.name.removeprefix("manifest.").removesuffix(".json")
    origins = {d["origin"] for d in manifest["datasets"]}
    seeds = {tuple(d["provenance"]["seeds"]) for d in manifest["datasets"]}
    if len(origins) != 1 or len(seeds) != 1 or len(next(iter(seeds))) != 1:
        raise SystemExit(f"{manifest_path.name}: its datasets must share one origin and one seed")
    unknown = [d["id"] for d in manifest["datasets"] if d["id"] not in HEADERS]
    if unknown:
        raise SystemExit(f"{manifest_path.name} declares datasets the simulator does not generate: {unknown}")
    return scenario, origins.pop(), next(iter(seeds))[0], {d["id"]: Path(d["path"]) for d in manifest["datasets"]}


def main(argv=None):
    """Write every dataset the `manifest.sim_*.json` files declare, under `--out`."""
    parser = argparse.ArgumentParser(prog="python -m rdm_analysis.simulate", description=main.__doc__)
    parser.add_argument("--out", type=Path, default=STUDY_DIR / SIMULATED_PREFIX, help="directory that replaces data/simulated")
    parser.add_argument("--study-dir", type=Path, default=STUDY_DIR)
    parser.add_argument("--planted", type=Path, default=None, help="planted.json (default: <study-dir>/planted.json)")
    parser.add_argument("--runs-per-cell", type=int, default=10)
    parser.add_argument("--dispatches", type=int, default=3)
    parser.add_argument("--runs-per-dispatch", type=int, default=3)
    parser.add_argument("--spread", type=float, default=None, help="log-scale sd of the run noise (default: planted)")
    parser.add_argument("--write-planted", type=Path, default=None, help="write default_planted() here and stop")
    args = parser.parse_args(argv)
    if args.write_planted:
        args.write_planted.write_text(json.dumps(default_planted(), indent=2) + "\n")
        return 0
    planted = json.loads((args.planted or args.study_dir / "planted.json").read_text())
    cells = args.study_dir / "cells_expected.csv"
    for manifest in sorted(args.study_dir.glob("manifest.sim_*.json")):
        scenario, origin, seed, declared = _declared(manifest)
        if scenario not in planted["scenarios"]:
            raise SystemExit(f"{manifest.name}: planted.json has no scenario {scenario!r}")
        spec = planted["scenarios"][scenario]
        if spec["origin"] != origin:
            raise SystemExit(f"{scenario}: the manifest says origin {origin}, planted.json {spec['origin']}")
        tables = simulate_dataset(spec, args.spread, seed, cells=cells, runs_per_cell=args.runs_per_cell,
                                  dispatches=args.dispatches, runs_per_dispatch=args.runs_per_dispatch)
        paths = {}
        for name, declared_path in declared.items():
            try:
                paths[name] = args.out / declared_path.relative_to(SIMULATED_PREFIX)
            except ValueError:
                raise SystemExit(f"{manifest.name}: {declared_path} is not under {SIMULATED_PREFIX}") from None
        write_dataset(tables, paths)
        print(f"{scenario}: {len(tables['runs']['run_id'])} runs -> {args.out / scenario}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
