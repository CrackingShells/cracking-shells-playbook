#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.9"
# dependencies = []
# ///
"""Check that every cell of cells_expected.csv appears in runs.csv, and that what is there conforms.

The frozen interface that the seams and the run leaves use:

    check_coverage.py --host <host> [--data <dir>] [--cells <csv>]

It exits 1 when any of these holds, one line each on stderr, and 0 otherwise:

  - an expected cell (host, nodes, history, path, build_profile) has no row in runs.csv
  - an excluded row has no reason (empty or NA)
  - a kept row's load is at or above the host's gate (1.5 load on mac, 1.0 on dlb2, 10 percent CPU
    on bicmsi), or is missing on a host that is gated
  - a kept row's signature_ok is not 1
  - on host windows, a cell has no row for one of the two run locations, runner_temp and
    workspace (the Defender pass of R01), or a row from another location

A cell that has rows but none kept, and no ci_budget exclusion, is a warning on stderr: the run
produced nothing for it, and nobody said it would not. The summary line goes to stdout.

Owner: bench_cells.
"""

import argparse
import csv
import sys
from pathlib import Path

STUDY = Path(__file__).resolve().parent

# Host -> (column of runs.csv the gate reads, limit). A kept row must be strictly below the limit.
GATES = {
    "mac": ("load_avg_1m", 1.5),
    "dlb2": ("load_avg_1m", 1.0),
    "bicmsi": ("cpu_busy_pct", 10.0),
}

# The two passes a Windows host runs: the Defender pass on the runner's temp, and one in the workspace.
WINDOWS_LOCATIONS = ("runner_temp", "workspace")

KEY = ("host", "nodes", "history", "path", "build_profile")

RUNS_COLUMNS = (
    "run_id",
    "host",
    "nodes",
    "history",
    "path",
    "build_profile",
    "run_location",
    "excluded",
    "exclusion_reason",
    "signature_ok",
    "load_avg_1m",
    "cpu_busy_pct",
)


def read_rows(path):
    with open(path, newline="", encoding="utf-8") as handle:
        reader = csv.DictReader(handle)
        return list(reader.fieldnames or []), list(reader)


def key_of(row):
    return tuple(row[column] for column in KEY)


def number(text):
    try:
        return float(text)
    except ValueError:
        return None


def check_coverage(expected_rows, runs_rows, host):
    """Return (problems, warnings) for the host's expected cells against the rows of runs.csv."""
    problems, warnings = [], []
    expected = [row for row in expected_rows if row["host"] == host]
    if not expected:
        problems.append(f"the expected cells have no row for host {host}")
    mine = [row for row in runs_rows if row["host"] == host]
    by_key = {}
    for row in mine:
        by_key.setdefault(key_of(row), []).append(row)

    for cell in expected:
        label = "{path} ({nodes} nodes, history {history}, build {build_profile})".format(**cell)
        rows = by_key.get(key_of(cell), [])
        if not rows:
            problems.append(f"absent: {label}")
            continue
        if host == "windows":
            seen = {row["run_location"] for row in rows}
            for location in WINDOWS_LOCATIONS:
                if location not in seen:
                    problems.append(f"no {location} pass: {label}")
            for location in sorted(seen - set(WINDOWS_LOCATIONS)):
                problems.append(f"run_location {location} is not a Windows pass: {label}")
        kept = [row for row in rows if row["excluded"] == "0"]
        budget = [row for row in rows if row["exclusion_reason"] == "ci_budget"]
        if not kept and not budget:
            reasons = sorted({row["exclusion_reason"] for row in rows})
            warnings.append(f"no kept row: {label}; excluded for {', '.join(reasons)}")

    for row in mine:
        label = "{path} {run_id}".format(**row)
        if row["excluded"] == "1":
            if row["exclusion_reason"] in ("", "NA"):
                problems.append(f"an exclusion without a reason: {label}")
            continue
        if row["signature_ok"] != "1":
            problems.append(f"a kept row whose signature_ok is {row['signature_ok']}: {label}")
        gate = GATES.get(host)
        if gate is None:
            continue
        column, limit = gate
        value = number(row[column])
        if value is None:
            problems.append(f"a kept row with no {column} on a gated host: {label}")
        elif value >= limit:
            problems.append(f"a kept row with {column} {value} at or above the gate {limit}: {label}")
    return problems, warnings


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--host", required=True, help="a host name used by cells_expected.csv")
    parser.add_argument("--data", type=Path, default=STUDY / "data" / "sample", help="directory holding runs.csv")
    parser.add_argument("--cells", type=Path, default=STUDY / "cells_expected.csv", help="the expected cells")
    args = parser.parse_args(argv)

    header, expected_rows = read_rows(args.cells)
    missing = [column for column in KEY if column not in header]
    if missing:
        sys.stderr.write(f"{args.cells} has no column {', '.join(missing)}\n")
        return 1
    header, runs_rows = read_rows(args.data / "runs.csv")
    missing = [column for column in RUNS_COLUMNS if column not in header]
    if missing:
        sys.stderr.write(f"runs.csv has no column {', '.join(missing)}\n")
        return 1

    problems, warnings = check_coverage(expected_rows, runs_rows, args.host)
    for line in warnings:
        sys.stderr.write(f"warning: {line}\n")
    for line in problems:
        sys.stderr.write(f"problem: {line}\n")
    cells = sum(1 for row in expected_rows if row["host"] == args.host)
    print(f"host={args.host} expected={cells} rows={len(runs_rows)} problems={len(problems)} warnings={len(warnings)}")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
