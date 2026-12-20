#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.9"
# dependencies = []
# ///
"""Check that every cell of cells_expected.csv appears in runs.csv, and that what is there conforms.

The frozen interface that the seams and the run leaves use:

    check_coverage.py --host <host> [--data <dir>] [--grid <name> | --cells <csv>] [--runs N]
                      [--allow-unsupported name[,name]] [--read-setting NAME] [--group drift_control]

`--grid` names the expected cells: `study` (the default: cells_expected.csv, the read path's) or one of
the write path's, `write_leaf_probe` and `write_path` (grids/<name>.csv, the grid `matrix` embeds under
that name; `write_path_baseline`, `write_path_after_a` and `write_path_after_b` are the same file; `write_path_ci` is the
hosted runners' grid, passed to `matrix` as a file; `write_path_concurrency` holds the cells of C9 to C12 and
`write_path_probe_p1` the probe of where multi-writer holds go).
`--cells <csv>` still takes any file and wins over `--grid`.

It exits 1 when any of these holds, one line each on stderr, and 0 otherwise:

  - an expected cell (host, nodes, history, path, build_profile) has no row in runs.csv
  - an expected cell has no kept row, unless every one of its rows carries a declared skip: a
    reason that is not a fault. The faults are signature_mismatch, copy_dirty, child_failed...,
    and unsupported: ... (a cell that was never measured); ci_budget, memory... and the text given
    to `matrix --skip` are declared. --allow-unsupported accepts the named cells' unsupported rows
  - a cell whose grid row has a `skip_reason` has only excluded rows carrying exactly that reason
  - an expected cell has fewer kept rows than its `runs` (the role's n of the grid's `runs` column;
    `--runs N` replaces it for every cell; per run location on windows), unless it is declared
    skipped as above
  - `excluded` is not 0 or 1
  - an excluded row has no reason (empty, blank or NA)
  - a kept row of a host that can read its load (the load average on mac, dlb2, ubuntu and macos; the
    CPU share on bicmsi and windows) has none. Load is a covariate and never a fault by its value
  - a kept row's signature_ok is not 1
  - on host windows, a cell has no row for the run locations it is expected in: the workspace for every
    cell, and also runner_temp unless its role is ci (role ci_defender: the Defender pass of R01, run on a few
    cells only), or a row from any other location

A kept row of a thread or process cell with a concurrent writer (`_w1`, or `_wN` for N writer processes) whose run wrote nothing in
throughput.csv is a warning on stderr: a writer that starved is data, and a reader must see it. The
summary line goes to stdout.

A `writes.csv` beside runs.csv is checked too: every kept run of a window of writer processes has rows in it, every row
has an outcome of accepted, refused, stale or error, and a refused write took the lock no time.

Owner: bench_cells.
"""

import argparse
import csv
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
# The one parser of a window cell's writer count (`_wN`, `_wpN`, `_rN`) is the budget's.
from budget import writer_procs

STUDY = Path(__file__).resolve().parent

# Host -> the column of runs.csv that records its load: a kept row must have it.
LOAD_COLUMN = {
    "mac": "load_avg_1m",
    "dlb2": "load_avg_1m",
    "ubuntu": "load_avg_1m",
    "macos": "load_avg_1m",
    "bicmsi": "cpu_busy_pct",
    "windows": "cpu_busy_pct",
}

# The passes a Windows host runs: a cell of role ci in the workspace only; any other (role ci_defender, or a grid
# with no role) in both, the workspace and the runner's temp (the Defender pass).
WINDOWS_LOCATIONS = ("runner_temp", "workspace")


def locations_of(cell):
    """The run locations a Windows cell is expected in: both unless its role says ci."""
    if cell.get("role") == "ci":
        return ("workspace",)
    return WINDOWS_LOCATIONS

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


FAULT_PREFIXES = ("child_failed", "unsupported")
FAULTS = ("signature_mismatch", "copy_dirty")


def blank(text):
    return text.strip() in ("", "NA")


def declared_skip(row, allowed):
    """True when an excluded row carries a reason that says the cell was dropped on purpose."""
    reason = row["exclusion_reason"].strip()
    if row["excluded"] != "1" or blank(reason):
        return False
    if reason.startswith("unsupported"):
        return row["path"] in allowed
    return reason not in FAULTS and not reason.startswith(FAULT_PREFIXES)


def is_writer_cell(path):
    """A window cell with a concurrent writer: `_wN` with N of 1 or more."""
    _, _, tail = path.rpartition("_w")
    return path.startswith("conc_") and tail.isdigit() and int(tail) >= 1


def starved(throughput_rows):
    """The run ids whose throughput rows show no write at all."""
    writes = {}
    for row in throughput_rows:
        writes[row["run_id"]] = writes.get(row["run_id"], 0) + int(row["writes"])
    return {run_id for run_id, total in writes.items() if total == 0}


WRITES_OUTCOMES = ("accepted", "refused", "stale", "error")


def writes_problems(mine, writes_rows):
    """Problems of `writes.csv` against the kept runs of a window of writer processes (`conc_procs_*` with a writer
    process: `_wN` of 2 or more, `_wp1`, `_r30`): each leaves at least one row, none has an unknown outcome, and a row
    that did not take the lock took it zero times."""
    problems = []
    by_run = {}
    for row in writes_rows:
        by_run.setdefault(row["run_id"], []).append(row)
        if row["outcome"] not in WRITES_OUTCOMES:
            problems.append(f"a write of {row['run_id']} has the outcome {row['outcome']!r}")
        elif row["outcome"] == "refused" and row["takes"] != "0":
            problems.append(f"a refused write of {row['run_id']} says it took the lock {row['takes']} times")
    for row in mine:
        has_writer_process = writer_procs(row["path"]) > 0
        if row["excluded"] == "0" and has_writer_process and row["run_id"] not in by_run:
            problems.append(f"no row of writes.csv for the writer processes of {row['path']} {row['run_id']}")
    return problems


def check_coverage(expected_rows, runs_rows, host, runs=0, allowed=(), throughput_rows=(), writes_rows=None):
    """Return (problems, warnings) for the host's expected cells against the rows of runs.csv."""
    problems, warnings = [], []
    for row in runs_rows:
        if row["excluded"] not in ("0", "1"):
            problems.append(f"excluded is {row['excluded']!r}, not 0 or 1: {row['path']} {row['run_id']}")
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
            wanted = locations_of(cell)
            for location in wanted:
                if location not in seen:
                    problems.append(f"no {location} pass: {label}")
            for location in sorted(seen - set(wanted)):
                problems.append(f"run_location {location} is not a pass of this cell: {label}")
        kept = [row for row in rows if row["excluded"] == "0"]
        skipped = all(declared_skip(row, allowed) for row in rows)
        declared = (cell.get("skip_reason") or "").strip()
        if declared:
            # The grid says the cell is not run, and why: its rows must say the same.
            wrong = sorted({row["exclusion_reason"] for row in rows if row["excluded"] != "1" or row["exclusion_reason"].strip() != declared})
            if wrong:
                problems.append(f"the grid declares {label} skipped for {declared!r}, its rows say {', '.join(wrong) or 'measured'}")
            continue
        if not kept and not skipped:
            reasons = sorted({row["exclusion_reason"] for row in rows})
            problems.append(f"never measured: {label}; its rows are excluded for {', '.join(reasons)}")
        elif not skipped:
            runs_needed = runs or int(cell.get("runs") or 0)
            places = sorted(set(locations_of(cell)) & {row["run_location"] for row in rows}) if host == "windows" else [None]
            for place in places:
                n = sum(1 for row in kept if place is None or row["run_location"] == place)
                if n < runs_needed:
                    where = "" if place is None else f" at {place}"
                    problems.append(f"{n} kept rows of {runs_needed}{where}: {label}")

    for row in mine:
        label = "{path} {run_id}".format(**row)
        if row["excluded"] == "1":
            if blank(row["exclusion_reason"]):
                problems.append(f"an exclusion without a reason: {label}")
            continue
        if row["signature_ok"] != "1":
            problems.append(f"a kept row whose signature_ok is {row['signature_ok']}: {label}")
        column = LOAD_COLUMN.get(host)
        if column is not None and number(row[column]) is None:
            problems.append(f"a kept row with no {column}, the load of {host}: {label}")
    wrote_nothing = starved(throughput_rows)
    for row in mine:
        if row["excluded"] == "0" and is_writer_cell(row["path"]) and row["run_id"] in wrote_nothing:
            warnings.append(f"the writer wrote nothing in {row['path']} {row['run_id']}")
    if writes_rows is not None:
        problems.extend(writes_problems(mine, writes_rows))
    return problems, warnings


# The named grids of the write path, and the file each one is (the names `matrix` embeds).
GRIDS = {
    "write_leaf_probe": "write_leaf_probe",
    "write_path": "write_path",
    "write_path_ci": "write_path_ci",
    "write_path_baseline": "write_path",
    "write_path_after_a": "write_path",
    "write_path_after_b": "write_path",
    "write_path_concurrency": "write_path_concurrency",
    "write_path_probe_p1": "write_path_probe_p1",
}


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--host", required=True, help="a host name used by cells_expected.csv")
    parser.add_argument("--data", type=Path, default=STUDY / "data" / "sample", help="directory holding runs.csv")
    parser.add_argument("--grid", default="study", help="the expected cells: the study's (cells_expected.csv) or the named grids of the write path (grids/<name>.csv), several joined by commas: " + ", ".join(["study", *GRIDS]))
    parser.add_argument("--cells", type=Path, default=None, help="the expected cells, as a file of your own (wins over --grid)")
    parser.add_argument("--read-setting", default="snapshot", help="the read setting whose rows are checked (default: snapshot, the store's one read path: data taken under dictionary v1 have no read_setting column and are all full)")
    parser.add_argument("--group", choices=["drift_control"], default=None, help="check only the expected cells of this group of the grid")
    parser.add_argument("--runs", type=int, default=0, help="fewest kept rows of each cell (default: not checked)")
    parser.add_argument("--allow-unsupported", default="", help="comma-separated cells that may be all unsupported")
    args = parser.parse_args(argv)
    if args.cells is not None:
        files = [args.cells]
    else:
        names = [name for name in args.grid.split(",") if name]
        unknown = [name for name in names if name != "study" and name not in GRIDS]
        if unknown or not names:
            parser.error(f"--grid {args.grid!r}: no grid named {', '.join(unknown) or '(none)'}; the grids are {', '.join(['study', *GRIDS])}")
        files = [STUDY / "cells_expected.csv" if name == "study" else STUDY / "grids" / f"{GRIDS[name]}.csv" for name in names]
        args.cells = files[0]

    header, expected_rows = read_rows(files[0])
    for extra in files[1:]:
        extra_header, extra_rows = read_rows(extra)
        if extra_header != header:
            sys.stderr.write(f"{extra} has not the columns of {files[0]}\n")
            return 1
        expected_rows = expected_rows + extra_rows
    missing = [column for column in KEY if column not in header]
    if missing:
        sys.stderr.write(f"{args.cells} has no column {', '.join(missing)}\n")
        return 1
    header, runs_rows = read_rows(args.data / "runs.csv")
    missing = [column for column in RUNS_COLUMNS if column not in header]
    if missing:
        sys.stderr.write(f"runs.csv has no column {', '.join(missing)}\n")
        return 1

    # A grid row runs under whatever setting the matrix was given (`any`) unless it pins one; rows of other settings are another arm.
    expected_rows = [r for r in expected_rows if r.get("read_setting", "any") in ("any", args.read_setting)
                     and (args.group is None or r.get("drift_control") == "1")]
    runs_rows = [r for r in runs_rows if r.get("read_setting", "full") == args.read_setting]

    throughput_rows = []
    if (args.data / "throughput.csv").is_file():
        _, throughput_rows = read_rows(args.data / "throughput.csv")
    writes_rows = None
    if (args.data / "writes.csv").is_file():
        _, writes_rows = read_rows(args.data / "writes.csv")
    allowed = {name for name in args.allow_unsupported.split(",") if name}
    problems, warnings = check_coverage(
        expected_rows, runs_rows, args.host, args.runs, allowed, throughput_rows, writes_rows
    )
    for line in warnings:
        sys.stderr.write(f"warning: {line}\n")
    for line in problems:
        sys.stderr.write(f"problem: {line}\n")
    cells = sum(1 for row in expected_rows if row["host"] == args.host)
    print(f"host={args.host} expected={cells} rows={len(runs_rows)} problems={len(problems)} warnings={len(warnings)}")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
