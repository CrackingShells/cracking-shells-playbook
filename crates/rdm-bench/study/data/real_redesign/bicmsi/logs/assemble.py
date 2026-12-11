#!/usr/bin/env python3
"""assemble.py HOST: pool a host's matrices into data/real_redesign/HOST (rows keep their harness_sha)."""
import csv, json, re, shutil, sys
from pathlib import Path
H = sys.argv[1]
S = Path.home() / ".local/share/rdm-read-path"
O = S / "rerun_offlock"
W = Path("/Users/hacker/Documents/tmp/claude-worktrees/cracking-shells-playbook/rdm-rerun_offlock/crates/rdm-bench/study")
W1 = re.compile(r"^conc_procs_p\d+_w1$")
write = lambda p: p.startswith("write_")
# (matrix dir, run_id prefix added, keep(path) predicate, logs)
LABEL = {"": "d1e4009f", "fx-": "b51157e4", "ol-": "52e82a5c"}
SRC = {
 "mac": [
  (S/"rerun_hosts/mac_run/out_drift", "", lambda p: True),
  (S/"rerun_hosts/mac_run/out_snapshot", "", lambda p: not write(p) and not W1.match(p)),
  (S/"rerun_hosts/mac_run/out_notify", "", lambda p: not write(p)),
  (S/"rerun_hosts/mac_run/out_check", "", lambda p: True),
  (S/"rerun_fixed/mac_run/out_snapshot", "fx-", write),
  (S/"rerun_fixed/mac_run/out_notify", "fx-", lambda p: True),
  (O/"mac_run/out_snapshot", "ol-", lambda p: True)],
 "dlb2": [
  (O/"dlb2_old/out_drift", "", lambda p: True),
  (O/"dlb2_old/out_snapshot", "", lambda p: not W1.match(p)),
  (O/"dlb2_old/out_notify", "", lambda p: True),
  (O/"dlb2_old/out_check", "", lambda p: True),
  (O/"dlb2_run/out_snapshot", "ol-", lambda p: True)],
 "bicmsi": [
  (O/"bic_old/out_drift", "", lambda p: True),
  (O/"bic_old/out_snapshot", "", lambda p: True),
  (O/"bic_run/out_snapshot", "ol-", lambda p: True)],
}[H]
out = W/"data/real_redesign"/H
(out/"logs").mkdir(parents=True, exist_ok=True)
for name in ("runs", "stages", "throughput"):
    rows, head = [], None
    for d, pre, keep in SRC:
        paths = {}
        if name != "runs":
            paths = {r["run_id"]: r["path"] for r in csv.DictReader(open(d/"runs.csv"))}
        with open(d/f"{name}.csv", newline="") as f:
            rd = csv.DictReader(f)
            if head is None: head = rd.fieldnames
            assert rd.fieldnames == head, (d, name)
            for r in rd:
                p = r["path"] if name == "runs" else paths[r["run_id"]]
                if not keep(p): continue
                r["run_id"] = pre + r["run_id"]
                if "cluster_id" in r: r["cluster_id"] = pre + r["cluster_id"]
                rows.append(r)
    ids = [r["run_id"] for r in rows] if name == "runs" else None
    if ids: assert len(ids) == len(set(ids)), "duplicate run_id"
    with open(out/f"{name}.csv", "w", newline="") as f:
        w = csv.DictWriter(f, head, lineterminator="\n"); w.writeheader(); w.writerows(rows)
    print(H, name, len(rows))
# logs: every matrix log and stage file that fed the dataset, then this script
for d, pre, _ in SRC:
    base = d.parent
    tag = base.name + "_" + d.name[4:]
    for lg in (base/f"log_{d.name[4:]}.txt",):
        if lg.exists(): shutil.copy(lg, out/"logs"/(LABEL[pre] + "_" + lg.name))
for g in ("grid_mac.csv","grid_dlb2.csv","grid_bicmsi.csv"):
    if g == f"grid_{H}.csv": shutil.copy(O/g, out/"logs"/g)
shutil.copy(O/"assemble.py", out/"logs"/"assemble.py")
# manifest from the baseline's, provenance rewritten
m = json.load(open(W/f"data/real/{H}/manifest.json"))
note = ("Pooled by logs/assemble.py from the d1e4009f rerun matrices (drift, snapshot, notify, check; bic-msi: drift and snapshot), "
        "with the cells the later fixes touched replaced: write_* rows under snapshot and notify by the b51157e4 rerun (run_id prefix fx-; Mac), "
        "conc_procs_p*_w1 under snapshot by the 52e82a5c rerun (prefix ol-; binary built with --features lock-trace, rdm-bench-52e82a5c72b6-off-locktrace; the rows carry the engine.* span rows). "
        "harness_sha per row names the run version. origin real, gate-free, load recorded per row.")
for ds in m["datasets"]:
    p = ds["provenance"]; p["code_commit"] = "52e82a5c72b6"; p["instrument"] = note
    p["dates"] = {"start": "2026-12-11", "end": "2026-12-11"}
    ds["path"] = Path(ds["path"]).name
    if ds["id"] == "runs": ds["dictionary"] = "../../../dictionary.json"
json.dump(m, open(out/"manifest.json", "w"), indent=2); open(out/"manifest.json", "a").write("\n")
