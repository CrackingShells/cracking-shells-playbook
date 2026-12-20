"""Every-row power of the write-path battery, with each row's own spread. Owner: findings_baseline.

A contract's verdict needs every one of its rows to support, so the power that sizes n is the share of
simulated datasets in which every row supports, not the per-row rate. The noise of a row depends strongly on its
size, so each size is simulated at its own spread: the upper 95 % limit (UCL) of the pooled standard deviation of the
log per-run median over the host's write cells at that size (the sizing rule), or the point sd, for the range.

Rebuilt `truth_every_row.csv` with (from the repository root, about 90 minutes at --jobs 4):

    uv run --project crates/rdm-bench/analysis python \
        __reports__/rdm_write_path/leaves/findings_baseline/every_row_power.py \
        --out __reports__/rdm_write_path/leaves/findings_baseline/truth_every_row.csv --sims 300 --jobs 4

It calls the analysis package (`simulate._simulate`, `load.from_columns`, `battery.judge_write_path`,
`sizing.cell_spreads`, `sizing.spread_upper_limit`) and copies none of their logic. Two pieces it keeps itself,
to lift into `sizing` after `concurrency_probe` merges: `size_spreads` (a spread per host and size) and
`simulate_per_size` (one dataset whose sizes carry different spreads).
"""
from __future__ import annotations

import argparse
import csv
import math
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

import numpy as np

from rdm_analysis import battery, load, simulate, sizing

STUDY = Path(__file__).resolve().parents[4] / "crates" / "rdm-bench" / "study"
DATA = STUDY / "data" / "write_path"
MANIFESTS = {"mac": DATA / "baseline/mac/manifest.json", "dlb2": DATA / "baseline/dlb2/manifest.json",
             "windows": DATA / "baseline_v3/bicmsi/manifest.json"}
SIZES = (160, 500, 1600, 5000, 16000)
# (c1_slope, c2a_slope, c2b_ratio, c6b_ratio): the lines, then the truth inside them, then the truth near them
SCENARIOS = {"null_on_the_lines": (0.1, 1.0, 1.10, 1.10), "truth_c1_0_ratio_1.00": (0.0, 0.8, 1.0, 1.0),
             "truth_c1_0.05_ratio_1.05": (0.05, 0.8, 1.05, 1.05)}
# runs per cell, by (host, spread kind): wide enough to bracket each host's floor, cut where a host is far from it (cost)
RUNS = {("mac", "ucl"): (6, 8, 12, 17, 24, 32, 48), ("mac", "sd"): (6, 8, 12, 17, 24),
        ("dlb2", "ucl"): (8, 12, 17, 24, 32, 48, 64), ("dlb2", "sd"): (8, 12, 17, 24, 32),
        ("windows", "ucl"): (12, 24, 32, 48, 64), ("windows", "sd"): (12, 24, 32, 48)}
NULL_RUNS = {"mac": (6, 32), "dlb2": (12, 64), "windows": (12, 64)}  # false pass: the UCL spread only
B = 2000


def size_spreads(manifest: Path) -> dict[int, dict[str, float]]:
    """Per size: the pooled sd of the log per-run median over the host's write cells, its UCL, and the df."""
    cells = [c for c in sizing.cell_spreads(load.load_dataset(manifest, "runs")) if c.path.startswith("write_")]
    out = {}
    for size in SIZES:
        group = [c for c in cells if c.nodes == size]
        df, sd = sizing._pooled(group)
        out[size] = {"sd": sd, "ucl": sizing.spread_upper_limit(sd, df), "df": df}
    return out


def grid(runs: int) -> list[dict]:
    """The write grid of the baseline: three C1 paths, the batch and arm cells at every size, the projection and the stage cell."""
    rows = []
    for host in simulate.WRITE_HOSTS:
        def add(path, nodes, history, build="off", n=runs, host=host):
            rows.append({"host": host, "nodes": nodes, "history": history, "path": path, "build_profile": build, "runs": n})

        for nodes in SIZES:
            for history in (1, 10):
                for path in (*simulate.WRITE_C1_PATHS, "write_batch_1_process", "write_batch_100_process",
                             "write_refused_batch_10_process", "write_dryrun_batch_10_process"):
                    add(path, nodes, history)
        for nodes in (1600, 16000):
            for history in (1, 10):
                add("project_outline", nodes, history)
        add("write_replace_process", 16000, 10, build="on", n=min(runs, 8))
    return rows


def simulate_per_size(planted, spreads: dict[int, float], seed: int, runs: int) -> dict:
    """One dataset's `runs` table, each size drawn at its own spread (one `_simulate` call per size, concatenated)."""
    rows = grid(runs)
    parts = []
    for i, size in enumerate(SIZES):
        sub = [r for r in rows if r["nodes"] == size]
        parts.append(simulate._simulate(planted, spreads[size], seed * 10 + i, sub, None, 9, 1)["runs"])
    return {k: np.concatenate([p[k] for p in parts]) for k in parts[0]}


def one(task):
    """One simulation: the outcomes of every row, per host replicate and contract, as (nodes, outcome) pairs."""
    planted, spreads, seed, runs, dictionaries = task
    ds = load.from_columns({"runs": simulate_per_size(planted, spreads, seed, runs)}, dictionaries)
    result = battery.judge_write_path(ds, B=B, seed=seed)
    out = {}
    for r in result.rows:
        out.setdefault((r.host, r.contract), []).append((int(r.nodes), r.outcome.value))
    return out


def wilson(k, n, z=1.96):
    p = k / n
    c = (p + z * z / (2 * n)) / (1 + z * z / n)
    h = z * math.sqrt(p * (1 - p) / n + z * z / (4 * n * n)) / (1 + z * z / n)
    return p, c - h, c + h


def main(argv=None):
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--sims", type=int, default=300)
    ap.add_argument("--jobs", type=int, default=4)
    ap.add_argument("--hosts", default="mac,dlb2,windows")
    ap.add_argument("--runs", default=None, help="comma list overriding the runs per cell")
    args = ap.parse_args(argv)
    spreads = {h: size_spreads(MANIFESTS[h]) for h in args.hosts.split(",")}
    dictionaries = {"runs": load.read_dictionary(STUDY / "dictionary.json")}
    runs_list = tuple(int(x) for x in args.runs.split(",")) if args.runs else None
    header = ["scenario", "spread_kind", "host", "runs", "sims", "host_replicates", "contract", "rowset", "rows_per_replicate",
              "row_support", "rows", "row_rate", "row_wilson_lo", "row_wilson_hi", "every_row_support", "every_row_rate",
              "every_row_wilson_lo", "every_row_wilson_hi", "every_row_mc_se", "bootstrap_draws", "spreads_by_size"]
    with open(args.out, "w", newline="") as handle, ProcessPoolExecutor(max_workers=args.jobs) as pool:
        writer = csv.writer(handle)
        writer.writerow(header)
        for scenario, truth in SCENARIOS.items():
            planted = simulate.write_scenario(scenario, c1_slope=truth[0], c2a_slope=truth[1], c2b_ratio=truth[2],
                                              c6b_ratio=truth[3], stage_t=0.0)
            for host in spreads:
                for kind in (("ucl",) if scenario.startswith("null") else ("ucl", "sd")):
                    per_size = {s: spreads[host][s][kind] for s in SIZES}
                    for runs in runs_list or (NULL_RUNS[host] if scenario.startswith("null") else RUNS[(host, kind)]):
                        seeds = [int(x) for x in np.random.SeedSequence([7, runs, sum(map(ord, scenario + host + kind))])
                                 .generate_state(args.sims, dtype=np.uint32) % 10**8]
                        outs = list(pool.map(one, [(planted, per_size, s, runs, dictionaries) for s in seeds], chunksize=4))
                        for contract in ("C1", "C2a", "C2b", "C6b"):
                            for rowset in (("all",) if contract in ("C1", "C6b") else ("all", "from_1600")):
                                rows = ok = every = reps = 0
                                per = 0
                                for o in outs:
                                    for (h, c), pairs in o.items():
                                        if c != contract:
                                            continue
                                        pairs = [x for x in pairs if rowset == "all" or x[0] >= 1600]
                                        if not pairs:
                                            continue
                                        reps += 1
                                        per = len(pairs)
                                        rows += len(pairs)
                                        ok += sum(v == "support" for _, v in pairs)
                                        every += all(v == "support" for _, v in pairs)
                                if not reps:
                                    continue
                                a, b = wilson(ok, rows), wilson(every, reps)
                                writer.writerow([scenario, kind, host, runs, args.sims, reps, contract, rowset, per, ok, rows,
                                                 f"{a[0]:.4f}", f"{a[1]:.4f}", f"{a[2]:.4f}", every, f"{b[0]:.4f}", f"{b[1]:.4f}",
                                                 f"{b[2]:.4f}", f"{math.sqrt(b[0] * (1 - b[0]) / reps):.4f}", B,
                                                 ";".join(f"{s}:{per_size[s]:.4f}" for s in SIZES)])
                        handle.flush()
                        print(scenario, host, kind, runs, flush=True)


if __name__ == "__main__":
    main()
