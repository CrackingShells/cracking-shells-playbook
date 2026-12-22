#!/usr/bin/env python3
"""Runtime budget of the rdm read-path benchmark: the per-cell cost table and the role-based grid.

    python3 -I budget.py [--full runtime_table.md] [--sweep] [--emit cost_table.csv] [--emit-grid [grid.csv]]

Everything the model needs is in this file or named by an argument: the measured pilot rows are the
`MEASURED` table below (regenerate it with `--print-measured` from the pilot's run directories given
by `--runs-dir`), the cell names come from `--cells` (default: `cells_expected.csv` beside this script).
Constants are tagged MEASURED (with source), OWNER (the brief) or ASSUMED (to be replaced by a probe,
`host_probe.py`, on the host; the table says which rows depend on it).

Provenance letters in the tables: M measured at that very cell, I interpolated between measured sizes,
E extrapolated beyond the measured sizes, A resting on an assumption (no pilot data for that path).
The model lives here only; the Rust harness embeds `cost_table.csv` and holds no model of its own.
"""
import argparse, csv, collections, math, statistics as st, sys
from pathlib import Path

STUDY = Path(__file__).resolve().parent
HOSTS = ["mac", "dlb2", "bicmsi"]
# The CI runners: they run cells for the grid but have no cost rows ("no model"), so they never join HOSTS.
CI_HOSTS = ["ubuntu", "macos", "windows"]
# cells_expected.csv names a machine by its hostname or by its CI runner label; both mean the same model host.
HOST_ALIASES = {"mac": {"mac", "macos"}, "dlb2": {"dlb2", "ubuntu"}, "bicmsi": {"bicmsi", "windows"}}

# ---- constants --------------------------------------------------------------------------------------
# Cores that a parallel phase may use (the owner keeps the rest). OWNER/ASSUMED.
CORES = {"mac": 12, "dlb2": 14, "bicmsi": 14}
# File-system speed relative to the Mac, from MEASURED generation of 1.6k aged: 225 s Mac, 432 s dlb2, 45.9 min bic-msi.
FS_FACTOR = {"mac": 1.0, "dlb2": 432 / 225, "bicmsi": 45.9 * 60 / 225}
# Process start + first allocation, s. ASSUMED (Windows slower).
T_START = {"mac": 0.03, "dlb2": 0.03, "bicmsi": 0.15}
# MEASURED today on the Mac (n800 aged master, 10,400 files, APFS): copy with the harness's method
# (read, create, write, set_modified), us per file; tar+gzip pack and unpack, us per file;
# directory clonefile(2), us per file. Other hosts: x FS_FACTOR (ASSUMED until probed).
COPY_US_MAC, PACK_US_MAC, UNPACK_US_MAC, CLONE_US_MAC = 140.0, 423.0, 450.0, 20.0
CHMOD_US_MAC = 10.0                       # ASSUMED: chmod u+w of a cloned read-only tree
GZ_BYTES_PER_FILE = 1_834_605 / 10_400    # MEASURED: tar (pax) + gzip of the n800 aged master
RAW_BYTES_PER_FILE = 4_985_796 / 10_400   # MEASURED: bytes of the same master
LINK_MB_S = 20.0                          # ASSUMED ssh throughput; the archive is tens of MB so this barely matters
D_CLONE_DERIVE = 4.5e-6                   # MEASURED (bench_generator 00-design section 4): clone + derive, s per node per store call
WINDOW_DEFAULT = 35                       # cells/mod.rs WINDOW_S
WINDOW_MIN_MEASURED_S, WINDOW_LONGEST_READS = 30, 3   # cells/concurrency.rs MIN_MEASURED_S, LONGEST_READS

def sized_window(nominal, longest_s):
    """The window the harness runs (cells/concurrency.rs `window_seconds`): the measured part is the larger of 30 s and 3 times the
    longest read seen in warm-up, and the warm-up the window discards (a seventh of it) is added."""
    measured = max(WINDOW_MIN_MEASURED_S, math.ceil(WINDOW_LONGEST_READS * longest_s))
    return max(nominal, math.ceil(measured * 7 / 6))
# Generation on the Mac, MEASURED, seconds, store API with GenFs, Process tier (bench_generator 00-design section 4;
# n=800 rows measured for this note, load 2).
GEN_AGED = {160: 4.5, 500: 29.0, 800: 60.3, 1600: 282.6}
GEN_FRESH = {800: 2.4, 1600: 7.7, 16000: 845.8}
SHARDS, SPINE = 20, 21                    # level-1 subtrees of the fanout-20 tree; root + 20 level-1 nodes
GEN_WORKERS, GEN_EFF = 6, 0.8             # ASSUMED parallel efficiency of generation workers
READONLY_US, HASH_US, UNION_US = 42.0, 33.0, 20.0   # MEASURED (readonly, hash) / ASSUMED (union by rename) per file
SETTLE_S = 3.0
# FITTED on the pilot's own matrices (sessions harness d5ce18a8; `--pilot-check` prints each matrix against its wall clock).
# Cold open of one session at 16k aged (208 000 files): the model's open there (7.7 s, 4.1 s, 78 s, extrapolated from the
# small masters) plus what the ten 16k sessions of each host's `spread` matrix spent beyond it: (actual - projected) / 10.
COLD_OPEN_16K_AGED_S = {"mac": 33.8, "dlb2": 4.73, "bicmsi": 220.3}
# Fixed seconds of one write run beyond its restore: least squares of (actual - projected) over the host's `on` and `off`
# matrices, which hold 25 and 5 write runs. Zero on the Mac and dlb2, whose matrices the model already over-projects.
WRITE_RUN_S = {"mac": 0.0, "dlb2": 0.0, "bicmsi": 8.54}
# Wide ceilings (cells_ceilings_wide), us per file, ASSUMED until the pilot runs them: R02 probe 1.2 us for the
# listing's metadata on bic-msi, about 1 us each way on the Mac and dlb2.
LISTMETA_US = {"mac": 1.0, "dlb2": 1.0, "bicmsi": 1.2}
BULK_US = 1.0
# Today's harness (cells/mod.rs): warmup 2, k 10, budget 30 s, MIN_K 5; cold_open warmup 0, k 1.
# ------------------------------------------------------------------------------------------------------

# ---- measured pilot rows ----------------------------------------------------------------------------
# {host: {build_frac, rows}}: rows are the median over kept runs of the per-run median, seconds, build off
# preferred; build_frac is the share of a cold open spent in `entries.build.*` (profile-on, 1.6k aged).
# Source: the pilot's runs.csv and stages.csv of the Mac, dlb2 and bic-msi (recompute: --print-measured).
MEASURED = {
    "mac": {"build_frac": 0.09680527909002887, "rows": {
        ('ceiling_decode_typed', 160, 1): 0.000377479,
        ('ceiling_decode_value', 160, 1): 0.001931958,
        ('ceiling_digest', 160, 1): 3.6833e-05,
        ('ceiling_list_only', 160, 1): 0.000148917,
        ('ceiling_list_stat_nodes', 160, 1): 0.0002919375,
        ('ceiling_read_no_revalidate', 160, 1): 1.099688e-08,
        ('ceiling_rev_one_encode', 160, 1): 0.000780604,
        ('ceiling_rev_two_encodes', 160, 1): 0.000954187,
        ('cold_open', 160, 1): 0.013291709,
        ('cold_open', 160, 10): 0.070109792,
        ('cold_open', 1600, 1): 0.135169708,
        ('cold_open', 1600, 10): 0.761804916,
        ('control_closure', 1600, 10): 0.066626563,
        ('control_overhead', 1600, 10): 0.06710372925,
        ('control_planted_stat', 1600, 10): 0.0670892295,
        ('diagnostics', 160, 1): 0.0012420205,
        ('single_node_read', 160, 1): 0.0007468125,
        ('tree_rev', 160, 1): 0.0007507705,
        ('warm_read_nochange', 160, 1): 0.0006975,
        ('warm_read_nochange', 160, 10): 0.004916729,
        ('warm_read_nochange', 1600, 1): 0.0073856665,
        ('warm_read_nochange', 1600, 10): 0.067516729,
        ('warm_read_nochange', 16000, 10): 0.7719894375,
        ('write_comment_fsync', 160, 1): 0.001848125,
        ('write_comment_process', 160, 1): 0.0018152495,
        ('write_create_process', 160, 1): 0.002860125,
        ('write_replace_process', 160, 1): 0.0024872495,
    }},
    "dlb2": {"build_frac": 0.29331015478905603, "rows": {
        ('ceiling_decode_typed', 160, 1): 0.000624082,
        ('ceiling_decode_value', 160, 1): 0.002675476,
        ('ceiling_digest', 160, 1): 2.80065e-05,
        ('ceiling_list_only', 160, 1): 9.52785e-05,
        ('ceiling_list_stat_nodes', 160, 1): 0.000146136,
        ('ceiling_read_no_revalidate', 160, 1): 9.868420000000001e-09,
        ('ceiling_rev_one_encode', 160, 1): 0.0014518105,
        ('ceiling_rev_two_encodes', 160, 1): 0.00163614,
        ('cold_open', 160, 1): 0.009624719,
        ('cold_open', 160, 10): 0.055270919,
        ('cold_open', 1600, 1): 0.09457545,
        ('cold_open', 1600, 10): 0.391104806,
        ('control_closure', 1600, 10): 0.044420187,
        ('control_overhead', 1600, 10): 0.042587694,
        ('control_planted_stat', 1600, 10): 0.044848466,
        ('diagnostics', 160, 1): 0.0011694275,
        ('single_node_read', 160, 1): 0.000478683,
        ('tree_rev', 160, 1): 0.0005160905,
        ('warm_read_nochange', 160, 1): 0.000566167,
        ('warm_read_nochange', 160, 10): 0.003371692,
        ('warm_read_nochange', 1600, 1): 0.004776496,
        ('warm_read_nochange', 1600, 10): 0.0425252025,
        ('warm_read_nochange', 16000, 10): 0.6088128935,
        ('write_comment_fsync', 160, 1): 0.0026216555,
        ('write_comment_process', 160, 1): 0.001031521,
        ('write_create_process', 160, 1): 0.001573982,
        ('write_replace_process', 160, 1): 0.0016071965,
    }},
    "bicmsi": {"build_frac": 0.06583528607322939, "rows": {
        ('ceiling_decode_typed', 160, 1): 0.00092385,
        ('ceiling_decode_value', 160, 1): 0.01298815,
        ('ceiling_digest', 160, 1): 0.00012345,
        ('ceiling_list_only', 160, 1): 0.0017172,
        ('ceiling_list_stat_nodes', 160, 1): 0.0286268,
        ('ceiling_read_no_revalidate', 160, 1): 5.3626000000000007e-08,
        ('ceiling_rev_one_encode', 160, 1): 0.00461315,
        ('ceiling_rev_two_encodes', 160, 1): 0.00592675,
        ('cold_open', 160, 1): 0.0831837,
        ('cold_open', 160, 10): 0.3036252,
        ('cold_open', 1600, 1): 0.5043635,
        ('cold_open', 1600, 10): 9.1227812,
        ('control_closure', 1600, 10): 4.7017367,
        ('control_overhead', 1600, 10): 4.5445683,
        ('control_planted_stat', 1600, 10): 4.6529938,
        ('diagnostics', 160, 1): 0.0084388,
        ('single_node_read', 160, 1): 0.0598852,
        ('tree_rev', 160, 1): 0.0075446,
        ('warm_read_nochange', 160, 1): 0.00722255,
        ('warm_read_nochange', 160, 10): 0.05328585,
        ('warm_read_nochange', 1600, 1): 0.0826025,
        ('warm_read_nochange', 1600, 10): 4.7305568,
        ('warm_read_nochange', 16000, 10): 44.1527637,
        ('write_comment_fsync', 160, 1): 0.0187222,
        ('write_comment_process', 160, 1): 0.01285275,
        ('write_create_process', 160, 1): 0.01733035,
        ('write_replace_process', 160, 1): 0.12378675,
    }},
}

def files_of(n, h):  # record files of a master: 2N fresh, 13N aged
    return 2 * n if h == 1 else 13 * n

def dir_of(n, h):    # entries of the biggest record directory (_amendments)
    return n * h

def gm(xs):
    return math.exp(sum(math.log(x) for x in xs) / len(xs))

def loglog(points, x, tail_slope=1.0):
    """Piecewise log-log interpolation of {x: y}; below the range slope `tail_slope`, above it the last slope is the caller's."""
    xs = sorted(points)
    if x in points:
        return points[x]
    if x < xs[0]:
        return points[xs[0]] * (x / xs[0]) ** tail_slope
    for a, b in zip(xs, xs[1:]):
        if a < x < b:
            s = math.log(points[b] / points[a]) / math.log(b / a)
            return points[a] * (x / a) ** s
    a, b = xs[-2], xs[-1]
    s = math.log(points[b] / points[a]) / math.log(b / a)
    return points[b] * (x / b) ** s

# ---- pilot data (only to regenerate MEASURED) -------------------------------------------------------
def load_runs(dirs_by_host):
    """{host: {(path, nodes, history, build): [run rows]}} from the runs.csv of each directory of the host."""
    out = {}
    for host, dirs in dirs_by_host.items():
        groups = collections.defaultdict(list)
        for d in dirs:
            with open(Path(d) / "runs.csv", newline="") as fh:
                for r in csv.DictReader(fh):
                    if r["excluded"] == "0" and r["median_ns"] not in ("NA", ""):
                        groups[(r["path"], int(r["nodes"]), int(r["history"]), r["build_profile"])].append(r)
        out[host] = groups
    return out

def measured_table(groups):
    """{(path, nodes, history): seconds}, the median over runs of the per-run median; build off preferred."""
    t = {}
    for (p, n, h, b), rs in sorted(groups.items(), key=lambda kv: kv[0][3] != "off"):
        if (p, n, h) not in t or b == "off":
            t[(p, n, h)] = st.median(float(r["median_ns"]) for r in rs) / 1e9
    return t

def build_fraction_from(dirs):
    """Share of a cold open that is `entries.build.*` (inclusive), from the profile-on stages of cold_open at 1.6k aged
    in the first directory that ran it; None when none did (a profile-off probe, such as the write path's)."""
    for d in map(Path, dirs):
        with open(d / "runs.csv", newline="") as fh:
            runs = {r["run_id"]: r for r in csv.DictReader(fh) if r["excluded"] == "0"}
        wall = {k: float(r["wall_ns"]) for k, r in runs.items() if r["path"] == "cold_open" and r["nodes"] == "1600" and r["history"] == "10" and r["build_profile"] == "on"}
        if not wall or not (d / "stages.csv").exists():
            continue
        with open(d / "stages.csv", newline="") as fh:
            inc = sum(float(s["inclusive_ns"]) for s in csv.DictReader(fh)
                      if s["run_id"] in wall and s["kind"] == "span" and s["stage"].startswith("entries.build.") and s["inclusive_ns"] != "NA")
        return inc / sum(wall.values())
    return None

def measure_from(dirs_by_host, current=None):
    """The MEASURED structure from run directories. A host whose directories hold no profile-on cold open at 1.6k aged
    keeps its current build_frac, and says so in `build_frac_kept`."""
    current = MEASURED if current is None else current
    runs = load_runs(dirs_by_host)
    out = {}
    for h, dirs in dirs_by_host.items():
        frac = build_fraction_from(dirs)
        out[h] = {"build_frac": current[h]["build_frac"] if frac is None else frac, "build_frac_kept": frac is None,
                  "rows": measured_table(runs[h])}
    return out

def print_measured(meas):
    print("MEASURED = {")
    for h in (h for h in HOSTS if h in meas):
        if meas[h].get("build_frac_kept"):
            print(f"    # {h}: build_frac kept, since no --runs-dir of {h} holds a profile-on cold_open at 1600x10")
        print(f'    "{h}": {{"build_frac": {meas[h]["build_frac"]!r}, "rows": {{')
        for k in sorted(meas[h]["rows"]): print(f"        ({k[0]!r}, {k[1]}, {k[2]}): {meas[h]['rows'][k]!r},")
        print("    }},")
    print("}")

# ---- cost model ------------------------------------------------------------------------------------
class Host:
    def __init__(self, name, meas, sigma, sigma_floor=0.0):
        self.name, self.sigma, self.sigma_floor = name, sigma, sigma_floor
        self.m = meas["rows"]
        self.build_frac = meas["build_frac"]
        warm = {(n, h): self.m[("warm_read_nochange", n, h)] for (p, n, h) in self.m if p == "warm_read_nochange"}
        cold = {(n, h): self.m[("cold_open", n, h)] for (p, n, h) in self.m if p == "cold_open"}
        # per-file rates keyed by the biggest directory D (the bic-msi jump follows it or the file count: unresolved, see note)
        rw, rq = collections.defaultdict(list), collections.defaultdict(list)
        for (n, h), t in warm.items():
            rw[dir_of(n, h)].append(t / files_of(n, h))
            if (n, h) in cold:
                rq[dir_of(n, h)].append((cold[(n, h)] - t) / files_of(n, h))
        self.rw = {d: gm(v) for d, v in rw.items()}
        self.rq = {d: gm(v) for d, v in rq.items()}
        self.dmeas = set(self.rw)
        # The pilot's sessions at 16k aged (the spread cell) are the only 16k data: their cold open sets the read part's rate there.
        warm16 = ("warm_read_nochange", 16000, 10)
        if warm16 in self.m:
            self.rq[dir_of(16000, 10)] = (COLD_OPEN_16K_AGED_S[name] - self.m[warm16]) / files_of(16000, 10)

    def _rate(self, tbl, d):
        sig = self.sigma
        ds = sorted(tbl)
        if d <= ds[-1]:
            return loglog(tbl, d, tail_slope=0.0)
        a, b = ds[-2], ds[-1]
        s = min(max(math.log(tbl[b] / tbl[a]) / math.log(b / a), 0.0), sig)
        s = max(s, self.sigma_floor)
        return tbl[b] * (d / b) ** s

    def label(self, n, h, path=None):
        d = dir_of(n, h)
        if path is not None and (path, n, h) in self.m:
            return "M"
        if d in self.dmeas:
            return "I"
        if d > max(self.dmeas):
            return "E"
        return "I"

    def t_warm(self, n, h):
        if ("warm_read_nochange", n, h) in self.m:
            return self.m[("warm_read_nochange", n, h)]
        return files_of(n, h) * self._rate(self.rw, dir_of(n, h))

    def t_cold(self, n, h):
        if ("cold_open", n, h) in self.m:
            return self.m[("cold_open", n, h)]
        return self.t_warm(n, h) + files_of(n, h) * self._rate(self.rq, dir_of(n, h))

    def c_diag(self):  # extra of diagnostics per record (node + amendment), measured at 160 fresh
        k = ("diagnostics", 160, 1)
        if k in self.m:
            return max(self.m[k] - self.m[("warm_read_nochange", 160, 1)], 0) / (160 + 160)
        return 0.0

    def own_write(self, kind):  # fixed part of a write call beyond revalidation + clone/derive, from the 160-fresh pilot
        w = self.m[("warm_read_nochange", 160, 1)]
        base = {}
        for k, path in (("create", "write_create_process"), ("replace", "write_replace_process"), ("comment", "write_comment_process")):
            base[k] = max(self.m[(path, 160, 1)] - w - D_CLONE_DERIVE * 160, 0.0)
        base["move"] = base["replace"]                # ASSUMED: one put + one amendment, as replace
        base["delete"] = base["replace"] * 1.5        # ASSUMED: 10 removals more
        base["batch"] = base["replace"] * 1.5         # ASSUMED: 10 puts, one amendment
        base["rename"] = base["replace"]              # ASSUMED: as move
        # The write-path cells, priced as the cell they are closest to (an upper bound, labelled A, until the baseline measures them):
        base["batch1"] = base["replace"]              # one put, one amendment
        base["batch100"] = base["replace"] * 1.5 * 10 # ASSUMED: ten times the batch of 10 (the k sweep asks whether it is)
        base["refused"] = base["replace"] * 0.5       # ASSUMED: reads and plans, publishes nothing
        base["dryrun"] = base["replace"] * 0.5
        return base[kind]

    def write_run_s(self):         # the fixed cost of one write run, beyond its restore
        return WRITE_RUN_S[self.name]

    def fsync_extra(self, kind):  # sync cost: (comment_fsync - comment_process) at 160, scaled by syncs per call (3 comment, 10 others)
        d = max(self.m[("write_comment_fsync", 160, 1)] - self.m[("write_comment_process", 160, 1)], 0.0)
        return d * (1.0 if kind == "comment" else 10 / 3)

def parse_path(path):
    if path.startswith("write_"):
        word = path.split("_")[1]
        kind = {"create": "create", "replace": "replace", "move": "move", "comment": "comment", "delete": "delete", "batch": "batch",
                "rename": "rename", "refused": "refused", "dryrun": "dryrun"}[word]
        if word == "batch":
            kind = {"1": "batch1", "100": "batch100"}.get(path.split("_")[2], "batch")
        return "write", kind, path.endswith("fsync")
    return None, None, None

def writer_procs(path):
    """Writer processes of a window cell: the digit of `_wN` when N > 1, of `_wpN` (N writer processes among the 30), or all 30 of the capacity
    cell `conc_procs_c11_r30` (its writers offer 30 writes a second, at most one process each); `_w1` is a thread of the parent, `_w0` none."""
    if not path.startswith("conc_procs"):
        return 0
    if "_c11_r" in path:
        return int(path.rpartition("_r")[2])
    _, _, tail = path.rpartition("_w")
    if tail.startswith("p") and tail[1:].isdigit():
        return int(tail[1:])
    return int(tail) if tail.isdigit() and int(tail) > 1 else 0

def reader_procs(path):
    """Processes of a `conc_procs` cell that open and settle as readers: the `_pN` of the name, as the model has always counted them
    (a writer's own handle is priced apart, in `writer_procs`); the capacity cell has no reader."""
    return 0 if "_c11_r" in path else int(path.split("_")[2][1:])

def has_writer(path):
    if path.startswith("conc_procs") and writer_procs(path):
        return True
    _, _, tail = path.rpartition("_w")
    return path.startswith("conc_") and tail.isdigit() and int(tail) >= 1

FAMILY = {
    "cold_open": "cold_open", "warm_read_nochange": "warm_read", "warm_read_after_change": "after_change",
    "single_node_read": "single_node", "diagnostics": "diagnostics", "tree_rev": "tree_rev",
    "control_closure": "control", "control_overhead": "control", "control_planted_stat": "control",
    "project_outline": "single_node",
}

def family_of(path):
    if path in FAMILY: return FAMILY[path]
    if path.startswith("write_"): return "write"
    if path.startswith("conc_threads"): return "conc_threads"
    if path.startswith("conc_procs"): return "conc_procs"
    if path.startswith("ceiling_"): return "ceiling"
    raise KeyError(path)

def iteration(host, path, n, h):
    """(seconds of one timed iteration, seconds of untimed arm per iteration, label)"""
    f, d = files_of(n, h), dir_of(n, h)
    tw, tc = host.t_warm(n, h), host.t_cold(n, h)
    lab = host.label(n, h, path)
    if path == "cold_open": return tc, 0.0, lab
    if path == "project_outline": return tw, 0.0, lab + "/A"   # excluded until GraphView exists; priced as a warm read
    if path in ("warm_read_nochange", "single_node_read", "tree_rev", "control_closure", "control_overhead"):
        direct = host.m.get((path, n, h))
        return (direct if direct else tw), 0.0, ("M" if direct else lab + ("/A" if path != "warm_read_nochange" else ""))
    if path == "control_planted_stat": return tw + 50e-6 * f, 0.0, lab + "/A"
    if path == "diagnostics": return tw + host.c_diag() * (n + d), 0.0, lab + "/A"
    if path == "warm_read_after_change": return tw + host.build_frac * tc, 0.0, lab + "/A"
    fam, kind, fsync = parse_path(path)
    if fam == "write":
        t = tw + D_CLONE_DERIVE * n + host.own_write(kind) + (host.fsync_extra(kind) if fsync else 0.0)
        arm = (tw + D_CLONE_DERIVE * n + host.own_write("replace") * 1.5) if kind == "delete" else 0.0
        return t, arm, lab + "/A"
    if path.startswith("ceiling_"):
        m = host.m
        s = min(n, 1000) / 160  # the compute ceilings run over a sample of at most 1000 node files; the pilot's 160 nodes were all of them
        base = {"ceiling_decode_typed": ("ceiling_decode_typed", s), "ceiling_decode_value": ("ceiling_decode_value", s),
                "ceiling_digest": ("ceiling_digest", s), "ceiling_rev_one_encode": ("ceiling_rev_one_encode", s),
                "ceiling_rev_two_encodes": ("ceiling_rev_two_encodes", s), "ceiling_read_no_revalidate": ("ceiling_read_no_revalidate", 1.0)}
        if path in base:
            k, sc = base[path]
            return m[(k, 160, 1)] * sc, 0.0, "A"
        # The three ceilings of the redesign (ceilings_redesign): priced as the twin each is closest to, an upper bound, labelled A
        # until the pilot has measured them. read_unchecked is a read with no revalidation; the incremental reverse index pays one
        # encode-sized step a node; a plan applied in a batch pays a decode-sized step a node.
        if path == "ceiling_read_unchecked":
            return m[("ceiling_read_no_revalidate", 160, 1)], 0.0, "A"
        if path == "ceiling_reverse_index_incremental":
            return m[("ceiling_rev_one_encode", 160, 1)] * s, 0.0, "A"
        if path == "ceiling_plan_batch":
            return m[("ceiling_decode_value", 160, 1)] * s, 0.0, "A"
        if path == "ceiling_decode_value_mimalloc":   # the same decode under another allocator: priced as its twin (upper bound)
            return m[("ceiling_decode_value", 160, 1)] * s, 0.0, "A"
        if path == "ceiling_list_with_meta":          # listing plus the metadata the listing already carries (R02 probe, Windows 1.2 us)
            return f * (m[("ceiling_list_only", 160, 1)] / 320 + LISTMETA_US[host.name] * 1e-6), 0.0, "A"
        if path == "ceiling_list_bulk_attr":          # getattrlistbulk: names, size, mtime in one call per buffer
            return f * (m[("ceiling_list_only", 160, 1)] / 320 + BULK_US * 1e-6), 0.0, "A"
        if path in ("ceiling_stat_by_name", "ceiling_list_statx_loop", "ceiling_list_statx_uring"):
            return f * host._rate(host.rw, dir_of(n, h)), 0.0, "A"   # priced as the warm read's stat per file: an upper bound until measured
        if path == "ceiling_list_only":
            return m[(path, 160, 1)] / 320 * f, 0.0, "A"
        if path == "ceiling_list_stat_nodes":  # N stats in a directory of N entries
            return host._rate(host.rw, n) * n + m[("ceiling_list_only", 160, 1)] / 320 * n, 0.0, "A"
    raise KeyError(path)

def prepare_cost(host, path, n, h):
    tw, tc = host.t_warm(n, h), host.t_cold(n, h)
    if path == "cold_open": return 0.0
    if path in WARM_CEILINGS and n == 16000: return WARM_OPEN_16K_S[host.name] - T_START[host.name]
    if path.startswith("ceiling_"): return min(n, 1000) * host._rate(host.rq, dir_of(n, h))  # preload the sample's bytes
    return tc + tw   # open, settle's read

def choose_k(t, budget_s, today=False, path="", kmin_small=3, k1_above=10.0):
    """(warmup, k) from the measured seconds of one iteration.

    New rule: warm-up 2 up to 0.1 s, 1 up to 10 s, 0 above (prepare already made two revalidating reads);
    k fills a time budget B but is held between a floor and 10: floor 3 up to 10 s (a median of three resists one
    bad iteration), 1 above (one iteration of over 10 s averages more than 10^5 system calls).
    """
    if today:
        if path == "cold_open": return 0, 1
        return 2, max(5, min(10, math.ceil(30.0 / t)))
    if path == "cold_open": return 0, 1     # ruling: cold_open keeps its definition, warmup 0 and k 1
    w = 2 if t <= 0.1 else (1 if t <= k1_above else 0)
    kmin = kmin_small if t <= k1_above else 1
    return w, min(10, max(kmin, int(budget_s // t)))

def conc_run(host, path, n, h, window_s):
    tw, tc = host.t_warm(n, h), host.t_cold(n, h)
    base = T_START[host.name] + tc + 3 * tw + window_s + 1.0
    if path.startswith("conc_procs"):
        p = int(path.split("_")[2][1:]) if "_c11_r" not in path else writer_procs(path)
        waves = math.ceil(p / CORES[host.name])
        base += waves * (tc + tw)
    return base

GROUP = {  # cells that one session (one fresh process, one open) may run together; the rest run alone
    "warm_read_nochange": "read", "single_node_read": "read", "tree_rev": "read", "diagnostics": "read",
    "warm_read_after_change": "read", "control_closure": "read", "control_overhead": "read",
}

def group_of(path):
    if path in GROUP: return GROUP[path]
    if path.startswith("write_"): return "w_fsync" if path.endswith("fsync") else "w_process"
    if path.startswith("conc_threads"): return "conc_threads"
    if path.startswith("conc_procs"): return "conc_procs"
    if path.startswith("ceiling_"): return "ceiling"
    return None   # cold_open, control_planted_stat

def per_host(name, meas, args, expected_rows, today=False):
    host = Host(name, meas, args.sigma, args.sigma_floor)
    sessions = args.sessions and not today
    cell_rows = []
    masters = collections.defaultdict(lambda: {"writer_runs": 0, "runs": 0})
    for e in expected_rows:
        n, h, path, bp = int(e["nodes"]), int(e["history"]), e["path"], e["build_profile"]
        fam = family_of(path)
        fam_w, kind, _ = parse_path(path)
        writer = (fam_w == "write") or path == "warm_read_after_change" or (fam in ("conc_threads", "conc_procs") and has_writer(path))
        nruns = int(e.get("runs") or args.runs)
        masters[(n, h)]["runs"] += nruns
        if writer: masters[(n, h)]["writer_runs"] += nruns
        f = files_of(n, h)
        copy = f * COPY_US_MAC * 1e-6 * FS_FACTOR[name] if today else 0.0
        restore = (0.05 * FS_FACTOR[name]) if (writer and not today) else 0.0
        tw, tc = host.t_warm(n, h), host.t_cold(n, h)
        if fam in ("conc_threads", "conc_procs"):
            window = args.window_s
            if today:
                # Today's path: a read of one handle takes `tw`, and the T threads of one handle wait for each other; the redesign's
                # reads are short, so its window stays the nominal one (the rule only lengthens a window).
                threads = int(path.split("_")[2][1:]) if fam == "conc_threads" else 1
                window = sized_window(WINDOW_DEFAULT, tw * threads)
            own = window + 1.0 + tw                       # probe read, window, teardown
            prep = T_START[name] + tc + 2 * tw
            if fam == "conc_procs" and sessions and args.pool:
                prep += math.ceil(reader_procs(path) / CORES[name]) * (tc + tw)  # the readers of the pool open once per run index (30 for P30; none for the capacity cell)
            elif fam == "conc_procs":
                own += math.ceil(reader_procs(path) / CORES[name]) * (tc + tw)   # the readers open and settle in waves on the cores
            if fam == "conc_procs" and writer_procs(path):
                own += math.ceil(writer_procs(path) / CORES[name]) * (tc + tw)   # the writer processes open a store each, every window
            cell = dict(iter=window, w=0, k=1, own=own, prep=prep, label=host.label(n, h) + "/A")
        else:
            t, arm, lab = iteration(host, path, n, h)
            w, k = choose_k(t, args.budget_s, today, path, args.kmin, args.k1_above)
            cell = dict(iter=t, w=w, k=k, own=(w + k) * (t + arm), prep=T_START[name] + prepare_cost(host, path, n, h), label=lab)
        cell.update(build=bp, fam=fam, path=path, n=n, h=h, runs=nruns, copy=copy, restore=restore, tw=tw, writer=writer,
                    group=group_of(path) if sessions else None)
        cell_rows.append(cell)
    # runs: one session per (master, run index, group), as matrix.rs `session_plan` makes them; a cell of R runs is in
    # the sessions 0..R, so a session of the run index r is paid once and shared by the cells that still have a run r
    runs_of_group = collections.defaultdict(list)
    for c in cell_rows:
        if c["group"]: runs_of_group[(c["build"], c["n"], c["h"], c["group"])].append(c["runs"])
    def session_share(c):
        peers = runs_of_group[(c["build"], c["n"], c["h"], c["group"])]
        return sum(1.0 / sum(1 for r in peers if r > i) for i in range(c["runs"])) / c["runs"] if c["runs"] else 1.0
    rows = []
    for c in cell_rows:
        share = 1.0
        extra_settle = 0.0
        if c["group"]:
            share = session_share(c)
            extra_settle = c["tw"]        # settle again after the previous cell (a write leaves racy files)
        setup = c["prep"] * share + c["copy"] + c["restore"] + extra_settle * (1 if c["group"] else 0) + (host.write_run_s() if c["writer"] and not today else 0.0)
        per_run = setup + c["own"]
        rows.append(dict(build=c["build"], fam=c["fam"], path=c["path"], n=c["n"], h=c["h"], iter=c["iter"], w=c["w"], k=c["k"], runs=c["runs"],
                         setup=setup, per_run=per_run, total=c["runs"] * per_run, label=c["label"]))
    extra = 0.0
    if not today:
        for (n, h), v in masters.items():
            f = files_of(n, h)
            mat = f * ((CLONE_US_MAC + CHMOD_US_MAC) if name == "mac" else COPY_US_MAC * FS_FACTOR[name]) * 1e-6
            verifies = math.ceil(v["writer_runs"] / 25) + 1
            extra += mat + verifies * host.t_warm(n, h)
    return host, rows, extra

def fixtures(args):
    """Generation on the Mac, archive, shipping and unpack, in seconds."""
    def gen_cpu(n, h):
        tbl = GEN_AGED if h == 10 else GEN_FRESH
        mono = n <= (500 if h == 10 else 1600)
        if mono:
            return loglog(tbl, n, 1.0 if h == 10 else 1.7), 1
        nn = (n - SPINE) / SHARDS + SPINE
        return SHARDS * loglog(tbl, nn, 1.0 if h == 10 else 1.7), SHARDS
    sizes = [160, 500, 1600, 5000, 16000]
    out = {"masters": []}
    cpu_total, mono_total = 0.0, 0.0
    for n in sizes:
        for h in (1, 10):
            cpu, shards = gen_cpu(n, h)
            tbl = GEN_AGED if h == 10 else GEN_FRESH
            mono = loglog(tbl, n, 1.0 if h == 10 else 1.7) * (1.0)
            if h == 10 and n in (5000, 16000):
                mono = GEN_AGED[1600] * (n / 1600) ** 2.23  # quadratic extrapolation, as bench_generator section 4
            f = files_of(n, h)
            out["masters"].append(dict(n=n, h=h, files=f, shards=shards, cpu=cpu, mono=mono, gz_mb=f * GZ_BYTES_PER_FILE / 1e6, raw_mb=f * RAW_BYTES_PER_FILE / 1e6))
            cpu_total += cpu; mono_total += mono
    all_files = sum(m["files"] for m in out["masters"])
    big = next(m for m in out["masters"] if m["n"] == 16000 and m["h"] == 10)
    wall_gen = cpu_total / (GEN_WORKERS * GEN_EFF)
    wall_gen = max(wall_gen, big["cpu"] / SHARDS / GEN_EFF)   # the biggest master's shards need at least one slot each
    finish = lambda m: m["files"] * (READONLY_US + HASH_US + UNION_US) * 1e-6 + SETTLE_S
    pack = lambda m: m["files"] * PACK_US_MAC * 1e-6
    tail_mac = wall_gen + finish(big) + pack(big)
    out.update(cpu_total=cpu_total, mono_total=mono_total, wall_gen=wall_gen, all_files=all_files, tail_mac=tail_mac,
               archive_mb=sum(m["gz_mb"] for m in out["masters"]), big=big)
    hosts = {}
    for name in ("dlb2", "bicmsi"):
        fx = FS_FACTOR[name]
        un = lambda m: m["files"] * UNPACK_US_MAC * 1e-6 * fx
        ver = lambda m: m["files"] * HASH_US * 1e-6 * fx
        cp = lambda m: m["files"] * COPY_US_MAC * 1e-6 * fx
        work = lambda m: un(m) + ver(m) + cp(m)
        ship = lambda m: m["gz_mb"] / LINK_MB_S
        total_work = sum(work(m) for m in out["masters"]) + out["archive_mb"] / LINK_MB_S
        last = tail_mac + ship(big) + work(big)
        hosts[name] = dict(ready=max(last, 60.0 + total_work), work_big=work(big), work_all=total_work, ship_big=ship(big),
                           unpack_all=sum(un(m) for m in out["masters"]))
    out["hosts"] = hosts
    out["mac_ready"] = tail_mac + sum(m["files"] for m in out["masters"] if m["n"] == 16000 and m["h"] == 10) * (CLONE_US_MAC + CHMOD_US_MAC) * 1e-6
    return out

def hms(s):
    s = int(round(s))
    return f"{s // 3600}h{(s % 3600) // 60:02d}" if s >= 3600 else (f"{s // 60}m{s % 60:02d}" if s >= 60 else f"{s}s")

BATTERY = ("single_node_read", "warm_read_nochange", "write_replace_process")
SQ3_CELL = "conc_procs_p30_w0"   # the one SQ3 cell: 30 readers at 16k aged (assumed w0; the brief did not say w0 or w1)
PROBE_READ = ("cold_open", "warm_read_nochange", "warm_read_after_change", "single_node_read", "diagnostics", "tree_rev")
SIZES = (160, 500, 1600, 5000, 16000)
# The read_setting column of the grid: every row is `any`; the store has one read path.
ANY_SETTING = "any"
# The drift_control group (matrix.rs DRIFT_CONTROL): the cells of 1 600 nodes on today's path, re-run in the new build to show it
# did not drift from the baseline. Defined here once and read by the matrix as the `drift_control` column.
DRIFT_ROLES = ("battery", "control")
DRIFT_NODES = 1600

# The redesign's ceilings that run at a size beyond the host's probe cap (`--bicmsi-probe-max`, 1 600 on bic-msi): B's
# real ceiling and the two stages no option covers, which the redesign's gates need at 16 000 x 10x on every OS. The
# cap stays for every other cell; only these names get a row at the size listed.
BEYOND_PROBE_MAX = {"bicmsi": {16000: ("ceiling_read_unchecked", "ceiling_reverse_index_incremental", "ceiling_plan_batch")}}
# Setup of those three cells at 16 000 x 10x, seconds: the open of a warm handle, copy and settle included. MEASURED, the
# `setup_s` of `warm_read_nochange` at 16 000 x 10x in the baseline's cost table (the cells open a handle the same way);
# bic-msi's is 199 s where the model's extrapolation said 44 s.
WARM_CEILINGS = BEYOND_PROBE_MAX["bicmsi"][16000]
WARM_OPEN_16K_S = {"mac": 7.84679, "dlb2": 1.80434, "bicmsi": 198.531}

# The cells of the write-path campaign (rdm-write-path, instruments/bench_cells): the write cells at the `Process` tier (today's six
# kinds and the six that R01 section 9 asks for), the writers among readers, and the projection. A host runs them whether or not
# the grid file already names them, so the file can be regenerated from nothing.
# Report 06: a create whose id sorts past the master's newest ULID (tail) and one in the middle of its range (skew). The stage probe
# prices them; the battery does not, since their question (does the cost of an id depend on where it sorts) is asked at two sizes.
CLOCK_CELLS = ("write_create_tail_process", "write_create_skew_process")
WRITE_PATH_WRITES = (
    "write_create_process",
    *CLOCK_CELLS,
    "write_replace_process", "write_move_process", "write_comment_process",
    "write_delete_subtree_10_process", "write_batch_10_process",
    "write_move_dir_process", "write_rename_dir_process", "write_batch_1_process", "write_batch_100_process",
    "write_refused_batch_10_process", "write_dryrun_batch_10_process",
)
WRITE_PATH_CONC = "conc_procs_p30_w4"   # C5 (peak RSS of 30 processes) and C8 (30 agents, 4 of them writing)
WRITE_PATH_PROJECTION = "project_outline"   # C6; excluded at run time until GraphView exists
WRITE_PATH_CELLS = tuple(WRITE_PATH_WRITES[8:]) + CLOCK_CELLS + (WRITE_PATH_CONC, WRITE_PATH_PROJECTION)
# Caps of the hours a grid may take on a host (campaign README, Runtime and spend).
CAPS_H = {"mac": 1.0, "dlb2": 1.0, "bicmsi": 7.5}

def role_grid(host, args):
    """Cells of the host by role: battery n=10 (profile off); probes n=3 at probe sizes; negative control pairing."""
    rows = []
    def add(path, n, h, bp, runs, role):
        drift = "1" if role in DRIFT_ROLES and n == DRIFT_NODES else "0"
        rows.append(dict(host=host, nodes=str(n), history=str(h), path=path, build_profile=bp, runs=runs, role=role,
                         read_setting=ANY_SETTING, drift_control=drift))
    exp = args.paths_by_host[host]   # the host's own cell names: a cell a host cannot run has no row, so no cost
    for p in BATTERY:
        for n in SIZES:
            for h in (1, 10):
                add(p, n, h, "off", args.battery_runs, "battery")
    add(SQ3_CELL, 16000, 10, "off", args.battery_runs if not args.sq3_runs else args.sq3_runs, "battery")
    psizes = [s for s in (160, 1600, 16000) if s <= args.probe_max.get(host, 16000)]
    for n in psizes:
        for p in PROBE_READ + tuple(c for c in (WRITE_PATH_PROJECTION,) if c in exp):
            add(p, n, 10, "on", args.probe_runs, "P1")
        for p in sorted(x for x in exp if x.startswith("write_")):
            add(p, n, 10, "on", args.probe_runs, "P2")
        if n >= 1600:
            for p in sorted(x for x in exp if x.startswith("ceiling_")):
                add(p, n, 10, "on", args.probe_runs, "P3")
    for n, beyond in BEYOND_PROBE_MAX.get(host, {}).items():
        if n > args.probe_max.get(host, 16000):
            for p in sorted(x for x in beyond if x in exp):
                add(p, n, 10, "on", args.probe_runs, "P3")
    if args.probe_max.get(host, 16000) >= 16000:
        for p in sorted(x for x in exp if x.startswith("conc_")):
            if p != SQ3_CELL:
                add(p, 16000, 10, "off", args.probe_runs, "P4")
    add("control_overhead", 1600, 10, "off", args.battery_runs, "control")
    add("control_overhead", 1600, 10, "on", args.battery_runs, "control")
    add("control_closure", 1600, 10, "on", args.probe_runs, "control")
    return rows

def write_leaf_probe_grid(host, args):
    """The per-leaf probe: every write cell of the campaign with the profile on, at 1.6k and 16k x 10, n = 3 (bic-msi at its probe cap)."""
    rows = []
    for n in (s for s in (1600, 16000) if s <= args.probe_max.get(host, 16000)):
        for p in WRITE_PATH_WRITES:
            rows.append(dict(host=host, nodes=str(n), history="10", path=p, build_profile="on", runs=args.probe_runs, role="P2",
                             read_setting=ANY_SETTING, drift_control="0"))
    return rows

def write_path_grid(host, args):
    """One dataset version of the battery of R01 section 9: every write cell at the five sizes and both histories (C1, C2), the writers
    among readers (C5, C8) and the projection (C6) at 16k, profile off, n runs as the battery."""
    rows = []
    def add(path, n, h):
        rows.append(dict(host=host, nodes=str(n), history=str(h), path=path, build_profile="off", runs=args.battery_runs, role="battery",
                         read_setting=ANY_SETTING, drift_control="0"))
    for p in (w for w in WRITE_PATH_WRITES if w not in CLOCK_CELLS):
        for n in SIZES:
            for h in (1, 10):
                add(p, n, h)
    for h in (1, 10):
        add(WRITE_PATH_PROJECTION, 16000, h)
    add(WRITE_PATH_CONC, 16000, 10)
    return rows

# The write path on the hosted runners: one replicate job is one VM, so the grid of a runner is the grid of the model host its
# name aliases (HOST_ALIASES) at one run a job, nine replicates (--ci-runs) as the read path's CI leg; the probe stage grid goes
# to 16k on every runner (a runner has no bic-msi cap). The job is priced with generation, which every job does for its ten masters.
CI_CORES = {"ubuntu": 4, "macos": 3, "windows": 4}   # ASSUMED: the hosted runners' vCPUs; a first dispatch confirms them
CI_CAP_H = 6.0                                       # GitHub-hosted job limit
def ci_model_host(name):
    return next((h for h, aliases in HOST_ALIASES.items() if name in aliases), name)

def write_path_ci_grid(host, args):
    """The write path's battery and its profile-on stage grid, for a CI runner: the rows of its model host, named for the runner."""
    model = ci_model_host(host)
    probe = argparse.Namespace(**{**vars(args), "probe_max": {}})
    return [dict(r, host=host, runs=args.ci_runs) for r in write_path_grid(model, args) + write_leaf_probe_grid(model, probe)]

# The lock-hold contracts (concurrency_probe). `wp1` is one writer process among 26 readers, 27 processes (the four-writer arm has the same 26 readers); `c11` the capacity cell: 30 writes a second from as
# many writer processes as the memory and the leaves allow, no reader (R06 section 7).
CONC_ONE_WRITER = "conc_procs_p27_wp1"
CONC_CAPACITY = "conc_procs_c11_r30"
# Probe P1 ran at harness 2dde6a1c, where the one-writer arm had 29 readers and this name; its grid names the cell as it ran, so it reproduces the committed data.
PROBE_P1_ONE_WRITER = "conc_procs_p30_wp1"
CONC_HOLD_SIZES = (160, 500, 1600, 5000, 16000)   # C9: the hold against size
CONC_RATIO_SIZES = (1600, 16000)                  # C10 and C12: four writers against one

def write_path_concurrency_grid(host, args):
    """The battery of C9 to C12: four writers at the five sizes, one writer and four at 1.6k and 16k, the capacity cell at 16k; profile off,
    history 10, n runs as the battery."""
    rows = []
    def add(path, n):
        rows.append({"host": host, "nodes": str(n), "history": "10", "path": path, "build_profile": "off", "runs": args.battery_runs,
                     "role": "battery", "read_setting": ANY_SETTING, "drift_control": "0"})
    for n in CONC_HOLD_SIZES:
        add(WRITE_PATH_CONC, n)
    for n in CONC_RATIO_SIZES:
        add(CONC_ONE_WRITER, n)
    add(CONC_CAPACITY, 16000)
    return rows

def write_path_probe_p1_grid(host, args):
    """Probe P1, where the hold of several writers goes: one and four writers at 1.6k and 16k x 10, profile on, n = 3. No probe cap: the
    Windows overrun it explains is a 16k question, so bic-msi runs 16k too (a deviation from its 1.6k probe cap)."""
    rows = []
    for n in CONC_RATIO_SIZES:
        for p in (PROBE_P1_ONE_WRITER, WRITE_PATH_CONC):
            rows.append({"host": host, "nodes": str(n), "history": "10", "path": p, "build_profile": "on", "runs": args.probe_runs,
                         "role": "probe_p1", "read_setting": ANY_SETTING, "drift_control": "0"})
    return rows

GRIDS = {"write_leaf_probe": write_leaf_probe_grid, "write_path": write_path_grid, "write_path_ci": write_path_ci_grid,
         "write_path_concurrency": write_path_concurrency_grid, "write_path_probe_p1": write_path_probe_p1_grid}

def old_grid(expected, name, args):
    return [dict(r, runs=args.runs) for r in expected if r["host"] == name]

def read_cells(path):
    """The rows of a cells_expected.csv and the set of path names each host runs."""
    with open(path, newline="") as fh:
        rows = list(csv.DictReader(fh))
    by = {h: {r["path"] for r in rows if r["host"] in HOST_ALIASES[h]} | set(WRITE_PATH_CELLS) for h in HOSTS}
    return rows, by

# What CI alone must establish (Eliott, 2026-12-09: "sized as per the tasks"): the lab hosts carry the battery on
# three OS, so a CI runner adds only (1) the per-OS ratios of the paths whose cost depends on the file system, on
# comparable runner hardware, and (2) Windows Defender's effect, the same few cells in the workspace and in RUNNER_TEMP.
# Concurrency, writes, the CPU-bound ceilings, the controls and history 10 at 16k are the hosts'.
CI_READS = ("single_node_read", "warm_read_nochange")          # the SQ1 slope per OS: three sizes at history 1, and two at history 10 (a slope needs two sizes in each stratum)
CI_READ_SIZES = ((160, 1), (1600, 1), (16000, 1), (160, 10), (1600, 10))
CI_COLD = ("cold_open",)                                       # the open of a store, at mid and top size
CI_COLD_SIZES = ((1600, 1), (16000, 1))
CI_LISTINGS = ("ceiling_list_only", "ceiling_list_with_meta", "ceiling_list_stat_nodes")   # the listing ceilings that decide option A
CI_LISTING_SIZES = ((16000, 1),)
# Windows only: the cells the Defender contrast runs twice (workspace, then RUNNER_TEMP), and the one the contrast adds.
CI_DEFENDER = ("cold_open", "warm_read_after_change", "single_node_read")
CI_DEFENDER_SIZES = ((1600, 1), (16000, 1))
CI_WINDOWS_EXTRA = ("warm_read_after_change",)

def ci_grid(host, runs):
    """Rows of a CI runner, role `ci`: the cells above. On Windows the Defender cells have role `ci_defender`: the
    harness runs them in the workspace and again under RUNNER_TEMP (one row each; the pass is the run location)."""
    rows = []
    def add(path, n, h, bp):
        role = "ci_defender" if host == "windows" and path in CI_DEFENDER and (n, h) in CI_DEFENDER_SIZES and bp == "off" else "ci"
        rows.append(dict(host=host, nodes=str(n), history=str(h), path=path, build_profile=bp, runs=runs, role=role,
                         read_setting=ANY_SETTING, drift_control="0"))
    for p in CI_READS:
        for n, h in CI_READ_SIZES:
            add(p, n, h, "off")
    for p in CI_COLD:
        for n, h in CI_COLD_SIZES:
            add(p, n, h, "off")
    if host == "windows":
        for p in CI_WINDOWS_EXTRA:
            for n, h in CI_DEFENDER_SIZES:
                add(p, n, h, "off")
    for p in CI_LISTINGS:
        for n, h in CI_LISTING_SIZES:
            add(p, n, h, "on")
    return rows

# The pilot's four matrices per host, as the binary ran them (`--window-s 2`): each one's wall clock in seconds, which the
# binary prints as a ratio to its projection (ratio x the projection recomputed with that run's table, d5ce18a8), and the
# seconds a file costs the host to walk (the checkpoints). Sources: `<host>/logs/matrix_{off,on}.log`, `spread.log`, `wide.log`.
PILOT_ACTUAL_S = {
    "mac": {"off": 41.0, "on": 60.5, "spread": 411.4, "wide": 7.0},
    "dlb2": {"off": 29.1, "on": 41.0, "spread": 101.1, "wide": 4.6},
    "bicmsi": {"off": 482.4, "on": 822.1, "spread": 4253.6, "wide": 118.7},
}
WALK_US = {"mac": 3.0, "dlb2": 1.5, "bicmsi": 4.0}
PILOT_WINDOW_S = 2

def pilot_matrices(host, data):
    """{name: grid rows} of the pilot's matrices on `host`: `off` and `on` (the first ten off rows and the on rows of
    grid.csv), `spread` (its warm reads at 10 runs, the rest of the off rows) and `wide` (the wide ceilings' own grid)."""
    with open(Path(data) / host / "grid.csv", newline="") as fh:
        grid = list(csv.DictReader(fh))
    with open(Path(data) / host / "wide" / "grid.csv", newline="") as fh:
        wide = list(csv.DictReader(fh))
    off = [r for r in grid if r["build_profile"] == "off"]
    return {"off": off[:10], "on": [r for r in grid if r["build_profile"] == "on"], "spread": off[10:], "wide": wide}

def pilot_check(args, data=None):
    """[(host, matrix, actual s, projected s)]: the model against what each pilot matrix took, the way `matrix` projects it
    (runs x per-run seconds of each cell, plus the checkpoints). The planted-stat control is priced as it ran, without its
    delay: the session path never planted it (pilot report, Finding 1)."""
    data = data or STUDY / "data" / "pilot"
    ns = argparse.Namespace(**{**vars(args), "window_s": PILOT_WINDOW_S})
    out = []
    for name in HOSTS:
        for matrix, rows in pilot_matrices(name, data).items():
            _, cells, _ = per_host(name, args.meas[name], ns, rows)
            price = {(c["path"], c["n"], c["h"]): c["per_run"] for c in cells}
            total, restores, masters = 0.0, collections.Counter(), set()
            for r in rows:
                n, h, runs = int(r["nodes"]), int(r["history"]), int(r["runs"])
                total += runs * price[(r["path"], n, h)]
                masters.add((n, h))
                if r["path"] == "control_planted_stat":
                    total -= runs * 50e-6 * files_of(n, h)
                if parse_path(r["path"])[0] == "write" or has_writer(r["path"]):
                    restores[(n, h)] += runs
            total += sum((math.ceil(restores[m] / 25) + 1) * WALK_US[name] * 1e-6 * files_of(*m) for m in masters)
            out.append((name, matrix, PILOT_ACTUAL_S[name][matrix], total))
    return out

def total_of(name, meas, args, rows_exp):
    _, rows, extra = per_host(name, meas, args, rows_exp)
    return sum(r["total"] for r in rows) + extra, rows

REC = dict()  # the defaults of the arguments are the recommended design
LIT = dict(budget_s=10.0, k1_above=10.0, sessions=False, pool=False, window_s=35)
VARIANTS = [  # label, overrides: the rungs from the brief's literal design to the recommended one
    ("A  literal: one process per cell run, B=10 s, k floor 3, window 35 s", LIT),
    ("B  + k from a time budget B=1 s: floor 3 up to 3 s, k = 1 and no warm-up above", {**LIT, "budget_s": 1.0, "k1_above": 3.0}),
    ("C  + sessions: one open per (master, run index, cell group)", {**LIT, "budget_s": 1.0, "k1_above": 3.0, "sessions": True}),
    ("D  + reader pool for the P cells", {**LIT, "budget_s": 1.0, "k1_above": 3.0, "sessions": True, "pool": True}),
    ("E  + window 12 s (the recommended design: the defaults)", REC),
    ("F  E with window 35 s (the spec's)", dict(window_s=35)),
    ("G  E with the SQ3 cell at n = 3 (bic-msi 16k aged battery n open)", dict(sq3_runs=3)),
    ("K  E with the k floor lowered to 1 above 0.5 s (statistically thinner)", dict(k1_above=0.5)),
    ("H  E, growth of per-file cost beyond the pilot forced to 0.4 per decade (risk)", dict(sigma=0.5, sigma_floor=0.4)),
    ("I  E without the write and ceiling cells (floor of reads and windows)", None),
]

def sweep_rows(args):
    """[(variant label, [projected seconds per host])]: the rungs from the literal design to the recommended one."""
    base = vars(args).copy()
    out = []
    for label, ov in VARIANTS:
        secs = []
        for name in HOSTS:
            rows_exp = role_grid(name, argparse.Namespace(**{**base, **(ov or {})}))
            if ov is None:
                rows_exp = [r for r in rows_exp if not (r["path"].startswith("write_") or r["path"].startswith("ceiling_"))]
                ns = argparse.Namespace(**base)
            else:
                ns = argparse.Namespace(**{**base, **ov})
            tot, _ = total_of(name, args.meas[name], ns, rows_exp)
            secs.append(tot)
        out.append((label, secs))
    return out

def sweep(args):
    print("| variant | " + " | ".join(HOSTS) + " |")
    print("|:--|" + "--:|" * len(HOSTS))
    for label, secs in sweep_rows(args):
        print(f"| {label} | " + " | ".join(hms(t) for t in secs) + " |")

def shares(args):
    ns = argparse.Namespace(**vars(args))
    print("\n| size x history | " + " | ".join(HOSTS) + " |")
    print("|:--|" + "--:|" * len(HOSTS))
    per = {}
    for name in HOSTS:
        _, rows = total_of(name, args.meas[name], ns, role_grid(name, ns))
        d = collections.defaultdict(float)
        for r in rows: d[(r["n"], r["h"])] += r["total"]
        per[name] = d
    for key in sorted({k for d in per.values() for k in d}):
        print(f"| {key[0]} x{key[1]} | " + " | ".join(hms(per[h][key]) for h in HOSTS) + " |")

GRID_COLUMNS = ["host", "nodes", "history", "path", "build_profile", "role", "runs", "read_setting", "drift_control", "skip_reason"]
# Cells the grid lists but no run starts, with the reason their excluded rows carry. The leaf that
# makes the cell measurable deletes its entry. The harness reads the reason from the grid.
SKIP_REASONS = {"project_outline": "needs GraphView (graph_view)"}
TABLE_COLUMNS = ["host", "build_profile", "path", "nodes", "history", "iter_s", "warmup", "k", "setup_s", "per_run_s", "label"]

def price_grid(args, rows_by_host, out):
    """Print the hours each host's rows of a grid take, from the model, against the host's cap."""
    out.write("| host | cells | runs | projected | cap | within |\n|:--|--:|--:|--:|--:|:--|\n")
    for name, rows in rows_by_host.items():
        total, priced = total_of(name, args.meas[name], args, rows)
        hours = total / 3600
        out.write(f"| {name} | {len(rows)} | {sum(int(r['runs']) for r in rows)} | {hms(total)} | {CAPS_H[name]:g} h | {'yes' if hours <= CAPS_H[name] else 'NO: to Eliott, priced'} |\n")

def ci_generation_s(args, name):
    """Seconds a runner's job spends generating the ten masters: the sharded CPU of `fixtures`, at the model host's file-system
    factor, on the runner's cores at the generation efficiency, plus the union, read-only and hash pass of each master."""
    model = ci_model_host(name)
    fx = fixtures(args)
    factor = FS_FACTOR[model]
    cpu = sum(m["cpu"] for m in fx["masters"]) * factor / (CI_CORES[name] * GEN_EFF)
    return cpu + sum(m["files"] for m in fx["masters"]) * (READONLY_US + HASH_US + UNION_US) * 1e-6 * factor

def price_ci_grid(args, rows_by_host, out):
    """Print what one replicate job of each runner takes (one run of every cell, the masters generated) against the 6 h job limit."""
    out.write("| runner | model host | cells | matrix | generation | job | cap | within |\n|:--|:--|--:|--:|--:|--:|--:|:--|\n")
    for name, rows in rows_by_host.items():
        model = ci_model_host(name)
        one = [dict(r, runs="1") for r in rows]
        matrix, _ = total_of(model, args.meas[model], args, one)
        gen = ci_generation_s(args, name)
        job = matrix + gen
        out.write(f"| {name} | {model} | {len(rows)} | {hms(matrix)} | {hms(gen)} | **{hms(job)}** | {CI_CAP_H:g} h | {'yes' if job / 3600 <= CI_CAP_H else 'NO: to Eliott, priced'} |\n")

def grid_row(r):
    """One row of a grid file: the row's columns, and the reason its cell is skipped, if it is."""
    return [SKIP_REASONS.get(r["path"], "") if c == "skip_reason" else r[c] for c in GRID_COLUMNS]

def emit_named_grid(args, fh):
    """A named grid of the write path, on the lab hosts, priced on stderr."""
    w = csv.writer(fh, lineterminator="\n")
    w.writerow(GRID_COLUMNS)
    by_host = {}
    ci = args.grid == "write_path_ci"
    for name in CI_HOSTS if ci else HOSTS:
        by_host[name] = GRIDS[args.grid](name, args)
        for r in by_host[name]:
            w.writerow(grid_row(r))
    (price_ci_grid if ci else price_grid)(args, by_host, sys.stderr)

def emit_grid(args, fh):
    """The role-based grid of every host, in a stable order (HOSTS, then the order role_grid builds, then CI_HOSTS)."""
    if args.grid != "study":
        return emit_named_grid(args, fh)
    w = csv.writer(fh, lineterminator="\n")
    w.writerow(GRID_COLUMNS)
    for name in HOSTS:
        for r in role_grid(name, args):
            w.writerow(grid_row(r))
    for name in CI_HOSTS:
        for r in ci_grid(name, args.ci_runs):
            w.writerow(grid_row(r))

def emit_cost_table(args, result, fh):
    """One row per host x build x path x size x history of the grid: iteration cost, warm-up, k, setup, per-run, label."""
    w = csv.writer(fh, lineterminator="\n")
    w.writerow(TABLE_COLUMNS)
    for name in HOSTS:
        for r in result[name]["rows"]:
            w.writerow([name, r["build"], r["path"], r["n"], r["h"], f"{r['iter']:.6g}", r["w"], r["k"],
                        f"{r['setup']:.6g}", f"{r['per_run']:.6g}", r["label"]])

def with_write_path_rows(args, result):
    """The cost rows of the study's grid, then those of the write path's own grid for the keys the study's does not have."""
    out = {}
    for name in HOSTS:
        _, wp_rows, _ = per_host(name, args.meas[name], args, write_path_grid(name, args))
        have = {(r["build"], r["path"], r["n"], r["h"]) for r in result[name]["rows"]}
        out[name] = {"rows": result[name]["rows"] + [r for r in wp_rows if (r["build"], r["path"], r["n"], r["h"]) not in have]}
    return out

def build_parser():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--cells", default=str(STUDY / "cells_expected.csv"), help="cells_expected.csv: the cell names each host runs")
    ap.add_argument("--runs-dir", action="append", default=[], metavar="HOST=DIR[,DIR...]", help="pilot run directories of a host (runs.csv, the first also stages.csv); with --print-measured")
    ap.add_argument("--pilot-check", action="store_true", help="print each pilot matrix's projection against its wall clock and exit")
    ap.add_argument("--print-measured", action="store_true", help="print the MEASURED table recomputed from --runs-dir and exit")
    ap.add_argument("--emit-grid", nargs="?", const="-", default=None, metavar="FILE", help="write the role-based grid (stdout if no file) and exit")

    ap.add_argument("--grid", choices=["study", *GRIDS], default="study", help="which grid --emit-grid writes: the study's (cells_expected.csv) or one of the write path's, priced per host on stderr")
    ap.add_argument("--sigma", type=float, default=0.3, help="cap on the per-file-rate growth exponent beyond the last measured size")
    ap.add_argument("--sigma-floor", type=float, default=0.0, help="risk test: force at least this growth exponent beyond the last measured size")
    ap.add_argument("--emit", default=None, help="write the per-cell cost table the matrix includes (host,build,path,nodes,history,...)")
    ap.add_argument("--budget-s", type=float, default=1.0, help="B: seconds of timed iterations a run aims at; sets k")
    ap.add_argument("--window-s", type=int, default=12, help="seconds of a throughput window (spec: 35)")
    ap.add_argument("--runs", type=int, default=10, help="runs of every cell of the OLD grid (today's column)")
    ap.add_argument("--battery-runs", type=int, default=16, help="runs of every battery cell and of control_overhead (Eliott, 2026-12-08)")
    ap.add_argument("--probe-runs", type=int, default=3)
    ap.add_argument("--sq3-runs", type=int, default=0, help="runs of the SQ3 cell; 0 means --battery-runs")
    ap.add_argument("--bicmsi-probe-max", type=int, default=1600, help="largest probe size on bic-msi")
    ap.add_argument("--ci-runs", type=int, default=9, help="runs of every cell of a CI runner: nine replicate jobs of one run each")
    ap.add_argument("--conc-runs", type=int, default=0, help="runs of each concurrency cell; 0 means --runs")
    ap.add_argument("--sweep", action="store_true", help="print the totals of the named design variants and exit")
    ap.add_argument("--no-sessions", dest="sessions", action="store_false", help="one process per cell run (the literal brief) instead of one per (master, run index, cell group)")
    ap.add_argument("--no-pool", dest="pool", action="store_false", help="each P cell spawns and opens its own readers")
    ap.add_argument("--k1-above", type=float, default=3.0, help="iterations longer than this many seconds get k = 1 (floor), else the k floor applies")
    ap.add_argument("--kmin", type=int, default=3, help="floor of k for iterations up to 10 s")
    ap.add_argument("--full", default=None)
    ap.add_argument("--quiet", action="store_true")
    return ap

def parse_args(argv=None):
    """Arguments plus what they name: the measured rows, the cell rows and the host's cell names."""
    ap = build_parser()
    args = ap.parse_args(argv)
    args.probe_max = {"bicmsi": args.bicmsi_probe_max}
    args.expected, args.paths_by_host = read_cells(args.cells)
    args.meas = MEASURED
    return args

def main(argv=None):
    args = parse_args(argv)
    if args.print_measured:
        dirs = {}
        for spec in args.runs_dir:
            host, _, ds = spec.partition("=")
            dirs[host] = ds.split(",")
        print_measured(measure_from(dirs))
        return
    if args.pilot_check:
        print("| host | matrix | actual s | projected s | ratio |")
        print("|:--|:--|--:|--:|--:|")
        for host, matrix, actual, projected in pilot_check(args):
            print(f"| {host} | {matrix} | {actual:.1f} | {projected:.1f} | {projected / actual:.2f} |")
        return
    if args.emit_grid is not None:
        if args.emit_grid == "-":
            emit_grid(args, sys.stdout)
        else:
            with open(args.emit_grid, "w", newline="") as fh:
                emit_grid(args, fh)
        return
    if args.sweep:
        sweep(args)
        shares(args)
        return
    expected = args.expected
    result = {}
    full = []
    for name in HOSTS:
        rows_exp = role_grid(name, args)
        host, rows, extra = per_host(name, args.meas[name], args, rows_exp)
        _, trows0, _ = per_host(name, args.meas[name], args, old_grid(expected, name, args), today=True)
        # today's column is on the old grid; keyed per family only, so the full table pairs by cell where it can
        tmap = collections.defaultdict(float)
        for r in trows0: tmap[(r["build"], r["fam"], r["n"], r["h"])] += r["total"]
        trows = [dict(r, total=0.0) for r in rows]
        ttot_old = sum(r["total"] for r in trows0)
        tot = sum(r["total"] for r in rows) + extra
        ttot = ttot_old
        result[name] = dict(total=tot, extra=extra, today=ttot, rows=rows, trows=trows0, host=host)
        by = collections.defaultdict(lambda: [0.0, 0.0, 0])
        for r in rows:
            by[r["fam"]][0] += r["total"]; by[r["fam"]][2] += 1
        for r in trows0:
            by[r["fam"]][1] += r["total"]
        result[name]["by"] = by
        # full table
        full.append(f"\n### {name}: per-iteration cost, k, runs, setup, total (battery n = {args.battery_runs}, probes n = {args.probe_runs})\n")
        full.append("| build | family | cells | size | hist | iter s (mean) | label | warmup+k | runs | setup s/run | per run s | total | today total |")
        full.append("|:--|:--|--:|--:|--:|--:|:--|:--|--:|--:|--:|--:|--:|")
        g = collections.OrderedDict()
        for r, tr in zip(rows, trows):
            key = (r["build"], r["fam"], r["n"], r["h"])
            g.setdefault(key, []).append((r, tr))
        for key in sorted(g, key=lambda k: (k[0], k[1], k[2], k[3])):
            items = g[key]
            rs = [a for a, _ in items]
            lab = "/".join(sorted({x["label"] for x in rs}))
            kk = f"{rs[0]['w']}+{rs[0]['k']}" if rs[0]["fam"] not in ("conc_threads", "conc_procs") else "window"
            full.append(f"| {key[0]} | {key[1]} | {len(rs)} | {key[2]} | {key[3]} | {st.mean(x['iter'] for x in rs):.4g} | {lab} | {kk} | {sum(x['runs'] for x in rs)} | "
                        f"{st.mean(x['setup'] for x in rs):.3g} | {st.mean(x['per_run'] for x in rs):.3g} | {hms(sum(x['total'] for x in rs))} | {hms(tmap.get(key, 0.0))} |")
    if args.emit:
        with open(args.emit, "w", newline="") as fh:
            emit_cost_table(args, with_write_path_rows(args, result), fh)
    fx = fixtures(args)

    out = []
    P = out.append
    P(f"## Budget run: sigma={args.sigma}, per-run budget B={args.budget_s:g} s, window={args.window_s} s, battery n={args.battery_runs}, probe n={args.probe_runs}\n")
    P("### Projected matrix wall clock per host (no gate waits, both builds, randomized order, one process per run)\n")
    P("| host | cells (off+on) | runs | today (excl. gate waits) | new design | of which setup+verify | ratio |")
    P("|:--|--:|--:|--:|--:|--:|--:|")
    for name in HOSTS:
        r = result[name]
        P(f"| {name} | {len(r['rows'])} | {sum(x['runs'] for x in r['rows'])} | {hms(r['today'])} | **{hms(r['total'])}** | {hms(r['extra'])} | {r['today'] / r['total']:.1f}x |")
    P("\n### New design: time by family (sum over both builds)\n")
    P("| family | " + " | ".join(HOSTS) + " |")
    P("|:--|" + "--:|" * len(HOSTS))
    fams = ["cold_open", "warm_read", "after_change", "single_node", "diagnostics", "tree_rev", "write", "conc_threads", "conc_procs", "ceiling", "control"]
    for fam in fams:
        P(f"| {fam} | " + " | ".join(hms(result[h]['by'][fam][0]) for h in HOSTS) + " |")
    P("\n### Same, today's harness\n")
    P("| family | " + " | ".join(HOSTS) + " |")
    P("|:--|" + "--:|" * len(HOSTS))
    for fam in fams:
        P(f"| {fam} | " + " | ".join(hms(result[h]['by'][fam][1]) for h in HOSTS) + " |")
    P("\n### 16k aged, profile off, one cell per row (per-iteration seconds; run = one process)\n")
    P("| cell | " + " | ".join(f"{h} iter / k / run" for h in HOSTS) + " |")
    P("|:--|" + ":--|" * len(HOSTS))
    sel = [r for r in role_grid("mac", args) if r["nodes"] == "16000" and r["history"] == "10" and r["build_profile"] == "off"]
    for e in sel:
        cells = []
        for h in HOSTS:
            r = next((x for x in result[h]["rows"] if x["path"] == e["path"] and x["n"] == 16000 and x["h"] == 10 and x["build"] == "off"), None)
            if r is None:
                cells.append("not run"); continue
            cells.append(f"{r['iter']:.3g} s / {'win' if r['fam'].startswith('conc') else r['w'] + r['k']} / {hms(r['per_run'])} {r['label']}")
        P(f"| {e['path']} | " + " | ".join(cells) + " |")
    P("\n### Fixtures\n")
    P("| master | files | MB raw | MB gzip | shards | CPU s (sharded) | monolith s (Mac) |")
    P("|:--|--:|--:|--:|--:|--:|--:|")
    for m in fx["masters"]:
        P(f"| {m['n']} x{m['h']} | {m['files']:,} | {m['raw_mb']:.1f} | {m['gz_mb']:.1f} | {m['shards']} | {m['cpu']:.0f} | {m['mono']:.0f} |")
    P(f"\nAll ten masters: {fx['all_files']:,} files, {fx['archive_mb']:.0f} MB gzip. Generation CPU {hms(fx['cpu_total'])} sharded against {hms(fx['mono_total'])} monolithic; "
      f"wall on {GEN_WORKERS} workers at efficiency {GEN_EFF}: {hms(fx['wall_gen'])}.")
    P(f"Mac fixtures ready (generation, union, read-only, hash, archive of the 16k aged master, working copy by clonefile): {hms(fx['mac_ready'])}.")
    for name, v in fx["hosts"].items():
        P(f"{name}: 16k aged archive shipped and unpacked, verified, working copy made {hms(v['work_big'])} after it is packed; all ten masters {hms(v['work_all'])} of work; ready at {hms(v['ready'])}.")
    text = "\n".join(out)
    if not args.quiet:
        print(text)
    if args.full:
        Path(args.full).write_text("# Runtime table (generated by budget.py; do not edit)\n\nLabels: M measured, I interpolated, E extrapolated, A assumption factor.\n" + "\n".join(full) + "\n")
    # model checks printed for the note
    if not args.quiet:
        print("\n### Model checks\n")
        for name in HOSTS:
            h = result[name]["host"]
            print(f"{name}: build_frac(cold)={h.build_frac:.3f}  rw us/file by D = " + ", ".join(f"{d}:{v * 1e6:.2f}" for d, v in sorted(h.rw.items())) +
                  "  rq us/file = " + ", ".join(f"{d}:{v * 1e6:.1f}" for d, v in sorted(h.rq.items())))
            for (n, hh) in [(500, 10), (5000, 10), (16000, 1), (16000, 10)]:
                print(f"    warm {n}x{hh}: {h.t_warm(n, hh):.3g} s, cold {h.t_cold(n, hh):.3g} s, label {h.label(n, hh)}")
    return result, fx

if __name__ == "__main__":
    main()
