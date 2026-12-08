"""Guards of the runtime model: its totals, its sweep, its two generated files and the ceilings' coverage.

Run: uv run --with pytest pytest crates/rdm-bench/study/test_budget.py
The totals are pinned on the cell names of the pilot's grid (PILOT_PATHS), not on the live
cells_expected.csv, so a new cell cannot move them; the live file is read only by the coverage test.
"""
import csv
import importlib.util
import io
import os
import subprocess
import sys
from pathlib import Path

STUDY = Path(__file__).resolve().parent
_spec = importlib.util.spec_from_file_location("budget", STUDY / "budget.py")
budget = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(budget)

PILOT_PATHS = (
    ["ceiling_decode_typed", "ceiling_decode_value", "ceiling_digest", "ceiling_list_only", "ceiling_list_stat_nodes",
     "ceiling_read_no_revalidate", "ceiling_rev_one_encode", "ceiling_rev_two_encodes", "cold_open",
     "control_closure", "control_overhead", "control_planted_stat", "diagnostics", "single_node_read", "tree_rev",
     "warm_read_after_change", "warm_read_nochange"]
    + [f"conc_{k}_{p}{n}_w{w}" for k, p in (("procs", "p"), ("threads", "t")) for n in (1, 4, 16, 30) for w in (0, 1)]
    + [f"write_{k}_{m}" for k in ("batch_10", "comment", "create", "delete_subtree_10", "move", "replace") for m in ("fsync", "process")]
)
WIDE = ["ceiling_list_with_meta", "ceiling_stat_by_name", "ceiling_list_bulk_attr", "ceiling_list_statx_loop",
        "ceiling_list_statx_uring", "ceiling_decode_value_mimalloc"]
SIZES = (160, 500, 1600, 5000, 16000)


def pinned_args(paths=PILOT_PATHS, extra=()):
    args = budget.parse_args(list(extra))
    args.paths_by_host = {h: set(paths) for h in budget.HOSTS}
    return args


# The model against the wall clock of each pilot matrix (`budget.py --pilot-check`), pinned to the second: it moves with the
# per-file rates, the 16k cold open, the write-run term and the session count. The first fit missed these by 0.4x to 0.0007x.
PILOT_PROJECTED = {
    "mac": {"off": 46.0, "on": 74.5, "spread": 411.1, "wide": 7.3},
    "dlb2": {"off": 34.3, "on": 59.7, "spread": 101.1, "wide": 7.1},
    "bicmsi": {"off": 460.1, "on": 826.5, "spread": 4253.5, "wide": 162.1},
}


def test_recommended_totals():
    """The three totals with the defaults (n = 16), the seconds behind them (rounding cannot hide a drift), and the model
    against each pilot matrix: the 16k cold open, the write-run term and the one-session-per-run-index count all move them."""
    args = pinned_args()
    want = {"mac": ("1h38", 5882), "dlb2": ("39m38", 2378), "bicmsi": ("12h28", 44898)}
    for name, (text, secs) in want.items():
        total, _ = budget.total_of(name, args.meas[name], args, budget.role_grid(name, args))
        assert budget.hms(total) == text, name
        assert abs(total - secs) <= 1.0, (name, total)
    for host, matrix, _, projected in budget.pilot_check(budget.parse_args([])):
        assert abs(projected - PILOT_PROJECTED[host][matrix]) <= 0.5, (host, matrix, projected)


def test_sweep_rungs():
    """Rungs A to K of the sweep, each host, as the design note prints them."""
    rows = {label.split()[0]: [budget.hms(t) for t in secs] for label, secs in budget.sweep_rows(pinned_args())}
    assert rows == {
        "A": ["3h32", "1h24", "14h33"], "B": ["3h20", "1h15", "13h33"], "C": ["2h20", "1h05", "12h34"],
        "D": ["2h01", "1h03", "12h34"], "E": ["1h38", "39m38", "12h28"], "F": ["2h01", "1h03", "12h34"],
        "G": ["1h04", "31m47", "8h07"], "K": ["1h33", "35m48", "12h25"], "H": ["1h38", "39m38", "12h28"],
        "I": ["1h15", "30m47", "9h03"],
    }


def _table(args):
    result = {}
    for name in budget.HOSTS:
        host, rows, extra = budget.per_host(name, args.meas[name], args, budget.role_grid(name, args))
        result[name] = {"rows": rows}
    buf = io.StringIO(newline="")
    budget.emit_cost_table(args, result, buf)
    return buf.getvalue()


def test_emit_is_deterministic():
    """Same bytes twice in one process, and across processes with different hash seeds (no set order leaks in)."""
    args = pinned_args()
    assert _table(args) == _table(args)
    outs = []
    for seed in ("1", "2"):
        out = STUDY / f".det_{seed}.csv"
        try:
            subprocess.run([sys.executable, "-s", str(STUDY / "budget.py"), "--emit", str(out), "--quiet"], check=True,
                           env={**os.environ, "PYTHONHASHSEED": seed}, stdout=subprocess.DEVNULL)
            outs.append(out.read_bytes())
        finally:
            out.unlink(missing_ok=True)
    assert outs[0] == outs[1]
    assert outs[0].count(b"\n") == len(outs[0].splitlines()) and b"\r" not in outs[0]


def test_every_ceiling_has_a_row():
    """Every ceiling_ row of cells_expected.csv, and each of the six wide names at every size, is priced and labelled A;
    every ceiling_ cell of the role grid has a row in the emitted table, labelled A."""
    args = budget.parse_args([])                     # the live cells_expected.csv
    live = [r for r in args.expected if r["path"].startswith("ceiling_")]
    assert live, "cells_expected.csv has no ceiling_ rows"
    for r in live:
        model_host = next(h for h in budget.HOSTS if r["host"] in budget.HOST_ALIASES[h])
        host = budget.Host(model_host, args.meas[model_host], args.sigma)
        assert budget.iteration(host, r["path"], int(r["nodes"]), int(r["history"]))[2] == "A", r
    for name in budget.HOSTS:
        host = budget.Host(name, args.meas[name], args.sigma)
        for path in WIDE:
            for n in SIZES:
                for h in (1, 10):
                    t, arm, label = budget.iteration(host, path, n, h)
                    assert label == "A" and t > 0.0 and arm == 0.0, (name, path, n, h)
    wide_args = pinned_args(PILOT_PATHS + WIDE)      # the merged tree: the six names are cells of every host
    table = list(csv.DictReader(io.StringIO(_table(wide_args))))
    for name in budget.HOSTS:
        grid = [r for r in budget.role_grid(name, wide_args) if r["path"].startswith("ceiling_")]
        for g in grid:
            hit = [t for t in table if (t["host"], t["build_profile"], t["path"], t["nodes"], t["history"]) == (name, g["build_profile"], g["path"], g["nodes"], g["history"])]
            assert len(hit) == 1 and hit[0]["label"] == "A", g
        assert {g["path"] for g in grid} == {p for p in PILOT_PATHS + WIDE if p.startswith("ceiling_")}


def test_grid_counts():
    """The role grid from cell names alone: 120, 120 and 79 cells, and the host rule of bic-msi."""
    args = pinned_args()
    grids = {name: budget.role_grid(name, args) for name in budget.HOSTS}
    assert {n: len(g) for n, g in grids.items()} == {"mac": 120, "dlb2": 120, "bicmsi": 79}
    for name, g in grids.items():
        battery = [r for r in g if r["role"] == "battery"]
        assert len(battery) == 3 * 5 * 2 + 1 and {r["runs"] for r in battery} == {16}
        assert {r["build_profile"] for r in battery} == {"off"}
        assert [r for r in g if r["path"] == "conc_procs_p30_w0"][0]["nodes"] == "16000"
        probes = [r for r in g if r["role"] in ("P1", "P2", "P3")]
        assert {r["runs"] for r in probes} == {3} and {r["build_profile"] for r in probes} == {"on"}
        assert {r["nodes"] for r in g if r["role"] == "P3"} == ({"1600", "16000"} if name != "bicmsi" else {"1600"})
        assert {r["nodes"] for r in g if r["role"] == "P4"} == ({"16000"} if name != "bicmsi" else set())
        control = {(r["path"], r["build_profile"]): r["runs"] for r in g if r["role"] == "control"}
        assert control[("control_overhead", "off")] == control[("control_overhead", "on")] == 16
        assert control[("control_closure", "on")] == control[("control_planted_stat", "on")] == 3
    assert max(int(r["nodes"]) for r in grids["bicmsi"] if r["role"] in ("P1", "P2", "P3")) == 1600


def test_new_cell_lands_in_its_role_by_prefix():
    """A cell name never seen before goes to its role by its prefix, with no code change."""
    args = pinned_args(PILOT_PATHS + ["ceiling_zzz_new"])
    for name, sizes in (("mac", {"1600", "16000"}), ("dlb2", {"1600", "16000"}), ("bicmsi", {"1600"})):
        rows = [r for r in budget.role_grid(name, args) if r["path"] == "ceiling_zzz_new"]
        assert {r["nodes"] for r in rows} == sizes and {r["role"] for r in rows} == {"P3"}
    args = pinned_args(PILOT_PATHS + ["write_zzz_new_process", "conc_procs_p99_w0"])
    roles = {r["path"]: r["role"] for r in budget.role_grid("mac", args) if r["path"] in ("write_zzz_new_process", "conc_procs_p99_w0")}
    assert roles == {"write_zzz_new_process": "P2", "conc_procs_p99_w0": "P4"}


def test_every_row_carries_a_label():
    """No row without a provenance letter: M, I, E or A, possibly a composite of them, never empty."""
    table = list(csv.DictReader(io.StringIO(_table(pinned_args()))))
    assert len(table) == 319
    assert all(r["label"] and set(r["label"]) <= set("MIEA/") for r in table)


def test_emit_grid_reproduces_cells_expected():
    """Regenerating the grid gives cells_expected.csv byte for byte: the three machines' role rows and the CI runners' rows."""
    out = io.StringIO()
    budget.emit_grid(budget.parse_args([]), out)
    with open(STUDY / "cells_expected.csv", newline="") as fh:
        assert out.getvalue() == fh.read()
