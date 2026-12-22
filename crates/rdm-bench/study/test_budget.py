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
    "mac": {"off": 45.2, "on": 73.5, "spread": 402.7, "wide": 7.3},
    "dlb2": {"off": 33.9, "on": 59.0, "spread": 94.6, "wide": 7.1},
    "bicmsi": {"off": 412.1, "on": 754.7, "spread": 3764.6, "wide": 162.1},
}


def test_recommended_totals():
    """The three totals with the defaults (n = 16), the seconds behind them (rounding cannot hide a drift), and the model
    against each pilot matrix: the 16k cold open, the write-run term and the one-session-per-run-index count all move them."""
    args = pinned_args()
    want = {"mac": ("1h34", 5689), "dlb2": ("38m28", 2308), "bicmsi": ("11h47", 42421)}  # the capacity cell has no reader to open (concurrency_probe)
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
        "A": ["3h29", "1h22", "13h27"], "B": ["3h18", "1h13", "12h27"], "C": ["2h19", "1h05", "11h53"],
        "D": ["1h58", "1h01", "11h53"], "E": ["1h34", "38m28", "11h47"], "F": ["1h58", "1h01", "11h53"],
        "G": ["1h01", "30m37", "7h26"], "K": ["1h30", "34m48", "11h44"], "H": ["1h34", "38m28", "11h47"],
        "I": ["1h13", "29m55", "8h42"],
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
    """The role grid from cell names alone: 119, 119 and 78 cells, and the host rule of bic-msi."""
    args = pinned_args()
    grids = {name: budget.role_grid(name, args) for name in budget.HOSTS}
    assert {n: len(g) for n, g in grids.items()} == {"mac": 119, "dlb2": 119, "bicmsi": 78}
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
        assert control[("control_closure", "on")] == 3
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
    assert len(table) == 316
    assert all(r["label"] and set(r["label"]) <= set("MIEA/") for r in table)


def test_emit_grid_reproduces_cells_expected():
    """Regenerating the grid gives cells_expected.csv byte for byte: the three machines' role rows and the CI runners' rows."""
    out = io.StringIO()
    budget.emit_grid(budget.parse_args([]), out)
    with open(STUDY / "cells_expected.csv", newline="") as fh:
        assert out.getvalue() == fh.read()


def test_write_path_grids_reproduce_their_files():
    """Each named grid of the write path is the file the harness embeds, byte for byte, and names only cells the harness registers."""
    registered = set(budget.WRITE_PATH_WRITES) | {budget.WRITE_PATH_CONC, budget.WRITE_PATH_PROJECTION}
    registered |= {budget.CONC_ONE_WRITER, budget.CONC_CAPACITY}
    # Probe P1's grid is not embedded: it records the cell as it ran (`conc_procs_p30_wp1`, 29 readers), which the harness no longer registers.
    registered_by_grid = {"write_path_probe_p1": registered | {budget.PROBE_P1_ONE_WRITER}}
    for name, file in (("write_leaf_probe", "write_leaf_probe.csv"), ("write_path", "write_path.csv"),
                       ("write_path_concurrency", "write_path_concurrency.csv"), ("write_path_probe_p1", "write_path_probe_p1.csv")):
        args = budget.parse_args(["--grid", name])
        out = io.StringIO(newline="")
        budget.emit_named_grid(args, out)
        with open(STUDY / "grids" / file, newline="") as fh:
            assert out.getvalue() == fh.read(), name
        rows = list(csv.DictReader(io.StringIO(out.getvalue())))
        assert {r["path"] for r in rows} <= registered_by_grid.get(name, registered)
        assert {r["host"] for r in rows} == set(budget.HOSTS)


def test_the_ci_grid_is_the_model_hosts_write_path_for_each_runner():
    """`write_path_ci` is the file CI passes to `matrix --cells`: each runner has the rows of the lab host it aliases (the battery
    and the stage grid, the latter to 16k on every runner), named for the runner, nine runs a cell, and only registered cells."""
    registered = set(budget.WRITE_PATH_WRITES) | {budget.WRITE_PATH_CONC, budget.WRITE_PATH_PROJECTION}
    args = budget.parse_args(["--grid", "write_path_ci"])
    out = io.StringIO(newline="")
    budget.emit_named_grid(args, out)
    with open(STUDY / "grids" / "write_path_ci.csv", newline="") as fh:
        assert out.getvalue() == fh.read()
    rows = list(csv.DictReader(io.StringIO(out.getvalue())))
    assert {r["host"] for r in rows} == set(budget.CI_HOSTS) and {r["path"] for r in rows} <= registered
    assert {r["runs"] for r in rows} == {"9"}
    key = lambda r: (r["nodes"], r["history"], r["path"], r["build_profile"], r["role"])
    probe = budget.parse_args(["--bicmsi-probe-max", "16000"])
    for runner in budget.CI_HOSTS:
        model = budget.ci_model_host(runner)
        want = sorted(key(r) for r in budget.write_path_grid(model, probe) + budget.write_leaf_probe_grid(model, probe))
        assert sorted(key(r) for r in rows if r["host"] == runner) == want, runner


def _coverage(tmp_path, *flags):
    """check_coverage.py on an empty runs.csv, with `flags`: its summary line and its problem lines."""
    spec = importlib.util.spec_from_file_location("check_coverage", STUDY / "check_coverage.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    (tmp_path / "runs.csv").write_text(",".join(module.RUNS_COLUMNS) + "\n")
    done = subprocess.run([sys.executable, str(STUDY / "check_coverage.py"), "--host", "mac", "--data", str(tmp_path), *flags],
                          capture_output=True, text=True)
    return done.stdout, [l for l in done.stderr.splitlines() if l.startswith("problem:")]


def test_check_coverage_reads_the_write_grid_by_name(tmp_path):
    """`--grid write_path` expects the 123 cells of the write path's grid for the host and not the read path's file; the default is the read path's."""
    for name, file in (("write_path", "write_path.csv"), ("write_leaf_probe", "write_leaf_probe.csv")):
        with open(STUDY / "grids" / file, newline="") as fh:
            want = sum(1 for r in csv.DictReader(fh) if r["host"] == "mac")
        summary, problems = _coverage(tmp_path, "--grid", name)
        assert f"expected={want} " in summary, (name, summary)
        assert len(problems) == want, name
    both, _ = _coverage(tmp_path, "--grid", "write_path,write_leaf_probe")
    assert "expected=151 " in both, both
    default, _ = _coverage(tmp_path)
    assert "expected=151 " not in default and "expected=123 " not in default, default
    baseline, _ = _coverage(tmp_path, "--grid", "write_path_baseline")
    assert "expected=123 " in baseline, baseline


def test_the_write_path_battery_asks_every_write_cell_at_every_size():
    """C1 and C2 need each write cell at five sizes and both histories, profile off; C5 and C8 the writers among readers at 16k."""
    args = budget.parse_args([])
    rows = [r for r in budget.write_path_grid("mac", args)]
    for cell in budget.WRITE_PATH_WRITES:
        got = {(int(r["nodes"]), int(r["history"])) for r in rows if r["path"] == cell}
        # The clock cells are the stage probe's: the battery does not ask them.
        want = set() if cell in budget.CLOCK_CELLS else {(n, h) for n in SIZES for h in (1, 10)}
        assert got == want, cell
    assert {r["build_profile"] for r in rows} == {"off"}
    assert [(r["nodes"], r["history"]) for r in rows if r["path"] == budget.WRITE_PATH_CONC] == [("16000", "10")]
    probe = budget.write_leaf_probe_grid("mac", args)
    assert {(r["nodes"], r["history"], r["build_profile"], r["runs"]) for r in probe} == {("1600", "10", "on", 3), ("16000", "10", "on", 3)}
    assert {r["nodes"] for r in budget.write_leaf_probe_grid("bicmsi", args)} == {"1600"}


def test_a_window_with_writer_processes_is_a_writer_cell():
    """`_w4` is four writer processes, `_w1` a thread of the parent, `_w0` none; every one with a writer is priced as a writer cell."""
    assert [budget.writer_procs(p) for p in ("conc_procs_p30_w4", "conc_procs_p30_w1", "conc_procs_p30_w0", "conc_threads_t4_w1")] == [4, 0, 0, 0]
    assert [budget.has_writer(p) for p in ("conc_procs_p30_w4", "conc_procs_p30_w1", "conc_procs_p30_w0")] == [True, True, False]


def test_the_projection_cell_is_declared_skipped_in_the_grid_and_checked_by_coverage():
    """`project_outline` carries its reason in the grid's `skip_reason` column; coverage accepts exactly that reason and nothing else."""
    import check_coverage
    rows = list(csv.DictReader(open(STUDY / "cells_expected.csv", newline="")))
    declared = {(r["path"], r["skip_reason"]) for r in rows if r["skip_reason"]}
    assert declared == {("project_outline", "needs GraphView (graph_view)")}
    cell = next(r for r in rows if r["path"] == "project_outline" and r["host"] == "mac")
    keys = {k: cell[k] for k in ("host", "nodes", "history", "path", "build_profile")}
    def run(reason, excluded="1"):
        row = {c: "NA" for c in check_coverage.RUNS_COLUMNS} | keys | dict(run_id="r1", excluded=excluded, exclusion_reason=reason, signature_ok="1")
        return check_coverage.check_coverage([cell], [row], "mac")[0]
    assert run("needs GraphView (graph_view)") == []
    assert run("child_failed: boom") != []
    assert run("some other reason") != []
    assert run("NA", excluded="0") != []


def test_the_capacity_cell_has_no_reader_and_a_writer_process_each_and_one_writer_costs_what_four_do():
    assert (budget.writer_procs("conc_procs_c11_r30"), budget.reader_procs("conc_procs_c11_r30")) == (30, 0)
    assert (budget.writer_procs("conc_procs_p27_wp1"), budget.writer_procs("conc_procs_p30_w4")) == (1, 4)
    assert budget.writer_procs("conc_procs_p30_w1") == 0 and budget.writer_procs("conc_procs_p30_w0") == 0
    assert all(budget.has_writer(p) for p in ("conc_procs_p27_wp1", "conc_procs_c11_r30", "conc_procs_p30_w4", "conc_procs_p4_w1"))
    assert not budget.has_writer("conc_procs_p30_w0")
    args = budget.parse_args([])
    def per_run(host, path, build="on"):
        row = {"host": host, "nodes": "16000", "history": "10", "path": path, "build_profile": build, "runs": "3", "role": "probe_p1", "read_setting": "any", "drift_control": "0"}
        return budget.per_host(host, args.meas[host], args, [row])[1][0]["per_run"]
    for host in budget.HOSTS:
        # the same 26 readers to open and the same window as four writers, but three writer processes less; the capacity cell has 30 writers and no reader
        assert per_run(host, "conc_procs_p27_wp1") <= per_run(host, "conc_procs_p30_w4")
        assert per_run(host, "conc_procs_c11_r30") < per_run(host, "conc_procs_p30_w4")


def test_probe_p1_runs_the_16k_cells_on_bicmsi_the_battery_grid_prices_per_host():
    args = budget.parse_args([])
    assert {r["nodes"] for r in budget.write_path_probe_p1_grid("bicmsi", args)} == {"1600", "16000"}
    assert len(budget.write_path_concurrency_grid("mac", args)) == 8 and {r["runs"] for r in budget.write_path_probe_p1_grid("mac", args)} == {3}


def test_print_measured_keeps_build_frac_when_no_run_dir_holds_a_profiled_cold_open(tmp_path, capsys):
    # A write-path probe is profile-off: it has no cold_open at 1600x10 with the profile on, and once divided by zero.
    cols = ["run_id", "excluded", "path", "nodes", "history", "build_profile", "median_ns", "wall_ns"]
    rows = [["r0", "0", "write_create_process", "160", "1", "off", "2000000", "9000000"],
            ["r1", "0", "conc_procs_p30_w4", "16000", "10", "off", "NA", "31000000000"]]
    (tmp_path / "runs.csv").write_text("\n".join(",".join(r) for r in [cols, *rows]) + "\n")
    budget.main(["--print-measured", "--runs-dir", f"dlb2={tmp_path}"])
    out = capsys.readouterr().out
    assert "build_frac kept" in out
    assert repr(budget.MEASURED["dlb2"]["build_frac"]) in out
    assert "('write_create_process', 160, 1): 0.002," in out
    assert '"mac"' not in out
