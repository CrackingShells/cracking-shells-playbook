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
    pattern_rates: dict[str, Rate]  # pattern of all hosts, over the simulations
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
    """The spread the pilot recorded: the largest upper 95% limit in the manifest's `pilot_spread` entry.

    The entry is prose in the evolution log, so it is read with a pattern. The largest limit is the
    conservative one (R01 sizes on the upper limit, never the observed value).
    """
    path = Path(manifest) if manifest else STUDY / "manifest.json"
    entries = [e["change"] for e in json.loads(path.read_text())["evolution_log"] if str(e.get("change", "")).startswith(_PILOT_ENTRY)]
    if not entries:
        raise ValueError(f"{path.name}: the evolution log has no '{_PILOT_ENTRY}' entry")
    limits = [float(m) for m in _UPPER_LIMIT.findall(entries[-1])]
    if not limits:
        raise ValueError(f"{path.name}: the pilot_spread entry names no 'upper 95% limit'")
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


@dataclass
class _Frame:
    """The intervals of one scenario, fixed by the first simulation read: identity, truth, hits so far."""

    ident: dict[str, np.ndarray]
    truth: np.ndarray
    kind: np.ndarray
    sq: np.ndarray
    host: np.ndarray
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
    return _Frame(ident, truth, ident["kind"], sq, ident["host"])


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
        return result.to_columns(), result.shares_to_columns(), {k: v.value for k, v in result.pattern.items()}, None
    except Exception as error:  # a simulation the analysis cannot read is a red G7, reported with the simulation
        return None, None, None, f"{type(error).__name__}: {error}"


def _scenario(name: str, spec: dict, make, sims: int, spread: float, seed: int, dictionaries: dict, B: int,
              gated: bool, shape: dict, progress: bool, pool) -> ScenarioReport:
    started = time.perf_counter()
    seeds = [int(s) for s in np.random.SeedSequence([seed, sum(map(ord, name))]).generate_state(sims, dtype=np.uint32)]
    tasks = [(make, spec, spread, s, dictionaries, B, shape) for s in seeds]
    outputs = map(_one_simulation, tasks) if pool is None else pool.map(_one_simulation, tasks, chunksize=1)
    frame: _Frame | None = None
    errors, patterns, hosts_pattern, outcomes = [], [], {}, {}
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
        for host, value in pattern.items():
            if host != "all":
                hosts_pattern.setdefault(host, []).append(value)
        for sq, outcome in zip(cols["sq"], cols["outcome"]):
            if outcome != "":
                outcomes.setdefault((str(sq), str(outcome)), []).append(i)
        if progress and (i + 1) % 50 == 0:
            print(f"  {name}: {i + 1}/{sims} simulations, {time.perf_counter() - started:.0f} s", file=sys.stderr, flush=True)
    ran = len(patterns)
    coverage = _coverage(frame, gated)
    n_rows = {sq: int(np.sum((frame.sq == sq) & np.isin(frame.kind, ("slope", "throughput")))) for sq in {s for s, _ in outcomes}} if frame else {}
    outcome_rates = {}
    for (sq, outcome), seen in outcomes.items():
        rate, error = coverage_with_mc_error(np.arange(n_rows[sq] * ran) < len(seen))
        outcome_rates[(sq, outcome)] = Rate(len(seen) / (n_rows[sq] * ran), error, n_rows[sq] * ran)
    return ScenarioReport(
        scenario=name, sims=ran, expected_pattern=_expected_pattern(spec), coverage=coverage, outcome_rates=outcome_rates,
        pattern_rates=pattern_rates(patterns), host_pattern_rates={h: pattern_rates(p) for h, p in sorted(hosts_pattern.items())},
        errors=errors, seconds=time.perf_counter() - started,
    )


def _coverage(frame: _Frame | None, gated: bool) -> list[Coverage]:
    if frame is None or not frame.lower:
        return []
    lower, upper = np.array(frame.lower), np.array(frame.upper)  # (sims, intervals)
    held = {"lower": lower, "upper": upper, "two_sided": lower & upper}
    out = []
    keys = sorted({(k, s, h) for k, s, h in zip(frame.kind, frame.sq, frame.host) if k})
    for kind, sq, host in keys:
        columns = (frame.kind == kind) & (frame.sq == sq) & (frame.host == host) & np.isfinite(frame.truth)
        for side in SIDES:
            hits = held[side][:, columns]
            rate, error = coverage_with_mc_error(hits)
            out.append(Coverage(kind, sq, host, side, gated and side in GATED_SIDES[kind], int(hits.sum()), hits.size, rate, error))
    return out


def run_truth(sims: int, spread: float, seed: int, *, B: int = 10_000, threshold: float = THRESHOLD,
              dispatches: int = 9, runs_per_dispatch: int = 1, scenarios=SCENARIOS, robustness: bool = True,
              min_draws: int = 1, gated_kinds=tuple(GATED_SIDES), jobs: int = 1, progress: bool = False) -> TruthResult:
    """The real analysis on `sims` simulations of each scenario, and once on the robustness case.

    `spread` is the log-scale sd of the run noise (the pilot's, from `pilot_spread`). `B` is the
    battery's bootstrap size, `threshold` the coverage below which a gated group fails. `dispatches`
    and `runs_per_dispatch` shape the CI cells (the study's 9 x 1 makes a run its own cluster; a
    shape with `runs_per_dispatch` > 1 is the only one where the resampling unit can be told apart).
    A group of fewer than `min_draws` intervals is reported and not gated (at a reduced simulation
    count a one-cell group is a handful of draws); the 1 000-simulation run leaves it at 1.
    Only the kinds in `gated_kinds` can fail the run (all four by default; the others are reported).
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
                                      dictionaries, B, True, shape, progress, pool)
        if robustness:
            robust = _scenario(ROBUST, planted["scenarios"][ROBUST], simulate.simulate_robustness, 1, spread, seed,
                               dictionaries, B, False, shape, progress, None)
    finally:
        if pool is not None:
            pool.shutdown()
    failures = []
    for name, report in reports.items():
        failures += [f"{name}: {e}" for e in report.errors]
        if report.sims == 0 and not report.errors:
            failures.append(f"{name}: no simulation ran")
        failures += [
            f"{name}: {c.kind} {c.sq} {c.host} {c.side} coverage {c.rate:.3f} +- {c.mc_error:.3f} below {threshold}"
            for c in report.coverage if c.gated and c.kind in gated_kinds and c.n >= min_draws and not c.rate >= threshold
        ]
    return TruthResult(spread, threshold, reports, robust, failures)


COVERAGE_HEADER = ["scenario", "kind", "sq", "host", "side", "nominal", "measured", "mc_error", "covered", "n", "gated", "sims", "spread"]
NOMINAL = 0.95  # every interval kind is a 95% interval, or a one-sided 95% bound


def write_coverage(result: TruthResult, path: str | Path) -> None:
    """The measured coverage of every group as a CSV, for the findings report to print beside its intervals.

    One row per scenario, interval kind, SQ, host and side. `kind`, `sq` and `host` are the keys of the
    battery's rows (`CellRow.kind`, `.sq`, `.host`; the stage shares are kind `shares`, sq `P1`), so a
    reader joins on them and prints "nominal 95%, measured 75%" next to an interval. The robustness case
    is one simulation and is left out.
    """
    with open(path, "w", newline="") as handle:
        writer = csv.writer(handle, lineterminator="\n")
        writer.writerow(COVERAGE_HEADER)
        for report in result.scenarios.values():
            for c in report.coverage:
                writer.writerow([report.scenario, c.kind, c.sq, c.host, c.side, NOMINAL, f"{c.rate:.4f}", f"{c.mc_error:.4f}",
                                 c.covered, c.n, int(c.gated), report.sims, result.spread])


# ---------------------------------------------------------------------------------------------
# The report
# ---------------------------------------------------------------------------------------------


def _print_scenario(report: ScenarioReport, out) -> None:
    print(f"\n== {report.scenario}: {report.sims} simulations in {report.seconds:.0f} s, planted pattern {report.expected_pattern}", file=out)
    print(f"{'pattern (all hosts)':<28}{'rate':>8}{'mc_error':>10}", file=out)
    for pattern, r in report.pattern_rates.items():
        print(f"{pattern:<28}{r.rate:>8.3f}{r.mc_error:>10.3f}", file=out)
    print(f"{'outcome by question':<28}{'rate':>8}{'mc_error':>10}{'draws':>8}", file=out)
    for (sq, outcome), r in sorted(report.outcome_rates.items()):
        print(f"{sq + ' ' + outcome:<28}{r.rate:>8.3f}{r.mc_error:>10.3f}{r.n:>8}", file=out)
    print(f"{'coverage':<40}{'side':<11}{'gated':>6}{'covered':>9}{'n':>8}{'rate':>8}{'mc_error':>10}", file=out)
    for c in report.coverage:
        print(f"{c.kind + ' ' + c.sq + ' ' + c.host:<40}{c.side:<11}{'yes' if c.gated else 'no':>6}{c.covered:>9}{c.n:>8}{c.rate:>8.3f}{c.mc_error:>10.3f}", file=out)


def main(argv=None) -> int:
    """Run G7 and print coverage and pattern rates; exit 1 if any gated coverage is below the threshold."""
    parser = argparse.ArgumentParser(prog="python -m rdm_analysis.truth", description=main.__doc__)
    parser.add_argument("--sims", type=int, default=1000, help="simulations per scenario (default 1000)")
    parser.add_argument("--jobs", type=int, default=os.cpu_count() or 1, help="worker processes over the simulations (default: the CPU count); the result does not depend on it")
    parser.add_argument("--coverage-csv", type=Path, default=None, help="write the measured coverage of every group here (see write_coverage)")
    parser.add_argument("--seed", type=int, default=20261209)
    parser.add_argument("--B", type=int, default=10_000, help="bootstrap draws per interval (the battery's default)")
    parser.add_argument("--threshold", type=float, default=THRESHOLD)
    parser.add_argument("--spread", type=float, default=None, help="log-scale sd of the run noise (default: the pilot's, from the manifest)")
    args = parser.parse_args(argv)
    spread = pilot_spread() if args.spread is None else args.spread
    started = time.perf_counter()
    result = run_truth(args.sims, spread, args.seed, B=args.B, threshold=args.threshold, jobs=args.jobs, progress=True)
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
