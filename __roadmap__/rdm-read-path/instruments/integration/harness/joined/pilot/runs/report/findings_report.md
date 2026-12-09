# Findings report

**Goal**: `06-findings_baseline_v0.md` states what the baseline shows: SQ1 to SQ3 against their lines with their intervals on every pre-specified cell, P1 to P7 labelled exploratory, and every number regenerable from the datasets with its dataset id. **[verifier]** A fresh verifier attacks it (R01 verifier table, plus the sanity line).
**Pre-conditions**:
- [ ] `run_mac`, `run_dlb2`, `run_bicmsi` and `run_ci` are merged, and `check_coverage.py` passes for each host and CI OS
- [ ] `analysis_truth` is merged and G7 passed in CI at the pilot's spread, with coverage at least 93%
- [ ] The leaf reports of `probe_amendment_rewrites`, `probe_notifications` and `pilot` hold the P5, P6 and P7 answers
**Success Gates**:
- ✅ [run] `uv run crates/rdm-bench/study/regenerate_findings.py --check` exits 0: it regenerates every number in `__reports__/rdm_read_path_efficiency/06-findings_baseline_v0.md` from the datasets and finds each equal to the report's, and every number carries a dataset id (`26 tables, 0 differences, 4.2 s` at 90213183; numbers outside the generated blocks are quoted with their source, verifier N2)
- ✅ [run] `uv run <designing-tests>/scripts/study_contract.py check crates/rdm-bench/study/data/real/<host>/manifest.json` prints `RESULT=OK` for each of mac, dlb2, bicmsi and ci before the script reads any (the script runs the check on all six manifests and stops unless each prints RESULT=OK)
- ✅ [static] The report shows SQ1 and SQ2 on their 90% intervals against *b* = 0.1 and SQ3 on its lower one-sided 95% bound against 300 reads/s, per OS and history level, every pre-specified cell (nulls included), with the outcome pattern of R01's table; an inconclusive cell is shown as inconclusive, never as a pass (verifier rounds 1 and 2: 33 confirmatory cells counted against cells_expected.csv; bic-msi SQ3 shown as 0 in-window reads, not a rate)
- ✅ [static] P1 to P7 are labelled exploratory wherever they appear; P1 and P3 rows carry stable row ids (`P1-<nn>`, `P3-<nn>`) that the architecture report cites; P5 and P6 are quoted from their leaf reports and P7 from the pilot's, each with its source (row ids keyed by content, 232 checked unique; P5 to P7 quoted with sources)
- ✅ [static] The three controls' results and the attrition per host are shown, the Windows Defender difference is shown as measured on CI only, and claims stay within the data (bic-msi's Defender is off, the CI runners carry no load gate) (controls C1 to C3 and attrition per host shown; Defender stated unmeasured on every host, K9)
- ✅ [static] A verifier checks that the numbers regenerate, that inconclusive is not read as a pass, the P-labels, and SQ3 on its lower bound (R01 verifier table, plus the sanity line: an equivalent of each new helper that already existed, leftovers in the diff, the script's measured cost on the real datasets, fit to the architecture report) (verifier round 1 FAIL, round 2 PASS with notes N1 to N3, recorded in the merge 90213183)
- ✅ [static] (A5, Eliott 2026-12-08) In the log-log latency figure every data point is one cell (host, path, size, history), drawn at the median of its per-run medians with its 95% bootstrap interval as error bars, and each series carries the fitted line of the battery itself (its slope *b* and intercept, no second estimator) instead of segments joining the points; the reference slope *b* = 0.1 stays (the line is the battery's slope and intercept, guarded in test_figures.py; checked by the verifier on the figure)
- ✅ [run] `uv run crates/rdm-bench/study/hygiene.py findings_report` passes (`hygiene ok`, with clippy skipped: no `.rs` file changed)
- ✅ [static] Its consumers (`architecture_report`, the redesign's rerun) can use the output as it is (the architecture report cites P1 and P3 rows by content id; the rerun swaps datasets under the same script)
**References**: [R01 Part 1, hypotheses, pattern-of-outcomes table and "Multiplicity"](../../../../../../../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — how each outcome is read and what the conjunction means; [R01 Part 3, findings_report row](../../../../../../../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — the regeneration rule; the writing-reports skill, findings type — data first, tables, charts, steering questions

## Step 1: The regeneration script
**Goal**: One script turns the datasets into every table the report holds, each row with a dataset id and a stable row id.
**Implementation Logic**:
Write `crates/rdm-bench/study/regenerate_findings.py` (PEP 723 calling the analysis project): it runs `study_contract.py check`, loads the real datasets only through `load.load_dataset`, runs `battery.run_battery` and `battery.stage_shares`, and prints the report's tables: SQ1 to SQ3 per cell, the pattern per OS, the attrition per host, the controls, and the P1 to P4 tables with row ids. `--check` parses the numbers out of the report and compares them to a fresh run, exit code only. It adds no second loader and no second estimator. Real-data figures: the script calls `figures.render_all(origin="real", ...)`; they land in `crates/rdm-bench/study/figures/real/`, which this leaf owns (`analysis_figures` owned `study/figures/**` at level 2 and is done by then). The log-log figure draws the battery's fitted line per series (amendment A5): if the battery's slope rows lack the intercept, add it to them in `battery.py` rather than refitting in `figures.py`; strengthen the figure's existing guard to check the line, add no test.
**Deliverables**: `crates/rdm-bench/study/regenerate_findings.py`: fns `regenerate`, `render_tables`, `check_report`, `main`
**Consistency Checks**: `uv run crates/rdm-bench/study/regenerate_findings.py --help` (expected: PASS)
**Commit**: `feat(rdm-bench): regenerate the findings tables from the datasets`

## Step 2: The report
**Goal**: The baseline is written up data first, within what the data show.
**Implementation Logic**:
Write `06-findings_baseline_v0.md` (writing-reports findings type, round-versioned): the headline pattern per path and OS; the SQ1 to SQ3 table against the lines; P1 stage shares at 16k; P2 write stages; P3 option ceilings beside today's cost; P4 reads/s against T and P; P5, P6 and P7 answers; the controls and attrition; steering questions for Eliott. Tables are inserted from the script's output. No sentence claims more than its table: SQ3 is read on its lower bound, and a straddling interval is inconclusive.
**Deliverables**: `__reports__/rdm_read_path_efficiency/06-findings_baseline_v0.md`: sections "Headline", "SQ1 to SQ3 against their lines", "P1 stages", "P2 writes", "P3 ceilings", "P4 concurrency", "P5 to P7", "Controls and attrition", "Steering questions"
**Consistency Checks**: `test -s __reports__/rdm_read_path_efficiency/06-findings_baseline_v0.md && grep -c 'P1-' __reports__/rdm_read_path_efficiency/06-findings_baseline_v0.md` (expected: PASS)
**Commit**: `docs(reports): report the rdm read path baseline`

## Step 3: Numbers regenerate
**Goal**: The report and the datasets cannot drift apart unnoticed.
**Implementation Logic**:
Run `regenerate_findings.py --check` until it exits 0; fix the report, never the script's tolerance. Confirm by hand that no cell of the pattern table is missing against `cells_expected.csv`. Record, at the end of the report, the dataset ids and the commit of the data it was generated from.
**Deliverables**: `__reports__/rdm_read_path_efficiency/06-findings_baseline_v0.md`: section "Provenance"; `crates/rdm-bench/study/regenerate_findings.py`: `check_report` as exercised
**Consistency Checks**: `uv run crates/rdm-bench/study/regenerate_findings.py --check` (expected: PASS)
**Commit**: `docs(reports): tie the baseline findings to their datasets`
