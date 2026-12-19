"""Tables of probe P1 from a host's `logs/probe.log`, `writes.csv`, `runs.csv` and `readers.log` (leaf concurrency_probe).

Usage: python3 p1_tables.py DATA_DIR HOST   (DATA_DIR holds the host directories, e.g. crates/rdm-bench/study/data/write_path/probe_p1)

The probe log has one line per event, written whole by the probe code (deleted after the run): `window` at a writer's `go`, `span` after
each write the writer tried (the profiler's spans of the write as `name:hits:inclusive_ns`, the file system calls as `fs.*:calls:extra`, the
watcher's counters as `watch.*:n:0`), and `cpu` at the end of a window (writer) or of a reader's report. A window's spans are matched to
`writes.csv` by (run, writer, seq); the spans with no row are the warm-up seconds, which `writes.csv` drops by design. Reader processes live
for two runs of a session, so their cumulative counters are differenced per pid.
"""
import sys, re, csv, collections, statistics as st
ROOT = None
SPLIT=re.compile(r"(?=window w=|span w=|cpu role=)")
def parse(path):
    """-> windows: list in order of (writer, spans[(seq,outcome,{name:(hits,incl)})], cpu), readers: list"""
    text=open(path).read()
    wins=collections.defaultdict(list); readers=[]
    for tok in SPLIT.split(text):
        tok=tok.strip()
        if not tok: continue
        if tok.startswith("window "):
            w=int(re.search(r"w=(\d+)",tok).group(1)); wins[w].append({"spans":[],"cpu":None})
        elif tok.startswith("span "):
            m=re.match(r"span w=(\d+) seq=(\d+) outcome=(\S+)(.*)",tok,re.S)
            d={}
            for t in m.group(4).split():
                n,h,i=t.rsplit(":",2); d[n]=(int(h),int(i))
            wins[int(m.group(1))][-1]["spans"].append((int(m.group(2)),m.group(3),d))
        elif tok.startswith("cpu role=writer"):
            m=re.search(r"w=(\d+) user_ns=(\d+) sys_ns=(\d+) rebuilds=(\S+)",tok)
            wins[int(m.group(1))][-1]["cpu"]=(int(m.group(2)),int(m.group(3)),m.group(4))
        elif tok.startswith("cpu role=reader"):
            pid=int(re.search(r"pid=(\d+)",tok).group(1))
            m=re.search(r"user_ns=(\d+) sys_ns=(\d+) ReaderStats \{ (.*?) \}",tok)
            kv=dict(x.split(": ") for x in m.group(3).split(", "))
            readers.append((int(m.group(1)),int(m.group(2)),{**{k:int(v) for k,v in kv.items()},"pid":pid}))
    return wins,readers
def runs_of(dirp):
    rows=list(csv.DictReader(open(f"{dirp}/runs.csv")))
    rows.sort(key=lambda r:r["run_id"])
    return rows

def q(xs,p):
    xs=sorted(xs); 
    if not xs: return float("nan")
    k=(len(xs)-1)*p; f=int(k); c=min(f+1,len(xs)-1); return xs[f]+(xs[c]-xs[f])*(k-f)
def load(host):
    d=f"{ROOT}/{host}"
    wins,readers=parse(f"{d}/logs/probe.log")
    runs=runs_of(d)
    writes=collections.defaultdict(list)
    for r in csv.DictReader(open(f"{d}/writes.csv")): writes[r["run_id"]].append(r)
    ptr=collections.Counter(); rptr=0
    out=[]
    for r in runs:
        W=int(writes[r["run_id"]][0]["writer_procs"]) if writes[r["run_id"]] else 0
        nread=29 if r["path"].endswith("wp1") else 26
        ws=[]
        for w in range(W):
            ws.append(wins[w][ptr[w]]); ptr[w]+=1
        rd=readers[rptr:rptr+nread]; rptr+=nread
        # check: spans of a window match its writes.csv rows (accepted+refused+stale+error) by (writer,seq)
        rows={(int(x["writer"]),int(x["seq"])):x for x in writes[r["run_id"]]}
        ok=True; per=[]
        for w,win in enumerate(ws):
            for seq,outc,d_ in win["spans"]:
                row=rows.get((w,seq))
                if outc=="none": continue
                if row is None: ok=False; continue
                per.append((w,seq,row,d_))
        out.append(dict(run=r,W=W,windows=ws,readers=rd,per=per,ok=ok,nrows=len(rows)))
    return out
def get(d,name,i=1): return d.get(name,(0,0))[i]
def summarize(host):
    data=load(host); res=[]
    for run in data:
        r=run["run"]; n=int(r["nodes"]); per=run["per"]
        acc=[(w,s,row,d) for w,s,row,d in per if row["outcome"]=="accepted"]
        ref=[x for x in per if x[2]["outcome"]!="accepted"]
        res.append((r["run_id"],r["path"],n,run))
    return res
def g(d,k,i=1): return d.get(k,(0,0))[i]
def table(host):
    data=load(host); cells=collections.defaultdict(list)
    for run in data:
        r=run["run"]; cells[(r["path"].split("_")[-1],int(r["nodes"]))].extend((run,)+p for p in run["per"])
    for (cell,n),items in sorted(cells.items(),key=lambda x:(x[0][1],x[0][0])):
        acc=[it for it in items if it[3]["outcome"]=="accepted"]
        refused=[it for it in items if it[3]["outcome"]!="accepted"]
        ms=lambda f:[f(it)/1e6 for it in acc]
        hold=ms(lambda it:int(it[3]["hold_ns"])); wait=ms(lambda it:int(it[3]["wait_ns"]))
        def s(name,i=1): return ms(lambda it:g(it[4],name,i))
        def row(label,xs): return f"{label} p50 {q(xs,.5):.1f} p90 {q(xs,.9):.1f} max {max(xs) if xs else 0:.1f}"
        print(f"== {host} {cell} {n}: accepted {len(acc)}, refused {len(refused)} (runs {len(set(it[0]['run']['run_id'] for it in items))})")
        print("  ",row("hold ms",hold)); print("  ",row("refresh ms",s("run.refresh")))
        print("  ",row("revalidate ms",s("entries.revalidate")),"| walks/write p50",q([g(it[4],"entries.revalidate",0) for it in acc],.5))
        print("  ",row("build ms",s("entries.build")),"| builds in",sum(1 for it in acc if g(it[4],"entries.build",0)>0),"of",len(acc))
        print("  ",row("build.reverse ms",s("entries.build.reverse")),row("build.campaign",s("entries.build.campaign")),row("build.amend",s("entries.build.amendments")))
        print("  ",row("apply ms",s("run.apply")),row("write_through",s("run.write_through")),row("publish",s("run.publish_snapshot")),row("clone",s("run.clone")))
        st_=[g(it[4],"fs.stat",0) for it in acc]; li=[g(it[4],"fs.list_dir",1) for it in acc]; rd=[g(it[4],"fs.read",0) for it in acc]; lc=[g(it[4],"fs.list_dir",0) for it in acc]
        fsns=ms(lambda it:g(it[4],"fs.stat",1)+g(it[4],"fs.read",1))
        print(f"   fs per write: stat p50 {q(st_,.5):.0f} max {max(st_) if st_ else 0}; list_dir calls p50 {q(lc,.5):.0f} entries p50 {q(li,.5):.0f} max {max(li) if li else 0}; read p50 {q(rd,.5):.0f}; stat+read ms p50 {q(fsns,.5):.1f}")
        print("  ",row("wait ms",wait))
import re
def kinds(host):
    data=load(host); out=collections.defaultdict(list)
    for run in data:
        r=run["run"]
        for w,s,row,d in run["per"]:
            if row["outcome"]=="accepted": out[(r["path"].split("_")[-1],int(r["nodes"]),row["kind"])].append(int(row["hold_ns"])/1e6)
    return out
def readers_log(host):
    # per run order, readers lines by pid in order of appearance matching windows
    return [l for l in open(f"{ROOT}/{host}/logs/readers.log")]
def reader_summary(host):
    data=load(host); lines=readers_log(host)
    # readers.log lines are in the same order as probe cpu role=reader lines (same process end); map via pid
    bypid={}
    for l in lines:
        m=re.match(r"snapshot_reader pid=(\d+) .*? Patch, taken: (\d+), refused: (\d+).*?Builder, taken: (\d+), refused: (\d+).*?reopens: (\d+), builds_swapped: (\d+), builds_dropped: (\d+), builds_busy: (\d+)",l)
        if m: bypid[int(m.group(1))]=[int(x) for x in m.groups()[1:]]
    return bypid
def deltas(host):
    wins,readers=parse(f"{ROOT}/{host}/logs/probe.log")
    last={}; out=[]
    for u,s,d in readers:
        p=d["pid"]; prev=last.get(p)
        cur=dict(d); cur["cpu_u"]=u; cur["cpu_s"]=s
        if prev: dd={k:cur[k]-prev[k] for k in cur if k!="pid"}; dd["pid"]=p
        else: dd=dict(cur)
        out.append(dd); last[p]=cur
    return out

if __name__ == "__main__":
    ROOT = sys.argv[1]
    host = sys.argv[2]
    table(host)
    for k, v in sorted(kinds(host).items(), key=lambda x: (x[0][1], x[0][0], x[0][2])):
        print(host, k, len(v), "p50 %.0f max %.0f" % (q(v, .5), max(v)))
    data = load(host); by = reader_summary(host); dl = deltas(host); ptr = 0
    agg = collections.defaultdict(lambda: collections.defaultdict(list))
    for run in data:
        r = run["run"]; key = (r["path"].split("_")[-1], int(r["nodes"]))
        n = len(run["readers"]); rd = dl[ptr:ptr + n]; ptr += n; a = agg[key]
        a["readers"].append(n)
        a["reader_cpu_s_each"].append(st.mean((d["cpu_u"] + d["cpu_s"]) / 1e9 for d in rd))
        a["reader_sys_share"].append(sum(d["cpu_s"] for d in rd) / sum(d["cpu_u"] + d["cpu_s"] for d in rd))
        a["stale_per_reader"].append(st.mean(d["stale_answers"] for d in rd))
        a["republishes_total"].append(sum(d["republishes"] for d in rd))
        t = [by.get(d["pid"]) for d in rd]; t = [x for x in t if x]
        a["patch_refused_total"].append(sum(x[1] for x in t)); a["builder_taken_total"].append(sum(x[2] for x in t))
        a["reopens_total"].append(sum(x[4] for x in t)); a["swapped_total"].append(sum(x[5] for x in t))
        a["dropped_total"].append(sum(x[6] for x in t)); a["busy_total"].append(sum(x[7] for x in t))
        a["writer_cpu_s_each"].append(st.mean((w["cpu"][0] + w["cpu"][1]) / 1e9 for w in run["windows"]))
        a["reads_per_s"].append(float(r["reads_per_s"]))
    for k, v in sorted(agg.items(), key=lambda x: (x[0][1], x[0][0])):
        print(host, k, {a: round(st.mean(b), 2) for a, b in v.items()})
    cells = collections.defaultdict(collections.Counter)
    for run in data:
        r = run["run"]
        for w, s, row, d in run["per"]:
            if row["outcome"] != "accepted": continue
            c = cells[(r["path"].split("_")[-1], int(r["nodes"]))]; c["accepted"] += 1
            for name in ("polls", "unsettled", "unarmed", "overflow", "burst", "error", "directory", "names", "moved", "node_check", "verify_all", "rereads"):
                c[name] += d.get("watch." + name, (0, 0))[0]
    for k, c in sorted(cells.items(), key=lambda x: (x[0][1], x[0][0])): print(host, "watcher", k, dict(c))
