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
    """The loaded datasets as one. Only stacking: rows (run ids prefixed with the host), the sibling tables' run indices and the cluster codes."""
    order = [parts[h] for h, _, _ in HOSTS]
    runs = {k: np.concatenate([p.runs[k] for p in order]) for k in order[0].runs}
    # run ids repeat across the lab hosts (`on-00001-00` on each): prefix them with the host so they are unique again.
    runs["run_id"] = np.concatenate([np.char.add(f"{h}:", p.runs["run_id"]) for (h, _, _), p in zip(HOSTS, order)])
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


def tm(ns: float) -> str:
    """A time with its unit, three significant figures."""
    if not np.isfinite(ns):
        return "-"
    for unit, scale in (("ns", 1.0), ("us", 1e3), ("ms", 1e6), ("s", 1e9)):
        if abs(ns) < scale * 1000 or unit == "s":
            return f"{ns / scale:.3g} {unit}"


NO_RATE = "0 in-window reads: not a rate"  # every run's in-window count is 0 (see the report, finding F1)


def pct(x: float, digits: int = 1) -> str:
    return "-" if not np.isfinite(x) else f"{100 * x:.{digits}f}%"


class Context:
    """What every table reads: the pooled data, the battery's result, the grid's roles and G7's coverage."""

    def __init__(self, parts: dict[str, load.Dataset]):
        self.parts = parts
        self.ds = pool(parts)
        self.res = battery.run_battery(self.ds, B=B, seed=SEED)
        self.role_of = truth._roles(load.read_expected())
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


def _no_reads(cx: Context, host: str, path: str, nodes: int, history: int) -> bool:
    """Whether every kept run of a throughput cell completed no read inside its window."""
    sel = cx.index.get((host, path, nodes, history, "off", "default"))
    return sel is not None and sel.size > 0 and bool(np.all(cx.ds.runs["reads_completed"][sel] == 0))


def t_sq3(cx: Context) -> Table:
    rows = []
    for host in LAB:
        for r in sorted(cx.rows("throughput", [host]), key=lambda r: r.path):
            role = cx.role(r)
            kept = r.n_clusters > 0
            reading = "confirmatory (16 runs)" if role == "battery" else "exploratory P4 (3 runs)"
            zero = kept and _no_reads(cx, host, r.path, r.nodes, r.history)
            if zero:
                cells = [NO_RATE, "-", "-"]
            elif kept:
                cells = [num(r.point, 2), num(r.lo, 2), num(r.hi, 2)]
            else:
                cells = ["-", "no kept run", "-"]
            rows.append([_sq_id(r), dataset_id(host), f"{host} ({cx.os[host]})", r.path, reading, *cells,
                         num(r.line, 0), OUTCOME[r.outcome], r.n_clusters, "-" if zero or not kept else cx.coverage("throughput", "SQ3", host, role, "lower")])
    return Table("sq3", "SQ3: reads/s with 30 readers at 16k nodes, 10x history",
                 ("row", "dataset", "host", "path", "role", "median reads/s", "lower 95% bound (BCa)", "upper 95% bound (BCa)", "line", "outcome", "clusters",
                  "G7 cover of the lower bound null/effect (nominal 0.95)"), rows)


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
    grid = [r for r in load.read_expected() if r["host"] == host and r["build_profile"] == "on" and r["role"] in ("P1", "P2")]
    nodes = max(int(r["nodes"]) for r in grid)
    names, matrix = cx.spans
    out = []
    for path, history in sorted({(r["path"], int(r["history"])) for r in grid if int(r["nodes"]) == nodes}):
        row = battery.share_row(cx.ds, cx.index, names, matrix, host, path, nodes, history, B=B, seed=SEED)
        if row.labels:
            out.append(row)
    return out, nodes


def t_shares(cx: Context, host: str, writes: bool) -> Table:
    code = "P2" if writes else "P1"
    found, nodes = _share_rows(cx, host)
    rows = []
    for r in sorted((r for r in found if r.path.startswith("write_") == writes), key=lambda r: (r.path, r.history)):
        un = dict(zip(r.labels, r.point))["unattributed"]
        rows.append([f"{code}-{host}-{r.path}-{r.nodes}x{r.history}", dataset_id(host), r.path, f"{r.nodes}x{r.history}", r.n_clusters, _top(r), pct(un), pct(r.closure_gap, 2),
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
    cells = sorted({(r["path"], int(r["nodes"]), int(r["history"])) for r in load.read_expected()
                    if r["host"] == host and r["path"].startswith("ceiling_")}, key=lambda c: (c[1], c[2], c[0]))
    for path, nodes, history in cells:
        name = path.removeprefix("ceiling_")
        ident = f"P3-{host}-{name}-{nodes}x{history}"
        est = figures._median_of(cx.ds, cx.res, (host, path, str(nodes), str(history), "on"), "default", None)
        if est is None:
            rows.append([ident, dataset_id(host), name, f"{nodes}x{history}", "no kept run", "-", "-", "-", "-", "-"])
            continue
        head = [ident, dataset_id(host), name, f"{nodes}x{history}", tm(est.point), f"[{tm(est.lo)}, {tm(est.hi)}]"]
        if _fixed_size(path):
            rows.append([*head, "fixed-size microbenchmark, not a whole-path cost", "-", "-", "-"])
            continue
        today_rows = cx.index.get((host, "warm_read_nochange", nodes, history, "off", "default"))
        today = None if today_rows is None else figures._median_of(cx.ds, cx.res, (host, "warm_read_nochange", str(nodes), str(history), "off"), "default", today_rows)
        if today is None:
            rows.append([*head, "warm_read_nochange: no kept run", "-", "-", "-"])
        elif name == "read_no_revalidate":  # a per-iteration value of tens of ns: not compared (hypothesis in the report, not a timer limit)
            rows.append([*head, "warm_read_nochange, profile-off", tm(today.point), "not compared", "-"])
        else:
            ratio = today.point / est.point
            rows.append([*head, "warm_read_nochange, profile-off", tm(today.point), f"{ratio:.1f}x", "yes" if ratio >= WORTH else "no"])
    return Table(f"p3_{host}", f"P3 exploratory: the ceilings beside today's cost, {host}",
                 ("row", "dataset", "ceiling", "nodes x history", "ceiling (per iteration)", "95% CI (3 runs)", "today's path", "today", "today / ceiling", "2x or more"), rows)


def _conc_levels(path: str):
    m = re.fullmatch(r"conc_(threads_t|procs_p)(\d+)_w(\d)", path)
    return m.group(1).removesuffix("_t").removesuffix("_p"), int(m.group(2)), int(m.group(3))


def t_p4(cx: Context, host: str) -> Table:
    rows = []
    cells = sorted({(r["path"], int(r["nodes"]), int(r["history"])) for r in load.read_expected() if r["host"] == host and r["path"].startswith("conc_")},
                   key=lambda c: (_conc_levels(c[0])[0], _conc_levels(c[0])[2], _conc_levels(c[0])[1]))
    why = defaultdict(list)
    a = cx.ds.attrition
    for h, p, n, hist, reason in zip(a["host"], a["path"], a["nodes"], a["history"], a["reason"]):
        if h == host and reason != "kept":
            why[(p, int(n), int(hist))].append(str(reason).split(":")[0])
    for path, nodes, history in cells:
        kind, level, writer = _conc_levels(path)
        index = cx.index.get((host, path, nodes, history, "off", "default"))
        role = cx.role_of(host, path, nodes, history, "off")
        ident = f"P4-{host}-{path.removeprefix('conc_')}-{nodes}x{history}"
        unit = "T" if kind == "threads" else "P"
        lead = [ident, dataset_id(host), f"{unit} = {level}", "yes" if writer else "no", role]
        if index is None:
            rows.append([*lead, "-", "-", "-", "not measured: " + ", ".join(sorted(set(why[(path, nodes, history)])) or ["no row"])])
            continue
        values = cx.ds.runs["reads_per_s"][index]
        rng = [SEED, zlib.crc32("|".join(map(str, ("3throughput", host, path, nodes, history, "default"))).encode())]
        est = battery.throughput_bound(values, cx.ds.cluster[index], B=B, rng=rng)
        if _no_reads(cx, host, path, nodes, history):
            rows.append([*lead, int(est.n_clusters), NO_RATE, "-", "-"])
        else:
            rows.append([*lead, int(est.n_clusters), num(est.point, 2), span(est.lo, est.hi, 2), cx.coverage("throughput", "SQ3", host, role, "lower")])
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
    for r in load.read_expected():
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


REVALIDATION = ("load_file.stat", "sync_kind", "entries.revalidate")  # the cache's revalidation stages (cache.rs)
ALL_SIX = "real/*:runs (all six)"


def _conf_rows(cx: Context) -> list:
    return [r for r in cx.rows() if _confirmatory(cx, r)]


def _leaders(cx: Context, host: str) -> list:
    """For each of the host's P1 and P2 shares: (code, path, leading stage, its share), the leader being the largest named stage."""
    out = []
    for r in _share_rows(cx, host)[0]:
        named = [(v, s) for s, v in zip(r.labels, r.point) if s != "unattributed"]
        share, stage = max(named)
        out.append(("P2" if r.path.startswith("write_") else "P1", r.path, stage, float(share)))
    return out


def _range(rows, key, fmt="{:.2f}"):
    lo, hi = min(rows, key=key), max(rows, key=key)
    return f"{fmt.format(key(lo))} ({_sq_id(lo)}) to {fmt.format(key(hi))} ({_sq_id(hi)})"


def t_headline(cx: Context) -> Table:
    read = _conf_rows(cx)
    lab, ci = [r for r in read if r.host in LAB], [r for r in read if r.host not in LAB]
    count = lambda rows, o: sum(r.outcome is o for r in rows)
    rows = [
        ["H01", ALL_SIX, "cells read (SQ1, SQ2, SQ3, confirmatory)", f"{len(read)} = {len(lab)} lab + {len(ci)} CI"],
        ["H02", ALL_SIX, "support / evidence against / inconclusive", f"{count(read, Outcome.SUPPORT)} / {count(read, Outcome.EVIDENCE_AGAINST)} / {count(read, Outcome.INCONCLUSIVE)}"],
        ["H03", ALL_SIX, "inconclusive cells", ", ".join(_sq_id(r) for r in read if r.outcome is Outcome.INCONCLUSIVE) or "none"],
    ]
    for code, label, paths in (("H04", "SQ1 single_node_read", ("single_node_read",)), ("H05", "SQ2 warm_read_nochange", ("warm_read_nochange",)),
                               ("H06", "SQ2 write_replace_process", ("write_replace_process",))):
        mine = [r for r in read if r.path in paths and np.isfinite(r.point)]
        rows.append([code, ALL_SIX, f"b of {label}, lowest to highest over hosts and history levels",
                     f"{_range(mine, lambda r: r.point)}; {sum(r.outcome is Outcome.EVIDENCE_AGAINST for r in mine)} of {len(mine)} cells against"])
    sq3 = [r for r in cx.rows("throughput", LAB) if r.n_clusters > 0 and not _no_reads(cx, r.host, r.path, r.nodes, r.history)]
    best = max(sq3, key=lambda r: r.point)
    worst = min(sq3, key=lambda r: r.point)
    rows.append(["H07", ALL_SIX, "SQ3 median reads/s, best and lowest readable cell",
                 f"{best.point:.1f} ({_sq_id(best)}), {best.line / best.point:.0f}x short of the line; {worst.point:.2f} ({_sq_id(worst)}), {worst.line / worst.point:.0f}x short"])
    zero = [_sq_id(r) for r in cx.rows("throughput", LAB) if r.n_clusters > 0 and _no_reads(cx, r.host, r.path, r.nodes, r.history)]
    rows.append(["H08", ALL_SIX, "SQ3 cells with no in-window read (no rate)", ", ".join(zero) or "none"])
    for k, host in enumerate(LAB):
        lead = _leaders(cx, host)
        part = []
        for code in ("P1", "P2"):
            mine = [t for t in lead if t[0] == code]
            part.append(f"{code}: {sum(t[2] in REVALIDATION for t in mine)} of {len(mine)} paths led by a revalidation stage")
        other = [f"{t[1]} ({t[2]} {pct(t[3], 0)})" for t in lead if t[2] not in REVALIDATION]
        rows.append([f"H{9 + k:02d}", dataset_id(host), f"exploratory stage leaders, {host}, 3 runs, not span-corrected", "; ".join(part) + "; led by another stage: " + ("; ".join(other) or "none")])
    return Table("headline", "Headline numbers", ("row", "dataset", "quantity", "value"), rows)


def t_observations(cx: Context) -> Table:
    read = _conf_rows(cx)
    slopes = [r for r in read if r.sq in ("SQ1", "SQ2") and np.isfinite(r.point)]
    sq3 = [r for r in cx.rows("throughput", LAB) if r.n_clusters > 0 and not _no_reads(cx, r.host, r.path, r.nodes, r.history)]
    best, worst = max(sq3, key=lambda r: r.point), min(sq3, key=lambda r: r.point)
    runs = cx.ds.runs
    rows = []
    rows.append(["O01", ALL_SIX, "SQ1 and SQ2 slope b", "about 1 today (R01); line 0.1", f"{_range(slopes, lambda r: r.point)}; every cell against",
                 "Cost follows the campaign's size, not what the call touches, on every OS and history level read."])
    rows.append(["O02", ALL_SIX, "SQ3 reads/s, 30 readers", "about 66 at 1.6k (R01); line 300",
                 f"best readable cell {best.point:.1f} ({_sq_id(best)}), {best.line / best.point:.0f}x short; lowest {worst.point:.2f} ({_sq_id(worst)}), {worst.line / worst.point:.0f}x short",
                 "No readable cell comes near the line. bic-msi's cell yields no rate (O08)."])
    # the P2 observation
    for host in ("mac", "dlb2"):
        lead = [t for t in _leaders(cx, host) if t[0] == "P2"]
        stages = sorted({s for r in _share_rows(cx, host)[0] if r.path.startswith("write_") for s, v in zip(r.labels, r.point) if s != "unattributed" and v >= SHARE_FLOOR and s not in REVALIDATION})
        rows.append([f"O03-{host}", dataset_id(host), f"P2 (exploratory) write stages, {host}", "S1 clone, tree_rev, double encode may matter (R01)",
                     f"{sum(t[2] in REVALIDATION for t in lead)} of {len(lead)} write paths led by a revalidation stage; other stages at {pct(SHARE_FLOOR, 0)} or more: {', '.join(stages) or 'none'}",
                     "On 3-run shares a write pays the revalidation first. That options aimed at the write's own stages gain little is a hypothesis for the architecture report."])
    # P4
    def p4(host, kind, level, writer=0):
        sel = cx.index.get((host, f"conc_{kind}_{'t' if kind == 'threads' else 'p'}{level}_w{writer}", 16000, 10, "off", "default"))
        return None if sel is None else float(np.median(runs["reads_per_s"][sel]))
    mac1, mac4, mac16 = (p4("mac", "procs", n) for n in (1, 4, 16))
    d1, d30 = p4("dlb2", "procs", 1), p4("dlb2", "procs", 30)
    t = {h: (p4(h, "threads", 1), p4(h, "threads", 30)) for h in ("mac", "dlb2")}
    rows.append(["O04", dataset_id("mac") + ", " + dataset_id("dlb2"), "P4 (exploratory) reads/s, no writer", "T and P both scale if I/O is the limit",
                 f"threads T=1 to 30: mac {t['mac'][0]:.2f} to {t['mac'][1]:.2f}, dlb2 {t['dlb2'][0]:.2f} to {t['dlb2'][1]:.2f}; processes: mac P=1, 4, 16: {mac1:.2f}, {mac4:.2f}, {mac16:.2f} (P=4 is {mac4 / mac1:.1f}x P=1, P=16 below P=4); dlb2 P=1 to 30: {d1:.2f} to {d30:.2f}",
                 "Hypothesis (3 runs each): on one handle the readers contend (S2/S13). More processes help on dlb2, and on the Mac up to P=4 only."])
    # P3
    ratios = []
    for host in ("mac", "dlb2"):
        for ceiling in ("list_only", "list_stat_nodes"):
            for nodes in (1600, 16000):
                e = figures._median_of(cx.ds, cx.res, (host, f"ceiling_{ceiling}", str(nodes), "10", "on"), "default", None)
                today = cx.index.get((host, "warm_read_nochange", nodes, 10, "off", "default"))
                today = None if today is None else figures._median_of(cx.ds, cx.res, (host, "warm_read_nochange", str(nodes), "10", "off"), "default", today)
                if e is not None and today is not None:
                    ratios.append(today.point / e.point)
    rows.append(["O05", dataset_id("mac") + ", " + dataset_id("dlb2"), "P3 (exploratory) list-only and list-plus-node-stat ceilings", "2x or more is worth a cost (R01)",
                 f"{min(ratios):.1f}x to {max(ratios):.1f}x under today's warm read, mac and dlb2, 1.6k and 16k at 10x history",
                 "Option A's ceilings clear 2x on these hosts; 3-run intervals cover far under 0.95 (K11), so only a wide margin is read."])
    # bic-msi spread
    spread = [r for r in t_spread(cx).rows if r[1] == dataset_id("bicmsi")]
    two = [r[0] for r in spread if r[-1] > 0]
    rows.append(["O06", dataset_id("bicmsi"), "bic-msi battery cells with slowest run 3x the fastest", "one mode per cell",
                 f"{len(spread)} cells, slowest/fastest up to {max(float(r[-2].rstrip('x')) for r in spread):.1f}x; two groups of runs in {', '.join(two) or 'none'}; the others a fast group with slow outliers",
                 "b at 10x history is not stable on this host. A scan cache of the antivirus stack is an unmeasured hypothesis."])
    # read_no_revalidate
    vals = {}
    for host in LAB:
        v = [figures._median_of(cx.ds, cx.res, (host, "ceiling_read_no_revalidate", str(n), "10", "on"), "default", None) for n in (1600, 16000)]
        v = [e.point for e in v if e is not None]
        if v:
            vals[host] = f"{host} {tm(min(v))} to {tm(max(v))}"
    rows.append(["O07", ALL_SIX, "P3 (exploratory) read_no_revalidate, per-iteration median", "option B's ceiling", "; ".join(vals.values()),
                 "A value of tens of ns may mean the cell does not exercise what a read pays for. This is a hypothesis about the cell, to check before option B is weighed on it."])
    # F1 evidence
    sel = cx.index.get(("bicmsi", "conc_procs_p30_w0", 16000, 10, "off", "default"))
    per_run = np.bincount(cx.ds.series_run, minlength=runs["run_id"].size)[sel]
    win = runs["window_ns"][sel] / 1e9
    rows.append(["O08", dataset_id("bicmsi"), "bic-msi conc_procs_p30_w0: window and in-window reads", "a 30 s window with reads inside it",
                 f"{int(np.median(per_run))} one-second rows per run; measured window {win.min():.0f} to {win.max():.0f} s; in-window reads {int(runs['reads_completed'][sel].sum())} over {sel.size} runs",
                 "Every in-window count is 0: one read outlasts the window. The overshoot is the last read running to completion; reads finishing after the window are late reads, which runs.csv does not record. Not a rate (finding F1)."])
    # F9
    pairs = []
    for lab_host, ci_host in (("mac", "macos"), ("dlb2", "ubuntu"), ("bicmsi", "windows")):
        a = next(r for r in cx.rows("slope", [lab_host], "SQ1") if r.history == 1 and r.run_location == "default")
        b = next(r for r in cx.rows("slope", [ci_host], "SQ1") if r.history == 1 and r.run_location in ("default", "workspace"))
        overlap = max(a.lo, b.lo) <= min(a.hi, b.hi)
        pairs.append(f"{lab_host} {a.point:.3f} {span(a.lo, a.hi)} against {ci_host} {b.point:.3f} {span(b.lo, b.hi)}: {'overlap' if overlap else 'no overlap'}")
    rows.append(["O09", ALL_SIX, "SQ1 b at 1x history, lab host against its CI runner", "the same OS agrees", "; ".join(pairs),
                 "Open question: the host, its hardware, the antivirus stack (unmeasured), or the 3-size CI slope. No cause is claimed."])
    return Table("observations", "Observations", ("row", "dataset", "signal", "baseline / expected", "observed", "interpretation"), rows)



def regenerate(parts: dict[str, load.Dataset] | None = None) -> tuple[dict[str, Table], Context]:
    """Every table of the report, by name, and the context that built them."""
    cx = Context(parts or load_real())
    check_cells(cx)
    tables = [t_provenance(cx), t_pattern(cx)]
    tables += [t_sq12(cx, g) for g in OS_GROUPS]
    tables += [t_sq3(cx), t_explore(cx), t_defender(cx)]
    tables += [t_shares(cx, h, False) for h in LAB] + [t_shares(cx, h, True) for h in LAB]
    tables += [t_p3(cx, h) for h in LAB] + [t_p4(cx, h) for h in LAB]
    tables += [t_controls(cx), t_attrition(cx), t_load(cx), t_spread(cx), t_headline(cx), t_observations(cx)]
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
# Sections whose prose carries no number of its own: every figure there is read from a generated block by its row id.
NUMBER_FREE = ("## Headline", "## Contradictions and surprises", "## Steering questions")
IDENT = re.compile(r"\b[A-Za-z][\w:.*-]*\d[\w:.*-]*\b|\b\d+x\b|^\s*\d+\.\s|`[^`]*`", re.M)
NUMBER = re.compile(r"(?<![\w-])\d+(?:[.,]\d+)?%?(?![\w-])")


def key_metric(tables: dict[str, Table]) -> str:
    row = next(r for r in tables["pattern"].rows if r[1] == "all hosts")
    return f"cells reading support against their line: {row[3]} of {row[2]} (prior: N/A, delta: N/A)"


def check_report(report: str, tables: dict[str, Table]) -> list[str]:
    """Each difference between the report and a fresh run, one line each; empty when they agree.

    No tolerance: a block is the same text or it is not. A table of the report that the script does not
    make, a table the report lacks, a block name that appears twice, a row without a dataset id, a front-matter
    key-metric that is not the fresh one and a number written in prose in a section that must hold none
    are differences too.
    """
    seen = [m["name"] for m in BLOCK.finditer(report)]
    found = {m["name"]: m.group(0) for m in BLOCK.finditer(report)}
    problems = [f"table {name} appears {seen.count(name)} times" for name in sorted(set(seen)) if seen.count(name) > 1]
    problems += [f"the report has no table {name}" for name in tables if name not in found]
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
    if f"key-metric: {key_metric(tables)}" not in report:
        problems.append(f"front matter: key-metric is not `{key_metric(tables)}`")
    bare = BLOCK.sub("", report)
    for heading in NUMBER_FREE:
        start = bare.find("\n" + heading)
        if start < 0:
            problems.append(f"the report has no section {heading}")
            continue
        end = bare.find("\n## ", start + 1)
        text = IDENT.sub(" ", bare[start:end if end > 0 else None])
        problems += [f"section {heading}: the number {m.group(0)} is written in prose; cite a generated row instead" for m in NUMBER.finditer(text)]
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
