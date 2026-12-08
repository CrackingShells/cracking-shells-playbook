import csv, sys, statistics as st
d = sys.argv[1]
r = list(csv.DictReader(open(d + '/runs.csv')))
by = {}
for a in r:
    by.setdefault(a['path'], []).append(a)
for p, rows in by.items():
    kept = [a for a in rows if a['excluded'] == '0']
    if not kept:
        print(p, 'no kept rows:', {a['exclusion_reason'][:80] for a in rows}); continue
    med = st.median(float(a['median_ns']) for a in kept)
    print(f"{p:28s} n={len(kept)} files={kept[0]['files']} median_ms={med/1e6:.3f} ns/file={med/float(kept[0]['files']):.0f} min={min(float(a['median_ns']) for a in kept)/1e6:.3f} max={max(float(a['median_ns']) for a in kept)/1e6:.3f}")
