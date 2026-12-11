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

Each planted in a copy of the matrix directory (`mut/` in the scratchpad) of a second, smaller Mac matrix (9 profile-on rows and 4 profile-off rows, 3 runs each, because the first data were cleaned up before the verifier's fixes); `seams.py` as committed with this report; the unmutated data pass all ten checks (exit 0).

| Mutant | Exit | Failing check |
|:--|:--|:--|
| a stage name with no site (`load_file.stat` renamed in `stages.csv`) | 1 | `check_stage_sites` ("no site in rdm-engine/src/span_sites.rs or in a bench cell") |
| a duration in µs (the four ns columns of span rows divided by 1000) | 1 | `check_units` (exclusive + unattributed is not the wall; the widest span is 1/1000 of it) |
| span hits do not equal the syscall calls (one `load_file.stat` row of a `cold_open` run gets +1 hit) | 1 | `check_calls` ("load_file.stat has 10001 hits, CountingFs counted 10000 stat calls"); this mutant passed every other check before `check_calls` existed |
| a `take()` row with a missing column (`max_ns` dropped) | 1 | `check_data`, by `study_contract.py` ("variable 'max_ns' is in the dictionary but not in the file"); the analysis check follows |

The missing-column row is caught by the contract's own validator, reached through `check_data`: no second validator was written. A header that differs between the two matrices is also a `check_data` failure.

An unplanned fourth: the first development matrix was run on a debug bench binary left built with G3 mutant d, and `check_stage_sites` reported `load_file.statx` on its real rows.

## Controls

| Control | Result |
|:--|:--|
| Positive, in process through the bench's own cells (`control_planted_stat` against `warm_read_nochange`, 160 x 10, 10 400 stats) | `CountingFs` stat +529.19 ms, `load_file.stat` +529.18 ms, planted 520.00 ms: **+1.77%** (limit 5%) |
| G3, in process (planted 50 µs on `stat`, 3 warm reads) | 160 x 1: 960 stats, +48.08 ms against 48.00 ms: **+0.17%**; 160 x 10: 6 240 stats, +317.02 ms against 312.00 ms: **+1.61%**; hits equal the stats counted; no other block moved by more than 5% of the delay |
| Closure, single thread, per thread (two threads in turn, a cold open and 3 reads each) | exclusive times sum to the roots' inclusive time: gap 0.0000% on both (limit 5%). Closure is checked per thread **only because the threads are serialised** (`take()` merges threads, so one thread per window is the only way to read one thread's closure); **no parallel run was measured** |
| Negative, `control_overhead` 500 x 1 (1 000 files), 16 pairs ABBA, k = 20, load 1.4 to 2.0, build against build | cell `median_ns`: **+6.64%, 95% interval [+4.91%, +13.10%]** against the 3% line: **red, "over"**. Whole-process wall (no line): +8.85% [+4.72%, +15.52%]. The whole profile build does **not** meet the 3% line |
| `overhead_by_track`, in process on the profile-on build only (mask switched), 24 rounds of 100 warm reads, 1 000 files, a campaign from `generate --dest` | all on / all off by the mask: +2.46% [+2.26, +2.72]; track 0 only / all off: +1.35% [+1.20, +1.47]; all on / track 0 only: +1.06% [+0.85, +1.32]. Per read: all on 3 520 887 ns, track 0 only 3 525 107 ns, all off 3 472 000 ns. Spans per read: track 0 holds `load_file` 1 000, `entries.revalidate` 1, `cached.read` 1; track 1 holds `load_file.stat` 1 000 and `sync_kind` 3; track 2 none |

**The residual, explained** (the verifier's repeat, same cell, three configurations against the profile-off build): all spans on against the profile-off build is **+5.76% [5.24, 6.54]**. It splits into the build overhead with every track switched off, on_none / off **+0.62% [-0.33, 1.04]**, and the span work, on_all / on_none **+5.04% [4.37, 5.56]**. The span work is about 37 ns per span (the open + close cost below) times 2 spans per file (`load_file` and `load_file.stat`): 74 ns per file, 5% of a 1.5 ms warm read of 1 000 files.

My own earlier reading, that the spans explained 2.5 of 6.6 points and "about 4 were unexplained", was **dilution across two different bases**: the in-process run read a campaign written by `generate --dest` at about 2.9 to 3.5 ms per read, the cell reads the master copy at about 1.54 ms. The same 74 µs of span work is 2.5% of the first and 5% of the second. There is no unexplained residual: build overhead 0.6% (not different from 0 at this size) plus span work 5.0%.

**Ruling (coordinator, open to Eliott's veto).** The negative control is split in two:
- the build overhead (on_none against off) is held to the 3% line, and it passes (+0.62%);
- the span overhead is reported per path as hits x the measured open + close cost (36.2 ns), and P1 and P3 are corrected by it;
- the whole-build line stays reported as red (+5.8% to +6.6% on a warm read);
- the pilot reruns `tests/seams.rs` on each host to get on_none; no track-mask environment variable is added to `measure()`.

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

1. **The profile-on build is red against the 3% line, and the cost is span work, not the build.** Whole build +5.76% [5.24, 6.54] (the verifier) and +6.64% [4.9, 13.1] (mine, noisier); the build with every track off costs +0.62% [-0.33, 1.04]; the span work is +5.04% [4.37, 5.56], 37 ns x 2 spans per file on a warm read. The line is not met for the whole profile build and is not claimed. The spans to look at are `load_file` and `load_file.stat`, 1 000 each per warm read at 1 000 files.
2. **`load_file.rev` is not under 1 µs** (2.5 µs per hit, 70x the open + close cost). The stages under 20x the cost that have a block of their own: `entries.build.comments`, `run.check_whole`, `load_file.digest`, `entries.build.file_diags`. Each is a block per call, not per file, except `load_file.digest`, which is per read file.
3. **`ceiling.digest` is a bench-side span** (`cells/ceilings.rs`), not an engine stage; `check_stage_sites` accepts it through an allowlist read from the `span!` sites of `crates/rdm-bench/src`, and nothing the engine lacks. The coordinator is updating `dictionary.stages.json` to say so.
4. **`apply_plan.intent` has two sites, so its row has `file` and `line` `NA`**; rows are summed by (stage, track).
5. **`run_battery` returns no rows on profile-on data**: the SQ cells are `build_profile = off` rows, so the analysis check needs the off matrix, at two sizes or more of a build-off path. `check_inputs` names a missing window cell (for `throughput.csv`) and a missing second size.
6. **For the pilot:** a write cell reuses its operation ids, so a second cell on the same campaign fails with `op_id_reused`; `rdm-bench generate --dest` leaves its newest files younger than the cache's 2 s window, so a warm cell needs a 3 s wait first (the master path does it); both build matrices need distinct `--run-id` values to merge, and the pilot's data directory per host holds both builds.
7. **The profile-off `stages.csv` fails the contract on its own** ("outcome `exclusive_ns` is entirely missing"): it does not on a directory holding both builds, which is what a host's data is. Not a defect.
8. **The harness's own span rows (`harness.writer_lock_wait`) are written in the profile-off build too**; `check_off` allows them and nothing else.
9. **The desktop, not the gate bound, limited the timing.** The Mac idled at load 1.3 to 3 (WindowServer, an aerial wallpaper extension, CrowdStrike, none of them builds). Each timed step started below 1.5; the matrix's own gate excluded runs (`load_gate`) when it rose, which makes a matrix slow. The negative control's interval is wide because of it.
10. **Pilot data do not exist before this leaf**: `seams.py` takes `--data`, and the pilot reruns it on the pilot data (a finding against R01, which lists "pilot data" among its checks).
11. **Fidelity note, a 2x gap.** A campaign written by `generate --dest` reads at about 2.9 ms (3.47 ms in `overhead_by_track`), the master copy of the same shape at 1.54 ms; the mechanism is unknown. Any comparison across the two is off by about 2x on the base; this is what diluted the span share in my first reading.
12. **Duplication, named and left in place.** The quiet gate is implemented three times: `seams.py` (`wait_quiet`), `tests/seams.rs` (`quiet`) and `matrix.rs` (`load_gate`). The matrix gate reads the load only; the other two also look for other `cargo` and `rustc` processes. They are left as they are.
13. **`check_units` skips window cells**: a window cell (`window_ns` set) runs its readers, and a `_w1` writer, together for a fixed window; the dictionary writes no `harness.over_coverage` row for it and R01 limits wall-time closure to single-thread runs, so its stage rows do not add up to the wall the way a single loop's do. `check_calls` compares `load_file.stat` hits with the `stat` calls of runs that wrote nothing: a write's `write_through` stats published files outside any `load_file`.
