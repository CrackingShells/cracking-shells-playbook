# Session hand-off: rdm-analysis (level 1)

Leaves: `analysis_battery` [verifier] and `analysis_simulator`. Both branches are ready; nothing is merged, pushed or marked in the roadmap.

**Hygiene scope.** This file belongs to the session entry of `owned_paths.toml`, not to a leaf, and it is the last commit of the battery branch. Run the battery's leaf gate at the leaf's own head, `79481b9`, below this commit (`hygiene.py analysis_battery` passes there; the full run with clippy exited 0 at `4a33cb7`, and no Rust, `Cargo.toml` or `Cargo.lock` file changed since, so `--skip clippy` at `79481b9` is equivalent). The branch also holds a commit `2805d2a` that added an earlier version of this file and `79481b9` that took it off again, because I could not rewrite history; `git merge --no-ff` of the leaf is unaffected, and a squash or drop of those two is harmless.

## Per leaf

| Leaf | Branch | Leaf head | Commits |
|:--|:--|:--|:--|
| `analysis_battery` | `task/rdm-read-path-analysis_battery` | `79481b9` (this file is on top) | `2de0e34` design note, `08e36b0` loader, `7da8fdd` engine and estimators, `7b75fe3` stage shares and classification, `2a2f8d0` sizing and report, `4a33cb7` the verifier's findings, `140a6eb` evolution-log entries for the CI shape and the SQ3 cell set |
| `analysis_simulator` | `task/rdm-read-path-analysis_simulator` | `ae2b300` | `662967b`, `66f42fc`, `8ef089c`, `3744496` (report: full hygiene result), `ae2b300` (9 x 1 CI shape by default) |

Reports: `__reports__/rdm_read_path_efficiency/leaves/analysis_battery/{00-design,01-report}.md` (mutant tables: 14 rows for the first build, N1 to N9 for the fixes) and `.../analysis_simulator/01-report.md` (the mutant row and nine more).

## Gates (exit codes)

| Gate | `analysis_battery` | `analysis_simulator` |
|:--|:--|:--|
| leaf pytest file | 0 (31 passed; rerun by me out of tree at `4a33cb7`) | 0 (24 passed) |
| `-k one_engine` / `-k shares_no_code` | 0 | 0 |
| `study_contract.py check manifest.json` | `RESULT=OK`, 0 (after the evolution-log entries too) | n/a |
| `check` on `manifest.sim_null`, `sim_effect`, `sim_robust` | n/a | `RESULT=OK` each, 0 |
| `compare manifest.json manifest.sim_*.json` | n/a | `SWAPPABLE` for all three (it ignores origin) |
| `uvx ruff check --select F crates/rdm-bench/analysis` | 0 | 0 |
| `hygiene.py <leaf>`, clippy included | 0 at `4a33cb7` (implementer, twice) | 0 at `3744496` (run by me) |
| `hygiene.py <leaf> --skip clippy` at the leaf head | 0 at `79481b9` (run by me) | 0 at `ae2b300` (implementer) |

Cross-check by me on the final simulator data (9 x 1 CI shape), the battery at B = 2 000 (0.4 s each): `sim_null` 12 SQ1, 24 SQ2, 24 SQ3 cells all EVIDENCE_AGAINST, overall evidence against; `sim_effect` all SUPPORT, overall support; `sim_robust` SQ3 24 SUPPORT, SQ1 8 SUPPORT and 4 INCONCLUSIVE, SQ2 15 and 9, overall inconclusive (drift at n = 10); no crash or NaN, no absent host, no `low_k` row.

## Verifier verdict (`analysis_battery`): PASS WITH FIXES, fixes applied in `4a33cb7`

Independent SQ1 (statsmodels OLS and a plain resampling loop): identical points, interval endpoints within Monte-Carlo error, at B = 20 000, on a host cell and a CI cell. Quantile indexing, `classify` inequalities and the cluster unit were confirmed. Defects found, all fixed and tested: `pattern["all"]` read SUPPORT with hosts missing; `median_ns == 0` crashed the run; sizing was 25% narrow for a median-based slope; K = 2 could read as a result; seeds depended on the job list; `BatteryResult` lacked dataset id, seed and B. I read the fix diff and reran the tests; I did not run a second verifier. One deviation from my brief, accepted: a zero `reads_per_s` is read as a measurement (a stalled fleet, EVIDENCE_AGAINST); only a negative rate gets the note.

## Decided by Eliott in this session (2026-12-04)

- **CI shape:** each CI OS runs 9 dispatches x 1 run instead of 3 x 3 (the same 9 runs; 3 x 3 covered 0.735 and 0.756, 9 x 1 covers 0.963 and 0.940 at nominal 95%). Logged in `manifest.json`'s evolution log (`140a6eb`). The simulator writes 9 x 1 by default and the Windows 16k x 10x partial exclusion leaves K = 8. Consequences for others: **`analysis_truth`** needs one simulated CI dataset with more than one run per dispatch (`--dispatches 3 --runs-per-dispatch 3`) for G7's cluster-unit mutant, because with one run per dispatch a rows-as-clusters mutant changes nothing on any dataset. **`run_ci`** pays about three times the fixed job overhead and three times the master generation per OS (9 dispatches instead of 3), which weighs on the budget that may drop the 16k x 10x cell.
- **SQ3's confirmatory cells:** all four 30-reader cells per host (`conc_threads_t30_w0`, `conc_threads_t30_w1`, `conc_procs_p30_w0`, `conc_procs_p30_w1`), logged in the evolution log (`140a6eb`). SQ3's evidence-against reading uses the one-sided 95% upper bound (R01 names only the lower).

## Still open (Eliott, or the coordinator)

1. **Slope estimator.** The battery fits the log of the per-size median of per-run medians (leaf spec Step 3 and R01's latency row); a literal reading of R01's slope row is the pooled OLS of all runs. Same estimand; points differ in finite samples (pooled 1.0066 / 0.0566 / 0.0592 against 0.9947 / 0.0447 / 0.0373 on the verifier's data) and pooled intervals are wider under heavy-tailed noise ([0.0252, 0.0963] against [0.0189, 0.0684]). Under normal noise the median is about 25% less efficient (the sizing carries that factor). My recommendation, asked for by Eliott and not yet answered: keep the per-size median, since the target is the typical call and R01 already rejects the mean for OS jitter; the heavy-tailed noise in that comparison is the simulator's own choice, so the pilot's residuals confirm or refute it. Record the answer in the evolution log.
2. **`power = 0.80`** in `min_detectable_slope` only shapes the reported minimum detectable slope and the sensitivity curve; n comes from the half-width rule. **B for G7** is a compute choice: 1 000 simulations take about 25 to 33 min at B = 10 000 (one core) or about 8 min at B = 2 000; at ten times the runs per cell `run_battery` is about 12x slower (17.7 s at B = 10 000, `np.sort` dominates), about 5 h for 1 000 simulations, which only matters if the pilot asks for a much larger n (`size_runs(0.15, 0.05, 0.1)` is 289 per size).
3. **Slope coverage with few clusters** (verifier, 90% nominal): host 10 x 1 0.924, CI 3 x 3 0.866, 3 x 3 as 9 rows 0.940; median CI at K = 10 under t3 noise 0.929 +/- 0.008, at the 93% BCa trigger. G7's robustness case decides on BCa. The battery flags `low_k` (K < 5) and never reads K < 3.

## Contract edits proposed and NOT made (`csv.rs`'s header test is coupled; neither touches a column name)

- **E1:** `dictionary.json` `cluster_id` description: "on a host equal to `run_id`; on CI the dispatch id, shared by its runs within a cell" (with 9 x 1 on CI that sharing is one run per dispatch).
- **E2:** `dictionary.stages.json` should say which column carries the `unattributed` row's time. The battery no longer needs it (it derives the unattributed share from `wall_ns`), but a reader of that row would be guessing.
- The three `manifest.sim_*.json` provenance blocks are stale (`code_commit` `e897b19`, "the file exists only once that leaf writes it"). `analysis_battery` owns them; I did not edit them, since a manifest edit wants its own decision. Update them at merge.

## For other leaves

- **`bench_cells` / `check_coverage.py`:** `cells_expected.csv` has no `run_location` or `av_state` in its key, so Windows CI's two Defender passes collapse to one expected cell and a missing pass gives no signal. Kept rows must carry `signature_ok = 1` (`from_columns` raises on a kept row without it). Whether profile-off runs carry syscall rows in `stages.csv` is open (the simulator writes stage rows only for profile-on runs).
- **`seams`:** simulated stage names, files and lines are placeholders; "every stage has an engine site" must run on real data only.
- **`analysis_truth` (G7):** the "excluded left in" mutant shows as a raised error, not a shifted estimate, because excluded rows carry NA by contract. The flipped sign is visible only on the null scenario. The dropped-cell mutant needs G7's own independent cell list. SQ3 coverage of planted/host_factor was 21/24 (null) and 14/24 (effect) in the verifier's single draw on the 3 x 3 data, for `analysis_truth` to measure properly. The simulator's invented numbers (spread 0.15, cluster sd 0.08, drift) must be rerun at the pilot's spread through `spread=`.
- **R01 wording:** "planted values recorded in the manifest" is stale: they are in `study/planted.json`, keyed by scenario id (`sim_null`, `sim_effect`, `sim_robust`), because the three manifests share the dataset ids.
- Not built, for lack of an agreed threshold: R01's steady-state check on the per-second series (`Dataset.series` carries the data).

## Spend (an estimate, not a measurement)

Subagent token counts as reported at each hand-back (cumulative per implementer): battery implementer about 318k, simulator implementer about 317k, verifier about 203k, so about 0.84 M tokens across three Sonnet agents. I did not read a dollar figure from the usage tool. Against the plan's per-leaf figures (battery 20 + 8, simulator 10, session 8, USD; 46 in all) this looks well inside the line, but that is a judgement, not a number. This coordinator session's own turns are not in the token figures.
