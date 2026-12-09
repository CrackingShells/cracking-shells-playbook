#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.11"
# dependencies = ["rdm-analysis"]
#
# [tool.uv.sources]
# rdm-analysis = { path = "../analysis", editable = true }
# ///
"""Regenerate every number of the baseline findings report from the real datasets.

    regenerate_findings.py [--check] [--report PATH] [--no-figures]

Without `--check` it prints the report's tables (each between `<!-- table:NAME -->` markers, so they
paste into the report as they are) and writes the real-data figures to `study/figures/real/`.
With `--check` it parses those blocks out of the report, compares them to a fresh run, prints each
difference and exits 1 on any: it never changes the report and has no tolerance. A number of the
report is either inside such a block, where it carries its dataset id, or quoted from a named
source, where it carries that source.

It runs `study_contract.py check` on each manifest first, reads the datasets only through
`rdm_analysis.load.load_dataset`, and estimates only with `rdm_analysis.battery`. It adds no loader
and no estimator: `pool` stacks the six loaded datasets so one battery run and one set of figures
cover every host (their run ids repeat across hosts, so `from_columns` cannot take them together).
"""

from __future__ import annotations

import argparse
import csv
import dataclasses
import hashlib
import json
import re
import subprocess
import sys
import time
import zlib
from collections import defaultdict
from pathlib import Path

import numpy as np

from rdm_analysis import battery, figures, load, truth
from rdm_analysis.battery import Outcome

STUDY = Path(__file__).resolve().parent
REPO = STUDY.parents[2]
REPORT = REPO / "__reports__/rdm_read_path_efficiency/06-findings_baseline_v0.md"
COVERAGE = REPO / "__reports__/rdm_read_path_efficiency/leaves/analysis_truth/ci_1000"
FIGURES = STUDY / "figures/real"

B = 10_000  # the resamples G7 measured the coverage at
SEED = 20261209  # G7's seed

# (host, OS group, manifest dir below study/data/real): the order of every table.
HOSTS = (
    ("mac", "macOS", "mac"), ("dlb2", "Linux", "dlb2"), ("bicmsi", "Windows", "bicmsi"),
    ("macos", "macOS", "ci/macos"), ("ubuntu", "Linux", "ci/ubuntu"), ("windows", "Windows", "ci/windows"),
)
LAB = ("mac", "dlb2", "bicmsi")
OS_GROUPS = {"macOS": ("mac", "macos"), "Linux": ("dlb2", "ubuntu"), "Windows": ("bicmsi", "windows")}
SHORT = {"single_node_read": "snr", "warm_read_nochange": "wrn", "write_replace_process": "wrp"}
PLANTED_STAT_NS = 50_000  # R01's positive control: 50 us per stat
SHARE_FLOOR = 0.10  # R01: a stage under 10% of a path at 16k is not a target
SPREAD_RATIO = 3.0
TIMER_FLOOR_NS = 1000  # pilot: the timer steps by 100 ns at worst; a per-read median under 1 us is below what a run can time
WORTH = 2.0  # R01: an option is worth its cost at 2x or more on the path it targets
READING = {
    battery.Pattern.SUPPORT: "support",
    battery.Pattern.EVIDENCE_AGAINST: "evidence against",
    battery.Pattern.INCONCLUSIVE: "inconclusive",
    battery.Pattern.FLEET_LIMITED_BY_HANDLE: "fleet limited by the handle",
}
OUTCOME = {Outcome.SUPPORT: "support", Outcome.EVIDENCE_AGAINST: "against", Outcome.INCONCLUSIVE: "inconclusive", None: "-"}
CONFIRMATORY = ("battery", "ci")  # roles whose SQ cells feed the pattern; P4 cells (3 runs) and ci_defender never do


@dataclasses.dataclass(frozen=True)
class Table:
    name: str
    title: str
    header: tuple
    rows: list
    note: str = ""

    def block(self) -> str:
        """The table as the report holds it: marker, Markdown, marker."""
        lines = [f"<!-- table:{self.name} -->", "| " + " | ".join(self.header) + " |", "|" + "|".join(":--" for _ in self.header) + "|"]
        lines += ["| " + " | ".join(str(c) for c in row) + " |" for row in self.rows]
        lines.append(f"<!-- /table:{self.name} -->")
        return "\n".join(lines)


# ---------------------------------------------------------------------------------------------
# Loading
# ---------------------------------------------------------------------------------------------


def dataset_id(host: str) -> str:
    """The id every row of a host carries: the manifest's folder under `data/` and the dataset's own id."""
    return "real/" + next(d for h, _, d in HOSTS if h == host) + ":runs"


def check_contract() -> None:
    """`study_contract.py check` on every manifest, before anything is read; any other result than `RESULT=OK` stops the run."""
    contract = _locate_contract()
    for host, _, directory in HOSTS:
        manifest = STUDY / "data/real" / directory / "manifest.json"
        done = subprocess.run(["uv", "run", str(contract), "check", str(manifest)], capture_output=True, text=True)
        if done.returncode != 0 or "RESULT=OK" not in done.stdout:
            raise SystemExit(f"study_contract.py check {manifest} did not print RESULT=OK:\n{done.stdout}{done.stderr}")


def _locate_contract() -> Path:
    sys.path.insert(0, str(STUDY))
    import seams  # the one place that knows where the designing-tests plugin keeps study_contract.py

    found = seams.locate_contract(None)
    if found is None or not Path(found).is_file():
        raise SystemExit("study_contract.py was not found: set STUDY_CONTRACT_PY")
    return Path(found)


def load_real() -> dict[str, load.Dataset]:
    return {host: load.load_dataset(STUDY / "data/real" / directory / "manifest.json") for host, _, directory in HOSTS}


def pool(parts: dict[str, load.Dataset]) -> load.Dataset:
    """The loaded datasets as one. Only stacking: rows, the sibling tables' run indices and the cluster codes."""
    order = [parts[h] for h, _, _ in HOSTS]
    runs = {k: np.concatenate([p.runs[k] for p in order]) for k in order[0].runs}
    offsets = np.cumsum([0] + [p.runs["run_id"].size for p in order])

    def stack(table: str, index: str):
        have = [(p, o) for p, o in zip(order, offsets) if getattr(p, table) is not None]
        if not have:
            return None, None
        rows = {k: np.concatenate([getattr(p, table)[k] for p, _ in have]) for k in getattr(have[0][0], table)}
        return rows, np.concatenate([getattr(p, index) + o for p, o in have])

    stages, stage_run = stack("stages", "stage_run")
    series, series_run = stack("series", "series_run")
    attrition = {k: np.concatenate([p.attrition[k] for p in order]) for k in order[0].attrition}
    cluster = load._codes([runs[name] for name in load.CELL_KEY] + [runs["cluster_id"]])
    return load.Dataset(runs, stages, stage_run, series, series_run, cluster, attrition, "real", "real")


def coverage_table() -> dict:
    """G7's measured coverage, `(kind, sq, host, role, side) -> (sim_null, sim_effect)`, from the CSVs the runner wrote."""
    out = {}
    for scenario in ("sim_null", "sim_effect"):
        with open(COVERAGE / scenario / "coverage.csv", newline="") as handle:
            for r in csv.DictReader(handle):
                out.setdefault((r["kind"], r["sq"], r["host"], r["role"], r["side"]), {})[scenario] = float(r["measured"])
    return {k: (v["sim_null"], v["sim_effect"]) for k, v in out.items() if len(v) == 2}


# ---------------------------------------------------------------------------------------------
# Formatting
# ---------------------------------------------------------------------------------------------


def num(x: float, digits: int = 3) -> str:
    if x is None or not np.isfinite(x):
        return "-"
    return f"{x:.{digits}f}"


def ms(ns: float, digits: int = 2) -> str:
    return num(ns / 1e6, digits)


def span(lo: float, hi: float, digits: int = 3, scale: float = 1.0) -> str:
    return f"[{num(lo / scale, digits)}, {num(hi / scale, digits)}]"


def pct(x: float, digits: int = 1) -> str:
    return "-" if not np.isfinite(x) else f"{100 * x:.{digits}f}%"


class Context:
    """What every table reads: the pooled data, the battery's result, the grid's roles and G7's coverage."""

    def __init__(self, parts: dict[str, load.Dataset]):
        self.parts = parts
        self.ds = pool(parts)
        self.res = battery.run_battery(self.ds, B=B, seed=SEED)
        self.role_of = truth._roles(truth._read_grid())
        self.cov = coverage_table()
        self.os = {h: o for h, o, _ in HOSTS}
        self.index = self.ds.cells()
        self.spans = battery._span_matrix(self.ds)

    def role(self, r) -> str:
        build = "on" if r.kind == "shares" else "off"
        return self.role_of(r.host, r.path, r.nodes, r.history, build)

    def coverage(self, kind, sq, host, role, side="two_sided") -> str:
        """`null/effect`: the coverage G7 measured for this kind of interval, nominal beside it in the header."""
        key = (kind, sq, host, role, side)
        if key not in self.cov:  # a slope's role is the join of the roles of its cells: fall back to any member
            key = next((k for k in self.cov if k[:3] == (kind, sq, host) and k[4] == side and role.split("+")[0] in k[3].split("+")), key)
        pair = self.cov.get(key)
        return "-" if pair is None else f"{pair[0]:.3f}/{pair[1]:.3f}"

    def rows(self, kind=None, hosts=None, sq=None):
        return [r for r in self.res.rows if (kind is None or r.kind == kind) and (hosts is None or r.host in hosts)
                and (sq is None or r.sq == sq)]


# ---------------------------------------------------------------------------------------------
# The tables
# ---------------------------------------------------------------------------------------------


def t_provenance(cx: Context) -> Table:
    rows = []
    for host, _, directory in HOSTS:
        base = STUDY / "data/real" / directory
        manifest = json.loads((base / "manifest.json").read_text())
        entry = next(d for d in manifest["datasets"] if d["id"] == "runs")
        digest = hashlib.sha256((base / "runs.csv").read_bytes()).hexdigest()[:12]
        p = cx.parts[host]
        total = int(sum(p.attrition["n_runs"]))
        kept = int(p.attrition["n_runs"][p.attrition["reason"] == "kept"].sum())
        rows.append([dataset_id(host), host, cx.os[host], entry["origin"], entry["provenance"]["code_commit"], total, kept,
                     digest, ", ".join(entry["provenance"]["dates"].values()) if entry["provenance"]["dates"]["start"] != entry["provenance"]["dates"]["end"] else entry["provenance"]["dates"]["start"]])
    return Table("provenance", "Datasets", ("dataset", "host", "OS", "origin", "harness commit", "rows", "kept", "runs.csv sha256 (12)", "date"), rows)


def _confirmatory(cx, r) -> bool:
    return (not r.exploratory and r.outcome is not None and r.run_location != "runner_temp"
            and any(role in CONFIRMATORY for role in cx.role(r).split("+")) and r.sq in ("SQ1", "SQ2", "SQ3"))


def t_pattern(cx: Context) -> Table:
    rows = []
    groups = [(h, [h]) for h, _, _ in HOSTS] + [(f"{o} (lab + CI)", list(hs)) for o, hs in OS_GROUPS.items()] + [("all hosts", [h for h, _, _ in HOSTS])]
    for name, hosts in groups:
        read = [r for r in cx.rows(hosts=hosts) if _confirmatory(cx, r)]
        missing = [r for r in read if r.n_clusters == 0]
        count = {o: sum(r.outcome is o for r in read) for o in (Outcome.SUPPORT, Outcome.EVIDENCE_AGAINST, Outcome.INCONCLUSIVE)}
        pattern = battery.pattern_of(read)
        if pattern is battery.Pattern.SUPPORT and missing:
            pattern = battery.Pattern.INCONCLUSIVE
        ids = sorted({dataset_id(h) for h in hosts})
        rows.append([", ".join(ids), name, len(read), count[Outcome.SUPPORT], count[Outcome.EVIDENCE_AGAINST], count[Outcome.INCONCLUSIVE],
                     len(missing), READING[pattern]])
    return Table("pattern", "R01's pattern of outcomes", ("dataset", "scope", "cells read", "support", "against", "inconclusive", "of which no kept run", "pattern"), rows)


def _sq_id(r) -> str:
    where = "" if r.run_location in ("default", "workspace") else f"-{r.run_location}"
    if r.sq == "SQ3":
        return f"SQ3-{r.host}-{r.path.removeprefix('conc_')}{where}"
    return f"{r.sq}-{r.host}-{SHORT.get(r.path, r.path)}-h{r.history}{where}"


def t_sq12(cx: Context, group: str) -> Table:
    rows = []
    for host in OS_GROUPS[group]:
        for r in sorted(cx.rows("slope", [host]), key=lambda r: (r.sq, r.path, r.history)):
            if r.sq == "explore" or r.run_location == "runner_temp":
                continue
            line = r.line
            have = np.isfinite(r.point)
            rows.append([_sq_id(r), dataset_id(host), f"{host} ({cx.os[host]})", r.path, f"{r.history}x",
                         num(r.point) if have else "-", span(r.lo, r.hi) if have else "no kept run", num(r.intercept, 2),
                         num(line, 1), OUTCOME[r.outcome], f"{r.n_clusters}" + ("!" if r.low_k else ""),
                         cx.coverage("slope", r.sq, host, cx.role(r)), "yes" if r.load_sensitive else "no"])
    return Table(f"sq12_{group.lower()}", f"SQ1 and SQ2, {group}",
                 ("row", "dataset", "host", "path", "history", "b", "90% CI", "a (ln ns)", "line", "outcome", "clusters", "G7 cover null/effect (nominal 0.90)", "load-sensitive"), rows)


def t_sq3(cx: Context) -> Table:
    rows = []
    for host in LAB:
        for r in sorted(cx.rows("throughput", [host]), key=lambda r: r.path):
            role = cx.role(r)
            kept = r.n_clusters > 0
            reading = "confirmatory (16 runs)" if role == "battery" else "exploratory P4 (3 runs)"
            rows.append([_sq_id(r), dataset_id(host), f"{host} ({cx.os[host]})", r.path, reading,
                         num(r.point, 2) if kept else "-", num(r.lo, 2) if kept else "no kept run",
                         num(r.line, 0), OUTCOME[r.outcome], r.n_clusters, cx.coverage("throughput", "SQ3", host, role, "lower")])
    return Table("sq3", "SQ3: reads/s with 30 readers at 16k nodes, 10x history",
                 ("row", "dataset", "host", "path", "role", "median reads/s", "lower 95% bound (BCa)", "line", "outcome", "clusters", "G7 cover of the lower bound null/effect (nominal 0.95)"), rows)


def t_explore(cx: Context) -> Table:
    rows = []
    for host in ("macos", "ubuntu", "windows"):
        for r in sorted(cx.rows("slope", [host], "explore"), key=lambda r: (r.path, r.history, r.run_location)):
            rows.append([f"X-{host}-{r.path}-h{r.history}-{r.run_location}", dataset_id(host), host, r.path, f"{r.history}x", r.run_location,
                         num(r.point), span(r.lo, r.hi), num(r.intercept, 2), r.n_clusters, cx.coverage("slope", "explore", host, "ci_defender" if host == "windows" else "ci")])
    return Table("explore", "Exploratory slopes on the CI runners (no line is read)", ("row", "dataset", "host", "path", "history", "location", "b", "90% CI", "a (ln ns)", "clusters", "G7 cover null/effect"), rows)


def t_defender(cx: Context) -> Table:
    med = {(r.path, r.nodes, r.history, r.run_location): r for r in cx.rows("median", ["windows"])}
    rows = []
    for path in ("cold_open", "single_node_read", "warm_read_after_change"):
        for nodes in (1600, 16000):
            ws, rt = med.get((path, nodes, 1, "workspace")), med.get((path, nodes, 1, "runner_temp"))
            if ws is None or rt is None:
                continue
            rows.append([f"D-{path}-{nodes}", dataset_id("windows"), path, nodes, ms(ws.point), span(ws.lo, ws.hi, 2, 1e6), ms(rt.point), span(rt.lo, rt.hi, 2, 1e6),
                         num(rt.point / ws.point, 2), ws.n_clusters])
    return Table("defender", "Windows CI: workspace against RUNNER_TEMP (the same drive, real-time protection off in both)",
                 ("row", "dataset", "path", "nodes", "workspace ms", "95% CI", "RUNNER_TEMP ms", "95% CI", "ratio rt / ws", "clusters"), rows)


def _top(row, share_floor=SHARE_FLOOR) -> str:
    named = [(s, v, lo, hi) for s, v, lo, hi in zip(row.labels, row.point, row.lo, row.hi) if s != "unattributed" and v >= share_floor]
    named.sort(key=lambda t: -t[1])
    return "; ".join(f"{s} {pct(v, 0)} [{pct(lo, 0)}, {pct(hi, 0)}]" for s, v, lo, hi in named) or "no stage at 10% or more"


def _share_rows(cx: Context, host: str) -> tuple[list, int]:
    """The host's stage shares and the size they are read at: the battery's rows at 16k where the host has them; where
    its probes stop lower (bic-msi at 1.6k aged), the same `_share_row` at the largest size its grid names."""
    rows = [r for r in cx.res.shares if r.host == host and r.labels]
    if rows:
        return rows, battery.SHARE_NODES
    grid = [r for r in truth._read_grid() if r["host"] == host and r["build_profile"] == "on" and r["role"] in ("P1", "P2")]
    nodes = max(int(r["nodes"]) for r in grid)
    names, matrix = cx.spans
    out = []
    for path, history in sorted({(r["path"], int(r["history"])) for r in grid if int(r["nodes"]) == nodes}):
        key = ("4shares", host, path, nodes, history, "default")
        rng = [SEED, zlib.crc32("|".join(map(str, key)).encode())]
        row = battery._share_row(cx.ds, cx.index, key, {"host": host, "os": cx.os[host], "path": path}, names, matrix, B, rng)
        if row.labels:
            out.append(row)
    return out, nodes


def t_shares(cx: Context, host: str, writes: bool) -> Table:
    code = "P2" if writes else "P1"
    found, nodes = _share_rows(cx, host)
    rows = []
    for k, r in enumerate(sorted((r for r in found if r.path.startswith("write_") == writes), key=lambda r: (r.path, r.history)), 1):
        un = dict(zip(r.labels, r.point))["unattributed"]
        rows.append([f"{code}-{host}-{k:02d}", dataset_id(host), r.path, f"{r.nodes}x{r.history}", r.n_clusters, _top(r), pct(un), pct(r.closure_gap, 2),
                     cx.coverage("shares", "P1", host, code)])
    return Table(f"{code.lower()}_{host}", f"{code} exploratory: exclusive stage shares at {nodes // 1000 if nodes >= 1000 else nodes}{'k' if nodes >= 1000 else ''} nodes, {host}",
                 ("row", "dataset", "path", "nodes x history", "clusters", f"stages at {pct(SHARE_FLOOR, 0)} or more [95% CI]", "unattributed", "closure gap", "G7 cover null/effect (nominal 0.95)"), rows)


def t_spread(cx: Context) -> Table:
    """Cells of the battery whose per-run medians split into two groups far apart: the median of such a cell sits on one of them."""
    rows = []
    runs = cx.ds.runs
    for (host, path, nodes, history, build, loc), sel in cx.index.items():
        if build != "off" or sel.size < 9 or path not in battery.SQ_PATHS["SQ1"] + battery.SQ_PATHS["SQ2"]:
            continue
        v = runs["median_ns"][sel]
        lo, mid, hi = float(v.min()), float(np.median(v)), float(v.max())
        if hi / lo >= SPREAD_RATIO:
            rows.append([f"S-{host}-{SHORT[path]}-{nodes}x{history}" + ("" if loc == "default" else f"-{loc}"), dataset_id(host), path, f"{nodes}x{history}", sel.size,
                         ms(lo), ms(mid), ms(hi), f"{hi / lo:.1f}x", int(np.sum(v < mid / 2))])
    rows.sort()
    return Table("spread", f"Battery cells whose slowest run is {SPREAD_RATIO:g} times their fastest",
                 ("row", "dataset", "path", "nodes x history", "runs", "fastest ms", "median ms", "slowest ms", "slowest / fastest", "runs under half the median"), rows)


def _fixed_size(ceiling: str) -> bool:
    return figures.TODAY[ceiling] != "warm_read_nochange"


def t_p3(cx: Context, host: str) -> Table:
    rows = []
    cells = sorted({(r["path"], int(r["nodes"]), int(r["history"])) for r in truth._read_grid()
                    if r["host"] == host and r["path"].startswith("ceiling_")}, key=lambda c: (c[1], c[2], c[0]))
    for k, (path, nodes, history) in enumerate(cells, 1):
        est = figures._median_of(cx.ds, cx.res, (host, path, str(nodes), str(history), "on"), "default", None)
        ident = f"P3-{host}-{k:02d}"
        if est is None:
            rows.append([ident, dataset_id(host), path.removeprefix("ceiling_"), f"{nodes}x{history}", "no kept run", "-", "-", "-", "-", "-"])
            continue
        if _fixed_size(path):
            rows.append([ident, dataset_id(host), path.removeprefix("ceiling_"), f"{nodes}x{history}", ms(est.point, 3), span(est.lo, est.hi, 3, 1e6),
                         "fixed-size microbenchmark, not a whole-path cost", "-", "-", "-"])
            continue
        today_rows = cx.index.get((host, "warm_read_nochange", nodes, history, "off", "default"))
        today = None if today_rows is None else figures._median_of(cx.ds, cx.res, (host, "warm_read_nochange", str(nodes), str(history), "off"), "default", today_rows)
        if today is None:
            rows.append([ident, dataset_id(host), path.removeprefix("ceiling_"), f"{nodes}x{history}", ms(est.point, 3), span(est.lo, est.hi, 3, 1e6), "warm_read_nochange: no kept run", "-", "-", "-"])
            continue
        floor = est.point < TIMER_FLOOR_NS
        ratio = "unbounded: ceiling under 1 us" if floor else f"{today.point / est.point:.1f}x"
        worth = "yes" if floor or today.point / est.point >= WORTH else "no"
        rows.append([ident, dataset_id(host), path.removeprefix("ceiling_"), f"{nodes}x{history}", ms(est.point, 3), span(est.lo, est.hi, 3, 1e6),
                     "warm_read_nochange, profile-off", ms(today.point, 2), ratio, worth])
    return Table(f"p3_{host}", f"P3 exploratory: the ceilings beside today's cost, {host}",
                 ("row", "dataset", "ceiling", "nodes x history", "ceiling ms", "95% CI (3 runs)", "today's path", "today ms", "today / ceiling", "2x or more"), rows)


def _conc_levels(path: str):
    m = re.fullmatch(r"conc_(threads_t|procs_p)(\d+)_w(\d)", path)
    return m.group(1).removesuffix("_t").removesuffix("_p"), int(m.group(2)), int(m.group(3))


def t_p4(cx: Context, host: str) -> Table:
    rows = []
    cells = sorted({(r["path"], int(r["nodes"]), int(r["history"])) for r in truth._read_grid() if r["host"] == host and r["path"].startswith("conc_")},
                   key=lambda c: (_conc_levels(c[0])[0], _conc_levels(c[0])[2], _conc_levels(c[0])[1]))
    why = defaultdict(list)
    a = cx.ds.attrition
    for h, p, n, hist, reason, count in zip(a["host"], a["path"], a["nodes"], a["history"], a["reason"], a["n_runs"]):
        if h == host and reason != "kept":
            why[(p, int(n), int(hist))].append(str(reason).split(":")[0])
    for k, (path, nodes, history) in enumerate(cells, 1):
        kind, level, writer = _conc_levels(path)
        index = cx.index.get((host, path, nodes, history, "off", "default"))
        role = cx.role_of(host, path, nodes, history, "off")
        ident = f"P4-{host}-{k:02d}"
        unit = "T" if kind == "threads" else "P"
        if index is None:
            rows.append([ident, dataset_id(host), f"{unit} = {level}", "yes" if writer else "no", role, "-", "-", "-", "not measured: " + ", ".join(sorted(set(why[(path, nodes, history)])) or ["no row"])])
            continue
        values = cx.ds.runs["reads_per_s"][index]
        rng = [SEED, zlib.crc32("|".join(map(str, ("3throughput", host, path, nodes, history, "default"))).encode())]
        est = battery.throughput_bound(values, cx.ds.cluster[index], B=B, rng=rng)
        rows.append([ident, dataset_id(host), f"{unit} = {level}", "yes" if writer else "no", role, int(est.n_clusters), num(est.point, 2),
                     span(est.lo, est.hi, 2), cx.coverage("throughput", "SQ3", host, role, "lower")])
    return Table(f"p4_{host}", f"P4 exploratory: reads/s against T threads and P processes at 16k nodes, 10x history, {host}",
                 ("row", "dataset", "readers", "concurrent writer", "role", "runs", "median reads/s", "95% one-sided bounds (BCa)", "G7 cover of the lower bound null/effect (nominal 0.95)"), rows)


def _stat_ns_per_hit(cx: Context, host: str, path: str, build: str, nodes: int, history: int):
    """Per-run `load_file.stat` ns per hit and the cluster of each run, of one cell (spans are the stages' `span` rows)."""
    runs, st = cx.ds.runs, cx.ds.stages
    sel = np.flatnonzero((runs["host"] == host) & (runs["path"] == path) & (runs["build_profile"] == build)
                         & (runs["nodes"] == nodes) & (runs["history"] == history))
    pick = (st["kind"] == "span") & (st["stage"] == "load_file.stat") & np.isin(cx.ds.stage_run, sel)
    run_of = cx.ds.stage_run[pick]
    return run_of, st["exclusive_ns"][pick] / st["hits"][pick]


def _arm(cx, host, path, build, nodes, history, field="median_ns"):
    sel = cx.index.get((host, path, nodes, history, build, "default"))
    if sel is None:
        sel = np.flatnonzero((cx.ds.runs["host"] == host) & (cx.ds.runs["path"] == path) & (cx.ds.runs["build_profile"] == build)
                             & (cx.ds.runs["nodes"] == nodes) & (cx.ds.runs["history"] == history))
    return sel


def t_controls(cx: Context) -> Table:
    rows = []
    for host in LAB:
        ds_id = dataset_id(host)
        # Positive: a planted 50 us per stat must show as +50 us in the stat stage, within 5%.
        base_run, base_v = _stat_ns_per_hit(cx, host, "warm_read_nochange", "on", 1600, 10)
        plant_run, plant_v = _stat_ns_per_hit(cx, host, "control_planted_stat", "on", 1600, 10)
        base = battery.median_ci(base_v, cx.ds.cluster[base_run], B=B, rng=[SEED, 1])
        plant = battery.median_ci(plant_v, cx.ds.cluster[plant_run], B=B, rng=[SEED, 2])
        delta = plant.point - base.point
        err = delta / PLANTED_STAT_NS - 1
        rows.append([f"C1-{host}", ds_id, "positive: planted 50 us per stat", f"stat ns per hit, 1600x10: base {num(base.point / 1e3, 2)} us {span(base.lo, base.hi, 2, 1e3)}, planted {num(plant.point / 1e3, 2)} us {span(plant.lo, plant.hi, 2, 1e3)}",
                     f"recovered {num(delta / 1e3, 2)} us, {num(100 * err, 2)}% from 50 us", "within 5%", "pass" if abs(err) <= 0.05 else "FAIL", f"{base.n_rows} base, {plant.n_rows} planted"])
        # Negative: profile on against profile off, same cell, 3% in wall time (here the median of the per-run medians).
        on_i, off_i = _arm(cx, host, "control_overhead", "on", 1600, 10), _arm(cx, host, "control_overhead", "off", 1600, 10)
        on = battery.median_ci(cx.ds.runs["median_ns"][on_i], cx.ds.cluster[on_i], B=B, rng=[SEED, 3])
        off = battery.median_ci(cx.ds.runs["median_ns"][off_i], cx.ds.cluster[off_i], B=B, rng=[SEED, 4])
        ratio = on.point / off.point - 1
        rows.append([f"C2-{host}", ds_id, "negative: profile on against off", f"median ms, 1600x10: on {ms(on.point)} {span(on.lo, on.hi, 2, 1e6)}, off {ms(off.point)} {span(off.lo, off.hi, 2, 1e6)}",
                     f"on over off {num(100 * ratio, 2)}%", "3% or less", "pass" if abs(ratio) <= 0.03 else "FAIL", f"{on.n_rows} on, {off.n_rows} off"])
        # Closure: exclusive times and the unattributed time sum to the wall time, within 5%.
        cl = _arm(cx, host, "control_closure", "on", 1600, 10)
        names, matrix = cx.spans
        used = matrix[cl].sum(axis=0) > 0
        est = battery.stage_shares(matrix[cl][:, used], cx.ds.runs["wall_ns"][cl], cx.ds.cluster[cl], tuple(names[used]), B=B, rng=[SEED, 5])
        gap = est.detail["closure_gap"]
        rows.append([f"C3-{host}", ds_id, "closure", "largest per-run |exclusive / wall - 1|, 1600x10", f"{num(100 * gap, 3)}%", "5% or less", "pass" if est.detail["closure_ok"] else "FAIL", f"{est.n_rows} runs"])
    return Table("controls", "The three controls on the real data", ("row", "dataset", "control", "measured", "result", "limit", "verdict", "runs"), rows)


def t_attrition(cx: Context) -> Table:
    rows = []
    a = cx.ds.attrition
    for host, _, _ in HOSTS:
        mine = a["host"] == host
        total = int(a["n_runs"][mine].sum())
        kept = int(a["n_runs"][mine & (a["reason"] == "kept")].sum())
        why = defaultdict(lambda: [0, set()])
        for p, reason, n in zip(a["path"][mine], a["reason"][mine], a["n_runs"][mine]):
            if reason != "kept":
                why[str(reason).split(":")[0]][0] += int(n)
                why[str(reason).split(":")[0]][1].add(str(p))
        detail = "; ".join(f"{k} {v[0]} ({', '.join(sorted(v[1]))})" for k, v in sorted(why.items())) or "none"
        rows.append([dataset_id(host), host, total, kept, total - kept, detail])
    return Table("attrition", "Attrition per host: every excluded row stays in runs.csv with its reason", ("dataset", "host", "rows", "kept", "excluded", "excluded, by reason (paths)"), rows)


def t_load(cx: Context) -> Table:
    rows = []
    load_all = load.start_load(cx.ds.runs)
    for host, _, _ in HOSTS:
        mine = (cx.ds.runs["host"] == host) & (cx.ds.runs["build_profile"] == "off")
        seen = load_all[mine]
        seen = seen[np.isfinite(seen)]
        unit = "cpu_busy_pct" if host in ("bicmsi", "windows") else "load_avg_1m"
        read = [r for r in cx.rows(hosts=[host]) if r.outcome is not None and r.run_location != "runner_temp"]
        flagged = sorted(_sq_id(r) for r in read if r.load_sensitive)
        rows.append([dataset_id(host), host, unit, seen.size, num(np.median(seen), 2) if seen.size else "-", num(np.quantile(seen, 0.9), 2) if seen.size else "-",
                     num(seen.max(), 2) if seen.size else "-", len(read), len(flagged), ", ".join(flagged) or "none"])
    return Table("load", "Start load of the profile-off runs as a covariate, and the cells whose verdict depends on it",
                 ("dataset", "host", "load measure", "runs", "median", "90th percentile", "max", "cells with a verdict", "load-sensitive", "which"), rows)


def check_cells(cx: Context) -> None:
    """Every pre-specified cell of `cells_expected.csv` that the battery reads has a row: a slope per (host, path, history) of the
    SQ1 and SQ2 paths measured at two sizes or more, and a throughput row per SQ3 cell. A missing one stops the run."""
    sq_paths = battery.SQ_PATHS["SQ1"] + battery.SQ_PATHS["SQ2"]
    slopes = {(r.host, r.path, r.history) for r in cx.rows("slope") if r.run_location != "runner_temp"}
    sizes, sq3 = defaultdict(set), set()
    for r in truth._read_grid():
        if r["build_profile"] != "off":
            continue
        if r["path"] in sq_paths:
            sizes[(r["host"], r["path"], int(r["history"]))].add(r["nodes"])
        elif r["path"] in battery.SQ3_PATHS:
            sq3.add((r["host"], r["path"]))
    gone = [k for k, v in sizes.items() if len(v) >= 2 and k not in slopes]
    have = {(r.host, r.path) for r in cx.rows("throughput")}
    gone += [k for k in sq3 if k not in have]
    if gone:
        raise SystemExit(f"cells of cells_expected.csv with no row in the battery's result: {sorted(gone)}")


def regenerate(parts: dict[str, load.Dataset] | None = None) -> tuple[dict[str, Table], Context]:
    """Every table of the report, by name, and the context that built them."""
    cx = Context(parts or load_real())
    check_cells(cx)
    tables = [t_provenance(cx), t_pattern(cx)]
    tables += [t_sq12(cx, g) for g in OS_GROUPS]
    tables += [t_sq3(cx), t_explore(cx), t_defender(cx)]
    tables += [t_shares(cx, h, False) for h in LAB] + [t_shares(cx, h, True) for h in LAB]
    tables += [t_p3(cx, h) for h in LAB] + [t_p4(cx, h) for h in LAB]
    tables += [t_controls(cx), t_attrition(cx), t_load(cx), t_spread(cx)]
    return {t.name: t for t in tables}, cx


def render_tables(tables: dict[str, Table]) -> str:
    return "\n\n".join(f"### {t.title}\n\n{t.block()}" for t in tables.values()) + "\n"


def render_figures(cx: Context, out: Path = FIGURES) -> list[Path]:
    """The four planned figures over every host at once. `figures.render_all` loads one manifest; the six real ones
    repeat run ids across hosts, so the pooled dataset goes to the plot functions directly."""
    out.mkdir(parents=True, exist_ok=True)
    label = f"real: {', '.join(dataset_id(h) for h, _, _ in HOSTS)}; B = {B}, seed = {SEED}"
    written = []
    for name, plot in zip(figures.FIGURE_FILES, (figures.plot_latency_loglog, figures.plot_reads_per_second, figures.plot_stage_shares, figures.plot_option_ceilings)):
        plot(cx.ds, cx.res, label=label).savefig(out / name, dpi=130)
        written.append(out / name)
    return written


# ---------------------------------------------------------------------------------------------
# The check
# ---------------------------------------------------------------------------------------------

BLOCK = re.compile(r"<!-- table:(?P<name>[\w]+) -->\n(?P<body>.*?)\n<!-- /table:(?P=name) -->", re.S)


def check_report(report: str, tables: dict[str, Table]) -> list[str]:
    """Each difference between the report's table blocks and a fresh run, one line each; empty when they agree.

    No tolerance: a block is the same text or it is not. A table of the report that the script does not
    make, a table the report lacks, and a row without a dataset id are differences too.
    """
    found = {m["name"]: m.group(0) for m in BLOCK.finditer(report)}
    problems = [f"the report has no table {name}" for name in tables if name not in found]
    problems += [f"the report holds table {name}, which the datasets do not make" for name in found if name not in tables]
    for name, table in tables.items():
        if name not in found:
            continue
        if any(not any(str(c).startswith("real/") for c in row[:2]) for row in table.rows):
            problems.append(f"table {name}: a row has no dataset id")
        have, want = found[name].splitlines(), table.block().splitlines()
        if have == want:
            continue
        for k, (a, b) in enumerate(zip(have, want)):
            if a != b:
                problems.append(f"table {name}, line {k}:\n  report: {a}\n  datasets: {b}")
                break
        else:
            problems.append(f"table {name}: the report has {len(have)} lines, the datasets {len(want)}")
    return problems


def main(argv=None) -> int:
    """Print the findings tables and write the figures, or, with --check, compare the report to the datasets."""
    parser = argparse.ArgumentParser(prog="regenerate_findings.py", description=main.__doc__)
    parser.add_argument("--check", action="store_true", help="compare the report's tables to a fresh run; exit code only")
    parser.add_argument("--report", type=Path, default=REPORT)
    parser.add_argument("--no-figures", action="store_true", help="do not write study/figures/real/")
    args = parser.parse_args(argv)
    start = time.perf_counter()
    check_contract()
    tables, cx = regenerate()
    if args.check:
        problems = check_report(args.report.read_text(encoding="utf-8"), tables)
        for line in problems:
            print(line, file=sys.stderr)
        print(f"{len(tables)} tables, {len(problems)} differences, {time.perf_counter() - start:.1f} s", file=sys.stderr)
        return 1 if problems else 0
    print(render_tables(tables))
    if not args.no_figures:
        for path in render_figures(cx):
            print(path, file=sys.stderr)
    print(f"{len(tables)} tables in {time.perf_counter() - start:.1f} s", file=sys.stderr)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
