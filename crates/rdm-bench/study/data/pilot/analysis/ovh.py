import csv, sys, random, statistics as st, json
d = sys.argv[1]
r = [a for a in csv.DictReader(open(d + '/runs.csv')) if a['path'] == 'control_overhead' and a['excluded'] == '0']
loadcol = 'load_avg_1m' if r[0]['load_avg_1m'] != 'NA' else 'cpu_busy_pct'
def pick(b, key): return [float(a[key]) for a in r if a['build_profile'] == b]
out = {'host': r[0]['host'], 'load_column': loadcol}
random.seed(20261204)
for key in ('median_ns', 'wall_ns'):
    on, off = pick('on', key), pick('off', key)
    ratios = []
    for _ in range(10000):
        a = [random.choice(on) for _ in on]; b = [random.choice(off) for _ in off]
        ratios.append(st.median(a) / st.median(b))
    ratios.sort()
    out[key] = {'on_runs': [round(x) for x in on], 'off_runs': [round(x) for x in off], 'on_median': st.median(on), 'off_median': st.median(off),
                'overhead_pct': 100 * (st.median(on) / st.median(off) - 1), 'ci95_pct': [100 * (ratios[250] - 1), 100 * (ratios[9749] - 1)]}
out['load_on'] = [round(float(a[loadcol]), 2) for a in r if a['build_profile'] == 'on']
out['load_off'] = [round(float(a[loadcol]), 2) for a in r if a['build_profile'] == 'off']
print(json.dumps(out))
