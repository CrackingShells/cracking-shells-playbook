#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.9"
# dependencies = []
# ///
"""The seams of the read-path study: the joints between the profiler, the engine spans, the harness and the analysis.

    seams.py --data DIR --cells GRID [--data-off DIR --cells-off GRID] [--host mac] [--runs N]
             [--allow-unsupported name[,name]] [--contract PATH]
    seams.py --self-test
    seams.py --negative-control [--scratch DIR] [--pairs 12] [--max-pairs 40] [--seed N] [--clean]

A data directory holds the three CSVs of a matrix (`runs.csv`, `stages.csv`, `throughput.csv`), made on
the Mac by the small matrix of the `seams` leaf or on a host by the pilot. Exit code 0 when every check
passes, 1 when any fails (each failure is one `FAIL <check>: ...` line), 2 when our own builders (`cargo`, `rustc`,
`rdm-bench generate`) run on the machine: the negative control refuses, naming their pids. The load never refuses and never
waits (Eliott, 2026-12-07): it is recorded as `load_avg_1m`, and a loaded pair widens the interval.

What it checks, and what it leaves to a guard that already exists (design note `leaves/seams/00-design.md`):

  check_names          the engine's track constants resolve in `rdm-schema/src/span.rs`, below the profiler's `TRACKS`, and
                       the data's tracks and files agree with the site list
  check_stage_sites    every span row of `stages.csv` is a site of the engine's list (summed by stage and
                       track), every syscall row an `Fs` method, and nothing else but the dictionary's own rows
  check_units          the times are ns: on a single-thread profile-on run, the exclusive times and the
                       unattributed share add up to the wall, and the widest span covers it
  check_calls          within a profile-on run that wrote nothing, the hits of `load_file.stat` equal the `stat` calls
                       that `CountingFs` counted
  check_take_shape     what `take()` hands over, beyond the contract: one row per site, an overflow row with no
                       file, exclusive <= inclusive, min <= max, bytes and MB/s together
  check_today          `figures.TODAY` names the ceiling cells and cells of the grid
  check_data           `study_contract.py check` and `check_coverage.py`, run as they are
  check_analysis_runs  the analysis loads the data and `run_battery` returns rows
  --data-off           a profile-off matrix (its own grid, --cells-off). It is merged with --data into one directory,
                       as a host's data is (both builds, distinct --run-id), and the contract, the coverage check
                       and the analysis run once on that. check_off: its rows are syscall rows and no span rows,
                       with the same calls per iteration as the profile-on run of the same cell

What the input must hold (check_inputs names what is missing): a window cell (a `conc_*` cell, for
throughput.csv: the contract refuses a dataset without rows), and at least two sizes of a build-off path (the
analysis fits slopes), so the profile-off matrix needs three sizes of `cold_open` or `warm_read_nochange`.

The unit of a column, its type and its missing codes belong to `study_contract.py`; whether a cell was
measured belongs to `check_coverage.py`. Neither is checked twice here.

Owner: seams.
"""

import argparse
import csv
import glob
import json
import os
import random
import re
import shutil
import stat
import statistics
import subprocess
import sys
import tempfile
from pathlib import Path, PurePosixPath, PureWindowsPath

STUDY = Path(__file__).resolve().parent
sys.path.insert(0, str(STUDY))

from check_coverage import read_rows as read_table  # noqa: E402  (the one CSV reader of the study)
CRATES = STUDY.parent.parent
ENGINE_SRC = CRATES / "rdm-engine" / "src"
SCHEMA_SRC = CRATES / "rdm-schema" / "src"
ANALYSIS = STUDY.parent / "analysis"

# The rows the harness writes besides the engine's spans (dictionary.stages.json, "stage").
HARNESS_STAGES = {
    "harness.over_coverage",
    "harness.writer_lock_wait",
    # What the writer processes of a window got from the engine's lock: writes accepted and refused
    # after the lock timeout (counts in `hits`), and the latency of a write (`inclusive_ns`).
    "harness.writes_accepted",
    "harness.writes_refused_lock_timeout",
    "harness.write_slots_missed",
    "harness.write_latency_p50",
    "harness.write_latency_p99",
    "harness.write_latency_max",
    # The window's own bookkeeping: how far it ran past its nominal length, what it was sized by,
    # and the refusals of the writers' opening that were tried again.
    "harness.window_overrun",
    "harness.warmup_first_read_max",
    "harness.open_lock_retries",
    # The engine's lock trace (`lock-trace` builds): the writer's longest lock wait, and what the
    # rebuild path did in the run. Counts in `hits`, no site and no track.
    "engine.writer_lock_wait_max",
    "engine.snapshot_reopens",
    "engine.builds_swapped",
    "engine.builds_dropped",
    "engine.builds_busy",
}
OVERFLOW = "<overflow>"
STAGE_COLUMNS = ["run_id", "kind", "stage", "track", "file", "line", "hits",
                 "inclusive_ns", "exclusive_ns", "min_ns", "max_ns", "bytes", "mb_per_s"]
NA = "NA"

BUILDER_NAMES = ("cargo", "rustc")
BENCH_NAMES = ("rdm-bench",)
MIN_PAIRS = 10
# The warm read, a few ns: it calibrates the cost of one span and is never gated.
CALIBRATION = "control_overhead"


# --- reading ----------------------------------------------------------------------------------

def engine_sites():
    """The (file, name, track constant) triples of the engine's site list, from its source."""
    text = (ENGINE_SRC / "span_sites.rs").read_text(encoding="utf-8")
    body = text[text.index("const EXPECTED"):]
    body = body[: body.index("];")]
    return re.findall(r'\(\s*"([a-z_/]+\.rs)",\s*"([^"]+)",\s*"([A-Z]+)"\s*,?\s*\)', body)


def bench_sites():
    """The allowlist of span names the bench itself opens (`ceiling.digest`), read from the `span!` sites of
    crates/rdm-bench/src the way the engine's come from `span_sites.rs`. A name only the engine could have, and
    that is gone from it, is not on it."""
    names = set()
    for source in sorted((STUDY.parent / "src").rglob("*.rs")):
        names |= set(re.findall(r'span!\(\s*[\w:]+,\s*"([a-z_.]+)"', source.read_text(encoding="utf-8")))
    return names


def file_is(data_file, listed):
    """Whether the path the profiler recorded (either separator) ends with the listed path of `span_sites.rs`:
    a bare name for a file of `src/`, `snapshot/<name>` for a file of `src/snapshot/`."""
    want = PurePosixPath(listed).parts
    return PureWindowsPath(data_file).parts[-len(want):] == want


def engine_tracks():
    """The track constants of `rdm-schema/src/span.rs` (the engine re-exports them): name to number."""
    text = (CRATES / "rdm-schema" / "src" / "span.rs").read_text(encoding="utf-8")
    return {name: int(number) for name, number in re.findall(r"pub const ([A-Z]+): u8 = (\d+);", text)}


def fs_methods():
    """The names `CountingFs::rows` gives its system-call rows."""
    text = (STUDY.parent.parent / "rdm-engine" / "src" / "fs" / "counting.rs").read_text(encoding="utf-8")
    body = text[text.index("pub fn rows"):]
    body = body[: body.index("]\n")]
    return set(re.findall(r'\("([a-z_]+)",', body))


def single_thread(run):
    return run["threads"] == "1" and run["processes"] == "1"


def stages_by_run(stage_rows):
    by_run = {}
    for row in stage_rows:
        by_run.setdefault(row["run_id"], []).append(row)
    return by_run


# --- the checks: each returns a list of problems --------------------------------------------

def check_names(stage_rows, sites=None, tracks=None):
    """The track constants resolve and the data agrees with the list on tracks and files."""
    sites = engine_sites() if sites is None else sites
    tracks = engine_tracks() if tracks is None else tracks
    problems = []
    limit = int(re.search(r"pub const TRACKS: usize = (\d+);",
                          (CRATES / "stichotrope-rs" / "src" / "lib.rs").read_text(encoding="utf-8")).group(1))
    if not sites:
        problems.append("no site was read from rdm-engine/src/span_sites.rs")
    for file, name, track in sites:
        if track not in tracks:
            problems.append(f"site {name}: track {track} is not a constant of rdm-schema/src/span.rs")
        elif tracks[track] >= limit:
            problems.append(f"site {name}: track {track} = {tracks[track]} is not below TRACKS = {limit}")
        if not any((src / file).is_file() for src in (ENGINE_SRC, SCHEMA_SRC)):
            problems.append(f"site {name}: the file {file} is in neither rdm-engine/src nor rdm-schema/src")
    listed = {name: (file, tracks.get(track)) for file, name, track in sites}
    for row in stage_rows:
        entry = listed.get(row["stage"])
        if row["kind"] != "span" or entry is None:
            continue
        if row["track"] != NA and int(row["track"]) != entry[1]:
            problems.append(f"{row['stage']}: the data says track {row['track']}, the list says {entry[1]}")
        if row["file"] != NA and not file_is(row["file"], entry[0]):
            problems.append(f"{row['stage']}: the data says file {row['file']}, the list says {entry[0]}")
    return sorted(set(problems))


def check_stage_sites(stage_rows, sites=None, methods=None, own=None):
    """Every stage of `stages.csv` has a site in the engine (or in a bench cell), or is a `CountingFs` row, or is
    the dictionary's own."""
    sites = engine_sites() if sites is None else sites
    methods = fs_methods() if methods is None else methods
    known = {name for _, name, _ in sites} | (bench_sites() if own is None else own)
    problems = []
    for row in stage_rows:
        kind, stage = row["kind"], row["stage"]
        if kind == "span":
            if stage not in known and stage not in HARNESS_STAGES and stage != OVERFLOW:
                problems.append(f"span {stage}: no site in rdm-engine/src/span_sites.rs or in a bench cell")
        elif kind == "syscall":
            if stage not in methods:
                problems.append(f"syscall {stage}: not a method of CountingFs")
        elif kind == "unattributed":
            if stage != "unattributed":
                problems.append(f"unattributed row named {stage}")
        else:
            problems.append(f"row of kind {kind!r}")
    return sorted(set(problems))


def check_units(runs, stage_rows, tolerance=1e-3):
    """Times are ns. A profile-on single-thread run's exclusive times plus the unattributed share equal its
    wall, and the widest engine span covers most of it: a column in µs is off by 10^3 and fails both."""
    problems = []
    by_run = stages_by_run(stage_rows)
    for run in runs:
        # A window cell (window_ns set) is not a single thread's loop: its readers, and a writer of a `_w1` cell,
        # run together for a fixed window, so the dictionary writes no harness.over_coverage row for it and R01
        # limits wall-time closure to single-thread runs. The unit is still checked on its other rows.
        if run["excluded"] != "0" or not single_thread(run) or run["window_ns"] != NA:
            continue
        rows = by_run.get(run["run_id"], [])
        spans = [r for r in rows if r["kind"] == "span" and r["stage"] not in HARNESS_STAGES
                 and r["stage"] != OVERFLOW]
        if not spans:
            continue  # a ceiling loop or a profile-off run: no engine span to compare
        wall = float(run["wall_ns"])
        label = f"{run['path']} {run['nodes']}x{run['history']} {run['run_id']}"
        exclusive = sum(float(r["exclusive_ns"]) for r in spans)
        unattributed = sum(float(r["inclusive_ns"]) for r in rows if r["kind"] == "unattributed")
        over = sum(float(r["inclusive_ns"]) for r in rows if r["stage"] == "harness.over_coverage")
        if abs(exclusive + unattributed - over - wall) > tolerance * wall:
            problems.append(f"{label}: exclusive {exclusive:.0f} + unattributed {unattributed:.0f} ns "
                            f"is not the wall {wall:.0f} ns")
        widest = max(float(r["inclusive_ns"]) for r in spans)
        if not 0.5 <= widest / wall <= 1.05:
            problems.append(f"{label}: the widest span is {widest:.0f} ns against a wall of {wall:.0f} ns")
        for r in rows:
            if r["kind"] == "syscall" and float(r["inclusive_ns"]) > 1.05 * wall:
                problems.append(f"{label}: {r['stage']} took {r['inclusive_ns']} ns, more than the wall {wall:.0f} ns")
    return problems


def check_calls(runs, stage_rows):
    """Within a profile-on run that wrote nothing, the hits of `load_file.stat` equal the calls of the `stat` row:
    the span and `CountingFs` count the same calls. (A write's `write_through` stats published files outside any
    `load_file`, so a run with writes is left out.)"""
    problems, by_run = [], stages_by_run(stage_rows)
    for run in runs:
        if run["excluded"] != "0":
            continue
        rows = by_run.get(run["run_id"], [])
        hits = sum(int(r["hits"]) for r in rows if r["kind"] == "span" and r["stage"] == "load_file.stat")
        calls = {r["stage"]: int(r["hits"]) for r in rows if r["kind"] == "syscall"}
        if hits == 0 or calls.get("write_new", 0) or calls.get("rename", 0):
            continue
        if hits != calls.get("stat", 0):
            problems.append(f"{run['path']} {run['nodes']}x{run['history']} {run['run_id']}: load_file.stat has "
                            f"{hits} hits, CountingFs counted {calls.get('stat', 0)} stat calls")
    return problems


def check_inputs(runs, throughput_rows):
    """What the contract and the analysis need of the input, named when it is missing."""
    problems = []
    if not throughput_rows:
        problems.append("the input has no window cell (a conc_* cell): throughput.csv has no rows, which "
                        "study_contract.py refuses")
    sizes = {}
    for run in runs:
        if run["build_profile"] == "off" and run["excluded"] == "0":
            sizes.setdefault((run["path"], run["history"]), set()).add(run["nodes"])
    if not any(len(nodes) >= 2 for nodes in sizes.values()):
        problems.append("the input has no build-off path at two sizes or more: the analysis' slopes need them")
    return problems


def check_take_shape(stage_rows):
    """The shape of what `take()` hands over, beyond the contract's columns, types and codes."""
    problems, seen = [], set()
    for row in stage_rows:
        if row["kind"] != "span":
            continue
        key = (row["run_id"], row["stage"], row["track"], row["file"], row["line"])
        if key in seen:
            problems.append(f"{row['run_id']}: two rows for {row['stage']} on track {row['track']} at {row['file']}:{row['line']}")
        seen.add(key)
        label = f"{row['run_id']} {row['stage']}"
        if row["stage"] == OVERFLOW and (row["file"] != NA or row["line"] != NA):
            problems.append(f"{label}: an overflow row carries a file or a line")
        if row["stage"] != OVERFLOW and row["stage"] not in HARNESS_STAGES and row["track"] == NA:
            problems.append(f"{label}: a span row without a track")
        if row["exclusive_ns"] != NA and float(row["exclusive_ns"]) > float(row["inclusive_ns"]):
            problems.append(f"{label}: exclusive time above inclusive time")
        if NA not in (row["min_ns"], row["max_ns"]) and float(row["min_ns"]) > float(row["max_ns"]):
            problems.append(f"{label}: min above max")
        if (row["bytes"] == NA) != (row["mb_per_s"] == NA):
            problems.append(f"{label}: bytes is {row['bytes']} and mb_per_s is {row['mb_per_s']}")
    return sorted(set(problems))


def figures_today():
    text = (ANALYSIS / "rdm_analysis" / "figures.py").read_text(encoding="utf-8")
    block = text[text.index("TODAY = {"):]
    block = block[: block.index("}")]
    return dict(re.findall(r'"(\w+)":\s*"(\w+)"', block))


def check_today(grid_rows, expected_rows):
    """`figures.TODAY` has one entry per ceiling cell, and each names a cell of the grid."""
    today = figures_today()
    ceilings = {r["path"] for r in expected_rows if r["path"].startswith("ceiling_")}
    cells = {r["path"] for r in grid_rows}
    problems = [f"TODAY has no entry for {c}" for c in sorted(ceilings - set(today))]
    problems += [f"TODAY names {c}, which is not a ceiling cell" for c in sorted(set(today) - ceilings)]
    problems += [f"TODAY maps {k} to {v}, which is not a cell of the grid" for k, v in sorted(today.items())
                 if v not in cells]
    return problems


def locate_contract(given):
    """`study_contract.py`: the argument, else STUDY_CONTRACT_PY, else the designing-tests plugin cache."""
    if given:
        return Path(given)
    if os.environ.get("STUDY_CONTRACT_PY"):
        return Path(os.environ["STUDY_CONTRACT_PY"])
    pattern = str(Path.home() / ".claude/plugins/cache/*/designing-tests/*/skills/designing-tests/scripts/study_contract.py")
    found = sorted(glob.glob(pattern))
    return Path(found[-1]) if found else None


def write_manifest(data, into):
    """A manifest of the three CSVs in `data`, with the study's own dictionaries."""
    manifest = json.loads((STUDY / "manifest.json").read_text(encoding="utf-8"))
    names = {"runs": ("runs.csv", "dictionary.json"), "stages": ("stages.csv", "dictionary.stages.json"),
             "throughput": ("throughput.csv", "dictionary.throughput.json")}
    for dataset in manifest["datasets"]:
        file, dictionary = names[dataset["id"]]
        dataset["path"] = str((data / file).resolve())
        dataset["dictionary"] = str(STUDY / dictionary)
        dataset["origin"] = "pilot"
    path = into / "manifest.json"
    path.write_text(json.dumps(manifest, indent=2), encoding="utf-8")
    return path


def merge(dirs, into):
    """One directory out of several matrices (a host's data holds both builds): the rows of each CSV in turn,
    one header. `rdm-bench matrix` rewrites its `--out` and cannot append a second build; the run ids must
    differ (`--run-id`), and are not renamed here."""
    into.mkdir(parents=True, exist_ok=True)
    for name in ("runs.csv", "stages.csv", "throughput.csv"):
        header, rows = None, []
        for data in dirs:
            these, found = read_table(data / name)
            if header not in (None, these):
                raise ValueError(f"{name} in {data} has another header than the other matrix: the two builds write one contract")
            header = these
            rows += found
        with open(into / name, "w", newline="", encoding="utf-8") as out:
            writer = csv.DictWriter(out, fieldnames=header, lineterminator="\n")
            writer.writeheader()
            writer.writerows(rows)
    return into


def merge_grids(grids, into):
    rows = [row for grid in grids for row in read_table(grid)[1]]
    with open(into, "w", newline="", encoding="utf-8") as out:
        writer = csv.DictWriter(out, fieldnames=list(rows[0]), lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)
    return into


def run_script(script, *args):
    return subprocess.run(["uv", "run", str(script), *map(str, args)], capture_output=True, text=True)


def check_data(data, host, grid, contract, runs, allow, scratch):
    """The contract's check and the coverage check, as they are."""
    problems = []
    if contract is None or not contract.is_file():
        return ["study_contract.py was not found: pass --contract or set STUDY_CONTRACT_PY"], None
    scratch.mkdir(parents=True, exist_ok=True)
    manifest = write_manifest(data, scratch)
    done = run_script(contract, "check", manifest)
    if done.returncode != 0:
        problems.append("study_contract.py check failed: " + (done.stdout + done.stderr).strip().replace("\n", " | "))
    args = ["--host", host, "--data", data, "--cells", grid, "--runs", runs]
    if allow:
        args += ["--allow-unsupported", allow]
    done = run_script(STUDY / "check_coverage.py", *args)
    if done.returncode != 0:
        problems.append("check_coverage.py failed: " + " | ".join(done.stderr.strip().splitlines()))
    return problems, manifest


def check_analysis_runs(manifest, grid):
    """The analysis project loads the data and `run_battery` returns rows (B is small: it must run, not conclude)."""
    code = ("import sys\nfrom rdm_analysis import battery, load\n"
            "ds = load.load_dataset(sys.argv[1])\n"
            "r = battery.run_battery(ds, B=200, expected=sys.argv[2])\n"
            "assert len(r.rows) > 0, 'run_battery returned no rows'\nprint(len(r.rows), 'rows')\n")
    done = subprocess.run(["uv", "run", "--project", str(ANALYSIS), "python", "-c", code, str(manifest), str(grid)],
                          capture_output=True, text=True)
    if done.returncode != 0:
        return ["the analysis did not run: " + (done.stderr.strip().splitlines() or ["?"])[-1]]
    return []


def check_off(runs_on, stages_on, runs_off, stages_off):
    """A profile-off matrix writes syscall rows and no span rows, and its cells make the same calls."""
    problems = []
    if any(r["build_profile"] != "off" for r in runs_off):
        problems.append("a run of the profile-off data is not build_profile off")
    # The harness's own span rows (a writer's lock wait) are written in both builds.
    if any(r["kind"] == "span" and r["stage"] not in HARNESS_STAGES for r in stages_off):
        problems.append("the profile-off data holds engine span rows")
    if not any(r["kind"] == "syscall" for r in stages_off):
        problems.append("the profile-off data holds no syscall rows")

    def calls(runs, stages):
        by_run, found = stages_by_run(stages), {}
        for run in runs:
            if run["excluded"] != "0" or run["k"] in ("0", NA):
                continue
            for r in by_run.get(run["run_id"], []):
                if r["kind"] == "syscall":
                    found.setdefault((run["path"], run["nodes"], run["history"], r["stage"]), set()).add(
                        float(r["hits"]) / float(run["k"]))
        return found

    on, off = calls(runs_on, stages_on), calls(runs_off, stages_off)
    shared = set(on) & set(off)
    if not shared:
        problems.append("no cell is in both the profile-on and the profile-off data")
    for key in sorted(shared):
        if on[key] != off[key]:
            problems.append(f"{key[0]} {key[1]}x{key[2]} {key[3]}: calls per iteration {sorted(on[key])} on, {sorted(off[key])} off")
    return problems


# --- our own builders --------------------------------------------------------------------------

class ScanError(Exception):
    """The platform's process listing failed: the start-up check refuses rather than pass blind."""


def normal(name):
    """A process name as compared: lower case, without `.exe`, so the Windows and Unix listings agree."""
    lower = name.strip().lower()
    return lower[:-4] if lower.endswith(".exe") else lower


def parse_windows(listing):
    """`pid,ppid,name,commandline` lines, as `scan_windows` asks PowerShell for them (the command line may hold commas)."""
    procs = []
    for line in listing.splitlines():
        fields = line.strip().split(",", 3)
        if len(fields) < 3 or not (fields[0].strip().isdigit() and fields[1].strip().isdigit()):
            continue
        procs.append((int(fields[0]), int(fields[1]), normal(fields[2]), fields[3] if len(fields) > 3 else ""))
    return procs


def scan_windows():
    script = ("Get-CimInstance Win32_Process | ForEach-Object { "
              "'{0},{1},{2},{3}' -f $_.ProcessId,$_.ParentProcessId,$_.Name,$_.CommandLine }")
    try:
        done = subprocess.run(["powershell", "-NoProfile", "-NonInteractive", "-Command", script],
                              capture_output=True, text=True)
    except OSError as why:
        raise ScanError(f"the process listing (powershell) did not start: {why}")
    if done.returncode != 0:
        raise ScanError(f"the process listing (powershell) failed with {done.returncode}")
    return parse_windows(done.stdout)


def scan_ps():
    """`(pid, ppid, basename, args)` from one `ps`, and one more for the arguments of each `rdm-bench`."""
    try:
        done = subprocess.run(["ps", "-axo", "pid=,ppid=,comm="], capture_output=True, text=True)
    except OSError as why:
        raise ScanError(f"the process listing (ps) did not start: {why}")
    if done.returncode != 0:
        raise ScanError(f"the process listing (ps) failed with {done.returncode}")
    procs = []
    for line in done.stdout.splitlines():
        words = line.split(None, 2)
        if len(words) < 3 or not (words[0].isdigit() and words[1].isdigit()):
            continue
        name = normal(re.split(r"[\\/]", words[2].strip())[-1])
        args = ""
        if name in BENCH_NAMES:
            args = subprocess.run(["ps", "-o", "args=", "-p", words[0]], capture_output=True, text=True).stdout
        procs.append((int(words[0]), int(words[1]), name, args))
    return procs


def scan():
    """The processes of the machine by the platform's own listing; ScanError when it fails or comes back empty."""
    procs = scan_windows() if os.name == "nt" else scan_ps()
    if not procs:
        raise ScanError("the process listing was empty")
    return procs


def builders_among(procs, me):
    """Pids of our own builders in `procs`: `cargo`, `rustc`, and `rdm-bench` run with the argument `generate`, by
    exact name (a search of the command lines would find the search itself). This process, its ancestors and its
    descendants are not "others"."""
    parent = {pid: ppid for pid, ppid, _, _ in procs}
    mine, at = {me}, me
    while parent.get(at, 0) > 1 and parent[at] not in mine:
        at = parent[at]
        mine.add(at)

    def descends(pid):
        for _ in range(len(procs)):
            up = parent.get(pid, 0)
            if up == me:
                return True
            if up <= 1:
                return False
            pid = up
        return False

    return sorted(pid for pid, _, name, args in procs
                  if (name in BUILDER_NAMES or (name in BENCH_NAMES and "generate" in args.split()))
                  and pid not in mine and not descends(pid))


def refuse_if_builders(procs=None, me=None):
    """The start-up check: None when the run may start, else the refusal naming the pids. Load never refuses."""
    try:
        procs = scan() if procs is None else procs
    except ScanError as why:
        return f"cannot tell whether our own builders run: {why}"
    pids = builders_among(procs, os.getpid() if me is None else me)
    if pids:
        return f"our own builders run (cargo, rustc or rdm-bench generate), pids {pids}; keep them off this host while the seams run"
    return None


CANNED_WINDOWS = (
    "4,0,System,\n900,4,Cargo.EXE,cargo test\n901,900,py.exe,py seams.py\n"
    "902,901,rdm-bench.exe,rdm-bench.exe generate --nodes 160\n7001,4,CARGO.exe,cargo build\n"
    "7002,7001,rustc.exe,rustc --crate-name a,b\n7003,4,rdm-bench.exe,\"C:\\b\\rdm-bench.exe\" generate --nodes 16000\n"
    "7004,4,rdm-bench.exe,rdm-bench.exe cell --cell cold_open\n7005,4,cargo-watch.exe,\ngarbage line\n")


def self_test():
    """The refusal on canned listings, no Windows host and no second builder needed: `seams.py --self-test`."""
    unix = [(1, 0, "launchd", ""), (50, 1, "cargo", ""), (100, 50, "py", ""), (101, 100, "rdm-bench", "generate --n 1"),
            (7001, 1, "cargo", ""), (7002, 7001, "rustc", ""), (7003, 1, "rdm-bench", "generate x"),
            (7004, 1, "rdm-bench", "cell --cell c"), (7005, 1, "cargo-watch", "")]
    win = parse_windows(CANNED_WINDOWS)
    problems = []
    if builders_among(unix, 100) != [7001, 7002, 7003]:
        problems.append(f"unix listing: {builders_among(unix, 100)}")
    if len(win) != 9 or builders_among(win, 901) != [7001, 7002, 7003]:
        problems.append(f"windows listing: {len(win)} rows, {builders_among(win, 901)}")
    if "7001" not in (refuse_if_builders(win, 901) or ""):
        problems.append("a Windows listing with builders did not refuse")
    if refuse_if_builders(unix[:3], 100) is not None:
        problems.append("no builder, yet it refused")  # load never refuses: it is not an input here
    # A span of rdm-schema (`campaign.insert`) is a site of the list like the engine's: the list names its file under
    # rdm-schema/src, and a name the list does not hold is refused.
    track = engine_tracks()["COMPUTE"]
    row = {"kind": "span", "stage": "campaign.insert", "track": str(track), "file": "campaign/mod.rs"}
    if check_stage_sites([row]) or check_names([row]):
        problems.append(f"campaign.insert was refused: {check_stage_sites([row]) + check_names([row])}")
    if not check_stage_sites([dict(row, stage="campaign.unregistered")]):
        problems.append("a span name that no site lists was accepted")
    return problems


def load_avg_1m():
    try:
        return os.getloadavg()[0]
    except (AttributeError, OSError):
        return None


# --- the negative control ----------------------------------------------------------------------

def build(scratch, name, features):
    target = scratch / f"target_{name}"
    cmd = ["cargo", "build", "--release", "--locked", "-p", "rdm-bench", *features]
    done = subprocess.run(cmd, cwd=CRATES.parent, env={**os.environ, "CARGO_TARGET_DIR": str(target)},
                          capture_output=True, text=True)
    if done.returncode != 0:
        sys.exit(f"the {name} build failed:\n{done.stderr[-2000:]}")
    return target / "release" / "rdm-bench"


def one_cell(binary, home, cell, nodes, history, extra):
    done = subprocess.run([str(binary), "cell", "--cell", cell, "--nodes", str(nodes), "--history", str(history), *extra],
                          capture_output=True, text=True, env={**os.environ, "RDM_BENCH_HOME": str(home)})
    if done.returncode != 0:
        sys.exit(f"{binary} cell {cell} failed: {done.stderr[-500:]}")
    values, spans = {}, []
    for line in done.stdout.splitlines():
        if line.startswith("span="):
            spans.append(line[5:].split("|"))
        elif "=" in line and " " not in line.split("=", 1)[0]:
            values.setdefault(line.split("=", 1)[0], line.split("=", 1)[1])
    return float(values["median_ns"]), float(values["wall_ns"]), spans, int(values["k"])


def bootstrap(values, resamples=10_000, seed=0):
    rng = random.Random(seed)
    n = len(values)
    medians = sorted(statistics.median(rng.choices(values, k=n)) for _ in range(resamples))
    return medians[int(0.025 * resamples)], medians[int(0.975 * resamples) - 1]


def verdict(ratios, line):
    """'pass' when the 95% interval of the median overhead is at or below the line, 'over' when it is above."""
    lo, hi = bootstrap(ratios)
    over = statistics.median(ratios) - 1
    if hi - 1 <= line:
        return "pass", over, lo - 1, hi - 1
    if lo - 1 > line:
        return "over", over, lo - 1, hi - 1
    return "undecided", over, lo - 1, hi - 1


def run_pairs(cell, off, on, home, args, extra, rng, pairs, max_pairs):
    """Randomised off/on pairs of one cell: the per-pair ratios, the on build's span rows and the reads (k) they cover."""
    ratios, walls, off_medians, on_medians, loads = [], [], [], [], []
    spans, reads, orders = [], args.k, {"off": 0, "on": 0}
    while len(ratios) < max_pairs:
        loads.append(load_avg_1m())
        pair = {}
        order = [("off", off), ("on", on)]
        rng.shuffle(order)  # the order of each pair is drawn: no pair is waited for, and none is favoured
        orders[order[0][0]] += 1
        for build_name, binary in order:
            median, wall, rows, k = one_cell(binary, home, cell, args.nodes, args.history, extra)
            pair[build_name] = (median, wall)
            if build_name == "on":
                spans, reads = rows, k  # the cell's own k: the operations the spans were counted over
        off_medians.append(pair["off"][0])
        on_medians.append(pair["on"][0])
        ratios.append(pair["on"][0] / pair["off"][0])
        walls.append(pair["on"][1] / pair["off"][1])
        done = len(ratios)
        if done >= pairs and (done - pairs) % 4 == 0 and verdict(ratios, args.line)[0] != "undecided":
            break
    return {"ratios": ratios, "walls": walls, "off": off_medians, "on": on_medians, "loads": loads,
            "spans": spans, "reads": reads, "orders": orders}


def spans_per_op(run):
    """Span hits per operation of the cell, by (stage, track), and their total."""
    per_stage = {}
    for track, stage, _file, _line, hits, *_ in run["spans"]:
        per_stage[(stage, track)] = per_stage.get((stage, track), 0) + int(hits) / run["reads"]
    return per_stage, sum(per_stage.values())


def negative_control(args):
    refused = refuse_if_builders()
    if refused:
        print(refused, file=sys.stderr)
        return 2
    scratch = Path(args.scratch or tempfile.mkdtemp(prefix="rdm-seams-"))
    scratch.mkdir(parents=True, exist_ok=True)
    home = scratch / "home"
    home.mkdir(exist_ok=True)
    off = build(scratch, "off", [])
    on = build(scratch, "on", ["--features", "profile"])
    extra = ["--warmup", str(args.warmup), "--k", str(args.k)]
    rng = random.Random(args.seed)
    pct = lambda x: f"{100 * x:+.2f}%"
    gated = [c for c in args.control_cells.split(",") if c]
    for cell in [CALIBRATION, *gated]:
        one_cell(off, home, cell, args.nodes, args.history, extra)  # the master is made once, outside the timing

    # The calibration: the warm read is a few ns, so the per-span cost is the whole of its overhead. Reported, not gated.
    cal = run_pairs(CALIBRATION, off, on, home, args, extra, rng, MIN_PAIRS, MIN_PAIRS)
    _, cal_spans = spans_per_op(cal)
    off_ns, on_ns = statistics.median(cal["off"]), statistics.median(cal["on"])
    span_ns = (on_ns - off_ns) / cal_spans
    print(f"calibration {CALIBRATION} at {args.nodes}x{args.history}: {len(cal['ratios'])} pairs, off {off_ns:.2f} ns, "
          f"on {on_ns:.2f} ns per read, {cal_spans:.2f} span per read: span cost {span_ns:.1f} ns "
          f"(not gated; the cross-check models a span at {args.open_close_ns:.0f} ns)")
    verdicts = []
    for cell in gated:
        run = run_pairs(cell, off, on, home, args, extra, rng, args.pairs, args.max_pairs)
        state, over, lo, hi = verdict(run["ratios"], args.line)
        verdicts.append(state)
        seen = [x for x in run["loads"] if x is not None]
        per_stage, total = spans_per_op(run)
        off_med = statistics.median(run["off"])
        modelled = total * span_ns / off_med
        print(f"negative control: {cell} at {args.nodes}x{args.history}, {len(run['ratios'])} pairs in randomized order "
              f"(seed {args.seed}, off first {run['orders']['off']}, on first {run['orders']['on']}), k={args.k}")
        if seen:
            print(f"  load_avg_1m at the start of each pair: min {min(seen):.2f} median {statistics.median(seen):.2f} max {max(seen):.2f}")
        print(f"  median_ns on/off per pair: {' '.join(f'{r:.4f}' for r in run['ratios'])}")
        print(f"  overhead of the cell's median_ns: measured median {pct(over)}, 95% interval [{pct(lo)}, {pct(hi)}], line {pct(args.line)}")
        print(f"  modelled overhead: {total:.1f} spans per op x {span_ns:.1f} ns / off median {off_med:.0f} ns = {pct(modelled)}")
        print(f"  whole-process wall (secondary, no line): median {pct(statistics.median(run['walls']) - 1)}")
        for (stage, track), per_op in sorted(per_stage.items(), key=lambda kv: -kv[1])[:6]:
            print(f"    {stage:28s} track {track}  {per_op:10.1f} per op  {per_op * span_ns:12.0f} ns  "
                  f"{100 * per_op * span_ns / off_med:6.2f}% of the off median")
        print(f"  {cell}: {state}")
    result = "pass" if verdicts and all(v == "pass" for v in verdicts) else (
        "over" if "over" in verdicts else "undecided")
    print(f"RESULT {result}")
    if args.clean:
        remove_tree(scratch)
    else:
        print(f"scratch kept: {scratch} (binaries {off} and {on})")
    return 0 if result == "pass" else 1


# --- main --------------------------------------------------------------------------------------

def remove_tree(path):
    """Delete a directory tree whose files and directories are read-only (masters and their copies are), on every OS."""
    path = Path(path)
    if not path.exists():
        return
    mode = stat.S_IRUSR | stat.S_IWUSR | stat.S_IXUSR
    for here, dirs, files in os.walk(path):
        for name in [*dirs, *files]:
            target = os.path.join(here, name)
            if not os.path.islink(target):
                os.chmod(target, mode)
    os.chmod(path, mode)
    shutil.rmtree(path)


def main(argv=None):
    p = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    p.add_argument("--data", type=Path, help="directory holding runs.csv, stages.csv, throughput.csv")
    p.add_argument("--data-off", type=Path, help="the same for a profile-off matrix")
    p.add_argument("--cells", type=Path, help="the grid the matrix ran (default: cells_expected.csv)")
    p.add_argument("--cells-off", type=Path, help="the grid of the profile-off matrix")
    p.add_argument("--host", default="mac")
    p.add_argument("--runs", type=int, default=0)
    p.add_argument("--allow-unsupported", default="")
    p.add_argument("--contract", help="study_contract.py (default: STUDY_CONTRACT_PY, then the plugin cache)")
    p.add_argument("--negative-control", action="store_true")
    p.add_argument("--self-test", action="store_true", help="check the refusal on canned process listings")
    p.add_argument("--control-cells", default="write_replace_process,write_batch_10_process",
                   help="the cells the negative control gates, comma-separated: the profile-on build is used to split these into stages")
    p.add_argument("--seed", type=int, default=0, help="seed of the pairs' order")
    p.add_argument("--scratch")
    p.add_argument("--pairs", type=int, default=12)
    p.add_argument("--max-pairs", type=int, default=40)
    p.add_argument("--nodes", type=int, default=500)
    p.add_argument("--history", type=int, default=1)
    p.add_argument("--warmup", type=int, default=2)
    p.add_argument("--k", type=int, default=20)
    p.add_argument("--line", type=float, default=0.03)
    p.add_argument("--open-close-ns", type=float, default=44.0)
    p.add_argument("--clean", action="store_true")
    args = p.parse_args(argv)

    if args.self_test:
        problems = self_test()
        for line in problems:
            print(f"FAIL self_test: {line}")
        print(f"self_test: {len(problems)} failure(s)")
        return 1 if problems else 0
    print(f"load_avg_1m={load_avg_1m()}")
    if args.negative_control:
        if args.pairs < MIN_PAIRS:
            p.error(f"--pairs must be at least {MIN_PAIRS}")
        return negative_control(args)
    if args.data is None:
        p.error("--data is required")

    grid = args.cells or STUDY / "cells_expected.csv"
    failures = []

    def report(name, problems):
        for line in problems:
            failures.append(name)
            print(f"FAIL {name}: {line}")
        if not problems:
            print(f"PASS {name}")

    with tempfile.TemporaryDirectory(prefix="rdm-seams-") as scratch:
        scratch = Path(scratch)
        contract = locate_contract(args.contract)
        data, cells = args.data, grid
        off = args.data_off
        if off:
            # A host's data is one directory with both builds: the contract and the coverage run once, on that.
            try:
                data = merge([args.data, off], scratch / "merged")
                cells = merge_grids([grid, args.cells_off or grid], scratch / "grid.csv")
            except ValueError as why:
                report("check_data", [str(why)])
                off = None  # the contract's own verdict on the profile-on data follows
        problems, manifest = check_data(data, args.host, cells, contract, args.runs,
                                        args.allow_unsupported, scratch / "manifest")
        report("check_data", problems)
        report("check_inputs", check_inputs(read_table(data / "runs.csv")[1], read_table(data / "throughput.csv")[1]))
        have = {name: read_table(data / f"{name}.csv") for name in ("runs", "stages")}
        if [c for c in STAGE_COLUMNS if c not in have["stages"][0]]:
            print("SKIP the other checks: stages.csv lacks a column (check_data says which)")
        else:
            runs, stages = have["runs"][1], have["stages"][1]
            report("check_names", check_names(stages))
            report("check_stage_sites", check_stage_sites(stages))
            report("check_units", check_units(runs, stages))
            report("check_take_shape", check_take_shape(stages))
            report("check_calls", check_calls(runs, stages))
            report("check_today", check_today(read_table(cells)[1], read_table(STUDY / "cells_expected.csv")[1]))
            if off:
                report("check_off", check_off(read_table(args.data / "runs.csv")[1], read_table(args.data / "stages.csv")[1],
                                              read_table(args.data_off / "runs.csv")[1],
                                              read_table(args.data_off / "stages.csv")[1]))
        if manifest is not None:
            report("check_analysis_runs", check_analysis_runs(manifest, cells))
    print(f"seams: {len(failures)} failure(s) in {len(set(failures))} check(s)")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
