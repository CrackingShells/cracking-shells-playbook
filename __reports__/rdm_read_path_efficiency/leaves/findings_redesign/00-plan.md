# findings_redesign: plan (v0)

1. Extend `regenerate_findings.py` with a `--redesign` mode (default stays the baseline report); no second script, loader or estimator.
2. Datasets: `real_redesign/<host>` (+ `ci/<os>` when merged), each shown as present or missing. Contract check per manifest first.
3. Run versions: keep the newest `harness_sha` per (host, cell, read_setting), counted and said in the provenance table; order of versions is a named constant, an unknown sha stops the run.
4. Arms: `read_setting` full (drift control), check_nodes (A), notify (B over A), snapshot (E); `gain_table.for_arm` per arm, then `battery.run_battery` per arm on the pooled hosts that hold it. A host without an arm is a row marked missing.
5. Lines: SQ1, SQ2 slopes and SQ3 reads/s against 0.1, 0.1 and 300, per arm and host (battery rows, G7 coverage not claimed for 10-run cells).
6. Gain lens: `gain_table.gain_rows(baseline, arm)` per host; one wide table per arm-path-size, one column per OS host with ratio, interval and `vs_best`; inconclusive and redesign-only cells print as such.
7. Drift control: gain of arm `full` against the baseline at 1.6k cells (expected near 1).
8. Concurrency: `engine.*` rows of `stages.csv` for the cells with a writer at 16 000 x 10x: failed runs, longest writer lock wait, builds swapped/dropped/busy, reopens, per cell and host.
9. Residuals: the ten open findings as one line each, sourced to R10 and R11 (static text, numbers only where a table row cites them).
10. Figures to `figures/redesign/`: log-log latency with fitted lines and error bars and reads/s per arm (existing `figures` plots), plus gain against size with intervals.
11. `--check` compares the report's blocks with a fresh run, as for R06; the number-free sections stay number-free.
12. Report `09-findings_redesign_v0.md` opens with what the numbers mean for the choice of mix; shape of R06.
13. Gates: `regenerate_findings.py --check`, `hygiene.py findings_redesign`, `study_contract.py` check and compare. Owned paths already name the files.
14. After the CI and bic-msi 16 000 datasets merge: rebase, rerun, regenerate; the script reads whatever is present.
15. No scratch left: temp files under the scratchpad, deleted; no commented-out code; one commit with the leaf's message.
