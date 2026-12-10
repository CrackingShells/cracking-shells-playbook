"""Summarize one host's matrix outputs: one line per call directory, from its runs.csv.

usage: uv run summarize.py <host dir with matrix/<cell>_<setting>_<nodes>_<history>[_stamp]/runs.csv>
Prints the median of the kept runs' median_ns (ms), the runs, the load range and the exclusions.
"""
import csv, statistics, sys
from pathlib import Path

def fmt(ns):
    if ns >= 1e6: return f"{ns/1e6:.1f} ms"
    if ns >= 1e3: return f"{ns/1e3:.2f} us"
    return f"{ns:.0f} ns"

rows = []
for p in sorted(Path(sys.argv[1], "matrix").glob("*/runs.csv")):
    with open(p, newline="") as f:
        rs = list(csv.DictReader(f))
    kept = [r for r in rs if r["excluded"] == "0"]
    med = [float(r["median_ns"]) for r in kept]
    load = [float(r["load_avg_1m"]) for r in rs if r["load_avg_1m"] not in ("NA", "")]
    r0 = rs[0]
    rows.append((r0["path"], r0["read_setting"], int(r0["nodes"]), int(r0["history"]), p.parent.name.endswith("_stamp"),
                 r0["build_profile"], len(kept), len(rs), [fmt(m) for m in med], statistics.median(med) if med else float("nan"),
                 (min(load), max(load)) if load else None, sorted({r["exclusion_reason"] for r in rs if r["excluded"] != "0"})))
for r in sorted(rows, key=lambda r: (r[0], r[4], r[2], r[3], r[1])):
    path, setting, n, h, stamp, prof, k, tot, runs, m, load, why = r
    print(f"{path:24s} {setting:12s} {n:6d}x{h:<2d} {'git' if stamp else '   '} {prof:3s} kept {k}/{tot}  median {fmt(m):>10s}  runs {', '.join(runs)}  load {load[0]:.1f}-{load[1]:.1f}" + (f"  EXCLUDED {why}" if why else ""))
