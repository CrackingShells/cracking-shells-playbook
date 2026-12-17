# Verification report: bench_cells and analysis_truth (rdm-write-path)

So what: do not merge bench_cells as it stands. Its `prepare` filter hides a real engine/watcher defect (item 1 is (b), not (a)). It is not a harness artifact, and it will hit consumers. analysis_truth is statistically sound but its verdict can pass with a missing host or cell, which breaks the intersection-union contract. Fix that before merge. Nothing was modified in either worktree.

## Item 1: the `prepare` filter ("keep only leaves whose file exists") is (b), a real engine/watcher defect on macOS

Severity: BLOCKER (the "no known defect ships" rule). Owner: the leaf that owns the cache/watcher (`store_b_notifications`, per the comments in `watch/macos.rs`), not bench_cells. bench_cells owns only the workaround.
Where the workaround is: `crates/rdm-bench/src/cells/write.rs`, `prepare()`, the line `.filter(|n| dir.join("nodes").join(format!("{}.json", n.id())).is_file())`.
Where the defect is:
- `crates/rdm-engine/src/watch/macos.rs::classify`. It ignores `Modify(Metadata)` on a record directory, and there is no fallback.
- `crates/rdm-engine/src/publish.rs::create` and `link_or_rename`. They publish a node by tmp file, then `hard_link`, then `remove_file(tmp)`.
- `crates/rdm-engine/src/cache.rs::revalidate_notified`. It trusts the watcher, with no periodic node check.

Evidence:
- Repro: a scratch copy of bench_cells with the filter removed, a 160-node history-1 master, and `session --cells write_move_dir_process,write_refused_batch_10_process`. The refused cell failed about 50 % of the time with `op N failed: not found: node n_...`.
- The shared handle still listed 7 to 22 nodes created by the previous cell and removed by `restore`. A fresh handle saw 0 stale nodes. The stale entries never healed, even after 2 s of polling and repeated `await_delivery`.
- Event logging: FSEvents delivered no `Remove` event for those node files, only creates. `Modify(Metadata)` on the `nodes/` directory was delivered but dropped by `classify`. The polls reported `lost=false`, so the node-check fallback never ran.
- A raw `notify` test with plain write then remove delivered every Remove. The same test with files created by `write tmp; hard_link(tmp, final); remove_file(tmp)` delivered none. So FSEvents does not report the unlink of a hard-link-created name.
- It is not restore-specific. A reader-only handle opened after creation kept listing 19 to 20 deleted nodes forever after another handle ran `delete_subtree`, at delays of 0 to 1500 ms. The same happened after plain `std::fs::remove_file`. Any consumer whose handle outlives another process or git removing node files is exposed.
- Side note: `await_delivery` returned about 3 ms after restore, before the removal events arrived. It is not an ordering guarantee inside a batch, but the permanent loss is the bigger issue.
- Direction: treat a record directory's metadata-modified event as a `Gap` (forces the node check), or publish by rename on macOS. Either needs an engine test that removes hard-link-published nodes and expects the handle to heal.
- Consequence for the campaign: any multi-cell session after a write cell reads a polluted shared handle. The filter keeps the leaf file list honest but not the cache. First-leaf and shape reads in later read cells are exposed too. If the filter stays, the report must say so, and write cells must not share a handle across a restore.

## Item 2: do the cells measure what the battery needs

- No finding on signatures. `batch_k_calls` (touched k, 1 create, k puts, stats_after k+1), `move_dir_calls`, `rename_dir_calls` and `writes_nothing_calls` are consistent with the design.
- The k sweep leaves are nested (first k leaves), so C2a compares like with like.
- Refused and dry-run replace 10 or 9 leaves and write nothing. They are comparable to `write_batch_10` for C2b.
- `cargo test -p rdm-bench --locked` in the bench_cells worktree: all suites passed (46, 3, 41, 38 passed, 0 failed).
- A smoke run of 7 write cells (mac, 160 and 500 nodes, history 1, 4 runs) passed: `check_coverage.py` reports `expected=14 rows=56 problems=0`.
- NOTE (bench_cells): torn reads in `conc_procs_p30_w4` are only detected as read errors (`child_failed`). Readers use `black_box` with no content or revision check, so a silent torn read cannot fail the guard.
- NOTE (bench_cells): `conc_procs_p30_w4` records peak RSS as the max over readers and writers (`concurrency.rs::procs_window`). That is not a per-role split. C5 is judged on a max, so it stays valid, but writer RSS is not separately visible.
- NOTE (bench_cells): no test runs two write cells in one session. This is why the item-1 defect went unguarded.
- NOTE (bench_cells): `project_outline` is excluded at run time, not in `cells_expected.csv`, because the CSV has no exclusion-reason column. The report acknowledges it. The spec asked for the CSV.

## Item 3: analysis_truth statistics

- `pytest` on the analysis worktree: 158 passed.
- No finding on the statistics:
  - One-sided non-inferiority compares the upper bound of the log ratio with log(1.10).
  - TOST uses symmetric margins on the log scale (1/1.10 and 1.10).
  - The 90 % two-sided interval is a 95 % one-sided bound.
  - The Wilson interval formula is correct.
  - Arms are resampled independently, which is conservative.
  - C1 selection is `write_batch_10` plus replace, create and move (batch_1/100, refused and dry-run excluded). C2a uses batch_1/10/100.
- FINDING, fix before merge (owner: analysis_truth, `analysis/rdm_analysis/battery.py`, `judge_directory` and `main --judge`): the intersection-union verdict passes with a missing host or cell.
  - Demonstrated on the simulated effect dataset: one host alone (bicmsi) gives C1, C2a, C2b, C6a and C6b all `support`. C1 cells alone give C1 `support`. The full three-host set gives C2b `inconclusive`, so a smaller dataset passes where the full one does not.
  - Cause: only the manifests and cells that are present are judged. `main` returns 0 when every contract that has rows supports, and contracts with no rows are ignored.
  - Needed: an expected-set check against `cells_expected.csv` or the grid (every host, cell, size and history), where any missing element makes the contract inconclusive.
- NOTE (analysis_truth): `truth.py write_main` exits non-zero only on simulation errors. The false-pass rate is not gated against 5 % in the command. Only the pytest bounds guard it, so a miscalibrated test is not caught by the command itself.
- NOTE (analysis_truth): `_is_write_cell` would include `_fsync` twins if a dataset had them. The write-path grid has none.

## Item 4: integration

- No finding on names. `dictionary.json` (bench_cells) and `dictionary.write_path.json` (analysis_truth) carry the same 62 `path` values. They differ only in order, so they will drift, and one should be generated from the other.
- NOTE (analysis_truth, bench_cells): the judge does not validate `path` against the dictionary's allowed values. It loaded the output of the bench_cells smoke run against the analysis worktree's older 54-value dictionary without complaint. The dictionary therefore guards nothing here.
- Ran on a smoke-shaped output (bench_cells `matrix` output, 56 rows, 7 write cells): `battery --judge` and `sizing --manifest` both ran. Column and cell names match: C1 rows for batch_10, move_dir and replace; C2a `write_batch_k`; C2b refused and dry-run vs batch_10. C6a and C6b report 0 cells, correctly, since `project_outline` was not in the smoke grid. C1 read `evidence_against` here only because the smoke had two sizes and 4 runs.
- NOTE: `study_contract.py check`, which the design (section 9.3) names, was not found in either worktree, so the manifest check could not be run.

## Item 5: leftovers

- No finding. In the added lines of both diffs there is no `allow(dead_code)`, `dbg!`, TODO, FIXME or stray debug print. `spawn_child` and the pool code are reused for the writer role, not duplicated. No attempt files.

## Scratch
Everything in the scratch directory was deleted except this report. A scratch 160-node master lived in my own `RDM_BENCH_HOME`. No existing master was touched or regenerated.
