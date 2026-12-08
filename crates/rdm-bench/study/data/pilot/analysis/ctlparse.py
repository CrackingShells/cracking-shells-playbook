import sys, glob, re, statistics as st, json
d = sys.argv[1]
res = {}
for f in sorted(glob.glob(d + '/*.txt')):
    m = re.search(r'(warm_read_nochange|control_planted_stat)_n(\d+)_h(\d+)_r(\d+)', f)
    cell, n, h, r = m.group(1), m.group(2), m.group(3), m.group(4)
    txt = open(f).read()
    stat = None; span = None
    for line in txt.splitlines():
        if line.startswith('syscall=stat '):
            mm = re.match(r'syscall=stat calls=(\d+) ns=(\d+)', line); stat = (int(mm.group(1)), int(mm.group(2)))
        if line.startswith('span=') and '|load_file.stat|' in line:
            p = line.split('|'); span = (int(p[4]), int(p[5]))
    if stat is None or span is None:
        print('MISSING', f, txt[:200]); continue
    res.setdefault((n, h), {}).setdefault(cell, []).append((stat[1] / stat[0], span[1] / span[0], span[0]))
out = {}
for (n, h), c in res.items():
    b, p = c['warm_read_nochange'], c['control_planted_stat']
    row = {}
    for i, name in ((0, 'syscall_stat'), (1, 'span_load_file.stat')):
        mb, mp = st.median(x[i] for x in b), st.median(x[i] for x in p)
        row[name] = {'base_ns': round(mb, 1), 'planted_ns': round(mp, 1), 'diff_ns': round(mp - mb, 1), 'error_pct': round(100 * (mp - mb - 50000) / 50000, 3)}
    row['n'] = (len(b), len(p)); row['hits_per_run'] = b[0][2]
    row['planted_runs_ns'] = sorted(round(x[1]) for x in p); row['base_runs_ns'] = sorted(round(x[1]) for x in b)
    out[f'{n}x{h}'] = row
print(json.dumps(out, indent=1))
