# harness_rerun_fixes: design note (v0)

**What this means for the next step.** The rerun's datasets stay swappable with the baseline's only if the
change is one small, additive contract edit: two new `runs.csv` columns, `late_reads` and `read_setting`, three new
cell names, and nothing else. Making the contract check pass on every manifest **requires touching files
this leaf does not own** (baseline data, the simulator's header); section 5 lists them. The coordinator must
decide that before code starts.

## 1. The four fixes

| Fix | What changes, where | Reused | Cost per run |
|:--|:--|:--|:--|
| `late_reads` column | `late_reads` is already counted (`Series.late_reads`, `cells/mod.rs:722`; per reader in `read_loop`, `cells/concurrency.rs:103`) and only feeds the signature check. Add it to `RunRow`/`RUNS_HEADER` (`csv.rs`), filled in `matrix.rs` where `reads_per_s` is (about line 2268). Window cells: a count; every other cell: `NA`. `reads_completed` keeps counting in-window reads only, so the rate is unchanged. | the counter, the reader pipe line `late_reads=` | 1 field per row; no time |
| SQ3 window | One function `window_seconds(longest_read_ns)` in `cells/concurrency.rs`: measured window = max(30 s, 3 x longest read), total adds the existing one-seventh warm-up (35 s today). Longest read = the slowest of the readers' first read, which `reader_main` already does before `ready` (`ready first_read_ns=<n>`), and the probe read for threads. `--window-s` still overrides. The rule (30 s, multiple 3, minimum 10 reads) goes once in `manifest.json`'s `evolution_log`, before any data. A window with fewer than 10 completed reads is flagged by `reads_completed < 10`, derived, **no extra column** (see Q1). | `ready` handshake, `WINDOW_S`, `discard = seconds / 7` | Redesign: none (reads are fast, window stays 35 s). Today's path, bic-msi P=30: about +95 s on each of 3 runs |
| Memory refusal | The check exists, late: `procs_window` (`concurrency.rs:416`) compares the parent's peak resident x handles to 70 % of **physical** memory after prepare, as a `memory` row. Change it to compare against **available** memory, and say why (handles, MB each, available MB) on stderr and in the row. The matrix already remembers a refused cell (`refused` map, `matrix.rs:1954`), so repeats skip. Add `host::available_memory_bytes` beside `physical_memory_bytes` (`matrix.rs:678`): Linux `MemAvailable`, macOS `host_statistics64`; Windows stays unread (finding B1). The Mac's P=30 is a redesign-only reading; its gain is read at P=16 (`P4-mac-procs_p16_w0-16000x10`, an existing P4 row). | `MEMORY_SHARE_PERCENT`, `memory_error`, the `refused` map | none when it fits |
| Read setting factor | `read_setting` column (value = `ReadPath::name()`; baseline `full`). `--read-setting <v>` on `matrix`, `cell`, `session`, `reader`, parsed by `ReadPath::from_name`, printed by `name()`, no list in the bench. One helper `cells::options(fs)` sets `Options.read_path` and replaces the two open-coded `Options {..}` sites (`read.rs:77`, `concurrency.rs:507`); a process-wide value set once from the flag, passed to every child (the matrix already forwards `--window-s` the same way, `matrix.rs:2182`). A later leaf adding B to `ReadPath::ALL` changes nothing here. The dictionary lists **no** `allowed_values` for it (`ReadPath::ALL` is the only list). | `ReadPath::{ALL,name,from_name}` (`rdm-engine/src/store.rs:37-57`) | none |

**Grid and `--read-setting`.** `cells_expected.csv` gains a column `read_setting`: `any` on every row except the
drift rows. `any` means "run under the setting the matrix was given", so the Python never lists settings. The
rows are unchanged otherwise; a baseline-shaped run is `--read-setting full`. `check_coverage.py` takes the same flag
and expands `any`.

## 2. The drift-control set

`drift_control` is a flag column of the grid (`budget.py` `role_grid` emits it: the battery rows at 1 600 nodes
and the three `control_*` rows, both histories, profile as listed), pinned to `full`, run as `matrix --group
drift_control`. One definition (in `budget.py`), read by Rust as data. Its rows are the baseline's own cells
(`single_node_read`, `warm_read_nochange`, `write_replace_process` at 1.6k, plus the controls), 10 rows. Cost, priced from `cost_table.csv` with the grid's runs:
**mac 2.4 min, dlb2 1.6 min, bic-msi 34.8 min** per rerun, against 40 min (Mac, dlb2) and 1 to 3 h (bic-msi) per mix.
It is a selector, not a role: a role is single-valued, and these rows are also battery rows.

## 3. The three ceilings' rows (for `ceilings_redesign`)

Names: `ceiling_read_unchecked`, `ceiling_reverse_index_incremental`, `ceiling_plan_batch`.
`ceiling_mode` values: `read_unchecked`, `reverse_index_incremental`, `plan_batch`.
Rows: on each of mac, dlb2, bicmsi, role `P3`, nodes 1 600 and 16 000, history 10, build profile `on`, runs 3,
`read_setting` `any`: 6 rows per host, 18 in all. Cost-table rows (label `A`, assumed from the existing ceilings' per-file rates until the pilot rows exist): about 2 min
per host in all. No new column. Added by me: `path` and `ceiling_mode` `allowed_values`, the grid rows, the cost rows,
`budget.py`'s pricing branch (`budget.py:341`). **Not mine, by globs:** the `Ceiling` enum variants and the three
`ceiling_row(...)` registry entries in `cells/mod.rs` reference functions in `ceilings.rs`. I cannot compile them first; they must be
added by that leaf (a two-line grant) or merged after theirs (Q2).

## 4. Keeping `study_contract.py check` at RESULT=OK

The checker requires the file header and the dictionary to hold the same variables
(`study_contract.py:241`), and `compare` demands the same variable set. So: both new variables go into
`dictionary.json` once, appended after `origin`: `late_reads` (number, outcome-free covariate, range 0 to 1e9,
`missing_codes ["NA"]`) and `read_setting` (string factor). Then each manifest's data must carry them.
Per-manifest plan: `manifest.json` (hand-written one-row sample), the three `manifest.sim_*.json`
(regenerated by `uv run python -m rdm_analysis.simulate` from `crates/rdm-bench/analysis`, then deleted), the
baseline manifests under `data/real/**` and `data/pilot/**` (all point at the shared `dictionary.json`). Evidence at
code time: `check` on `manifest.json` and each of the three simulated manifests, `check` on each baseline manifest, and `compare` baseline against the new sample = `SWAPPABLE`;
`check_coverage.py`, `test_budget.py`, `cargo test -p rdm-bench --locked`, `hygiene.py harness_rerun_fixes`.
Today the sim manifests report `PROBLEMS 3` until regenerated, as expected.

## 5. Spec defects and open questions (blocking the go)

- **D1, baseline data.** The spec's step 1 lists no data file, but a dictionary change fails `check` on every
  baseline manifest (columns missing) and `compare` would say `DIFFERS`. The fix is a one-off, mechanical suffix on `runs.csv`
  of `data/real/{mac,dlb2,bicmsi,ci/*}`, `data/pilot/**` and `data/sample` (header `+,late_reads,read_setting`, each row `+,NA,full`), proved by a diff showing the 39 old
  columns byte-identical. Those paths belong to finished leaves. I ask for a grant for exactly that edit.
- **D2, the simulator.** `rdm_analysis/simulate.py` (`HEADERS`, line 44) and `load.py` list the columns; they belong to
  `analysis_gain_lens`. They must emit `late_reads` = `NA` and `read_setting` = `full`. I will give that leaf
  the two names and value rules now; the sim manifests pass only after both merges.
- **D3, mod.rs for the ceilings** (section 3).
- **Q1, the "flagged in the row" gate.** I derive the flag (`reads_completed < 10`) rather than add a third column. Say if you want the
  column.
- **Q2, per-handle resident "from the P4 rows".** No row carries resident memory (the child prints `max_rss_bytes=`
  to stdout only), so the refusal measures it live, after the probe. A `peak_rss_bytes` column would also let the analysis state E's memory claim
  (about 30 GB today); I did not add it (a third column paid by all readers). Your call.
- **CI power (steering question 5).** Not decided. More replicates per OS: change `ci_runs` and the CI rows' `runs` in `budget.py`
  and the grid (no code; CI wall-clock grows with it). Per-OS ratios: nothing in the harness; only the gain lens changes.

## 6. Not built

A resident-memory column; Windows memory reading; an adaptive window that grows mid-run; per-setting lists in
Python; a validation test for `read_setting` values (the engine's `from_name` refuses an unknown one); any new test beyond
extending the existing grid-equals-`budget.py` test (`matrix.rs:2685`) and `test_budget.py`; any change to `Cargo.toml`.
