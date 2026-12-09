# harness_rerun_fixes: report (v0)

**What this means for the next step.** The harness can now rerun the battery under any read setting, say how long
its windows were and why a cell was refused, and the contract carries three new columns. Merge this leaf first: the
gain lens then adds the columns to its simulator, and `ceilings_redesign` takes `cells/mod.rs`, `tests/cells.rs` and
`cells_expected.csv` and adds its three cells, their dictionary values and their grid and cost rows.

## What changed

| Fix | Where | Evidence |
|:--|:--|:--|
| `late_reads`, `read_setting`, `peak_rss_bytes` columns, appended after `origin` | `dictionary.json`, `csv.rs` (`RUNS_HEADER` 42), `matrix.rs`, `main.rs` | `cargo test -p rdm-bench --locked` green (headers equal the dictionary); a 2-run matrix wrote `read_setting=full`, `peak_rss_bytes` set, `late_reads` NA on a latency cell; a `conc_procs_p4_w0` cell printed `late_reads=4` and `peak_rss_bytes` |
| Window sizing | `cells/concurrency.rs` `window_seconds`; the readers say `ready first_read_ns=<n>` | A 35 s window at 160 nodes (reads are short). `--window-s` still fixes the window. Rule (30 s, 3 x, minimum 10 reads read as short, derived: `reads_completed < 10`) is in `manifest.json`'s evolution log |
| Memory refusal | `procs_window` compares against memory **available** (new `host::available_memory_bytes`: Linux `MemAvailable`, Mac free + inactive pages), before any reader starts, prints why; the matrix prints each refusal | Windows memory stays unread (finding B1): no check there, as before |
| Read setting | `cells::options(fs, tier)` is the one place a handle's options are made (two open-coded sites replaced); `--read-setting` on `cell`, `session`, `reader`, `matrix`, parsed by `ReadPath::from_name`; the matrix and the reader pool pass it on | An unknown name is refused with `ReadPath::ALL`'s names |
| Drift control | `cells_expected.csv` columns `read_setting` (`any` on every row) and `drift_control` (`1` on the battery and control rows at 1 600 nodes: 10 a host), emitted by `budget.py`; `matrix --group drift_control` (requires `--read-setting full`); `check_coverage.py --read-setting/--group` | 10 rows a host; `check_coverage` on the three baselines gives the same result as before |
| Pricing | `budget.py`: `sized_window` for today's column; the three ceilings' pricing branch | `test_budget.py` 8 passed |

## Contract gates

- `study_contract.py check`: `RESULT=OK` on `manifest.json` and the 7 baseline manifests (pilot; real mac, dlb2, bicmsi;
  real/ci macos, ubuntu, windows). The simulated manifests are checked at the gain lens's merge.
- Baseline data: `git diff --stat b22dd539..HEAD -- data` shows only the 7 manifests' dictionary lines, the new `data/dictionary.v1.json`
  (a copy of the dictionary as it was) and `data/sample/**`. No measured file changed.
- `compare` baseline against `manifest.json` reports `DIFFERS 3`: exactly `late_reads`, `read_setting`, `peak_rss_bytes` only in the new one. That is
  by design (the frozen dictionary): the spec's "swappable" can only hold for the shared variables.
- `hygiene.py harness_rerun_fixes`: ok.

## Cost against the wall-clock budget

Window rule on today's path (priced in the today column of `budget.py`; the redesign's reads are short, so its windows stay 35 s):

| host | today column before | after | P=30 cell per run, before to after |
|:--|--:|--:|--:|
| mac | 43 060 s | 44 200 s | 205 to 205 s |
| dlb2 | 42 175 s | 42 775 s | 114.5 s to 115 s |
| bicmsi | 89 448 s | 90 658 s | 1 538.7 s to 1 659.7 s (+121 s) |

(The Mac and dlb2 per-run figures move by less than a second; the totals moved by 20 and 10 minutes, in the threaded cells.)
The role grid's totals, which the rerun runs, are unchanged (mac 5 885 s, dlb2 2 311 s, bicmsi 44 210 s). The drift set per rerun: mac 2.4, dlb2 1.6, bic-msi 34.8 min.
Three columns add about 30 bytes a row; no run time.

## How the rerun's files will look

One `runs.csv` per host holds the rows of every read setting; `read_setting` says which. The drift-control run is a `--read-setting full` run, so its
rows carry `full` and the new `harness_sha`; the baseline's rows lack the column and are `full` by dictionary v1. The gain lens reads `read_setting` as the arm
and keeps it out of its cell key: a cell is (host, path, nodes, history, build), and the arms are compared within it. Confirmed against the grid and the writer: nothing in the grid pins a setting.

## Left out, and why

- The three ceilings' grid rows, `path` and `ceiling_mode` values and cost rows: `tests/cells.rs` (`registry_names_equal_cells_expected`,
  `the_dictionary_enumerates_every_path_and_ceiling_mode`) rejects names that are not registered, and the registry is `ceilings_redesign`'s. The names to use:
  `ceiling_read_unchecked`, `ceiling_reverse_index_incremental`, `ceiling_plan_batch`; modes `read_unchecked`, `reverse_index_incremental`, `plan_batch`; rows on each lab host,
  role `P3`, 1 600 and 16 000 nodes, history 10, profile `on`, runs 3, `read_setting` `any`, `drift_control` 0. `budget.py` prices them (label A) once they are in the grid, so
  its `--emit-grid` and `--emit` regenerate both files. `read_no_revalidate` is untouched.
- Windows memory (finding B1). CI power (steering question 5): not decided here.
- `read_setting`'s dictionary `allowed_values` is `["full"]`, because the checker requires them on a factor. A test in `matrix.rs` holds them equal to
  `ReadPath::ALL`; the leaf that adds a setting to `ALL` fails it until the dictionary names it.

## Findings

- The Mac's per-handle resident is a reader's peak; the in-cell check uses the parent's peak after its probe, as before.
- A threads window on one handle is sized as the probe read times the thread count (the threads wait for each other). On bic-msi's today path that is very long (about 44 s x 30);
  the baseline is not rerun there, and `--window-s` bounds it.
- `tests/cells.rs` and `mod.rs` both bind the registry to the contract: the next leaf must change them together.
