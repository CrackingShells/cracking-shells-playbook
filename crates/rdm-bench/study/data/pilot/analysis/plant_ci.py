import csv, sys, json, random, statistics as st
d = sys.argv[1]; PLANT = float(sys.argv[2])
r = list(csv.DictReader(open(d + '/runs.csv'))); s = list(csv.DictReader(open(d + '/stages.csv')))
by = {x['run_id']: x for x in s if x['kind'] == 'syscall' and x['stage'] == 'stat'}
def pc(path):
    return [float(by[a['run_id']]['inclusive_ns']) / float(by[a['run_id']]['hits']) for a in r
            if a['excluded'] == '0' and a['path'] == path and a['run_id'] in by]
b, p = pc('warm_read_nochange'), pc('control_planted_stat')
rng = random.Random(20261204)
ds = []
for _ in range(10000):
    ds.append(st.median(rng.choices(p, k=len(p))) - st.median(rng.choices(b, k=len(b))))
ds.sort()
rec = st.median(p) - st.median(b)
out = {'n_base': len(b), 'n_planted': len(p), 'base_median_ns': st.median(b), 'planted_median_ns': st.median(p),
       'recovered_ns': rec, 'planted_ns': PLANT, 'error_pct': 100 * (rec - PLANT) / PLANT,
       'ci95_recovered_ns': [ds[249], ds[9749]], 'ci95_error_pct': [100 * (ds[249] - PLANT) / PLANT, 100 * (ds[9749] - PLANT) / PLANT],
       'base_runs_ns': sorted(round(v) for v in b), 'planted_runs_ns': sorted(round(v) for v in p)}
print(json.dumps(out, indent=1))
