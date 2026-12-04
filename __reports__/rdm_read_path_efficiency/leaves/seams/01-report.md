# seams: leaf report

Branch `task/rdm-read-path-seams`, cut from `feat/rdm-read-path` at c92a067, merged with abf5e8a (the D ceilings). Commits: `adcf044` (design), `f7e58e5` (G3 end to end and the in-process controls), `408a843` (`seams.py`), then the report. The Mac is an M3 Pro, macOS, load 1.3 to 2.2 from the desktop while timing (the gate is below 1.5 at each start; see Findings 9).

## Gates

| Gate | Command | Exit |
|:--|:--|:--|
| G3 end to end, controls | `cargo test -p rdm-bench --features profile --test seams --locked` | 0 (4 passed, 2 ignored) |
| seams.py on the Mac matrix | `uv run crates/rdm-bench/study/seams.py --data matrix_on --cells grid_on.csv --data-off matrix_off --cells-off grid_off.csv --runs 5` | 0 (8 checks pass) |
| negative control | `uv run crates/rdm-bench/study/seams.py --negative-control` | **1: red, "over"** (see Controls) |
| open + close cost | `cargo test --release ... open_close_cost_ns -- --ignored --nocapture` | 0 |
| overhead by track | `cargo test --release ... overhead_by_track -- --ignored --nocapture` | 0 |
| workspace, engine with `profile` | `cargo test --workspace --locked`; `cargo test -p rdm-engine --features profile --locked` | 0 (188 passed); 0 |
| ownership and lints | `uv run crates/rdm-bench/study/hygiene.py seams` | 0 |

## Mutants G3

Each a temporary patch on `f7e58e5`, reverted after the run (the tree was clean after each). Tests run: `planted_stat_delay_lands_in_load_file_stat` and `every_listed_stage_has_a_block`. The counts of the first are asserted before its quiet-machine gate, so these are red on a busy machine too.

| Mutant | Commit | Failing test |
|:--|:--|:--|
| a: the `load_file.stat` span moved to wrap the digest (a mislabelled block) | `f7e58e5` | `planted_stat_delay_lands_in_load_file_stat` ("the block's hits are the stat calls CountingFs counted": no block); `every_listed_stage_has_a_block` (`load_file.digest` has no block) |
| b: the `rev.tree_rev` span removed (a stage missing its block) | `f7e58e5` | `every_listed_stage_has_a_block` only. The planted test stays green: it does not read `rev.tree_rev` |
| c: `CountingFs` counts only node-file `stat`s | `f7e58e5` | `planted_stat_delay_lands_in_load_file_stat` ("a warm read stats every file once": 480 against 960). `every_listed_stage_has_a_block` went red too, as a side effect: a cell's own signature check failed |
| d: a span name that differs from the stage list (`load_file.stat` renamed in the engine) | `f7e58e5` | both tests |

## Mutants seams.py

Each planted in a copy of the matrix directory (`mut/` in the scratchpad), commit `408a843`; the unmutated data pass (exit 0).

| Mutant | Exit | Failing check |
|:--|:--|:--|
| a stage name with no site (`load_file.stat` renamed in `stages.csv`) | 1 | `check_stage_sites` ("no site in rdm-engine/src/span_sites.rs or in a bench cell") |
| a duration in µs (the four ns columns of span rows divided by 1000) | 1 | `check_units` (exclusive + unattributed is not the wall; the widest span is 1/1000 of it) |
| a `take()` row with a missing column (`max_ns` dropped) | 1 | `check_data`, by `study_contract.py` ("variable 'max_ns' is in the dictionary but not in the file"); the analysis check follows |

The third is caught by the contract's own validator, reached through `check_data`: no second validator was written. A header that differs between the two matrices is also a `check_data` failure.

An unplanned fourth: the first development matrix was run on a debug bench binary left built with G3 mutant d, and `check_stage_sites` reported `load_file.statx` on its real rows.

## Controls

| Control | Result |
|:--|:--|
| Positive, in process through the bench's own cells (`control_planted_stat` against `warm_read_nochange`, 160 x 10, 10 400 stats) | `CountingFs` stat +529.19 ms, `load_file.stat` +529.18 ms, planted 520.00 ms: **+1.77%** (limit 5%) |
| G3, in process (planted 50 µs on `stat`, 3 warm reads) | 160 x 1: 960 stats, +48.08 ms against 48.00 ms: **+0.17%**; 160 x 10: 6 240 stats, +317.02 ms against 312.00 ms: **+1.61%**; hits equal the stats counted; no other block moved by more than 5% of the delay |
| Closure, single thread, per thread (two threads in turn, a cold open and 3 reads each) | exclusive times sum to the roots' inclusive time: gap 0.0000% on both (limit 5%) |
| Negative, `control_overhead` 500 x 1 (1 000 files), 16 pairs ABBA, k = 20, load 1.4 to 2.0 | cell `median_ns`: **+6.64%, 95% interval [+4.91%, +13.10%]** against the 3% line. The lower bound is above the line: **red, "over"**. Per-pair ratios 0.97 to 1.27. Whole-process wall (no line): +8.85%, [+4.72%, +15.52%] |
| `overhead_by_track`, in process on the profile-on build, 24 rounds of 100 warm reads, 1 000 files | all tracks on / all off: **+2.46% [+2.26%, +2.72%]**; track 0 only / all off: **+1.35% [+1.20%, +1.47%]**; all on / track 0 only: **+1.06% [+0.85%, +1.32%]** |

`overhead_by_track` per configuration (median ns per read): all on 3 520 887; track 0 only 3 525 107; all off 3 472 000. Spans per read: track 0 holds `load_file` 1 000, `entries.revalidate` 1, `cached.read` 1; track 1 holds `load_file.stat` 1 000 and `sync_kind` 3; track 2 holds none on a warm read. So the measured span cost of a warm read is 2.5%: 1.35% in track 0, carried by `load_file` (1 000 spans per read), and 1.06% in track 1, carried by `load_file.stat` (1 000 per read). The modelled cost (hits x 36.2 ns / median) is 2.0 to 2.8%, in line.

The build-against-build number (+6.64%, +8.85% on the wall) is above what the spans account for (+2.5% by the runtime mask). The other 4 points are not span open and close work: they sit in what the profile-on build changes outside the mask (the code the spans leave in the hot loop, the evaluation of the `bytes` arguments, code layout), or in noise, since the interval is wide at 16 pairs on a machine with load near 2. This is a finding, not a harness defect: see Findings 1.

## Open and close cost

Release, 11 000 000 guard pairs per row (11 batches of 1 000 000), the empty loop (0.32 ns) subtracted:

| Block | Median ns per open + close | Min | Max |
|:--|:--|:--|:--|
| flat | **36.17** | 36.08 | 40.09 |
| nested in another | 36.11 | 35.87 | 37.40 |
| with `bytes` | 36.93 | 36.88 | 37.11 |
| track switched off | 0.23 | 0.20 | 0.24 |

Twenty times the cost is 724 ns. Stages of the Mac matrix (median inclusive time per hit) under it that have their own block: `entries.build.comments` 38 ns (1.0x), `run.check_whole` 71 ns (2.0x), `load_file.digest` 149 ns (4.1x, a 3 to 4 KB file), `entries.build.file_diags` 567 ns (15.7x). `load_file.stat` (898 ns, 24.8x) and `load_file` (1 034 ns, 28.6x) are just above it but are the stages with 1 000 spans per read, so they carry the overhead. `load_file.rev` is 2 542 ns (70x): above the line, not under it. The figures for dlb2 and bic-msi come from the pilot, which runs the same command; R01's "per host" has no leaf that measures it before the pilot (a gap, reported as a finding).

## The small Mac matrix

`rdm-bench matrix --host mac --origin pilot --runs 5 --warmup 2 --k 10 --window-s 1`, release binaries, one per build. Profile-on grid (25 rows, `grid_on.csv`): `cold_open` and `warm_read_nochange` at 160, 500 and 1 600 x 1; at 160 x 1 `single_node_read`, `tree_rev`, `diagnostics`, the three controls, the eight ceilings, `write_comment_process`, `write_comment_fsync`, `write_replace_process`, `write_create_process`, `conc_threads_t4_w1`. Profile-off grid (8 rows, `grid_off.csv`): `cold_open` and `warm_read_nochange` at the three sizes, `control_overhead` and `conc_threads_t4_w1` at 160 x 1 (run id `off`). Profile-on: 125 jobs, 0 failures, **9.7 minutes**. Profile-off: 40 jobs, 0 failures. `seams.py` merges the two into one directory (a host's data holds both builds) and the contract, the coverage check and the analysis run once on it; `rdm-bench matrix` rewrites its `--out`, so it cannot write both itself.

## Reused

`CountingFs::with_stat_delay` (`countingfs.rs`), the control cells (`cells/controls.rs`), `rdm-bench cell --campaign`, `matrix --cells`, `check_coverage.py`, `study_contract.py` (located as `tests/cells.rs` does), `load.load_dataset` and `run_battery`, the engine's site list (`span_sites.rs`, parsed by both `seams.rs` and `seams.py`), the stage names of `CountingFs::rows`, `figures.TODAY`. Not written: a contract validator, a coverage check, a CSV writer.

## Findings

1. **The profile-on build costs more than its spans.** +6.64% [4.9, 13.1] on the cell and +8.85% on the wall against the profile-off build, but the spans cost +2.5% by the runtime mask (1.35% track 0, 1.06% track 1). Where the other 4 points sit is not known; a quieter machine and 40 pairs would narrow the interval. The negative control is red as `bench_cells` predicted (+5.4% there). The spans to look at are `load_file` and `load_file.stat`, 1 000 per warm read at 1 000 files, one pair of them per file.
2. **`load_file.rev` is not under 1 µs** (2.5 µs per hit, 70x the open + close cost). The stages under 20x the cost that have a block of their own: `entries.build.comments`, `run.check_whole`, `load_file.digest`, `entries.build.file_diags`. Each is a block per call, not per file, except `load_file.digest`, which is per read file.
3. **`ceiling.digest` is a bench-side span** (`cells/ceilings.rs`), not an engine stage; `check_stage_sites` accepts it through an allowlist read from the `span!` sites of `crates/rdm-bench/src`, and nothing the engine lacks. The dictionary does not say so yet.
4. **`apply_plan.intent` has two sites, so its row has `file` and `line` `NA`**; rows are summed by (stage, track).
5. **`run_battery` returns no rows on profile-on data**: the SQ cells are `build_profile = off` rows, so the analysis check needs the off matrix, and three sizes of `cold_open` and `warm_read_nochange` in it.
6. **For the pilot:** a write cell reuses its operation ids, so a second cell on the same campaign fails with `op_id_reused`; `rdm-bench generate --dest` leaves its newest files younger than the cache's 2 s window, so a warm cell needs a 3 s wait first (the master path does it); both build matrices need distinct `--run-id` values to merge, and the pilot's data directory per host holds both builds.
7. **The profile-off `stages.csv` fails the contract on its own** ("outcome `exclusive_ns` is entirely missing"): it does not on a directory holding both builds, which is what a host's data is. Not a defect.
8. **The harness's own span rows (`harness.writer_lock_wait`) are written in the profile-off build too**; `check_off` allows them and nothing else.
9. **The 60-minute gate was not the limit; the desktop was.** The Mac idled at load 1.3 to 2.6 (WindowServer, an aerial wallpaper extension, CrowdStrike, none of them builds), so each timed step started in a window below 1.5 and ran with load 1.4 to 2.0 inside it. The negative control's interval is wide because of it. The gate checks the 1-minute load only at a step's start and between pairs.
10. **Pilot data do not exist before this leaf**: `seams.py` takes `--data`, and the pilot reruns it on the pilot data (a finding against R01, which lists "pilot data" among its checks).
11. **The in-process per-read time (3.47 ms, 1 000 files) is about twice the cell's (about 1.6 ms)** for the same warm read; not explained here (different campaign opening, load).
