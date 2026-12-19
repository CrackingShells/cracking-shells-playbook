"""The known-truth run (G7): the real analysis on simulated datasets with planted truth.

Each simulation draws a contract-shaped dataset from `simulate` at the pilot's spread, loads it
through `load.from_columns` (the entry the real data use), runs `battery.run_battery` and asks of
every interval whether it holds the value the simulator planted. Over many simulations that gives
the coverage of each kind of interval and the rate of each outcome pattern, each with its Monte
Carlo error, on the scenario where H0 is true (`sim_null`) and the one where H1 is true
(`sim_effect`); `sim_robust` (log-normal noise with run-level drift, which the fitted model does not
generate) is run once and reported, never gated.

The truth of an interval is derived here from `planted.json` alone, with the textbook formulas of
the model the simulator documents; nothing is taken from the simulator's internals, and the
simulator imports nothing from the estimators.

What coverage means, per kind of interval (the gate is `threshold`, 93% by default):

* slope (SQ1, SQ2, exploratory): the interval is a 90% two-sided one, and a verdict reads each end
  as a 95% one-sided bound, so each bound must hold the planted b with probability >= `threshold`;
  the two-sided coverage (about 90% by construction) is reported and not gated;
* throughput (SQ3): the same, two one-sided 95% bounds on the planted reads per second;
* median latency and stage shares: 95% two-sided intervals, gated as such.

Coverage is pooled over the cells of a group (kind, SQ, host, side) and over the simulations; a
cell the analysis did not estimate counts as a miss. The Monte Carlo error is the binomial one on
the pooled count: cells of one group carry independent noise, so the pooled draws are independent.
"""

from __future__ import annotations

import argparse
import csv
import json
import os
import re
import sys
import time
from concurrent.futures import ProcessPoolExecutor
from dataclasses import dataclass, field
from pathlib import Path

import numpy as np

from rdm_analysis import battery, load, simulate

STUDY = Path(__file__).resolve().parents[2] / "study"
SCENARIOS = ("sim_null", "sim_effect")
ROBUST = "sim_robust"
THRESHOLD = 0.93
SIDES = ("two_sided", "lower", "upper")
GATED_SIDES = {"slope": ("lower", "upper"), "throughput": ("lower", "upper"), "median": ("two_sided",), "shares": ("two_sided",)}
LAB_HOSTS = ("mac", "dlb2", "bicmsi")
GATED_ROLES = ("battery",)  # the confirmatory battery (g7_gate_scope, manifest evolution log): SQ1 to SQ3 on the lab hosts' battery cells
MC_SIGMAS = 2.0  # a group fails when coverage + MC_SIGMAS x its Monte Carlo error is below the threshold
_PILOT_ENTRY = "pilot_spread:"
_UPPER_LIMIT = re.compile(r"upper 95% limit ([0-9.]+)")


@dataclass(frozen=True)
class Rate:
    """A proportion, its binomial Monte Carlo error and the number of draws it rests on."""

    rate: float
    mc_error: float
    n: int


@dataclass(frozen=True)
class Coverage:
    """How often one group of intervals held the planted value (`side` is which end, or both)."""

    kind: str  # slope, throughput, median or shares
    sq: str  # SQ1, SQ2, SQ3, explore, or P1 for the stage shares
    host: str
    role: str  # the grid's role of the cells: battery, P1, P4, ci, ... (`cells_expected.csv`)
    side: str  # two_sided, lower or upper
    gated: bool
    covered: int
    n: int
    rate: float
    mc_error: float


@dataclass(frozen=True)
class ScenarioReport:
    scenario: str
    sims: int  # simulations that ran through the analysis
    expected_pattern: str  # the pattern of the planted truth: support (H1) or evidence_against (H0)
    coverage: list[Coverage]
    outcome_rates: dict[tuple[str, str], Rate]  # (sq, outcome) over the cells of that SQ that have a line
    pattern_rates: dict[str, Rate]  # pattern of the lab hosts (the confirmatory battery), over the simulations
    all_pattern_rates: dict[str, Rate]  # pattern of every host, CI included
    host_pattern_rates: dict[str, dict[str, Rate]]
    errors: list[str]  # a simulation the analysis could not read: each one is a failure
    seconds: float


@dataclass(frozen=True)
class TruthResult:
    spread: float
    threshold: float
    scenarios: dict[str, ScenarioReport]
    robustness: ScenarioReport | None
    failures: list[str] = field(default_factory=list)
    marginal: list[str] = field(default_factory=list)  # gated groups below the threshold but within their Monte Carlo error: reported, not failed

    @property
    def ok(self) -> bool:
        return not self.failures


def coverage_with_mc_error(hits: np.ndarray) -> tuple[float, float]:
    """Proportion of True in `hits` and its binomial Monte Carlo error, `sqrt(p (1 - p) / n)`."""
    hits = np.asarray(hits, dtype=bool).ravel()
    if hits.size == 0:
        return float("nan"), float("nan")
    p = float(hits.mean())
    return p, float(np.sqrt(p * (1.0 - p) / hits.size))


def pattern_rates(patterns) -> dict[str, Rate]:
    """The rate of each outcome pattern over simulations, each with its Monte Carlo error."""
    patterns = list(patterns)
    out = {}
    for value in sorted(set(patterns) | {p.value for p in battery.Pattern}):
        rate, error = coverage_with_mc_error(np.array([p == value for p in patterns]))
        out[value] = Rate(rate, error, len(patterns))
    return out


def pilot_spread(manifest: str | Path | None = None) -> float:
    """The spread the pilot recorded: the largest upper 95% limit over the manifest's `pilot_spread` entries.

    The entry is prose in the evolution log, so it is read with a pattern. The largest limit is the
    conservative one (R01 sizes on the upper limit, never the observed value).
    """
    path = Path(manifest) if manifest else STUDY / "manifest.json"
    entries = [e["change"] for e in json.loads(path.read_text())["evolution_log"] if str(e.get("change", "")).startswith(_PILOT_ENTRY)]
    if not entries:
        raise ValueError(f"{path.name}: the evolution log has no '{_PILOT_ENTRY}' entry")
    limits = [float(m) for entry in entries for m in _UPPER_LIMIT.findall(entry)]
    if not limits:
        raise ValueError(f"{path.name}: the pilot_spread entries name no 'upper 95% limit'")
    return max(limits)


# ---------------------------------------------------------------------------------------------
# What each interval should hold
# ---------------------------------------------------------------------------------------------


def _row_truth(spec: dict, kind, host, path, history, nodes) -> float:
    """The planted value of one cell row (`planted.json` and the model of `simulate`)."""
    if kind == "slope":
        return float(spec["slope"]["by_path"][path])
    if kind == "throughput":
        return float(spec["reads_per_s"][path]) / float(spec["host_factor"][host])
    files = int(nodes) * int(spec["files_per_node"][str(int(history))])
    return (float(spec["base_ns"][path]) * float(spec["host_factor"][host])
            * (files / float(spec["ref_files"])) ** float(spec["slope"]["by_path"][path]))


def _share_truth(spec: dict, path, stage) -> float:
    if stage == "unattributed":
        return 1.0 - float(spec["closure"])
    return float(spec["stage_shares"][path].get(stage, 0.0)) if stage else float("nan")


def _read_grid() -> list[dict]:
    with open(STUDY / "cells_expected.csv", newline="") as handle:
        return list(csv.DictReader(handle))


def _roles(grid: list[dict]):
    """`role_of(host, path, nodes, history, build)`: the role of a cell row; nodes 0 asks for a slope's, the role its cells share."""
    cells = {(r["host"], r["path"], r["nodes"], r["history"], r["build_profile"]): r["role"] for r in grid}
    slopes: dict[tuple, set] = {}
    for (host, path, _, history, build), role in cells.items():
        slopes.setdefault((host, path, history, build), set()).add(role)

    def role_of(host, path, nodes, history, build):
        if str(nodes) == "0":
            return "+".join(sorted(slopes.get((host, path, str(history), build), {""})))
        return cells.get((host, path, str(nodes), str(history), build), "")

    return role_of


def _expected_groups(grid: list[dict]) -> set[tuple]:
    """The (kind, sq, host, role) groups the grid says the battery must estimate, derived from the grid alone."""
    role_of = _roles(grid)
    sq_of = {path: sq for sq, paths in battery.SQ_PATHS.items() for path in paths}
    out, levels = set(), {}
    for r in grid:
        host, path, nodes, history, build = r["host"], r["path"], r["nodes"], r["history"], r["build_profile"]
        if build == "off" and (path in sq_of or path in battery.EXPLORATORY_PATHS):
            sq = sq_of.get(path, "explore")
            out.add(("median", sq, host, r["role"]))
            levels.setdefault((host, path, history), set()).add(nodes)
        elif build == "off" and path in battery.SQ3_PATHS:
            out.add(("throughput", "SQ3", host, r["role"]))
        elif build == "on" and nodes == str(battery.SHARE_NODES) and not path.startswith(("control", "ceiling")):
            out.add(("shares", "P1", host, r["role"]))
    for (host, path, history), nodes in levels.items():
        if len(nodes) >= 2:
            out.add(("slope", sq_of.get(path, "explore"), host, role_of(host, path, 0, history, "off")))
    return out


@dataclass
class _Frame:
    """The intervals of one scenario, fixed by the first simulation read: identity, truth, hits so far."""

    ident: dict[str, np.ndarray]
    truth: np.ndarray
    kind: np.ndarray
    sq: np.ndarray
    host: np.ndarray
    role: np.ndarray
    lower: list = field(default_factory=list)  # one bool row per simulation: planted >= lo
    upper: list = field(default_factory=list)  # planted <= hi


def _frame_of(spec: dict, cols: dict, shares: dict) -> _Frame:
    n_cells, n_shares = len(cols["kind"]), len(shares["stage"])
    ident = {name: np.concatenate([cols[name].astype(str), np.full(n_shares, "")]) for name in ("kind", "host", "path", "history", "nodes", "run_location")}
    ident["kind"][n_cells:] = "shares"
    ident["stage"] = np.concatenate([np.full(n_cells, ""), shares["stage"].astype(str)])
    ident["path"][n_cells:] = shares["path"].astype(str)
    ident["host"][n_cells:] = shares["host"].astype(str)
    ident["history"][n_cells:] = shares["history"].astype(str)
    ident["nodes"][n_cells:] = shares["nodes"].astype(str)
    ident["run_location"][n_cells:] = shares["run_location"].astype(str)
    truth = np.array(
        [_row_truth(spec, k, h, p, hist, n) for k, h, p, hist, n in zip(cols["kind"], cols["host"], cols["path"], cols["history"], cols["nodes"])]
        + [_share_truth(spec, p, s) for p, s in zip(shares["path"], shares["stage"])]
    )
    sq = np.concatenate([cols["sq"].astype(str), np.full(n_shares, "P1")])
    role_of = _roles(_read_grid())
    role = np.array([role_of(h, p, n, hist, "off") for h, p, n, hist in zip(cols["host"], cols["path"], cols["nodes"], cols["history"])]
                    + [role_of(h, p, n, hist, "on") for h, p, n, hist in zip(shares["host"], shares["path"], shares["nodes"], shares["history"])])
    return _Frame(ident, truth, ident["kind"], sq, ident["host"], role)


def _bounds(cols: dict, shares: dict) -> tuple[np.ndarray, np.ndarray]:
    lo = np.concatenate([cols["lo"].astype(float), shares["lo"].astype(float)])
    hi = np.concatenate([cols["hi"].astype(float), shares["hi"].astype(float)])
    return lo, hi


def _same_identity(frame: _Frame, cols: dict, shares: dict) -> bool:
    n_cells = len(cols["kind"])
    if n_cells + len(shares["stage"]) != frame.truth.size:
        return False
    return all(np.array_equal(frame.ident[name][:n_cells], cols[name].astype(str)) for name in ("kind", "host", "path", "history", "nodes", "run_location"))


# ---------------------------------------------------------------------------------------------
# The run
# ---------------------------------------------------------------------------------------------


def _read_dictionaries() -> dict:
    return {"runs": load.read_dictionary(STUDY / "dictionary.json"),
            "stages": load.read_dictionary(STUDY / "dictionary.stages.json"),
            "throughput": load.read_dictionary(STUDY / "dictionary.throughput.json")}


def _expected_pattern(spec: dict) -> str:
    sides = {text.split(" ")[0] for text in spec["truth"].values()}
    if len(sides) != 1:
        raise ValueError(f"scenario truth is not one side of the lines: {spec['truth']}")
    return "evidence_against" if sides == {"H0"} else "support"


def _one_simulation(task):
    """One simulation through the real analysis: its result columns, or the error that stopped it.

    A top-level function of picklable arguments, so a process pool can run it; the seed in `task`
    is derived from the base seed and the simulation's index, never from the order a pool runs them.
    """
    make, spec, spread, seed, dictionaries, B, shape = task
    try:
        ds = load.from_columns(make(spec, spread, seed, **shape), dictionaries)
        result = battery.run_battery(ds, B=B, seed=seed)
        pattern = {k: v.value for k, v in result.pattern.items()}
        pattern["lab"] = battery.pattern_of([r for r in result.rows if r.host in LAB_HOSTS]).value
        if result.absent_hosts:
            return None, None, None, f"ValueError: the analysis has no data for hosts {list(result.absent_hosts)}"
        return result.to_columns(), result.shares_to_columns(), pattern, None
    except Exception as error:  # a simulation the analysis cannot read is a red G7, reported with the simulation
        return None, None, None, f"{type(error).__name__}: {error}"


def _scenario(name: str, spec: dict, make, sims: int, spread: float, seed: int, dictionaries: dict, B: int,
              gated: bool, shape: dict, progress: bool, pool, gated_hosts=LAB_HOSTS, gated_roles=GATED_ROLES) -> ScenarioReport:
    started = time.perf_counter()
    seeds = [int(s) for s in np.random.SeedSequence([seed, sum(map(ord, name))]).generate_state(sims, dtype=np.uint32)]
    tasks = [(make, spec, spread, s, dictionaries, B, shape) for s in seeds]
    outputs = map(_one_simulation, tasks) if pool is None else pool.map(_one_simulation, tasks, chunksize=1)
    frame: _Frame | None = None
    errors, patterns, lab_patterns, hosts_pattern, outcomes = [], [], [], {}, {}
    for i, (cols, shares, pattern, error) in enumerate(outputs):
        if error is None:
            if frame is None:
                frame = _frame_of(spec, cols, shares)
            elif not _same_identity(frame, cols, shares):
                error = "ValueError: the analysis returned a different set of cells than the first simulation"
        if error is not None:
            errors.append(f"simulation {i} (seed {seeds[i]}): {error}")
            continue
        lo, hi = _bounds(cols, shares)
        with np.errstate(invalid="ignore"):  # NaN bounds compare False: a missing interval is a miss
            frame.lower.append(frame.truth >= lo)
            frame.upper.append(frame.truth <= hi)
        patterns.append(pattern["all"])
        lab_patterns.append(pattern["lab"])
        for host, value in pattern.items():
            if host not in ("all", "lab"):
                hosts_pattern.setdefault(host, []).append(value)
        for sq, outcome in zip(cols["sq"], cols["outcome"]):
            if outcome != "":
                outcomes.setdefault((str(sq), str(outcome)), []).append(i)
        if progress and (i + 1) % 50 == 0:
            print(f"  {name}: {i + 1}/{sims} simulations, {time.perf_counter() - started:.0f} s", file=sys.stderr, flush=True)
    ran = len(patterns)
    coverage = _coverage(frame, gated, gated_hosts, gated_roles)
    n_rows = {sq: int(np.sum((frame.sq == sq) & np.isin(frame.kind, ("slope", "throughput")))) for sq in {s for s, _ in outcomes}} if frame else {}
    outcome_rates = {}
    for (sq, outcome), seen in outcomes.items():
        rate, error = coverage_with_mc_error(np.arange(n_rows[sq] * ran) < len(seen))
        outcome_rates[(sq, outcome)] = Rate(len(seen) / (n_rows[sq] * ran), error, n_rows[sq] * ran)
    return ScenarioReport(
        scenario=name, sims=ran, expected_pattern=_expected_pattern(spec), coverage=coverage, outcome_rates=outcome_rates,
        pattern_rates=pattern_rates(lab_patterns), all_pattern_rates=pattern_rates(patterns), host_pattern_rates={h: pattern_rates(p) for h, p in sorted(hosts_pattern.items())},
        errors=errors, seconds=time.perf_counter() - started,
    )


def _coverage(frame: _Frame | None, gated: bool, gated_hosts, gated_roles) -> list[Coverage]:
    if frame is None or not frame.lower:
        return []
    lower, upper = np.array(frame.lower), np.array(frame.upper)  # (sims, intervals)
    held = {"lower": lower, "upper": upper, "two_sided": lower & upper}
    out = []
    keys = sorted({(k, s, h, r) for k, s, h, r in zip(frame.kind, frame.sq, frame.host, frame.role) if k})
    for kind, sq, host, role in keys:
        columns = (frame.kind == kind) & (frame.sq == sq) & (frame.host == host) & (frame.role == role) & np.isfinite(frame.truth)
        for side in SIDES:
            hits = held[side][:, columns]
            rate, error = coverage_with_mc_error(hits)
            in_scope = gated and host in gated_hosts and role in gated_roles and side in GATED_SIDES[kind] and sq != "explore"
            out.append(Coverage(kind, sq, host, role, side, in_scope, int(hits.sum()), hits.size, rate, error))
    return out


def run_truth(sims: int, spread: float, seed: int, *, B: int = 10_000, threshold: float = THRESHOLD,
              dispatches: int = 9, runs_per_dispatch: int = 1, scenarios=SCENARIOS, robustness: bool = True,
              min_draws: int = 1, gated_hosts=LAB_HOSTS, gated_roles=GATED_ROLES, jobs: int = 1, progress: bool = False) -> TruthResult:
    """The real analysis on `sims` simulations of each scenario, and once on the robustness case.

    `spread` is the log-scale sd of the run noise (the pilot's, from `pilot_spread`). `B` is the
    battery's bootstrap size, `threshold` the coverage below which a gated group fails. `dispatches`
    and `runs_per_dispatch` shape the CI cells (the study's 9 x 1 makes a run its own cluster; a
    shape with `runs_per_dispatch` > 1 is the only one where the resampling unit can be told apart).
    A group of fewer than `min_draws` intervals is reported and not gated (at a reduced simulation
    count a one-cell group is a handful of draws); the 1 000-simulation run leaves it at 1.
    The gate is the confirmatory battery (`g7_gate_scope`): medians and slope bounds of the SQ1 and SQ2
    cells, and the SQ3 bounds, of the `gated_hosts` (the lab hosts) whose cells have a role in `gated_roles`
    (`battery`: so SQ3 is the 16-run `conc_procs_p30_w0` cell alone). Every other group is reported with
    its coverage. A gated group fails when coverage + 2 x its Monte Carlo error is below `threshold`; below
    it but within that it is `marginal`, listed and not failed. A host dropped from the data, or a group
    the grid expects and the analysis did not return (or the reverse), is a failure too.
    `jobs` > 1 spreads the simulations over a process pool; the result is the same as with 1 for one
    seed (each simulation's seed comes from its index). Patches made in this process reach only `jobs=1`.
    The result's `failures` say what is red; `ok` is true when there are none.
    """
    planted = json.loads((STUDY / "planted.json").read_text())
    dictionaries = _read_dictionaries()
    shape = {"cells": STUDY / "cells_expected.csv", "dispatches": dispatches, "runs_per_dispatch": runs_per_dispatch}
    reports, robust = {}, None
    pool = ProcessPoolExecutor(max_workers=jobs) if jobs > 1 else None
    try:
        for name in scenarios:
            reports[name] = _scenario(name, planted["scenarios"][name], simulate.simulate_dataset, sims, spread, seed,
                                      dictionaries, B, True, shape, progress, pool, gated_hosts, gated_roles)
        if robustness:
            robust = _scenario(ROBUST, planted["scenarios"][ROBUST], simulate.simulate_robustness, 1, spread, seed,
                               dictionaries, B, False, shape, progress, None)
    finally:
        if pool is not None:
            pool.shutdown()
    failures, marginal = [], []
    expected = _expected_groups(_read_grid())
    for name, report in reports.items():
        failures += [f"{name}: {e}" for e in report.errors]
        if report.sims == 0 and not report.errors:
            failures.append(f"{name}: no simulation ran")
        seen = {(c.kind, c.sq, c.host, c.role) for c in report.coverage}
        if report.coverage and seen != expected:
            failures.append(f"{name}: the analysis' groups differ from the grid's: missing {sorted(expected - seen)[:4]}, unexpected {sorted(seen - expected)[:4]}")
        for c in report.coverage:
            if not (c.gated and c.n >= min_draws):
                continue
            text = f"{name}: {c.kind} {c.sq} {c.host} {c.role} {c.side} coverage {c.rate:.3f} +- {c.mc_error:.3f} below {threshold}"
            if not c.rate + MC_SIGMAS * c.mc_error >= threshold:
                failures.append(text)
            elif not c.rate >= threshold:
                marginal.append(text)
    return TruthResult(spread, threshold, reports, robust, failures, marginal)


COVERAGE_HEADER = ["scenario", "kind", "sq", "host", "role", "side", "nominal", "measured", "mc_error", "covered", "n", "gated", "sims", "spread"]


def nominal(kind: str, side: str) -> float:
    """The level an interval is advertised at: a slope or SQ3 interval is 90% two-sided (two one-sided 95% bounds), every other one 95%."""
    return 0.90 if kind in ("slope", "throughput") and side == "two_sided" else 0.95


def write_coverage(result: TruthResult, path: str | Path) -> None:
    """The measured coverage of every group as a CSV, for the findings report to print beside its intervals.

    One row per scenario, interval kind, SQ, host, role and side. `kind`, `sq` and `host` are the keys of
    the battery's rows (`CellRow.kind`, `.sq`, `.host`; the stage shares are kind `shares`, sq `P1`) and
    `role` is the grid's role of the cells (a slope's is the role its cells share), so a reader joins on
    them and prints "nominal 95%, measured 75%" next to an interval. The robustness case
    is one simulation and is left out.
    """
    with open(path, "w", newline="") as handle:
        writer = csv.writer(handle, lineterminator="\n")
        writer.writerow(COVERAGE_HEADER)
        for report in result.scenarios.values():
            for c in report.coverage:
                writer.writerow([report.scenario, c.kind, c.sq, c.host, c.role, c.side, nominal(c.kind, c.side), f"{c.rate:.4f}", f"{c.mc_error:.4f}",
                                 c.covered, c.n, int(c.gated), report.sims, result.spread])


# ---------------------------------------------------------------------------------------------
# The report
# ---------------------------------------------------------------------------------------------


def _print_scenario(report: ScenarioReport, out) -> None:
    print(f"\n== {report.scenario}: {report.sims} simulations in {report.seconds:.0f} s, planted pattern {report.expected_pattern}", file=out)
    print(f"{'pattern (lab hosts)':<28}{'rate':>8}{'mc_error':>10}   {'(all hosts)':<14}{'rate':>8}{'mc_error':>10}", file=out)
    for pattern, r in report.pattern_rates.items():
        a = report.all_pattern_rates[pattern]
        print(f"{pattern:<28}{r.rate:>8.3f}{r.mc_error:>10.3f}   {'':<14}{a.rate:>8.3f}{a.mc_error:>10.3f}", file=out)
    print(f"{'outcome by question':<28}{'rate':>8}{'mc_error':>10}{'draws':>8}", file=out)
    for (sq, outcome), r in sorted(report.outcome_rates.items()):
        print(f"{sq + ' ' + outcome:<28}{r.rate:>8.3f}{r.mc_error:>10.3f}{r.n:>8}", file=out)
    print(f"{'coverage (kind sq host role)':<50}{'side':<11}{'gated':>6}{'covered':>9}{'n':>8}{'rate':>8}{'mc_error':>10}", file=out)
    for c in report.coverage:
        print(f"{c.kind + ' ' + c.sq + ' ' + c.host + ' ' + c.role:<50}{c.side:<11}{'yes' if c.gated else 'no':>6}{c.covered:>9}{c.n:>8}{c.rate:>8.3f}{c.mc_error:>10.3f}", file=out)


# ---------------------------------------------------------------------------------------------
# The write path: C1, C2 and C6 on known truth (analysis_truth)
# ---------------------------------------------------------------------------------------------
#
# `sim_write_null` plants every contract at the boundary of its H0 (slope 0.1, op-count slope 1, ratios 1.10), so
# a row that supports is a false pass and its rate should sit at or under the nominal 5 %. `sim_write_effect`
# plants the effect (slopes 0 and 0.5, ratios 1), so a row that supports is power. Each rate is the share of
# rows over simulations and carries a Wilson 95 % interval; the rows of one simulation are independent cells
# except that C2b's two arms share their accepted batch, so the interval is a little optimistic there. The
# intersection-union rate is the share of simulations whose every row of the contract supports.

WRITE_NOMINAL = 0.05  # one-sided alpha of every test
WRITE_SCENARIOS = simulate.WRITE_SCENARIO_FILES
WRITE_RUNS = 16  # runs per cell of the placeholder grid; n is sized at findings_baseline


def wilson(k: int, n: int, z: float = 1.959964) -> tuple[float, float, float]:
    """Proportion `k / n` with its Wilson interval (`z` = 1.96 for 95 %): well-behaved at 0 and near the nominal 5 %."""
    if n == 0:
        return float("nan"), float("nan"), float("nan")
    p = k / n
    centre = (p + z * z / (2 * n)) / (1 + z * z / n)
    half = z * np.sqrt(p * (1 - p) / n + z * z / (4 * n * n)) / (1 + z * z / n)
    return float(p), float(centre - half), float(centre + half)


@dataclass(frozen=True)
class WriteRate:
    """How often a contract supported, over rows and over simulations (its intersection-union)."""

    contract: str
    rows_per_sim: int
    row_rate: float
    row_lo: float
    row_hi: float
    iut_rate: float
    iut_lo: float
    iut_hi: float
    sims: int


@dataclass(frozen=True)
class WriteReport:
    scenario: str
    spread: float
    sims: int
    runs: int
    B: int
    rates: list[WriteRate]
    errors: list[str]
    seconds: float


def write_spreads(sources=("mac", "dlb2", "bicmsi")) -> dict[str, float]:
    """The placeholder spread of write cells per lab host: the upper 95 % limit of the pooled sd of the log
    per-run median of the `write_*_process` cells of `data/real_redesign/<host>`, the read-path campaign's
    redesign run (the only data that has write cells). Replaced at `findings_baseline` by the write-path baseline's."""
    from rdm_analysis import sizing

    out = {}
    for host in sources:
        ds = load.load_dataset(STUDY / "data" / "real_redesign" / host / "manifest.json")
        cells = [c for c in sizing.cell_spreads(ds) if c.path.startswith("write_") and c.path.endswith("_process")]
        df, sd = sizing._pooled(cells)
        out[host] = sizing.spread_upper_limit(sd, df)
    return out


def _one_write_simulation(task):
    """One simulated write-path dataset through `judge_write_path`: the outcome of each contract's rows, or the error."""
    spec, spread, seed, runs, B, dictionaries = task
    try:
        tables = simulate.simulate_write(spec, spread, seed, runs=runs)
        ds = load.from_columns({"runs": tables["runs"]}, dictionaries)
        result = battery.judge_write_path(ds, B=B, seed=seed)
        return {c: [r.outcome.value for r in result.rows if r.contract == c] for c in battery.CONTRACTS}, None
    except Exception as error:  # noqa: BLE001 - a simulation the analysis cannot read is a red known-truth run
        return None, f"{type(error).__name__}: {error}"


def run_write_truth(scenario: str, sims: int, spread: float, seed: int, *, runs: int = WRITE_RUNS, B: int = 2000, jobs: int = 1,
                    planted: dict | None = None) -> WriteReport:
    """`sims` simulations of one write-path scenario through the battery; `planted` overrides the scenario (for the tests)."""
    started = time.perf_counter()
    spec = planted if planted is not None else simulate.default_write_planted()[scenario]
    dictionaries = {"runs": load.read_dictionary(STUDY / "dictionary.json"), "writes": load.read_dictionary(STUDY / "data" / "dictionary.writes.json")}
    seeds = [int(x) for x in np.random.SeedSequence([seed, sum(map(ord, scenario))]).generate_state(sims, dtype=np.uint32)]
    tasks = [(spec, spread, s, runs, B, dictionaries) for s in seeds]
    if jobs > 1:
        with ProcessPoolExecutor(max_workers=jobs) as pool:
            outputs = list(pool.map(_one_write_simulation, tasks, chunksize=4))
    else:
        outputs = [_one_write_simulation(t) for t in tasks]
    errors = [f"simulation {i} (seed {seeds[i]}): {e}" for i, (_, e) in enumerate(outputs) if e is not None]
    good = [o for o, e in outputs if e is None]
    rates = []
    for contract in battery.CONTRACTS:
        per_sim = [o[contract] for o in good]
        rows = [x for sim in per_sim for x in sim]
        if not rows:
            continue
        p, lo, hi = wilson(sum(x == "support" for x in rows), len(rows))
        ip, ilo, ihi = wilson(sum(bool(sim) and all(x == "support" for x in sim) for sim in per_sim), len(per_sim))
        rates.append(WriteRate(contract, len(per_sim[0]), p, lo, hi, ip, ilo, ihi, len(per_sim)))
    return WriteReport(scenario, spread, len(good), runs, B, rates, errors, time.perf_counter() - started)


def format_write_report(report: WriteReport) -> str:
    """`support` is a false pass under the null scenario and power under the effect one."""
    what = "false-pass rate (nominal <= 0.05)" if report.scenario == "sim_write_null" else "power"
    lines = [f"{report.scenario}  spread {report.spread:.4f}  {report.sims} sims, {report.runs} runs per cell, B {report.B}, {report.seconds:.0f} s",
             f"{'contract':<9}{'rows/sim':>9}  {what + ' per row [95 % Wilson]':<56}every row supports [95 %]"]
    for r in report.rates:
        lines.append(f"{r.contract:<9}{r.rows_per_sim:>9}  {r.row_rate:>6.3f} [{r.row_lo:.3f}, {r.row_hi:.3f}]{'':<{56 - 16}}{r.iut_rate:>6.3f} [{r.iut_lo:.3f}, {r.iut_hi:.3f}]")
    lines += [f"  ERROR {e}" for e in report.errors]
    return "\n".join(lines)


NOMINAL_FALSE_PASS = 0.05
NOT_A_FALSE_PASS = ("C6a",)  # planted under its line in both scenarios: power only


def false_pass_breaches(report: WriteReport) -> list[WriteRate]:
    """The contracts of a null scenario whose false-pass rate is above nominal with confidence (Wilson lower bound over 0.05)."""
    if report.scenario != "sim_write_null":
        return []
    return [r for r in report.rates if r.contract not in NOT_A_FALSE_PASS and r.row_lo > NOMINAL_FALSE_PASS]


def write_main(args) -> int:
    spreads = [float(x) for x in args.spreads.split(",")] if args.spreads else [pilot_spread()]
    out, failed = [], False
    for spread in spreads:
        for scenario in WRITE_SCENARIOS:
            report = run_write_truth(scenario, args.sims, spread, args.seed, runs=args.runs, B=args.B, jobs=args.jobs)
            print(format_write_report(report), flush=True)
            print()
            failed |= bool(report.errors)
            for bad in false_pass_breaches(report):
                print(f"FAIL {scenario} spread {spread}: {bad.contract} false-pass rate {bad.row_rate:.3f}, Wilson lower bound {bad.row_lo:.3f} above the nominal {NOMINAL_FALSE_PASS}", flush=True)
                failed = True
            out.append({"scenario": scenario, "spread": spread, "sims": report.sims, "runs": report.runs, "B": report.B, "seconds": report.seconds,
                        "rates": [r.__dict__ for r in report.rates], "errors": report.errors})
    if args.write_json is not None:
        args.write_json.write_text(json.dumps(out, indent=2) + "\n")
    return 1 if failed else 0


# ---------------------------------------------------------------------------------------------
# C9 to C12: the known truth of the lock-hold battery
# ---------------------------------------------------------------------------------------------

CONCURRENCY_SCENARIOS = simulate.CONCURRENCY_SCENARIO_FILES
CONCURRENCY_RUNS = 16
CONCURRENCY_HOST = "mac"  # one host is one intersection-union row set: a rate per host, the hosts are independent
OUTCOMES = ("support", "evidence_against", "inconclusive")


@dataclass(frozen=True)
class OutcomeRates:
    """How often a contract's rows (every row supports, for the intersection-union) ended each way over the simulations."""

    contract: str
    rows_per_sim: int
    sims: int
    rates: dict[str, tuple[float, float, float]]  # outcome -> (rate, Wilson lo, Wilson hi) of the contract (intersection-union)
    row_support: tuple[float, float, float]  # the same for support over every row


@dataclass(frozen=True)
class ConcurrencyReport:
    scenario: str
    sims: int
    runs: int
    B: int
    rates: list[OutcomeRates]
    errors: list[str]
    seconds: float


def _one_concurrency_simulation(task):
    """One simulated scenario through `judge_concurrency`: each contract's row outcomes, or the error."""
    spec, seed, runs, B, dictionaries = task
    try:
        tables = simulate.simulate_concurrency(spec, seed, runs=runs, hosts=(CONCURRENCY_HOST,))
        ds = load.from_columns({"runs": tables["runs"], "writes": tables["writes"]}, dictionaries)
        margins = {(c, CONCURRENCY_HOST): d for c, d in spec["margins"].items()}
        result = battery.judge_concurrency(ds, margins=margins, B=B, seed=seed)
        return {c: [r.outcome.value for r in result.rows if r.contract == c] for c in battery.CONCURRENCY_CONTRACTS}, None
    except Exception as error:  # noqa: BLE001 - a simulation the analysis cannot read is a red known-truth run
        return None, f"{type(error).__name__}: {error}"


def run_concurrency_truth(scenario: str, sims: int, seed: int, *, runs: int = CONCURRENCY_RUNS, B: int = 1000, jobs: int = 1,
                          planted: dict | None = None) -> ConcurrencyReport:
    """`sims` simulations of one C9 to C12 scenario through the battery; `planted` overrides the scenario (for the tests)."""
    started = time.perf_counter()
    spec = planted if planted is not None else simulate.default_concurrency_planted()[scenario]
    dictionaries = {"runs": load.read_dictionary(STUDY / "dictionary.json"), "writes": load.read_dictionary(STUDY / "data" / "dictionary.writes.json")}
    seeds = [int(x) for x in np.random.SeedSequence([seed, sum(map(ord, scenario))]).generate_state(sims, dtype=np.uint32)]
    tasks = [(spec, s, runs, B, dictionaries) for s in seeds]
    if jobs > 1:
        with ProcessPoolExecutor(max_workers=jobs) as pool:
            outputs = list(pool.map(_one_concurrency_simulation, tasks, chunksize=4))
    else:
        outputs = [_one_concurrency_simulation(t) for t in tasks]
    errors = [f"simulation {i} (seed {seeds[i]}): {e}" for i, (_, e) in enumerate(outputs) if e is not None]
    good = [o for o, e in outputs if e is None]
    rates = []
    for contract in battery.CONCURRENCY_CONTRACTS:
        per_sim = [o[contract] for o in good]
        if not per_sim or not per_sim[0]:
            continue
        iut = [battery.iut_outcome([battery.Outcome(x) for x in sim]).value for sim in per_sim]
        by = {name: wilson(sum(x == name for x in iut), len(iut)) for name in OUTCOMES}
        rows = [x for sim in per_sim for x in sim]
        rates.append(OutcomeRates(contract, len(per_sim[0]), len(per_sim), by, wilson(sum(x == "support" for x in rows), len(rows))))
    return ConcurrencyReport(scenario, len(good), runs, B, rates, errors, time.perf_counter() - started)


def format_concurrency_report(report: ConcurrencyReport) -> str:
    """Per contract, the share of simulations that ended in each outcome. `support` is a false pass when H0 is true and power when H1 is."""
    lines = [f"{report.scenario}  {report.sims} sims, {report.runs} runs per cell, B {report.B}, {report.seconds:.0f} s",
             f"{'contract':<9}{'rows':>5}  {'support [95 % Wilson]':<26}{'evidence_against':<26}inconclusive"]
    for r in report.rates:
        cells = [f"{r.rates[o][0]:>6.3f} [{r.rates[o][1]:.3f}, {r.rates[o][2]:.3f}]" for o in OUTCOMES]
        lines.append(f"{r.contract:<9}{r.rows_per_sim:>5}  {cells[0]:<26}{cells[1]:<26}{cells[2]}")
    lines += [f"  ERROR {e}" for e in report.errors]
    return "\n".join(lines)


@dataclass(frozen=True)
class E3Report:
    """E3's rule against simulated runs: the margin it gives from the arms' own spreads, and the rate of `support` at ratio 1 and at the margin."""

    contract: str
    n: int
    s4: float
    s1: float
    delta: float
    power: tuple[float, float, float]  # support rate when the true ratio is 1 (the rule aims at 0.80)
    false_pass: tuple[float, float, float]  # support rate when the true ratio is at the margin (at most 0.05)
    sims: int


def _e3_support(task):
    """Support of the one-sided test on one simulated pair of arms of `n` runs, at planted ratio `ratio`."""
    spec, seed, n, contract, delta, dictionaries = task
    tables = simulate.simulate_concurrency(spec, seed, runs=n, hosts=(CONCURRENCY_HOST,), cells=[
        {"host": CONCURRENCY_HOST, "nodes": 16000, "history": 10, "path": p, "build_profile": "off", "runs": n}
        for p in (battery.HOLD_ARM, battery.REFERENCE_ARM)])
    ds = load.from_columns({"runs": tables["runs"], "writes": tables["writes"]}, dictionaries)
    arms = battery.arm_runs(ds)
    four, one = arms[(CONCURRENCY_HOST, battery.HOLD_ARM, 16000, 10)], arms[(CONCURRENCY_HOST, battery.REFERENCE_ARM, 16000, 10)]
    a, b = (four.hold_ns, one.hold_ns) if contract == "C10" else (four.reads_per_s, one.reads_per_s)
    direction = "below" if contract == "C10" else "above"
    return battery.ratio_of_runs(a, b, delta, direction=direction).outcome is battery.Outcome.SUPPORT


def run_e3_truth(contract: str, n: int, sims: int, seed: int, *, pilot_runs: int = 400, jobs: int = 1) -> E3Report:
    """Does `sizing.margin_delta` give the margin at which the test has 80 % power, and is the test at that margin still no more than 5 % false?

    The spreads are measured on a large pilot of the same simulator (the rule is applied to the arms' own spreads, as
    an `after_a` leaf applies it to its pilot), the margin is computed at the confirmatory `n`, and then `sims` pairs of
    arms of `n` runs are judged at true ratio 1 and at the ratio the margin names.
    """
    from rdm_analysis import sizing

    effect = simulate.default_concurrency_planted()["sim_conc_effect"]
    dictionaries = {"runs": load.read_dictionary(STUDY / "dictionary.json"), "writes": load.read_dictionary(STUDY / "data" / "dictionary.writes.json")}
    pilot = simulate.simulate_concurrency(effect, seed, runs=pilot_runs, hosts=(CONCURRENCY_HOST,), cells=[
        {"host": CONCURRENCY_HOST, "nodes": 16000, "history": 10, "path": p, "build_profile": "off", "runs": pilot_runs}
        for p in (battery.HOLD_ARM, battery.REFERENCE_ARM)])
    arms = battery.arm_runs(load.from_columns({"runs": pilot["runs"], "writes": pilot["writes"]}, dictionaries))
    four, one = arms[(CONCURRENCY_HOST, battery.HOLD_ARM, 16000, 10)], arms[(CONCURRENCY_HOST, battery.REFERENCE_ARM, 16000, 10)]
    a, b = (four.hold_ns, one.hold_ns) if contract == "C10" else (four.reads_per_s, one.reads_per_s)
    s4, s1 = float(np.std(np.log(a), ddof=1)), float(np.std(np.log(b), ddof=1))
    delta = sizing.margin_delta(contract, s4, s1, n)[0]
    seeds = [int(x) for x in np.random.SeedSequence([seed, n, sum(map(ord, contract))]).generate_state(sims, dtype=np.uint32)]
    at_margin = dict(effect)
    if contract == "C10":
        at_margin = simulate.concurrency_scenario("sim_conc_null", c9_slope=0.0, c10_ratio=1 + delta, c12_ratio=1.0, c11_p99_of_line=0.5, c11_refusals=0, margins=simulate.CONC_MARGINS)
    else:
        at_margin = simulate.concurrency_scenario("sim_conc_null", c9_slope=0.0, c10_ratio=1.0, c12_ratio=1 - delta, c11_p99_of_line=0.5, c11_refusals=0, margins=simulate.CONC_MARGINS)
    results = {}
    for name, spec in (("power", effect), ("false_pass", at_margin)):
        tasks = [(spec, s, n, contract, delta, dictionaries) for s in seeds]
        if jobs > 1:
            with ProcessPoolExecutor(max_workers=jobs) as pool:
                got = list(pool.map(_e3_support, tasks, chunksize=8))
        else:
            got = [_e3_support(t) for t in tasks]
        results[name] = wilson(sum(got), len(got))
    return E3Report(contract, n, s4, s1, delta, results["power"], results["false_pass"], sims)


def format_e3_report(r: E3Report) -> str:
    return (f"E3 {r.contract} n={r.n}: s4 {r.s4:.4f}, s1 {r.s1:.4f} -> delta {r.delta:.4f}; "
            f"power at ratio 1 {r.power[0]:.3f} [{r.power[1]:.3f}, {r.power[2]:.3f}] (aimed at 0.80); "
            f"support at the margin {r.false_pass[0]:.3f} [{r.false_pass[1]:.3f}, {r.false_pass[2]:.3f}] (at most 0.05)  [{r.sims} sims]")


def concurrency_main(args) -> int:
    failed = False
    for scenario in CONCURRENCY_SCENARIOS:
        report = run_concurrency_truth(scenario, args.sims, args.seed, runs=args.runs, B=min(args.B, 2000), jobs=args.jobs)
        print(format_concurrency_report(report), flush=True)
        print()
        failed |= bool(report.errors)
    for contract in ("C10", "C12"):
        for n in (8, args.runs):
            print(format_e3_report(run_e3_truth(contract, n, args.sims, args.seed, jobs=args.jobs)), flush=True)
    return 1 if failed else 0


def main(argv=None) -> int:
    """Run G7 and print coverage and pattern rates; exit 1 if a gated group fails (coverage + 2 x its Monte Carlo error below the threshold)."""
    parser = argparse.ArgumentParser(prog="python -m rdm_analysis.truth", description=main.__doc__)
    parser.add_argument("--sims", type=int, default=1000, help="simulations per scenario (default 1000)")
    parser.add_argument("--jobs", type=int, default=os.cpu_count() or 1, help="worker processes over the simulations (default: the CPU count); the result does not depend on it")
    parser.add_argument("--coverage-csv", type=Path, default=None, help="write the measured coverage of every group here (see write_coverage)")
    parser.add_argument("--seed", type=int, default=20261209)
    parser.add_argument("--B", type=int, default=10_000, help="bootstrap draws per interval (the battery's default)")
    parser.add_argument("--threshold", type=float, default=THRESHOLD)
    parser.add_argument("--spread", type=float, default=None, help="log-scale sd of the run noise (default: the pilot's, from the manifest)")
    parser.add_argument("--scenario", action="append", choices=SCENARIOS, default=None, help="run only this scenario (repeatable; default: both). Each scenario is gated on its own and draws from the same seed, so runs split by scenario give the result of one run")
    parser.add_argument("--no-robustness", action="store_true", help="skip the robustness case (run it in one of the split runs only)")
    parser.add_argument("--write-path", action="store_true", help="run the known truth of the write-path battery (C1, C2, C6) instead of G7")
    parser.add_argument("--spreads", default=None, help="with --write-path: comma-separated log-scale spreads (default: the pilot's)")
    parser.add_argument("--concurrency", action="store_true", help="run the known truth of C9 to C12 (the lock hold, the capacity, readers under writers) and E3's margin rule")
    parser.add_argument("--runs", type=int, default=WRITE_RUNS, help="with --write-path or --concurrency: runs per cell")
    parser.add_argument("--write-json", type=Path, default=None, help="with --write-path: write every rate here")
    args = parser.parse_args(argv)
    if args.write_path:
        return write_main(args)
    if args.concurrency:
        return concurrency_main(args)
    spread = pilot_spread() if args.spread is None else args.spread
    started = time.perf_counter()
    scenarios = tuple(args.scenario) if args.scenario else SCENARIOS
    result = run_truth(args.sims, spread, args.seed, B=args.B, threshold=args.threshold, scenarios=scenarios,
                       robustness=not args.no_robustness, jobs=args.jobs, progress=True)
    print(f"spread {spread}, threshold {args.threshold}, B {args.B}, seed {args.seed}, jobs {args.jobs}")
    for report in result.scenarios.values():
        _print_scenario(report, sys.stdout)
    if result.robustness is not None:
        _print_scenario(result.robustness, sys.stdout)
        print("(robustness: one simulation, reported and not gated)")
    if args.coverage_csv is not None:
        write_coverage(result, args.coverage_csv)
    total = time.perf_counter() - started
    done = sum(r.sims for r in result.scenarios.values())
    gated = sum(c.gated for r in result.scenarios.values() for c in r.coverage)
    print(f"\ngated groups: {gated} ({', '.join(scenarios)}; a group fails when coverage + 2 x Monte Carlo error < {args.threshold})")
    for line in result.marginal:
        print(f"  MARGINAL {line}")
    print(f"\n{done} simulations in {total:.0f} s ({total / max(done, 1):.2f} s each, robustness included)")
    if result.failures:
        print(f"\nG7 RED: {len(result.failures)} failure(s)")
        for failure in result.failures:
            print(f"  {failure}")
        return 1
    print("\nG7 GREEN")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
