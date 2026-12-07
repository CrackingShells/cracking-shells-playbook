# Cost model: runtime table, shares by label and what they rest on

Leaf `cost_model` of the harness level (amendment A2). Generated from the tree at the commit of this report:
`python3 -I crates/rdm-bench/study/budget.py` (the defaults are the recommended design: sessions, k from a 1 s budget,
12 s window, battery n = 10, probes n = 3). The model lives in `crates/rdm-bench/study/budget.py` only; the Rust harness
embeds `cost_table.csv` (319 rows) and models nothing.

## Runtime table

Projected matrix wall clock per host, both builds, no gate waits (the gate is gone), one process per run.

| host | cells (off+on) | runs | today (excl. gate waits) | new design | of which setup+verify | ratio |
|:--|--:|--:|--:|--:|--:|--:|
| mac | 120 | 591 | 9h01 | **32m28** | 14s | 16.7x |
| dlb2 | 120 | 591 | 12h42 | **28m00** | 1m37 | 27.2x |
| bicmsi | 79 | 468 | 137h54 | **7h16** | 12m08 | 19.0x |

By family, sum over both builds (new design):

| family | mac | dlb2 | bicmsi |
|:--|--:|--:|--:|
| cold_open | 23s | 12s | 1m20 |
| warm_read | 2m43 | 1m53 | 1h01 |
| after_change | 30s | 29s | 53s |
| single_node | 2m43 | 1m53 | 1h01 |
| diagnostics | 25s | 19s | 47s |
| tree_rev | 19s | 13s | 46s |
| write | 8m21 | 6m06 | 1h53 |
| conc_threads | 6m15 | 5m55 | 0s |
| conc_procs | 9m32 | 8m27 | 2h54 |
| ceiling | 28s | 25s | 2m02 |
| control | 36s | 30s | 8m53 |

Today's harness on the same families (excluding gate waits), for scale:

| family | mac | dlb2 | bicmsi |
|:--|--:|--:|--:|
| cold_open | 17m40 | 29m20 | 4h37 |
| warm_read | 22m32 | 32m56 | 7h28 |
| after_change | 26m51 | 38m58 | 7h46 |
| single_node | 22m33 | 32m56 | 7h28 |
| diagnostics | 24m45 | 35m10 | 7h28 |
| tree_rev | 22m33 | 32m56 | 7h28 |
| write | 2h18 | 3h17 | 44h59 |
| conc_threads | 1h39 | 2h09 | 15h28 |
| conc_procs | 1h56 | 2h19 | 24h28 |
| ceiling | 45m28 | 1h27 | 9h25 |
| control | 4m59 | 6m28 | 1h16 |

The budget rows of the campaign README are Mac 1 h, dlb2 1 h, bic-msi 7 h 30: the projections are inside them (margins 27 min, 32 min and 14 min).

The rungs from the brief's literal design to the recommended one (the sweep, `--sweep`):

| variant | mac | dlb2 | bicmsi |
|:--|--:|--:|--:|
| A  literal: one process per cell run, B=10 s, k floor 3, window 35 s | 1h22 | 1h07 | 9h15 |
| B  + k from a time budget B=1 s: floor 3 up to 3 s, k = 1 and no warm-up above | 1h13 | 1h00 | 8h32 |
| C  + sessions: one open per (master, run index, cell group) | 1h00 | 52m43 | 7h20 |
| D  + reader pool for the P cells | 53m33 | 49m05 | 7h20 |
| E  + window 12 s (the recommended design: the defaults) | 32m28 | 28m00 | 7h16 |
| F  E with window 35 s (the spec's) | 53m33 | 49m05 | 7h20 |
| G  E with the SQ3 cell at n = 3 (bic-msi 16k aged battery n open) | 30m19 | 26m05 | 5h14 |
| K  E with the k floor lowered to 1 above 0.5 s (statistically thinner) | 28m33 | 24m59 | 7h15 |
| H  E, growth of per-file cost beyond the pilot forced to 0.4 per decade (risk) | 47m03 | 37m54 | 7h16 |
| I  E without the write and ceiling cells (floor of reads and windows) | 23m38 | 21m28 | 5h20 |

Risk variant H (growth of per-file cost beyond the pilot forced to 0.4 per decade, `--sigma 0.5 --sigma-floor 0.4`): Mac 47m03, dlb2 37m54, bic-msi 7h16. Mac and dlb2 stay inside their hour; bic-msi does not move because its 16k aged anchor is the owner's 36 s datum.

One cell per row at 16k aged, profile off (iteration seconds, warm-up plus k, seconds per run, label):

| cell | mac iter / k / run | dlb2 iter / k / run | bicmsi iter / k / run |
|:--|:--|:--|:--|
| single_node_read | 0.78 s / 4 / 8s E/A | 0.564 s / 4 / 5s E/A | 36 s / 1 / 3m26 E/A |
| warm_read_nochange | 0.78 s / 4 / 8s E | 0.564 s / 4 / 5s E | 36 s / 1 / 3m26 M |
| write_replace_process | 0.854 s / 4 / 13s E/A | 0.637 s / 4 / 8s E/A | 36.1 s / 1 / 5m40 E/A |
| conc_procs_p30_w0 | 12 s / win / 18s E/A | 12 s / win / 16s E/A | 12 s / win / 17m27 M/A |
| conc_procs_p16_w0 | 12 s / win / 18s E/A | 12 s / win / 16s E/A | not run |
| conc_procs_p16_w1 | 12 s / win / 18s E/A | 12 s / win / 16s E/A | not run |
| conc_procs_p1_w0 | 12 s / win / 18s E/A | 12 s / win / 16s E/A | not run |
| conc_procs_p1_w1 | 12 s / win / 18s E/A | 12 s / win / 16s E/A | not run |
| conc_procs_p30_w1 | 12 s / win / 18s E/A | 12 s / win / 16s E/A | not run |
| conc_procs_p4_w0 | 12 s / win / 18s E/A | 12 s / win / 16s E/A | not run |
| conc_procs_p4_w1 | 12 s / win / 18s E/A | 12 s / win / 16s E/A | not run |
| conc_threads_t16_w0 | 12 s / win / 16s E/A | 12 s / win / 15s E/A | not run |
| conc_threads_t16_w1 | 12 s / win / 16s E/A | 12 s / win / 15s E/A | not run |
| conc_threads_t1_w0 | 12 s / win / 16s E/A | 12 s / win / 15s E/A | not run |
| conc_threads_t1_w1 | 12 s / win / 16s E/A | 12 s / win / 15s E/A | not run |
| conc_threads_t30_w0 | 12 s / win / 16s E/A | 12 s / win / 15s E/A | not run |
| conc_threads_t30_w1 | 12 s / win / 16s E/A | 12 s / win / 15s E/A | not run |
| conc_threads_t4_w0 | 12 s / win / 16s E/A | 12 s / win / 15s E/A | not run |
| conc_threads_t4_w1 | 12 s / win / 16s E/A | 12 s / win / 15s E/A | not run |

Hot loop of the matrix at 16k x 10x (208 000 files), as the model assumes it: revalidation is 3 `list_dir` plus 208 000 `stat` per read, 0.78 s on the Mac (extrapolated), 0.56 s on dlb2 (extrapolated), 36 s on bic-msi (the owner's datum); a cold open is 6.0 s, 3.1 s and 159 s. The model itself is O(cells x sizes): 319 rows, under a second, nothing superlinear.

## Shares by label

Every row of `cost_table.csv` carries a letter: M measured at that very cell, I interpolated between measured sizes, E extrapolated beyond them, A resting on an assumption. A composite (`I/A`, `E/A`, `M/A`) is a measured or interpolated base with an assumed part (the write's own cost, the k rule, the open of a pool), so it counts as A here; the setup and verify seconds (assumed copy, unpack and hash rates) count as A. Nobody should read an A row as a measurement.

| tag | Mac | dlb2 | bic-msi | all three |
|:--|--:|--:|--:|--:|
| M | 2.0% | 1.7% | 10.9% | 9.8% |
| I | 1.3% | 1.1% | 5.0% | 4.5% |
| E | 7.3% | 5.6% | 0.0% | 0.8% |
| A | 89.4% | 91.7% | 84.2% | 85.0% |

Share of projected seconds, by host and pooled (bic-msi dominates the pool: 26 180 s of 29 800). Row counts of the table: 37 M, 13 I, 8 E, 40 A, 140 I/A, 74 E/A, 7 M/A. The campaign README's "about 5% M, 89% A" matches the Mac's A share and not the pooled or per-host M share; see Findings.

## Assumptions

- Rates assumed for dlb2 and bic-msi until `host_probe.py` runs on them: working copy 140 us per file, unpack 450 us, hash 33 us, scaled from the Mac by `FS_FACTOR` (dlb2 x1.92, bic-msi x12.2, from the measured generation of 1.6k aged: 225 s, 432 s, 45.9 min). They set the setup and verify seconds (14 s Mac, 1m37 dlb2, 12m08 bic-msi); the coordinator replaces `COPY_US_MAC`, `UNPACK_US_MAC`, `HASH_US` with the probe's per-host output.
- bic-msi 16k aged warm read is the owner's 36 s datum; its cold read follows the stat part (assumed). Beyond the pilot's largest directory the per-file rate grows at most 0.3 per decade (variant H tests 0.4).
- Writes: the fixed part is the 160-fresh pilot's write minus revalidation and clone/derive; move is replace, delete and batch are 1.5 x replace; fsync cost is the pilot's comment difference, scaled by syncs per call.
- Concurrency cells: one window of 12 s plus an open and waves of readers on the cores (12, 14, 14 usable); the reader pool is opened once per run index.
- The six wide ceilings (`ceiling_list_with_meta`, `ceiling_stat_by_name`, `ceiling_list_bulk_attr`, `ceiling_list_statx_loop`, `ceiling_list_statx_uring`, `ceiling_decode_value_mimalloc`) are A rows: listing plus metadata 1.0 us per file (1.2 us on bic-msi, the R02 probe) on top of the listing cost, bulk attributes 1.0 us per file, the by-name and statx cells priced at the warm read's stat cost per file (an upper bound), the mimalloc decode at its system-allocator twin. The first pilot run of these cells replaces them.
- Generation and fixtures are not part of the matrix totals (once, on the Mac, 6 workers at an assumed efficiency 0.8).

## Findings

1. **Row count.** The leaf text says 534 rows for three hosts; the role grid has 120 + 120 + 79 = 319 cells and the table 319 rows, the same as the design note's scratchpad table. The Success Gate's 534 does not reproduce from any reading of the grid (it is half of the 1068 rows of today's `cells_expected.csv`). The grid counts 120, 120, 79 match.
2. **Shares.** Pooled, M is 9.8% and A 85.0%; the README's "about 5% M, 89% A" is not the pooled figure (the Mac alone gives M 2.0%, A 89.4%). The README sentence should cite per host.
3. **The merged tree's totals move.** `cells_ceilings_wide` adds six `ceiling_` names. The grid reads each host's own names, so the totals follow them: with all six on every host (the upper bound) the model gives Mac 33m27, dlb2 28m51, bic-msi 7h18 against 32m28, 28m00, 7h16. The level README's gate "prints 32m28, 28m00, 7h16 from the merged tree" cannot hold literally once the rows exist; `test_budget.py` pins the three totals on the pilot's 45 cell names (`PILOT_PATHS`), so a new cell cannot move them, and the live file is read only by the coverage test.
4. **Ceiling coverage gate.** Today's `cells_expected.csv` holds `ceiling_` rows at every size, history and build, the role grid only at 1.6k and 16k aged, profile on. `test_every_ceiling_has_a_row` therefore asserts: every `ceiling_` row of the live file is priced by the model and labelled A; each of the six wide names is priced at every size and history on every host; and, on a grid built with the six names added, every `ceiling_` cell of the grid has exactly one table row labelled A. Re-run after both merges: `uv run --with pytest pytest crates/rdm-bench/study/test_budget.py -k ceiling`. It reads `cells_expected.csv` through `--cells` (default beside the script) and maps a CI label to a model host (`macos`, `ubuntu`, `windows`; or the hostnames `mac`, `dlb2`, `bicmsi`). A row on a host the model does not know raises `StopIteration`, which is the failure wanted.
5. **"Today" column.** `bench_sessions` rewrites `cells_expected.csv` from `--emit-grid`; the "today's harness" column and `--runs` then price the role grid under the old harness, no longer the old grid. The column is a scale reference only; no gate reads it.
6. **Measured rows are embedded.** The Mac's pilot CSVs live in a session scratchpad and the other two in the pilot branch, so `budget.py` embeds the 86-line `MEASURED` table; `--print-measured --runs-dir HOST=DIR[,DIR]` regenerates it and was checked byte-identical against the three sources. No absolute path remains in either script.
7. **Step 1 "red against an empty script"** was replaced by seeing every guard red against mutants after the code existed (below). The seven tests run in 0.2 s.
8. **PowerShell twin.** `budget/host_probe.ps1` (bic-msi has no Python) is not committed; the leaf does not own it. `host_probe.py --help` now works (it read `sys.argv` before).

### Mutants

| mutant | commit | failing test |
|:--|:--|:--|
| the mimalloc decode pricing branch renamed away (a wide name unpriced) | c6c96a0 | `test_every_ceiling_has_a_row` |
| P3 names taken in set order, not sorted (nondeterministic order) | c6c96a0 | `test_emit_is_deterministic` |
| bic-msi probe maximum 16k instead of 1.6k | c6c96a0 | `test_recommended_totals`, `test_sweep_rungs`, `test_grid_counts`, `test_new_cell_lands_in_its_role_by_prefix`, `test_every_row_carries_a_label` |
| default window 35 s instead of 12 s | c6c96a0 | `test_recommended_totals`, `test_sweep_rungs` |
| P2 limited to `write_create*` names (role rule by name list) | c6c96a0 | the same five as the third row |
| P3 at 160 and above instead of 1.6k | c6c96a0 | the same five |
