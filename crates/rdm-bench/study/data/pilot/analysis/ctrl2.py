import csv, sys, math, json, statistics as st
W = '/Users/hacker/Documents/tmp/claude-worktrees/cracking-shells-playbook/rdm-pilot'
sys.path.insert(0, W + '/crates/rdm-bench/analysis')
from rdm_analysis.sizing import spread_upper_limit
d = sys.argv[1]
PLANT_NS = float(sys.argv[2]) if len(sys.argv) > 2 else 50000.0  # the planted delay of the binary that ran
r = list(csv.DictReader(open(d + '/runs.csv'))); s = list(csv.DictReader(open(d + '/stages.csv')))
kept = [a for a in r if a['excluded'] == '0']
out = {'host': r[0]['host'], 'rows': len(r), 'kept': len(kept),
       'excluded': [(a['path'], a['nodes'], a['history'], a['build_profile'], a['exclusion_reason']) for a in r if a['excluded'] != '0']}
by = {}; rows_by = {}
for x in s:
    rows_by.setdefault(x['run_id'], []).append(x)
    if x['kind'] == 'syscall' and x['stage'] == 'stat': by[x['run_id']] = x
def stat_pc(path):
    return [float(by[a['run_id']]['inclusive_ns']) / float(by[a['run_id']]['hits']) for a in kept
            if a['path'] == path and a['build_profile'] == 'on' and a['nodes'] == '1600' and a['history'] == '10' and a['run_id'] in by]
base, pl = stat_pc('warm_read_nochange'), stat_pc('control_planted_stat')
# also the load-matched spans: the planted run has files*... hits
if base and pl:
    mb, mp = st.median(base), st.median(pl)
    out['planted'] = {'base_ns_per_stat': mb, 'planted_ns_per_stat': mp, 'n_base': len(base), 'n_planted': len(pl),
                      'recovered_ns': mp - mb, 'planted_ns': PLANT_NS, 'error_pct': 100 * (mp - mb - PLANT_NS) / PLANT_NS,
                      'planted_runs_ns': sorted(round(v) for v in pl), 'base_runs_ns': sorted(round(v) for v in base)}
def med(path, build, key='median_ns'):
    return [float(a[key]) for a in kept if a['path'] == path and a['build_profile'] == build and a['nodes'] == '1600' and a['history'] == '10']
for key in ('median_ns', 'wall_ns'):
    on, off = med('control_overhead', 'on', key), med('control_overhead', 'off', key)
    if on and off:
        out['overhead_' + key] = {'on': st.median(on), 'off': st.median(off), 'n_on': len(on), 'n_off': len(off),
                                  'pct': 100 * (st.median(on) / st.median(off) - 1),
                                  'cv_on_pct': 100 * st.stdev(on) / st.mean(on) if len(on) > 1 else None,
                                  'cv_off_pct': 100 * st.stdev(off) / st.mean(off) if len(off) > 1 else None}
cl = []
for a in kept:
    if a['path'] == 'control_closure' and a['build_profile'] == 'on':
        rows = rows_by.get(a['run_id'], [])
        spans = [x for x in rows if x['kind'] == 'span' and not x['stage'].startswith('harness.') and x['stage'] != '<overflow>']
        excl = sum(float(x['exclusive_ns']) for x in spans)
        un = sum(float(x['inclusive_ns']) for x in rows if x['kind'] == 'unattributed')
        over = sum(float(x['inclusive_ns']) for x in rows if x['stage'] == 'harness.over_coverage')
        wall = float(a['wall_ns']); cl.append(100 * (excl + un - over - wall) / wall)
if cl: out['closure_gap_pct'] = {'n': len(cl), 'max_abs': max(abs(c) for c in cl), 'values': [round(c, 4) for c in cl]}
# spread
sp = {}
for a in kept:
    if a['run_id'].startswith('spread') and a['path'] == 'warm_read_nochange':
        sp.setdefault(a['nodes'] + 'x' + a['history'], []).append(float(a['median_ns']))
out['spread'] = {}
for k, v in sp.items():
    ls = [math.log(x) for x in v]; sd = st.stdev(ls)
    out['spread'][k] = {'n': len(v), 'median_ms': st.median(v) / 1e6, 'min_ms': min(v) / 1e6, 'max_ms': max(v) / 1e6,
                        'sd_ln': sd, 'ucl95': spread_upper_limit(sd, len(v) - 1), 'runs_ms': [round(x / 1e6, 3) for x in v]}
print(json.dumps(out, indent=1))
