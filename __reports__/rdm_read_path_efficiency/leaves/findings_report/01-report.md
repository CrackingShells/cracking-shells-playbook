# findings_report: leaf report

Leaf `findings_report` of `rdm-read-path`, branch `task/rdm-read-path-findings_report`, cut from `feat/rdm-read-path` at `a8795013`. Deliverables: `crates/rdm-bench/study/regenerate_findings.py`, `__reports__/rdm_read_path_efficiency/06-findings_baseline_v0.md`, `crates/rdm-bench/study/figures/real/`, and the A5 edits to `battery.py` and `figures.py`.

## Commits

Round 0: `cd57994f` feat(rdm-bench): regenerate the findings tables from the datasets; `71f68a51` docs(reports): report the rdm read path baseline; `12c9d863` docs(reports): tie the baseline findings to their datasets. Round 1 (verifier FAIL): the commits after `12c9d863` on this branch (script and analysis fixes; the report; this file).

## Gates and evidence

| gate | evidence |
|:--|:--|
| `regenerate_findings.py --check` exits 0 | `24 tables ... 0 differences` in round 0; 26 tables in round 1, exit 0. Red seen on four tampers of a copy: a changed digit in a table, a duplicated block, a number written in the Headline prose, a changed Headline row. |
| `study_contract.py check` prints `RESULT=OK` before the script reads data | the script runs it on all six manifests and stops otherwise |
| SQ1, SQ2 on 90% intervals, SQ3 on the lower bound, every cell, inconclusive shown | tables `sq12_*`, `sq3`, `pattern`; `check_cells` stops the run if a `cells_expected.csv` cell has no row |
| P1 to P7 exploratory, row ids, sources | P1 to P4 tables, P5 to P7 quoted with sources; ids below |
| controls, attrition, Defender as measured on CI only | tables `controls`, `attrition`, `defender`; K9 |
| A5 | `figures/real/latency_loglog.png`; `test_loglog_draws_the_reference_slope` checks each series against the battery row (red seen with a shifted intercept) |
| `hygiene.py findings_report --skip clippy` | `hygiene ok` (clippy skipped: no `.rs` file changed) |
| analysis tests | 99 passed |

## Row-id scheme (for the architecture report)

Row ids are keyed by content, not by position: `SQ1-<host>-snr-h<history>`, `SQ2-<host>-wrn|wrp-h<history>`, `SQ3-<host>-<path minus conc_>`; `P1-<host>-<path>-<nodes>x<history>` and `P2-...` (stage shares); `P3-<host>-<ceiling minus ceiling_>-<nodes>x<history>`; `P4-<host>-<path minus conc_>-<nodes>x<history>`; `C1|C2|C3-<host>` (controls); `D-<path>-<nodes>` (Defender); `S-<host>-<path short>-<nodes>x<history>` (spread); `H01..` (headline), `O01..` (observations). The spec's literal `P1-<nn>` is replaced by this scheme in the report only.

## Findings

F1 to F9 are in the report's "Findings about the instruments". In short: F1 the Mac's overhead control is red on real data; F2 the brief's dlb2 control caveat mismatched its source; F3 the battery makes "no kept run" slope rows for the Windows `RUNNER_TEMP` location; F4 `figures.render_all` cannot take six datasets (run ids repeat; `pool` prefixes them with the host); F5 the span correction in the evolution log is not applied; F6 `ceiling_read_no_revalidate` costs tens of ns per iteration (round 0 wrongly called this a timer floor); F7 a zero-throughput cell was invisible on a log axis; F8 bic-msi's SQ3 window; F9 no-data crosses for `RUNNER_TEMP`.

## Round 1: the verifier's findings and their resolutions

| verifier | resolution |
|:--|:--|
| F1 bic-msi "0 reads" | Shown as "0 in-window reads: not a rate" in `sq3` and `p4_bicmsi`, with the upper bound column; nominal window 30 s, measured 167 to 192 s, late reads not recorded; verdict "against" argued without the count; finding F8; row `O08` generated. |
| F2 timer floor | Removed. Real per-iteration values printed with 3 significant figures; no ratio and no "yes" for the cell; the cell hypothesis stated as a hypothesis (F6, `O07`); steering question rewritten. |
| F3 prose numbers | `headline` and `observations` are generated blocks; `--check` fails on any number in the Headline, Contradictions and Steering prose and on the front-matter key-metric. |
| F4 duplicate blocks | `--check` fails on a block name that appears twice. |
| F5 Headline item 5 | Rewritten from `H09` to `H11`: paths led by a revalidation stage, and those led by another. |
| F6 "exploratory" | Added at each use of P1 to P4 and P3 in Observations, Contradictions, findings and steering. |
| F7 overstatements | Observations are generated: Mac P=4 is 1.8x P=1, P=16 below P=4; dlb2's best is 13x short; one-handle contention is labelled a hypothesis. |
| F8 Mac load | K6 and the P4 limits corrected: the Mac's high loads come from the 4- and 16-process cells; run_mac's finding 5 is imprecise. |
| F9 bic-msi against its CI runner | `O09` generated; in Contradictions as an open question, no cause. |
| F10 SQ3 | Upper-bound column added; G7 coverage "-" on degenerate and empty cells. |
| F11 row ids | Content keys (above). |
| F12 spread | Two groups (snr cells) separated from fast-group-with-outliers in `O06`; the scan cache stays an unmeasured hypothesis. |
| F13 | "about 43 s" now cites `warm_read_nochange` 42.9 s; the amended negative control (2026-12-05) and which one C2 is are stated; P5's inode row added. |
| F14 | `H01`: "33 = 21 lab + 12 CI". |
| F15 | No-data crosses for the Windows `RUNNER_TEMP` location removed from the latency figure. |
| F16 | `load.read_expected()` replaces `truth._read_grid()`; `Table.note` dropped; `pool` prefixes run ids with the host (the comment says why; `load.py` is not this leaf's). |
| F17 | Public `battery.share_row(...)` owns the seed derivation; the bic-msi P1 fallback uses it; an existing battery test asserts it equals `run_battery`'s row. |

## Reused, left behind

Reused: `load.load_dataset`, `load.read_expected`, `battery.*`, `figures.*`, `truth._roles`, `seams.locate_contract`, G7's `coverage.csv`. Added: `battery.share_row` (public wrapper). Left behind: nothing; scratch and the `uv` environment cache were deleted.
