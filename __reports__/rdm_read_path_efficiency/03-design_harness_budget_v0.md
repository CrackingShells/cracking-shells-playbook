# rdm-bench: rebuilding the read-path harness to fit a budget (design note, no code written)

Branch `feat/rdm-read-path`. Every number below is printed by `budget.py` (written in the coordinator's scratchpad; the `cost_model` leaf moves it to `crates/rdm-bench/study/`) from the pilot CSVs
(`python3 -I budget.py`, `--sweep`, `--full runtime_table.md`, `--emit cost_table.csv`). Rows are tagged
**M** measured at that cell, **I** interpolated between measured sizes, **E** extrapolated past them, **A** resting on an
assumption factor. Terms: *F* = record files of a master (2N fresh, 13N aged); *D* = entries in the biggest record
directory (`_amendments`: N fresh, 10N aged); *run* = one process on one copy; *session* = one fresh process that opens a
master once and measures several cells (proposed, section 4).

## 0. Verdict (revised after the coordinator's rulings)

Roles replace "n = 10 everywhere". **Battery, n = 10, profile-off build:** single-node warm read, warm read no-change, one-node replace
x 5 sizes x fresh/aged (30 cells), plus the SQ3 cell (`conc_procs_p30_w0`, 30 readers, 16k aged; the brief did not say w0 or w1, w0 assumed).
**Probes, n = 3:** P1 stages (6 read paths, profile-on), P2 writes (12 kinds, profile-on), P3 ceilings (profile-on), at 160, 1.6k and 16k aged
(ceilings 1.6k and 16k); P4 concurrency (15 remaining cells, profile-off, 16k aged, 12 s window, 1 s discarded). **Negative control**
`control_overhead` off and on at 1.6k aged, n = 10; positive and closure controls n = 3. No other cell runs on both builds.
bic-msi: battery at all five sizes; probes at 1.6k and below only, so P4 does not run there.

| host | cells / runs | today (old grid, n = 10, no gate waits) | recommended | spec window 35 s | growth 0.4 per decade (risk) | target |
|:--|--:|--:|--:|--:|--:|--:|
| mac | 120 / 591 | 9h01 | **32m28** | 53m33 | **47m03** | 1h |
| dlb2 | 120 / 591 | 12h42 | **28m00** | 49m05 | **37m54** | 1h |
| bic-msi | 79 / 468 | 137h54 | **7h16** | 7h20 | 7h16 | 1h |

**Mac and dlb2 fit 1 h, with and without the 0.4-per-decade growth variant**, and also at the spec's 35 s window. Fixtures are unchanged
(all ten masters are still needed): **Mac 7.6 min, dlb2 11.7 min, bic-msi 45 min** (assumed rates, to be replaced by `host_probe.py`).
**bic-msi misses 1 h:** the SQ3 cell alone (30 readers open a 16k aged campaign, 3 waves of 231 s, 17 min per run) is 2h54 at n = 10; at n = 3
the total is 5h14. The rest of 7h16 is its battery: warm read and single-node at 16k aged, 36 s per iteration, 3m26 per run (about 1h per
path), and the replace cell 1h53 for writes. The 16k-aged battery n is yours to decide with the owner after phase C. Fixtures on bic-msi miss
the 10 min target by 35 min on assumed rates.
Only about 5% of projected seconds stand on measured rows (89% carry the **A** tag: no pilot for writes, windows, ceilings or after_change
at 1.6k or 16k); the first full run must refit the table.

## 1. Findings and rulings

| # | finding | ruling and what the note does |
|:--|:--|:--|
| 1 | Batch cannot keep the history shape (one amendment per call, `write.rs::plan`) | **Accepted: sharded generation.** Every file is still written by the store's API; the union is a rename with byte-identical collision checks. G5 additionally asserts the merged master opens cold with zero diagnostics and matches the brute-force recount. The implementation records that this **supersedes the bench_generator note's "no sharded campaigns" line**, because the per-call revalidation is the very defect under study |
| 2 | Fresh process per run vs the budget | **Accepted: sessions.** One fresh process per (master, run index, cell group), cells in random order inside. See the `cluster_id` answer below |
| 3 | Window and concurrency n | **12 s window, 1 s discarded, n = 3 for P4; the SQ3 cell keeps n = 10** |
| 4 | bic-msi cannot reach 1 h | Battery at five sizes, probes at 1.6k and below (shown above); 16k-aged battery n open |
| 5 | Clock skew; `cold_open` definition | **Both adopted:** preflight asserts every mtime is at least 60 s older than the host clock; `cold_open` keeps warmup 0, k 1 in the new design (the k rule applies to every other cell) |
| 6 | dlb2 / bic-msi rates assumed | `host_probe.py` written (not run); the coordinator runs it on both hosts and the printed us per file replace `COPY_US`, `UNPACK_US` and `HASH_US` |
| 7 | `runs.csv` frozen | Only **`session_pos`** is added; see below |

**Can `cluster_id` carry the session? On the lab hosts yes, on CI no, so the session goes into `run_id`.** On a lab host each cell has one
row per session, so resampling sessions is resampling runs; but on CI `cluster_id` already means the dispatch (3 dispatches x 3 runs), and a
dispatch holds many sessions. So `cluster_id` keeps its meaning, the session is the prefix of `run_id` (`{matrix}-{session}-{pos}`), and the only
new column is `session_pos` (position of the cell inside its session, for order effects). No dictionary change beyond that one column.

Open items from before, unchanged: the bic-msi per-stat jump is unmeasured between 3.2k and 20.8k files (its 500 and 5k battery cells are
interpolated); `cold_open` was run 2+10 in the pilot.

## 2. Generator: batch size, shards, time

| | value |
|:--|:--|
| comment batch **B = 20** (one fanout group) | 32k comment calls become 1.6k; about 15% fewer calls, no amendment lost. Not counted in the times below |
| shards **P = 20** (one per level-1 subtree of the fanout-20 tree) for aged N >= 1.6k and fresh N >= 5k; one store campaign otherwise | each shard = replay of an identical **spine** (root, 20 level-1 nodes, their full history, same seed, so same ids and bytes in every shard) + its own subtree of (N - 21)/20 nodes (820 at 16k) |
| union | rename every shard's files into one directory; a name collision must be byte-identical (spine) or the generator fails; then the existing G5 steps: cold open without diagnostics, recount, `hash_tree`, read-only, settle, publish |

Cost of one campaign is quadratic (per call about 1.4 ms + 4.5 us x N + 1 us x F). Measured on the Mac: 800 nodes aged
**60.3 s**, 800 fresh 2.4 s (today, with the pilot binary); 1.6k aged 282.6 s, 16k fresh 846 s (earlier note). Sharding
turns one campaign of N into P of N/P: 16k aged = 20 x T(820) = 20 x 63 s = **1,274 s CPU** against **13.3 h**
monolithic (quadratic extrapolation from 1.6k). All ten masters: 27 min CPU against 14.7 h; on 6 workers at an assumed
efficiency of 0.8 the **wall is 5 min 42 s (Mac)**; 16k aged alone 4 min 25 s. If dlb2 had to generate (x1.92): about 11 min.
Memory and disk: six handles of 10k files each; the ten masters total 349k files (about 170 MB of JSON, 1.4 GB on disk at 4 KB blocks).

## 3. Shipping: one archive per master

Measured today on the Mac (n = 800 aged, 10,400 files, 4.99 MB of JSON): `bsdtar --format pax -cz` 5.3 s, **1.83 MB**
(176 B per file); untar 4.6 s; zstd gives 1.41 MB (a 0.4 MB gain, not worth a dependency on Windows). **Nanosecond mtimes survive
tar (pax) APFS to APFS: 0 mismatches of 10,400** (gz and zstd), and `cp -p`, `clonefile` and Python `utime(ns)` likewise.

| master | files | raw MB | gzip MB |
|:--|--:|--:|--:|
| 16k aged | 208,000 | 99.7 | 36.7 |
| all ten | 348,900 | 167 | 62 |

| host | transfer (20 MB/s, assumed) | unpack + hash verify + working copy, 16k aged | same, all ten masters |
|:--|--:|--:|--:|
| dlb2 (x1.92) | 1.8 s | 4m09 | 7m00 |
| bic-msi (x12.2) | 1.8 s | 26m26 | 44m24 |

Verification is the master's recorded G5 `master_hash` (33 us per file Mac) plus the archive's SHA-256 and a file count. Critical
path = generation 5m42 + union/hash/read-only 23 s + pack of the 16k aged master 88 s, then the host's unpack. **Mac
7m39, dlb2 11m43, bic-msi 45m24**: bic-msi misses the 10 min target by 35 min on assumed rates (4 parallel extractors would
bring it to about 15 min; not counted). Gate-free and cheap: nothing is generated on dlb2 or bic-msi.

## 4. Per-run copies, restore and sessions

Today every run copies F files: **Mac 4h52, dlb2 9h21, bic-msi 59h37** of the totals in section 0 (Mac 140 us per file
measured; 29 s per 16k aged run; 6 min on bic-msi). New:

* **One working copy per master per host**, made once. Mac: directory `clonefile(2)`: 177 to 241 ms for 10,400 files (17 to 23 us per
  file, about 4 s at 208k), then `chmod -R u+w`; `copy_method = clonefile`. dlb2 (ext4) and bic-msi (NTFS) have no reflink:
  one byte copy with `set_modified`, as now (`copy_method = copy_set_modified`).
* **Pure cells share it.** A cell whose `CountingFs` signature has `write_new = rename = hard_link = remove_file = 0` never
  touches the copy. Writing cells (writes, `warm_read_after_change`, concurrency with a writer) get a **journal** in
  `CountingFs` (path of every mutating call; the harness's own `std::fs` writes register theirs). Restore after the run:
  remove `.rdm/` and every created path; for each path that existed in the master and was renamed over or removed, copy the
  master's bytes back and `set_modified(master mtime)`. Cost: 0.05 s Mac (x FS factor), O(files touched).
* **Checkpoints.** A manifest (path, size, mtime in ns) is built once per master (12 MB at 208k); a stat-walk compare runs
  every 25 restores and at the end (= one warm read: 0.8 s Mac). A mismatch aborts and excludes the runs since the last
  good checkpoint as `copy_dirty` (a fault, not a gate).
* **Directory mtimes are not restored.** The engine never reads them: `Fs::stat` is called on files only.
* **Sessions** (ruling 2): a session opens a master once, then runs a group of cells in a random order per run index:
  `read` (warm read, single node, tree_rev, diagnostics, after_change, closure, overhead), `w_process`, `w_fsync` (the tier is an `Options`
  field, so it needs its own handle), `conc_threads` (8 windows on one handle), `ceiling` (no open), and a **reader pool** for the
  8 process cells: 30 readers open once per run index and each window wakes the first P of them (102 opens per run index become
  30). `cold_open` and `control_planted_stat` stay one process per run. A window with a writer adds at most 12 comments to a 208k-file
  campaign (0.006%); the restore removes them.

## 5. Iterations per run: a time budget sets k

Decided at run time from the run's own first measured iteration *t* (not from the cost table):

| t | warm-up | k |
|:--|:--|:--|
| <= 0.1 s | 2 | min(10, max(3, floor(B / t))) |
| <= 3 s | 1 | same, B = 1 s |
| > 3 s | 0 | 1 (prepare already made an open and two revalidating reads) |
| `cold_open`, any t | 0 | 1 (its existing definition, kept by ruling 5) |

`runs.csv` keeps `warmup` and `k`. **Why the median stays meaningful.** k >= 3 wherever t <= 3 s, so there is always a median
of at least three (the pilot's one wild iteration, p95/median 7.2 on bic-msi 160 aged cold, is exactly what it
absorbs). Above 3 s one iteration is one pass over more than 10^5 files, and the pilot's within-run spread is small
there: p95/median 1.00 to 1.14 in 22 of 24 pilot groups (the others: 1.31 and the 7.2 above) (1.03 to 1.07 on bic-msi 1.6k aged), against run-to-run CV of 0.4 to 13%
(one outlier of 44% on dlb2 160 fresh). The bootstrap resamples runs, so the within-run part only widens the CI, by at most
sqrt(1 + (sigma_w / sigma_b)^2), about 1.2 at bic-msi's 1.6k aged. Lowering the floor to k = 1 above 0.5 s (variant K) saves 4 min
on the Mac and is the thinner statistical choice; not recommended.

## 6. The runtime table

Model (all in `budget.py`): per-file rates by D from the pilot, log-log interpolated, extrapolated with the last
segment's slope capped at 0.3 per decade (bic-msi 16k aged anchored by the 36 s datum). Warm read t_w = F x r_w(D); cold open
t_c = t_w + F x r_q(D); a run = start + (t_c + 2 t_w) open and settle (shared in a session) + (warm-up + k) x t + restore.
Write = t_w + 4.5 us x N + fixed part measured at 160 nodes (+ measured fsync delta x 10/3 for non-comment kinds). Rates (us per
file, w = revalidate, q = read and decode) at D = 160 / 1.6k / 16k / 160k: Mac w 1.6 / 1.8 / 2.6 / E 3.8, q 30 / 30 / 29;
dlb2 w 1.9 / 1.5 / 2.0, q 25 / 19 / 15; bic-msi w 22 / 24 / 231 / 173 (owner), q 123 / 329 / 1,023.

**Time by family** (recommended design, new grid; the old-grid "today" per family is in `summary.md`):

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

Every row (host x family x size x history x build, with k, runs, setup, total, today) is in `runtime_table.md`; the sweep of design rungs
(the same new grid, parameters stepped from the literal brief) is `sweep.md`:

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

Rung A on the new grid already gives Mac 1h22 and dlb2 1h07: the role-based grid alone does most of the work (old grid: 4h17 and 3h27 at
rung A); sessions and the 12 s window do the rest.

## 7. Projected duration printed before the matrix starts

`budget.py --emit` writes `study/cost_table.csv` (one row per host x build x path x size x history: `iter_s, warmup, k,
setup_s, per_run_s, label`; 534 rows for three hosts). `rdm-bench matrix` embeds it (`include_str!`, as it embeds
`cells_expected.csv`), sums `runs x per_run_s` over the selected jobs plus working-copy and checkpoint time, and prints before
the first run: `projected 32m (120 cells, 591 runs; 6% E rows, 89% A rows; model of 2026-12-07 pilot)` with the top
five cells, then refuses to start above `--max-hours` unless `--accept-projection`. At the end it prints projected against actual
per family, so the next pilot refits the table. No modelling lives in Rust, so the two cannot drift. A host without rows (the
CI runners) prints "no model", not a guess.

## 8. Hot loops at 16k aged (208,000 files, 16,000 nodes)

| loop | cost | scales as |
|:--|:--|:--|
| revalidation: 3 `list_dir` + 208,000 `stat` per read and per write | Mac 0.78 s, dlb2 0.56 s (E), bic-msi 36 s (M) | O(F), measured exponent 1.1 to 1.2: the object of the study |
| cold open: read + decode + build of 208,000 files | 6.0 s Mac, 3.1 s dlb2, 159 s bic-msi | O(F) |
| write call: clone + derive of 16,000 nodes | 72 ms | O(N) per call |
| diagnostics: `serde_json::to_value` per node and amendment | +0.37 s Mac | O(N + D) |
| generation: 20 shards x 820 nodes x 12 calls | 63 s per shard | O(n^2.2) in the shard, n = 820 fixed, so linear in N at a fixed shard size (P grows with N) |
| `hash_tree` (once per master per host) | 6.9 s Mac | O(F) |
| pack (once) / unpack (once per host) | 88 s Mac / 180 s dlb2 (assumed) | O(F) |
| working copy (once) | 4 s clone Mac; 56 s dlb2 | O(F) |
| restore per writer run; checkpoint per 25 | 0.05 s; one warm read | O(touched); O(F) amortized |
| reader pool opens (30 per run index) | 3 waves x 7.6 s Mac | O(P) |

Per-run copy (O(F) per run, 29 s Mac) is gone. Nothing in the harness is superlinear at the largest cell; the monolithic
generator (O(N^2.2)) is what sharding removes.

## 9. What replaces the idle gate

`load_avg_1m` (Unix) and `cpu_busy_pct` (Windows) stay on every row as covariates; no row is excluded for load.

* `matrix.rs`: delete `Gate`, `gate_of`, `load_gate`, the attempts and waits, `wait_for_own_load`, `--gate-*` flags; keep reading load. The
  matrix never builds or generates while it runs (a start-up check refuses if our own `cargo` or `rdm-bench generate` is running).
* `check_coverage.py`: remove `GATES` and the `load_gate` fault. New checks: every kept row has its load column on the host that
  can read it; faults are `signature_mismatch` and `copy_dirty` only.
* `seams.py`, `tests/seams.rs`: `wait_quiet` (load below 3.0, an hour of waiting) goes. The seam run refuses to start while our own
  builders run and records the load; the "take turns" lock stays. `tests/cells.rs`: `a_shut_gate_excludes_each_attempt...` becomes
  `load_is_recorded_on_every_kept_run`.
* Analysis (`load.py`, `battery.py`): the primary estimate uses all runs. Beside it, per cell: (a) the median-of-medians CI after dropping runs
  above the host's 90th percentile of start load; (b) a regression of log(per-run median) on load with its CI. A cell whose
  CI-versus-line verdict flips under (a) or (b) is reported **load-sensitive**, never silently dropped. `simulate.py` plants a load effect to
  show the sensitivity analysis finds it. The manifest's evolution log records the ruling.

## 10. Deliberately not built

Parallel cells on one host (they would be each other's load); any idle detection or waiting; reflink on ext4 or NTFS (not offered); a Rust tar or
zstd (system `tar`, gzip); delta or checkpoint masters; per-run adaptation of the table (k comes from the run's own iteration); a cost model
for the CI runners (no pilot); a change to any statistical question (the roles and the window are the coordinator's rulings); a pooled `cold_open` (the open is the measurement).

## 11. Files the implementation would touch

`crates/rdm-bench/src/`: `generator.rs` (shards, spine replay, union, comment batches B = 20), `matrix.rs` (gate removed, working-copy pool,
restore, checkpoints, session scheduler, projection), `countingfs.rs` (mutation journal), `cells/mod.rs` (`measure`: budget rule, journal hook),
`cells/read.rs`, `cells/write.rs`, `cells/concurrency.rs` (session groups, reader pool), `csv.rs` (`session_id`, `session_pos`), `main.rs` (`generate`
arm, `pack` / `unpack` subcommands that wrap system tar, SHA-256 and the G5 hash; `session` child; `--max-hours`). `crates/rdm-bench/study/`: `budget.py`
(this script, moved), `cost_table.csv` (new, generated), `check_coverage.py`, `seams.py`, `manifest.json` (evolution log), `dictionary.json`.
`crates/rdm-bench/tests/`: `seams.rs`, `cells.rs`, `generator.rs` (union and shard determinism). `crates/rdm-bench/analysis/rdm_analysis/`: `load.py`,
`battery.py`, `simulate.py`. The worktree's uncommitted gate edits (`matrix.rs`, `check_coverage.py`, `seams.py`, `tests/*.rs`, `manifest.json`) become
moot and were left untouched.

Probes run for this note (scratchpad, deleted): generation of 800 nodes fresh and aged with the pilot binary; tar, untar, `cp`, `clonefile` and
mtime checks on the 800 aged master. Nothing ran on dlb2 or bic-msi.

---

## Appendix A: budget summary (`budget.py`, 2026-12-07)

### Budget run: sigma=0.3, per-run budget B=1 s, window=12 s, battery n=10, probe n=3

#### Projected matrix wall clock per host (no gate waits, both builds, randomized order, one process per run)

| host | cells (off+on) | runs | today (excl. gate waits) | new design | of which setup+verify | ratio |
|:--|--:|--:|--:|--:|--:|--:|
| mac | 120 | 591 | 9h01 | **32m28** | 14s | 16.7x |
| dlb2 | 120 | 591 | 12h42 | **28m00** | 1m37 | 27.2x |
| bicmsi | 79 | 468 | 137h54 | **7h16** | 12m08 | 19.0x |

#### New design: time by family (sum over both builds)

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

#### Same, today's harness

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

#### 16k aged, profile off, one cell per row (per-iteration seconds; run = one process)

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

#### Fixtures

| master | files | MB raw | MB gzip | shards | CPU s (sharded) | monolith s (Mac) |
|:--|--:|--:|--:|--:|--:|--:|
| 160 x1 | 320 | 0.2 | 0.1 | 1 | 0 | 0 |
| 160 x10 | 2,080 | 1.0 | 0.4 | 1 | 4 | 4 |
| 500 x1 | 1,000 | 0.5 | 0.2 | 1 | 1 | 1 |
| 500 x10 | 6,500 | 3.1 | 1.1 | 1 | 29 | 29 |
| 1600 x1 | 3,200 | 1.5 | 0.6 | 1 | 8 | 8 |
| 1600 x10 | 20,800 | 10.0 | 3.7 | 20 | 56 | 283 |
| 5000 x1 | 10,000 | 4.8 | 1.8 | 20 | 8 | 79 |
| 5000 x10 | 65,000 | 31.2 | 11.5 | 20 | 212 | 3587 |
| 16000 x1 | 32,000 | 15.3 | 5.6 | 20 | 50 | 846 |
| 16000 x10 | 208,000 | 99.7 | 36.7 | 20 | 1274 | 47992 |

All ten masters: 348,900 files, 62 MB gzip. Generation CPU 27m22 sharded against 14h40 monolithic; wall on 6 workers at efficiency 0.8: 5m42.
Mac fixtures ready (generation, union, read-only, hash, archive of the 16k aged master, working copy by clonefile): 7m39.
dlb2: 16k aged archive shipped and unpacked, verified, working copy made 4m09 after it is packed; all ten masters 7m00 of work; ready at 11m43.
bicmsi: 16k aged archive shipped and unpacked, verified, working copy made 26m26 after it is packed; all ten masters 44m24 of work; ready at 45m24.

#### Model checks

mac: build_frac(cold)=0.109  rw us/file by D = 160:1.59, 1600:1.80, 16000:2.60  rq us/file = 160:30.0, 1600:30.2, 16000:28.8
    warm 500x10: 0.014 s, cold 0.206 s, label I
    warm 5000x10: 0.203 s, cold 2.07 s, label E
    warm 16000x1: 0.0832 s, cold 1 s, label I
    warm 16000x10: 0.78 s, cold 6.76 s, label E
dlb2: build_frac(cold)=0.278  rw us/file by D = 160:1.93, 1600:1.54, 16000:2.04  rq us/file = 160:25.0, 1600:19.3, 16000:15.0
    warm 500x10: 0.0115 s, cold 0.122 s, label I
    warm 5000x10: 0.153 s, cold 1.13 s, label E
    warm 16000x1: 0.0654 s, cold 0.545 s, label I
    warm 16000x10: 0.564 s, cold 3.68 s, label E
bicmsi: build_frac(cold)=0.027  rw us/file by D = 160:22.46, 1600:24.01, 16000:231.00, 160000:173.08  rq us/file = 160:123.0, 1600:329.1, 16000:1023.2, 160000:766.6
    warm 500x10: 0.478 s, cold 4.23 s, label I
    warm 5000x10: 13 s, cold 70.7 s, label I
    warm 16000x1: 7.39 s, cold 40.1 s, label I
    warm 16000x10: 36 s, cold 195 s, label M

## Appendix B: runtime table per host


Labels: M measured, I interpolated, E extrapolated, A assumption factor.

#### mac: per-iteration cost, k, runs, setup, total (battery n = 10, probes n = 3)

| build | family | cells | size | hist | iter s (mean) | label | warmup+k | runs | setup s/run | per run s | total | today total |
|:--|:--|--:|--:|--:|--:|:--|:--|--:|--:|--:|--:|--:|
| off | conc_procs | 8 | 16000 | 10 | 12 | E/A | window | 31 | 4.68 | 18.5 | 9m32 | 1h56 |
| off | conc_threads | 8 | 16000 | 10 | 12 | E/A | window | 24 | 1.85 | 15.6 | 6m15 | 1h39 |
| off | control | 1 | 1600 | 10 | 0.05416 | M | 2+10 | 10 | 0.317 | 0.967 | 10s | 44s |
| off | single_node | 1 | 160 | 1 | 0.0005926 | M | 2+10 | 10 | 0.0211 | 0.0282 | 0s | 1s |
| off | single_node | 1 | 160 | 10 | 0.003876 | I/A | 2+10 | 10 | 0.0525 | 0.099 | 1s | 4s |
| off | single_node | 1 | 500 | 1 | 0.001692 | I/A | 2+10 | 10 | 0.0343 | 0.0546 | 1s | 2s |
| off | single_node | 1 | 500 | 10 | 0.01403 | I/A | 2+10 | 10 | 0.146 | 0.314 | 3s | 13s |
| off | single_node | 1 | 1600 | 1 | 0.005565 | I/A | 2+10 | 10 | 0.0836 | 0.15 | 2s | 7s |
| off | single_node | 1 | 1600 | 10 | 0.05405 | I/A | 2+10 | 10 | 0.317 | 0.966 | 10s | 44s |
| off | single_node | 1 | 5000 | 1 | 0.02159 | I/A | 2+10 | 10 | 0.216 | 0.475 | 5s | 20s |
| off | single_node | 1 | 5000 | 10 | 0.2026 | E/A | 1+4 | 10 | 1.46 | 2.47 | 25s | 2m20 |
| off | single_node | 1 | 16000 | 1 | 0.08316 | I/A | 2+10 | 10 | 0.683 | 1.68 | 17s | 1m07 |
| off | single_node | 1 | 16000 | 10 | 0.7803 | E/A | 1+3 | 10 | 4.96 | 8.08 | 1m21 | 7m48 |
| off | warm_read | 1 | 160 | 1 | 0.0005094 | M | 2+10 | 10 | 0.0211 | 0.0272 | 0s | 1s |
| off | warm_read | 1 | 160 | 10 | 0.003876 | M | 2+10 | 10 | 0.0525 | 0.099 | 1s | 4s |
| off | warm_read | 1 | 500 | 1 | 0.001692 | I | 2+10 | 10 | 0.0343 | 0.0546 | 1s | 2s |
| off | warm_read | 1 | 500 | 10 | 0.01403 | I | 2+10 | 10 | 0.146 | 0.314 | 3s | 13s |
| off | warm_read | 1 | 1600 | 1 | 0.005565 | M | 2+10 | 10 | 0.0836 | 0.15 | 2s | 7s |
| off | warm_read | 1 | 1600 | 10 | 0.05405 | M | 2+10 | 10 | 0.317 | 0.966 | 10s | 44s |
| off | warm_read | 1 | 5000 | 1 | 0.02159 | I | 2+10 | 10 | 0.216 | 0.475 | 5s | 20s |
| off | warm_read | 1 | 5000 | 10 | 0.2026 | E | 1+4 | 10 | 1.46 | 2.47 | 25s | 2m20 |
| off | warm_read | 1 | 16000 | 1 | 0.08316 | I | 2+10 | 10 | 0.683 | 1.68 | 17s | 1m07 |
| off | warm_read | 1 | 16000 | 10 | 0.7803 | E | 1+3 | 10 | 4.96 | 8.08 | 1m21 | 7m48 |
| off | write | 1 | 160 | 1 | 0.003103 | M/A | 2+10 | 10 | 0.0916 | 0.129 | 1s | 1s |
| off | write | 1 | 160 | 10 | 0.006469 | I/A | 2+10 | 10 | 0.151 | 0.229 | 2s | 5s |
| off | write | 1 | 500 | 1 | 0.005815 | I/A | 2+10 | 10 | 0.117 | 0.187 | 2s | 3s |
| off | write | 1 | 500 | 10 | 0.01816 | I/A | 2+10 | 10 | 0.328 | 0.546 | 5s | 14s |
| off | write | 1 | 1600 | 1 | 0.01464 | I/A | 2+10 | 10 | 0.212 | 0.387 | 4s | 8s |
| off | write | 1 | 1600 | 10 | 0.06313 | I/A | 2+10 | 10 | 0.894 | 1.65 | 17s | 45s |
| off | write | 1 | 5000 | 1 | 0.04596 | I/A | 2+10 | 10 | 0.461 | 1.01 | 10s | 23s |
| off | write | 1 | 5000 | 10 | 0.2269 | E/A | 1+4 | 10 | 2.76 | 3.89 | 39s | 2m23 |
| off | write | 1 | 16000 | 1 | 0.157 | I/A | 1+6 | 10 | 1.33 | 2.43 | 24s | 1m16 |
| off | write | 1 | 16000 | 10 | 0.8542 | E/A | 1+3 | 10 | 9.18 | 12.6 | 2m06 | 7m57 |
| on | after_change | 1 | 160 | 10 | 0.01035 | I/A | 2+10 | 3 | 0.0733 | 0.197 | 1s | 0s |
| on | after_change | 1 | 1600 | 10 | 0.1251 | I/A | 1+7 | 3 | 0.217 | 1.22 | 4s | 52s |
| on | after_change | 1 | 16000 | 10 | 1.517 | E/A | 1+3 | 3 | 2.5 | 8.57 | 26s | 9m17 |
| on | ceiling | 8 | 1600 | 10 | 0.004753 | A | 2+10 | 24 | 0.0614 | 0.118 | 3s | 0s |
| on | ceiling | 8 | 16000 | 10 | 0.02087 | A | 2+10 | 24 | 0.788 | 1.04 | 25s | 39m14 |
| on | cold_open | 1 | 160 | 10 | 0.0594 | M | 0+1 | 3 | 0.03 | 0.0894 | 0s | 0s |
| on | cold_open | 1 | 1600 | 10 | 0.6522 | M | 0+1 | 3 | 0.03 | 0.682 | 2s | 36s |
| on | cold_open | 1 | 16000 | 10 | 6.761 | E | 0+1 | 3 | 0.03 | 6.79 | 20s | 5m59 |
| on | control | 3 | 1600 | 10 | 0.4014 | M/M/A | 2+10 | 16 | 0.375 | 2.27 | 26s | 4m16 |
| on | diagnostics | 1 | 160 | 10 | 0.007532 | I/A | 2+10 | 3 | 0.0233 | 0.114 | 0s | 0s |
| on | diagnostics | 1 | 1600 | 10 | 0.09061 | I/A | 2+10 | 3 | 0.167 | 1.25 | 4s | 48s |
| on | diagnostics | 1 | 16000 | 10 | 1.146 | E/A | 1+3 | 3 | 2.45 | 7.03 | 21s | 8m32 |
| on | single_node | 1 | 160 | 10 | 0.003876 | I/A | 2+10 | 3 | 0.0233 | 0.0698 | 0s | 0s |
| on | single_node | 1 | 1600 | 10 | 0.05405 | I/A | 2+10 | 3 | 0.167 | 0.816 | 2s | 44s |
| on | single_node | 1 | 16000 | 10 | 0.7803 | E/A | 1+3 | 3 | 2.45 | 5.57 | 17s | 7m48 |
| on | tree_rev | 1 | 160 | 10 | 0.003876 | I/A | 2+10 | 3 | 0.0233 | 0.0698 | 0s | 0s |
| on | tree_rev | 1 | 1600 | 10 | 0.05405 | I/A | 2+10 | 3 | 0.167 | 0.816 | 2s | 44s |
| on | tree_rev | 1 | 16000 | 10 | 0.7803 | E/A | 1+3 | 3 | 2.45 | 5.57 | 17s | 7m48 |
| on | warm_read | 1 | 160 | 10 | 0.003876 | M | 2+10 | 3 | 0.0233 | 0.0698 | 0s | 0s |
| on | warm_read | 1 | 1600 | 10 | 0.05405 | M | 2+10 | 3 | 0.167 | 0.816 | 2s | 44s |
| on | warm_read | 1 | 16000 | 10 | 0.7803 | E | 1+3 | 3 | 2.45 | 5.57 | 17s | 7m48 |
| on | write | 12 | 160 | 10 | 0.006719 | I/A | 2+10 | 36 | 0.0701 | 0.166 | 6s | 0s |
| on | write | 12 | 1600 | 10 | 0.06338 | I/A | 2+10 | 36 | 0.236 | 1.12 | 40s | 9m11 |
| on | write | 12 | 16000 | 10 | 0.8544 | E/A | 1+3 | 36 | 2.22 | 6.21 | 3m44 | 1h38 |

#### dlb2: per-iteration cost, k, runs, setup, total (battery n = 10, probes n = 3)

| build | family | cells | size | hist | iter s (mean) | label | warmup+k | runs | setup s/run | per run s | total | today total |
|:--|:--|--:|--:|--:|--:|:--|:--|--:|--:|--:|--:|--:|
| off | conc_procs | 8 | 16000 | 10 | 12 | E/A | window | 31 | 2.81 | 16.4 | 8m27 | 2h19 |
| off | conc_threads | 8 | 16000 | 10 | 12 | E/A | window | 24 | 1.22 | 14.8 | 5m55 | 2h09 |
| off | control | 1 | 1600 | 10 | 0.04254 | M | 2+10 | 10 | 0.199 | 0.71 | 7s | 1m06 |
| off | single_node | 1 | 160 | 1 | 0.0006408 | M | 2+10 | 10 | 0.0205 | 0.0282 | 0s | 1s |
| off | single_node | 1 | 160 | 10 | 0.003335 | I/A | 2+10 | 10 | 0.0379 | 0.0779 | 1s | 7s |
| off | single_node | 1 | 500 | 1 | 0.001728 | I/A | 2+10 | 10 | 0.0303 | 0.051 | 1s | 3s |
| off | single_node | 1 | 500 | 10 | 0.01153 | I/A | 2+10 | 10 | 0.0992 | 0.237 | 2s | 21s |
| off | single_node | 1 | 1600 | 1 | 0.00475 | I/A | 2+10 | 10 | 0.0694 | 0.126 | 1s | 10s |
| off | single_node | 1 | 1600 | 10 | 0.04253 | I/A | 2+10 | 10 | 0.199 | 0.709 | 7s | 1m06 |
| off | single_node | 1 | 5000 | 1 | 0.01773 | I/A | 2+10 | 10 | 0.144 | 0.357 | 4s | 32s |
| off | single_node | 1 | 5000 | 10 | 0.1528 | E/A | 1+6 | 10 | 0.884 | 1.95 | 20s | 3m28 |
| off | single_node | 1 | 16000 | 1 | 0.06543 | I/A | 2+10 | 10 | 0.418 | 1.2 | 12s | 1m41 |
| off | single_node | 1 | 16000 | 10 | 0.5636 | E/A | 1+3 | 10 | 2.98 | 5.24 | 52s | 11m15 |
| off | warm_read | 1 | 160 | 1 | 0.0006176 | M | 2+10 | 10 | 0.0205 | 0.028 | 0s | 1s |
| off | warm_read | 1 | 160 | 10 | 0.003335 | M | 2+10 | 10 | 0.0379 | 0.0779 | 1s | 7s |
| off | warm_read | 1 | 500 | 1 | 0.001728 | I | 2+10 | 10 | 0.0303 | 0.051 | 1s | 3s |
| off | warm_read | 1 | 500 | 10 | 0.01153 | I | 2+10 | 10 | 0.0992 | 0.237 | 2s | 21s |
| off | warm_read | 1 | 1600 | 1 | 0.00475 | M | 2+10 | 10 | 0.0694 | 0.126 | 1s | 10s |
| off | warm_read | 1 | 1600 | 10 | 0.04253 | M | 2+10 | 10 | 0.199 | 0.709 | 7s | 1m06 |
| off | warm_read | 1 | 5000 | 1 | 0.01773 | I | 2+10 | 10 | 0.144 | 0.357 | 4s | 32s |
| off | warm_read | 1 | 5000 | 10 | 0.1528 | E | 1+6 | 10 | 0.884 | 1.95 | 20s | 3m28 |
| off | warm_read | 1 | 16000 | 1 | 0.06543 | I | 2+10 | 10 | 0.418 | 1.2 | 12s | 1m41 |
| off | warm_read | 1 | 16000 | 10 | 0.5636 | E | 1+3 | 10 | 2.98 | 5.24 | 52s | 11m15 |
| off | write | 1 | 160 | 1 | 0.002727 | M/A | 2+10 | 10 | 0.136 | 0.169 | 2s | 2s |
| off | write | 1 | 160 | 10 | 0.005445 | I/A | 2+10 | 10 | 0.168 | 0.234 | 2s | 7s |
| off | write | 1 | 500 | 1 | 0.005367 | I/A | 2+10 | 10 | 0.155 | 0.219 | 2s | 4s |
| off | write | 1 | 500 | 10 | 0.01517 | I/A | 2+10 | 10 | 0.283 | 0.465 | 5s | 21s |
| off | write | 1 | 1600 | 1 | 0.01334 | I/A | 2+10 | 10 | 0.23 | 0.39 | 4s | 11s |
| off | write | 1 | 1600 | 10 | 0.05112 | I/A | 2+10 | 10 | 0.608 | 1.22 | 12s | 1m07 |
| off | write | 1 | 5000 | 1 | 0.04162 | I/A | 2+10 | 10 | 0.367 | 0.867 | 9s | 34s |
| off | write | 1 | 5000 | 10 | 0.1767 | E/A | 1+5 | 10 | 1.71 | 2.77 | 28s | 3m31 |
| off | write | 1 | 16000 | 1 | 0.1388 | I/A | 1+7 | 10 | 0.868 | 1.98 | 20s | 1m50 |
| off | write | 1 | 16000 | 10 | 0.637 | E/A | 1+3 | 10 | 5.5 | 8.05 | 1m20 | 11m24 |
| on | after_change | 1 | 160 | 10 | 0.01237 | I/A | 2+10 | 3 | 0.113 | 0.262 | 1s | 0s |
| on | after_change | 1 | 1600 | 10 | 0.1411 | I/A | 1+7 | 3 | 0.206 | 1.33 | 4s | 1m18 |
| on | after_change | 1 | 16000 | 10 | 1.588 | E/A | 1+3 | 3 | 1.63 | 7.98 | 24s | 13m18 |
| on | ceiling | 8 | 1600 | 10 | 0.01019 | A | 2+10 | 24 | 0.0482 | 0.17 | 4s | 0s |
| on | ceiling | 8 | 16000 | 10 | 0.04324 | A | 2+10 | 24 | 0.569 | 0.877 | 21s | 1h15 |
| on | cold_open | 1 | 160 | 10 | 0.03248 | M | 0+1 | 3 | 0.03 | 0.0625 | 0s | 0s |
| on | cold_open | 1 | 1600 | 10 | 0.3544 | M | 0+1 | 3 | 0.03 | 0.384 | 1s | 1m00 |
| on | cold_open | 1 | 16000 | 10 | 3.683 | E | 0+1 | 3 | 0.03 | 3.71 | 11s | 9m56 |
| on | control | 3 | 1600 | 10 | 0.3899 | M/M/A | 2+10 | 16 | 0.23 | 2.02 | 23s | 5m22 |
| on | diagnostics | 1 | 160 | 10 | 0.007041 | I/A | 2+10 | 3 | 0.0172 | 0.102 | 0s | 0s |
| on | diagnostics | 1 | 1600 | 10 | 0.07959 | I/A | 2+10 | 3 | 0.11 | 1.06 | 3s | 1m10 |
| on | diagnostics | 1 | 16000 | 10 | 0.9342 | E/A | 1+3 | 3 | 1.53 | 5.27 | 16s | 12m00 |
| on | single_node | 1 | 160 | 10 | 0.003335 | I/A | 2+10 | 3 | 0.0172 | 0.0572 | 0s | 0s |
| on | single_node | 1 | 1600 | 10 | 0.04253 | I/A | 2+10 | 3 | 0.11 | 0.62 | 2s | 1m06 |
| on | single_node | 1 | 16000 | 10 | 0.5636 | E/A | 1+3 | 3 | 1.53 | 3.79 | 11s | 11m15 |
| on | tree_rev | 1 | 160 | 10 | 0.003335 | I/A | 2+10 | 3 | 0.0172 | 0.0572 | 0s | 0s |
| on | tree_rev | 1 | 1600 | 10 | 0.04253 | I/A | 2+10 | 3 | 0.11 | 0.62 | 2s | 1m06 |
| on | tree_rev | 1 | 16000 | 10 | 0.5636 | E/A | 1+3 | 3 | 1.53 | 3.79 | 11s | 11m15 |
| on | warm_read | 1 | 160 | 10 | 0.003335 | M | 2+10 | 3 | 0.0172 | 0.0572 | 0s | 0s |
| on | warm_read | 1 | 1600 | 10 | 0.04253 | M | 2+10 | 3 | 0.11 | 0.62 | 2s | 1m06 |
| on | warm_read | 1 | 16000 | 10 | 0.5636 | E | 1+3 | 3 | 1.53 | 3.79 | 11s | 11m15 |
| on | write | 12 | 160 | 10 | 0.007498 | I/A | 2+10 | 36 | 0.111 | 0.213 | 8s | 0s |
| on | write | 12 | 1600 | 10 | 0.05317 | I/A | 2+10 | 36 | 0.217 | 0.958 | 35s | 13m36 |
| on | write | 12 | 16000 | 10 | 0.639 | E/A | 1+3 | 36 | 1.47 | 4.45 | 2m40 | 2h19 |

#### bicmsi: per-iteration cost, k, runs, setup, total (battery n = 10, probes n = 3)

| build | family | cells | size | hist | iter s (mean) | label | warmup+k | runs | setup s/run | per run s | total | today total |
|:--|:--|--:|--:|--:|--:|:--|:--|--:|--:|--:|--:|--:|
| off | conc_procs | 1 | 16000 | 10 | 12 | M/A | window | 10 | 998 | 1.05e+03 | 2h54 | 24h28 |
| off | control | 1 | 1600 | 10 | 4.959 | M | 0+1 | 10 | 16.8 | 21.7 | 3m37 | 19m21 |
| off | single_node | 1 | 160 | 1 | 0.006866 | M | 2+10 | 10 | 0.113 | 0.195 | 2s | 8s |
| off | single_node | 1 | 160 | 10 | 0.05045 | I/A | 2+10 | 10 | 0.313 | 0.919 | 9s | 47s |
| off | single_node | 1 | 500 | 1 | 0.02321 | I/A | 2+10 | 10 | 0.233 | 0.512 | 5s | 24s |
| off | single_node | 1 | 500 | 10 | 0.4785 | I/A | 1+3 | 10 | 3.15 | 5.06 | 51s | 3m42 |
| off | single_node | 1 | 1600 | 1 | 0.07606 | I/A | 2+10 | 10 | 1.87 | 2.79 | 28s | 1m40 |
| off | single_node | 1 | 1600 | 10 | 4.805 | I/A | 0+1 | 10 | 16.8 | 21.6 | 3m36 | 19m07 |
| off | single_node | 1 | 5000 | 1 | 0.7361 | I/A | 1+3 | 10 | 4.8 | 7.74 | 1m17 | 5m41 |
| off | single_node | 1 | 5000 | 10 | 13.02 | I/A | 0+1 | 10 | 61.4 | 74.5 | 12m25 | 49m53 |
| off | single_node | 1 | 16000 | 1 | 7.392 | I/A | 0+1 | 10 | 34.9 | 42.3 | 7m03 | 26m56 |
| off | single_node | 1 | 16000 | 10 | 36 | E/A | 0+1 | 10 | 170 | 206 | 34m18 | 2h26 |
| off | warm_read | 1 | 160 | 1 | 0.007186 | M | 2+10 | 10 | 0.113 | 0.199 | 2s | 8s |
| off | warm_read | 1 | 160 | 10 | 0.05045 | M | 2+10 | 10 | 0.313 | 0.919 | 9s | 47s |
| off | warm_read | 1 | 500 | 1 | 0.02321 | I | 2+10 | 10 | 0.233 | 0.512 | 5s | 24s |
| off | warm_read | 1 | 500 | 10 | 0.4785 | I | 1+3 | 10 | 3.15 | 5.06 | 51s | 3m42 |
| off | warm_read | 1 | 1600 | 1 | 0.07606 | M | 2+10 | 10 | 1.87 | 2.79 | 28s | 1m40 |
| off | warm_read | 1 | 1600 | 10 | 4.805 | M | 0+1 | 10 | 16.8 | 21.6 | 3m36 | 19m07 |
| off | warm_read | 1 | 5000 | 1 | 0.7361 | I | 1+3 | 10 | 4.8 | 7.74 | 1m17 | 5m41 |
| off | warm_read | 1 | 5000 | 10 | 13.02 | I | 0+1 | 10 | 61.4 | 74.5 | 12m25 | 49m53 |
| off | warm_read | 1 | 16000 | 1 | 7.392 | I | 0+1 | 10 | 34.9 | 42.3 | 7m03 | 26m56 |
| off | warm_read | 1 | 16000 | 10 | 36 | M | 0+1 | 10 | 170 | 206 | 34m18 | 2h26 |
| off | write | 1 | 160 | 1 | 0.01448 | M/A | 2+10 | 10 | 0.83 | 1 | 10s | 9s |
| off | write | 1 | 160 | 10 | 0.05775 | I/A | 2+10 | 10 | 1.19 | 1.88 | 19s | 48s |
| off | write | 1 | 500 | 1 | 0.03204 | I/A | 2+10 | 10 | 1.06 | 1.44 | 14s | 25s |
| off | write | 1 | 500 | 10 | 0.4873 | I/A | 1+3 | 10 | 6.43 | 8.38 | 1m24 | 3m43 |
| off | write | 1 | 1600 | 1 | 0.08983 | I/A | 2+10 | 10 | 4.28 | 5.36 | 54s | 1m42 |
| off | write | 1 | 1600 | 10 | 4.819 | I/A | 0+1 | 10 | 41.3 | 46.1 | 7m41 | 19m09 |
| off | write | 1 | 5000 | 1 | 0.7652 | I/A | 1+3 | 10 | 9.48 | 12.5 | 2m05 | 5m44 |
| off | write | 1 | 5000 | 10 | 13.05 | I/A | 0+1 | 10 | 110 | 124 | 20m35 | 49m56 |
| off | write | 1 | 16000 | 1 | 7.471 | I/A | 0+1 | 10 | 63.1 | 70.5 | 11m45 | 27m02 |
| off | write | 1 | 16000 | 10 | 36.08 | E/A | 0+1 | 10 | 304 | 340 | 56m43 | 2h26 |
| on | after_change | 1 | 160 | 10 | 0.05787 | I/A | 2+10 | 3 | 0.768 | 1.46 | 4s | 0s |
| on | after_change | 1 | 1600 | 10 | 5.51 | I/A | 0+1 | 3 | 10.5 | 16 | 48s | 19m16 |
| on | ceiling | 8 | 1600 | 10 | 0.01121 | A | 2+10 | 24 | 4.95 | 5.09 | 2m02 | 0s |
| on | cold_open | 1 | 160 | 10 | 0.2745 | M | 0+1 | 3 | 0.15 | 0.424 | 1s | 0s |
| on | cold_open | 1 | 1600 | 10 | 26.09 | M | 0+1 | 3 | 0.15 | 26.2 | 1m19 | 10m19 |
| on | control | 3 | 1600 | 10 | 4.901 | M/M/A | 0+1 | 16 | 18.6 | 23.5 | 5m15 | 57m28 |
| on | diagnostics | 1 | 160 | 10 | 0.05275 | I/A | 2+10 | 3 | 0.156 | 0.788 | 2s | 0s |
| on | diagnostics | 1 | 1600 | 10 | 4.828 | I/A | 0+1 | 3 | 9.93 | 14.8 | 44s | 19m09 |
| on | single_node | 1 | 160 | 10 | 0.05045 | I/A | 2+10 | 3 | 0.156 | 0.761 | 2s | 0s |
| on | single_node | 1 | 1600 | 10 | 4.805 | I/A | 0+1 | 3 | 9.93 | 14.7 | 44s | 19m07 |
| on | tree_rev | 1 | 160 | 10 | 0.05045 | I/A | 2+10 | 3 | 0.156 | 0.761 | 2s | 0s |
| on | tree_rev | 1 | 1600 | 10 | 4.805 | I/A | 0+1 | 3 | 9.93 | 14.7 | 44s | 19m07 |
| on | warm_read | 1 | 160 | 10 | 0.05045 | M | 2+10 | 3 | 0.156 | 0.761 | 2s | 0s |
| on | warm_read | 1 | 1600 | 10 | 4.805 | M | 0+1 | 3 | 9.93 | 14.7 | 44s | 19m07 |
| on | write | 12 | 160 | 10 | 0.06499 | I/A | 2+10 | 36 | 0.75 | 1.65 | 59s | 0s |
| on | write | 12 | 1600 | 10 | 4.826 | I/A | 0+1 | 36 | 11.4 | 17 | 10m13 | 4h04 |

## Appendix C: sensitivity sweep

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

| size x history | mac | dlb2 | bicmsi |
|:--|--:|--:|--:|
| 160 x1 | 2s | 2s | 14s |
| 160 x10 | 12s | 13s | 1m52 |
| 500 x1 | 3s | 3s | 25s |
| 500 x10 | 12s | 9s | 3m05 |
| 1600 x1 | 7s | 6s | 1m49 |
| 1600 x10 | 2m12 | 1m49 | 41m03 |
| 5000 x1 | 20s | 16s | 4m40 |
| 5000 x10 | 1m28 | 1m07 | 45m24 |
| 16000 x1 | 58s | 44s | 25m52 |
| 16000 x10 | 26m40 | 21m53 | 4h59 |

## Appendix D: host rates measured after the note (2026-12-07)

`host_probe.py` (Python, dlb2) and its PowerShell twin (bic-msi has no Python), 10 000 files of 480 bytes over three
directories, µs per file. These replace the assumed rates of §3 and §4 in `cost_model`.

| Step | dlb2 (ext4) | bic-msi (NTFS, CrowdStrike) |
|:--|--:|--:|
| create + set mtime | 25.5 | 4 010 |
| copy keeping mtimes, one thread (`shutil.copy2`; robocopy `/COPY:DAT /DCOPY:T`) | 43.4 | 5 798 |
| copy keeping mtimes, robocopy `/MT:8` | — | 386 |
| unpack, system tar (gzip) | 17.6 | 2 352 |
| stat walk by path (`os.stat`; .NET `GetLastWriteTimeUtc`) | 4.0 | 175 |
| read + SHA-256 | 11.5 | 677 |
| nanosecond mtime kept through tar / robocopy | yes | yes / yes |

- **Unpack with verification and working copy, 16k aged (208 000 files):** dlb2 about 15 s (the note assumed 4 min 9);
  bic-msi about 12 min with a parallel copy (the note assumed 26 min 26), but about 33 min with a one-thread copy.
- **On bic-msi a working copy must be made in parallel.** A one-thread copy costs 5.8 ms per file (create, write and
  close each go through the filter stack); eight threads bring it to 0.39 ms. `bench_sessions` makes its working copy
  that way.
- **Creating a file costs 4 ms on bic-msi,** which confirms generating masters once on the Mac and shipping them.
