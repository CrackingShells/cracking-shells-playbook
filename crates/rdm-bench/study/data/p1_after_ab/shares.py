#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.11"
# dependencies = ["rdm-analysis"]
#
# [tool.uv.sources]
# rdm-analysis = { path = "../../../analysis", editable = true }
# ///
"""Stage shares of the P1 cells at 16000 x 10x after options A and B, per host.

    shares.py [--min-share 0.0] [--baseline] [--groups]

Reads `<host>/manifest.json` of this directory only through `rdm_analysis.load.load_dataset` and estimates with
`rdm_analysis.battery.share_row` (the baseline's own estimator: ratio of sums, cluster bootstrap), so a share
here is comparable with the baseline's `06-findings_baseline_v0.md` rows. Beside the point and interval it prints the
lowest and highest of the per-run shares (the spread over the 3 runs). Prints TSV: host, path, stage, share, lo, hi,
run_min, run_max, closure_gap. With `--groups` the stages are summed per run into decode, read, listing_stat,
reverse_index and rest (the report's columns) and the point is the ratio of sums over the runs.
"""

import argparse
from pathlib import Path

import numpy as np
from rdm_analysis import battery, load

HERE = Path(__file__).resolve().parent
SEED = 20261204
B = 10_000
GROUPS = {
    "load_file.decode": "decode",
    "load_file.read": "read",
    "load_file.stat": "listing_stat",
    "sync_kind": "listing_stat",
    "entries.revalidate": "listing_stat",
    "list_dir": "listing_stat",
    "entries.build.reverse": "reverse_index",
}
GROUP_NAMES = ("decode", "read", "listing_stat", "reverse_index", "rest")
HOSTS = ("mac", "dlb2", "bicmsi")
P1 = {"cold_open", "warm_read_nochange", "warm_read_after_change", "single_node_read", "diagnostics", "tree_rev"}


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--min-share", type=float, default=0.0)
    ap.add_argument("--groups", action="store_true", help="sum the stages into the report's columns")
    ap.add_argument("--baseline", action="store_true", help="read ../real/<host> (the baseline) at 16000 nodes, bicmsi at 1600")
    args = ap.parse_args()
    print("host\tpath\tstage\tshare\tlo\thi\trun_min\trun_max\tclosure_gap")
    where = HERE.parent / "real" if args.baseline else HERE
    for host in sorted(p.parent.name for p in where.glob("*/manifest.json") if p.parent.name in HOSTS):
        nodes = 1600 if args.baseline and host == "bicmsi" else 16000
        ds = load.load_dataset(where / host / "manifest.json")
        names, matrix = battery._span_matrix(ds)
        index = ds.cells()
        for path in sorted(set(ds.runs["path"]) & P1):
            row = battery.share_row(ds, index, names, matrix, host, path, nodes, 10, B=B, seed=SEED)
            rows = index[(host, path, nodes, 10, "on", "default")]
            wall = ds.runs["wall_ns"][rows]
            excl = matrix[rows]
            per_run = {n: excl[:, i] / wall for i, n in enumerate(names) if excl[:, i].any()}
            per_run["unattributed"] = 1.0 - excl.sum(axis=1) / wall
            if args.groups:
                total = {g: np.zeros(wall.size) for g in GROUP_NAMES}
                for stage, r in per_run.items():
                    total[GROUPS.get(stage, "rest")] = total[GROUPS.get(stage, "rest")] + r
                for g, r in total.items():
                    point = float(np.sum(r * wall) / np.sum(wall))
                    print(f"{host}\t{path}\t{g}\t{point:.4f}\t\t\t{np.min(r):.4f}\t{np.max(r):.4f}\t{row.closure_gap:.4f}")
                continue
            for stage, point, lo, hi in zip(row.labels, row.point, row.lo, row.hi):
                if point >= args.min_share:
                    r = per_run[stage]
                    print(f"{host}\t{path}\t{stage}\t{point:.4f}\t{lo:.4f}\t{hi:.4f}\t{np.min(r):.4f}\t{np.max(r):.4f}\t{row.closure_gap:.4f}")


if __name__ == "__main__":
    main()
