import json, sys
W = '/Users/hacker/Documents/tmp/claude-worktrees/cracking-shells-playbook/rdm-pilot'
sys.path.insert(0, W + '/crates/rdm-bench/analysis')
from rdm_analysis import sizing
spreads = json.load(open(sys.argv[1]))   # {host: {size: ucl}}
out = {}
worst = max(v['16000x10'] for v in spreads.values())
out['ucl_by_host_16k'] = {h: v['16000x10'] for h, v in spreads.items()}
out['ucl_worst_16k'] = worst
for exp in (0.0, 0.05):
    out[f'n_expected_{exp}'] = {h: sizing.size_runs(v['16000x10'], exp, 0.1, kind='slope') for h, v in spreads.items()}
    out[f'n_expected_{exp}_worst'] = sizing.size_runs(worst, exp, 0.1, kind='slope')
n = out['n_expected_0.05_worst']
out['proposed_n'] = n
out['mds_at_n_by_host'] = {h: sizing.min_detectable_slope(n, v['16000x10']) for h, v in spreads.items()}
out['mds_at_10_by_host'] = {h: sizing.min_detectable_slope(10, v['16000x10']) for h, v in spreads.items()}
ns = [3, 5, 10, 15, 20, 30, 50, 100]
cur = sizing.sensitivity_curve([v['16000x10'] for v in spreads.values()] + [worst], ns)
out['curve'] = {'hosts': list(spreads) + ['worst'], 'n': ns, 'half_width': cur['half_width'].round(5).tolist(), 'min_detectable_slope': cur['min_detectable_slope'].round(5).tolist()}
print(json.dumps(out, indent=1))
