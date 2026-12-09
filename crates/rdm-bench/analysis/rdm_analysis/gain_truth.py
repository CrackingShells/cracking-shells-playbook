"""The known-truth run of the gain estimator: does its 95% interval hold the ratio the simulator planted?

Owner: analysis_gain_lens. Each simulation plants a ratio, draws a baseline and a redesign dataset from
`simulate` with independent seeds (the redesign is the baseline with every host's latency divided, and
every host's rate multiplied, by the planted ratio, through the planted `host_factor`), loads both through
`load.from_columns` and reads `gain_table.gain_rows`. Whether each interval holds the planted ratio is the
coverage of its group (planted ratio, kind of cell, host), with its binomial Monte Carlo error; a group
fails when coverage plus `truth.MC_SIGMAS` errors is below `truth.THRESHOLD`, the rule G7 applies. The
simulator shares no code with the estimator: only the planted truth crosses.
"""

from __future__ import annotations

import argparse
import copy
import csv
import json
import subprocess
import sys
import time
from concurrent.futures import ProcessPoolExecutor
from dataclasses import dataclass, field
from pathlib import Path

import numpy as np

from rdm_analysis import gain_table, load, simulate, truth
from rdm_analysis.truth import MC_SIGMAS, THRESHOLD, coverage_with_mc_error

STUDY = Path(__file__).resolve().parents[2] / "study"
RATIOS = (1.0, 2.0, 6.0, 15.0)
MIXED = {"mac": 15.0, "ubuntu": 15.0, "dlb2": 6.0, "macos": 6.0, "bicmsi": 2.0, "windows": 2.0}  # a different gain per OS
SOURCE = "sim_null"  # the planted scenario the baseline is, and the redesign is derived from
COVERAGE_HEADER = ["scenario", "kind", "host", "planted", "nominal", "measured", "mc_error", "n", "low_k", "gated", "ok", "sims", "spread"]


@dataclass(frozen=True)
class Group:
    scenario: str
    kind: str
    host: str
    planted: float
    measured: float
    mc_error: float
    n: int
    low_k: bool  # cells on fewer than `battery.LOW_K` clusters: read and flagged, never gated (as G7 gates the battery cells only)

    def ok(self, threshold: float = THRESHOLD) -> bool:
        return self.low_k or self.measured + MC_SIGMAS * self.mc_error >= threshold


@dataclass
class GainTruth:
    groups: list[Group]
    sims: int
    spread: float
    seconds: float
    errors: list[str] = field(default_factory=list)

    def failures(self, threshold: float = THRESHOLD) -> list[Group]:
        return [g for g in self.groups if not g.ok(threshold)]

    @property
    def ok(self) -> bool:
        return not self.errors and not self.failures()


def planted_pair(by_host: dict[str, float], planted: dict | None = None) -> tuple[dict, dict]:
    """The baseline's planted scenario and the redesign's: each host's `host_factor` divided by its ratio."""
    base = (planted or simulate.default_planted())["scenarios"][SOURCE]
    redesign = copy.deepcopy(base)
    for host, ratio in by_host.items():
        redesign["host_factor"][host] = base["host_factor"][host] / ratio
    return base, redesign


def _one(task):
    """One simulation: its rows' `(kind, host, path, nodes, history, location, ratio, lo, hi, low_k)`, or the error that stopped it."""
    base, redesign, seeds, spread, B, shape, cells = task
    try:
        dictionaries = {"runs": load.read_dictionary(STUDY / "dictionary.json")}
        sets = []
        for spec, seed in zip((base, redesign), seeds):
            tables = simulate.simulate_dataset(spec, spread, seed, cells=cells, **shape)
            sets.append(load.from_columns({"runs": tables["runs"]}, dictionaries))
        rows = gain_table.gain_rows(sets[0], sets[1], B=B, seed=seeds[0], expected=cells)
        return [(r.kind, r.host, r.path, r.nodes, r.history, r.run_location, r.ratio, r.lo, r.hi, bool(r.low_k and np.isfinite(r.ratio))) for r in rows], None  # a cell with no ratio is a gated miss, never a low-k exemption
    except Exception as error:  # a simulation the estimator cannot read is a red run, reported with its seed
        return None, f"{type(error).__name__}: {error} (seeds {seeds})"


def run_gain_truth(
    sims: int,
    spread: float,
    seed: int,
    *,
    ratios: dict[str, dict[str, float]] | None = None,
    B: int = 10_000,
    dispatches: int = 9,
    runs_per_dispatch: int = 1,
    jobs: int = 1,
    progress: bool = False,
) -> GainTruth:
    """`sims` simulations of each planted scenario (default: 1x, 2x, 6x, 15x everywhere, and the per-OS mix).

    `ratios` maps a scenario name to the ratio of each host. The result does not depend on `jobs`.
    """
    scenarios = ratios or {**{f"x{r:g}": {h: r for h in MIXED} for r in RATIOS}, "mixed": dict(MIXED)}
    cells = gain_table.gain_cells_expected()
    shape = {"dispatches": dispatches, "runs_per_dispatch": runs_per_dispatch}
    started = time.perf_counter()
    pool = ProcessPoolExecutor(max_workers=jobs) if jobs > 1 else None
    groups, errors = [], []
    try:
        for name, by_host in scenarios.items():
            base, redesign = planted_pair(by_host)
            states = np.random.SeedSequence([seed, sum(map(ord, name))]).generate_state(2 * sims, dtype=np.uint32)
            tasks = [(base, redesign, (int(states[2 * i]), int(states[2 * i + 1])), spread, B, shape, cells) for i in range(sims)]
            outputs = map(_one, tasks) if pool is None else pool.map(_one, tasks, chunksize=1)
            identity, hits = None, []
            for i, (rows, error) in enumerate(outputs):
                if error is None and identity is not None and [r[:6] for r in rows] != [i[:6] for i in identity]:
                    error = "the estimator returned a different set of cells than the first simulation"
                if error is not None:
                    errors.append(f"{name} simulation {i}: {error}")
                    continue
                identity = identity or rows
                truth_of = np.array([by_host[r[1]] for r in rows])
                ratio, lo, hi = (np.array([r[k] for r in rows]) for k in (6, 7, 8))
                with np.errstate(invalid="ignore"):  # a missing interval (NaN bounds) compares False: a miss
                    hits.append((lo <= truth_of) & (truth_of <= hi))
                if progress and (i + 1) % 50 == 0:
                    print(f"  {name}: {i + 1}/{sims}, {time.perf_counter() - started:.0f} s", file=sys.stderr, flush=True)
            if not hits:
                continue
            held = np.array(hits)  # (sims, cells)
            kinds, hosts, few = (np.array([r[k] for r in identity]) for k in (0, 1, 9))
            for kind in sorted(set(kinds)):
                for host in sorted(set(hosts)):
                    for low in (False, True):
                        columns = (kinds == kind) & (hosts == host) & (few == low)
                        if columns.any():
                            rate, err = coverage_with_mc_error(held[:, columns])
                            groups.append(Group(name, kind, host, by_host[host], rate, err, held[:, columns].size, low))
    finally:
        if pool is not None:
            pool.shutdown()
    return GainTruth(groups, sims, spread, time.perf_counter() - started, errors)


def write_coverage(result: GainTruth, path: str | Path) -> None:
    """One row per scenario, kind of cell and host, for the findings report to print beside the gain table."""
    with open(path, "w", newline="") as handle:
        writer = csv.writer(handle, lineterminator="\n")
        writer.writerow(COVERAGE_HEADER)
        for g in result.groups:
            writer.writerow([g.scenario, g.kind, g.host, f"{g.planted:g}", 0.95, f"{g.measured:.4f}", f"{g.mc_error:.4f}", g.n, g.low_k, not g.low_k, g.ok(), result.sims, result.spread])


def write_sim_gain(out: Path | None = None, spread: float | None = None, seed: int = 20261210) -> list[Path]:
    """Generate the manifests `manifest.sim_gain_*.json` and the datasets they declare: the baseline and one redesign per planted ratio.

    The manifests copy the contract header of `manifest.sim_effect.json` and declare the `runs` dataset only.
    """
    out = out or STUDY / simulate.SIMULATED_PREFIX / "sim_gain"
    template = json.loads((STUDY / "manifest.sim_effect.json").read_text())
    commit = subprocess.run(["git", "rev-parse", "--short", "HEAD"], capture_output=True, text=True, cwd=STUDY).stdout.strip() or "unknown"
    spread = truth.pilot_spread() if spread is None else spread
    cells = gain_table.gain_cells_expected()
    sets = {"base": {h: 1.0 for h in MIXED}, **{f"x{r:g}": {h: r for h in MIXED} for r in RATIOS}, "mixed": dict(MIXED)}
    written = []
    for i, (name, by_host) in enumerate(sets.items()):
        base, redesign = planted_pair(by_host)
        spec = base if name == "base" else redesign
        tables = simulate.simulate_dataset(spec, spread, seed + i, cells=cells)
        simulate.write_dataset({"runs": tables["runs"]}, {"runs": out / name / "runs.csv"})
        manifest = copy.deepcopy(template)
        manifest["datasets"] = [{
            "id": "runs", "path": f"data/simulated/sim_gain/{name}/runs.csv", "format": "csv", "origin": "simulated-effect",
            "dictionary": "dictionary.json", "unit": "run_id",
            "provenance": {"code_commit": commit, "seeds": [seed + i],
                           "instrument": "rdm_analysis.gain_truth.write_sim_gain: the baseline (sim_null) and the redesign with each host's host_factor divided by the planted ratio "
                                         f"({', '.join(f'{h} {r:g}x' for h, r in by_host.items())}); `python -m rdm_analysis.gain_truth --write-manifests`; same seed, same bytes",
                           "dates": template["datasets"][0]["provenance"]["dates"]},
        }]
        target = STUDY / f"manifest.sim_gain_{name}.json"
        target.write_text(json.dumps(manifest, indent=2) + "\n")
        written.append(target)
    return written


def main(argv=None) -> int:
    """Run the known-truth run (exit 1 if a group fails) or write the simulated pairs."""
    parser = argparse.ArgumentParser(prog="python -m rdm_analysis.gain_truth", description=main.__doc__)
    parser.add_argument("--sims", type=int, default=1000, help="simulations per planted scenario")
    parser.add_argument("--B", type=int, default=10_000)
    parser.add_argument("--seed", type=int, default=20261210)
    parser.add_argument("--jobs", type=int, default=4)
    parser.add_argument("--spread", type=float, default=None, help="default: the pilot's (truth.pilot_spread)")
    parser.add_argument("--coverage-csv", type=Path, default=None)
    parser.add_argument("--write-manifests", action="store_true", help="write the manifests and datasets of the simulated pairs and stop")
    args = parser.parse_args(argv)
    if args.write_manifests:
        for path in write_sim_gain(spread=args.spread):
            print(path)
        return 0
    spread = truth.pilot_spread() if args.spread is None else args.spread
    result = run_gain_truth(args.sims, spread, args.seed, B=args.B, jobs=args.jobs, progress=True)
    for g in result.groups:
        print(f"{g.scenario:7s} {g.kind:10s} {g.host:7s} planted {g.planted:4g}x  {'low_k ' if g.low_k else 'gated '} coverage {g.measured:.3f} +- {g.mc_error:.3f}  n {g.n}  {'ok' if g.ok() else 'FAIL'}")
    print(f"{result.sims} simulations per scenario, spread {spread}, {result.seconds:.0f} s", file=sys.stderr)
    for e in result.errors[:10]:
        print(e, file=sys.stderr)
    if args.coverage_csv:
        write_coverage(result, args.coverage_csv)
    return 0 if result.ok else 1


if __name__ == "__main__":
    raise SystemExit(main())
