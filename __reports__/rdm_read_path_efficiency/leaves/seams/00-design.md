# seams: design note

Leaf `seams` of `rdm-read-path`, Step 1. Question (R01, Part 3): which checks run in `seams.py`, and which already belong to a guard, so none is written twice. Paths are under `crates/` unless a prefix says otherwise; line numbers are at `c92a067`.

## 1. What exists and is reused (colgrep hits)

| Piece | Where | Used for |
|:--|:--|:--|
| `CountingFs::with_stat_delay`, `CountingFs::stat` | `rdm-bench/src/countingfs.rs:152`, `:257` (guards `tests/cells.rs:159`, `:180`: count equals calls, delay stays on `stat`) | the planted delay of G3 and the positive control; Step 2 drives it through the real engine |
| `check_coverage.py` (`check_coverage` :115, `declared_skip` :97, `main` :179) | `rdm-bench/study/` | called as it is by `seams.py`; never re-implemented |
| `study_contract.py` | not in the repo: the `designing-tests` plugin cache, found by `study_contract()` (`tests/cells.rs:930`: `STUDY_CONTRACT_PY`, else `~/.claude/plugins/cache/*/designing-tests/*/skills/designing-tests/scripts/`); manifest by `write_manifest` (`:953`) | called as it is; `seams.py` re-states the 10-line locator in Python and takes `--contract` |
| `run_battery` | `rdm-bench/analysis/rdm_analysis/battery.py:435`, loader `load.load_dataset` | the "analysis runs" check, at small B |
| G3 unit part, G4 | `stichotrope-rs/tests/registry.rs:1`, `overflow.rs:1`; `closure.rs:1` | not touched; Step 2 only adds the engine-and-fake-`Fs` half |
| G2 | `rdm-engine/tests/*.rs` with `--features profile`; the site list `rdm-engine/src/span_sites.rs` (`EXPECTED`, tests `:133`, `:157`) | `seams.py` reads `EXPECTED` from this one place |
| G5, G6 | `rdm-bench/tests/generator.rs:1`; `tests/cells.rs:903` (`small_matrix_is_complete_and_conforms` :995, `check_coverage_fails_on_each_thing_it_is_for` :1104) | the recipe for a small matrix and its contract check |
| `control_overhead`, `control_planted_stat`, `control_closure` | `rdm-bench/src/cells/controls.rs:1` | the three control cells; `warm_read_nochange` under another name |
| `matrix --skip/--reason`, `--cells GRID` | `rdm-bench/src/matrix.rs:45` (`MatrixArgs`), `:870` (`selected`) | the small matrix is `matrix` on a grid of our own |
| `figures.TODAY` | `rdm-bench/analysis/rdm_analysis/figures.py:45` | checked against the ceiling cells (section 6) |

## 2. The seven checks and the three controls against their guard

| Check or control | Already guarded by | Written here |
|:--|:--|:--|
| 1. macro and track names resolve in both crates | the profile build compiles (macro, `CALL/IO/COMPUTE`); `span_sites_cover_the_stage_list`, `every_span_in_the_files_is_on_the_list` (static, both directions) | only the data side, folded into 2: the data's `track` number equals the `EXPECTED` track's number in `span.rs` (`check_names`) |
| 2. every stage in `stages.csv` has a site (or is a `CountingFs` row) | nothing on real data: the simulator's names are placeholders. `span_sites` is static, and cannot see a name in data | `check_stage_sites`: each (stage, track) of a span row is in `EXPECTED`; each `syscall` row is an `Fs` method; `unattributed` and the two `harness.*` rows are the dictionary's own. Sums by (stage, track), never one row per name |
| 3. `CountingFs` counts equal the planted delay's calls | the unit pair `cells.rs:159`/`:180`; each cell's signature (`signature_ok`) | the joint: in `seams.rs`, `CountingFs` `stat` calls equal the `load_file.stat` hits, and the delay appears as calls x delay. Not a `seams.py` check |
| 4. the unit is ns throughout | `study_contract.py` checks `units` and range, and a value in µs is in range | `check_units`: on a single-thread profile-on run the widest span's inclusive time is within [0.5, 1.05] of `profile_wall_ns`, and the exclusive times plus `unattributed` equal the wall. A value off by 10^3 fails it |
| 5. `take()` maps into the contract's shape | `stichotrope-rs` `take()` tests; `study_contract.py` (columns, types, missing codes) | `check_take_shape`, semantic only: one row per (run, stage, track, file, line); `<overflow>` rows carry `NA` file and line; exclusive <= inclusive; min <= max; `mb_per_s` is `NA` exactly when `bytes` is. Columns and types stay with the contract |
| 6. the data pass `check` and `check_coverage.py` | G6 itself | `check_data` calls both as subprocesses and relays their verdict (`--allow-unsupported` passes through; no call of ours uses it since `cells_ceilings` merged) |
| 7. the analysis runs on the data | `analysis_battery` tests, on simulations | `check_analysis_runs`: `load_dataset` then `run_battery` at B = 200, on the profile-off data (the SQ cells are the off build's); it asserts that it runs and returns rows, not what they say |
| Positive control | `control_planted_stat` cell; unit pair above | `seams.rs` `positive_control_recovers_the_planted_delay`: +50 µs per `stat` = +50 µs x files in `load_file.stat`, within 5% |
| Closure control | `closure.rs` (G4); `harness.over_coverage` row | `seams.rs` `closure_control_sums_to_the_root`: single thread, per thread, within 5% |
| Negative control | the cell exists; +5.4% seen once by `bench_cells` | `seams.py --negative-control` (section 4) |

Also in `seams.rs` (Step 2): `planted_stat_delay_lands_in_load_file_stat` (160 and 320 aged nodes: the delta in `load_file.stat`'s exclusive time per call is the delay within 5% at both sizes, and no other block moves) and `every_listed_stage_has_a_block` (the runtime twin of `span_sites`: after a real read, write and lock, every `EXPECTED` name is in `take()`). The static test cannot see a block that compiles but never opens.

The three `seams.py` mutants: a stage with no site goes red in `check_stage_sites`; a µs duration in `check_units`; a missing column in `study_contract.py`, reached through `check_data`, which is the point of not writing a second validator.

## 3. The small Mac matrix

`rdm-bench matrix --host mac --origin pilot --cells <grid> --runs 5 --warmup 2 --k 10 --window-s 1`, one profile-on binary and one profile-off, each in its own scratchpad target dir (`cargo build --release -p rdm-bench [--features profile]`); each binary has its own grid (`check_coverage.py` keys on `build_profile`), a CSV of `cells_expected.csv`'s form, kept in the scratchpad and printed in the leaf report. Outputs: `matrix_on/` and `matrix_off/`, each with `runs.csv`, `stages.csv`, `throughput.csv`. `seams.py --data matrix_on [--data-off matrix_off]`.

| Binary | Rows |
|:--|:--|
| on | `cold_open`, `warm_read_nochange` at 160, 500, 1600 x history 1 (three sizes, so the analysis has a slope); at 160 x 1: `single_node_read`, `tree_rev`, `diagnostics`, the three controls, the eight ceilings, `write_comment_process`, `write_comment_fsync`, `write_replace_process`, `write_create_process`, `conc_threads_t4_w1` (25 rows) |
| off | `cold_open`, `warm_read_nochange` at 160, 500, 1600 x 1 and `control_overhead` at 160 x 1 (7 rows): `--data-off` checks that profile-off runs carry `syscall` rows and no `span` rows, that their `syscall` hits per iteration equal the profile-on run's for the same cell, and runs the contract, coverage and the analysis on them |

Run time: 25 rows x 5 runs and 7 x 5, each one process of a few seconds; a debug-build trial of 5 rows x 2 runs took 10 s, the release matrix took 9.7 minutes for the 125 profile-on jobs (measured), 1.5 to 2 minutes for the 40 profile-off jobs, excluding the wait for a quiet machine. Disk: a release `rdm-bench` with deps is below 1 GB per binary (to be measured with `du` after the first build); `df -h /System/Volumes/Data` is read before building (167 GiB free now). Both target dirs, the matrices and the masters are deleted at the end of Step 4 and listed in the report.

## 4. The negative control

- **Cell and size:** `control_overhead` (a warm read) at 500 x history 1, where `bench_cells` measured +5.4% (3.9 to 6.7% per pair); a second size, 1600, shows whether the cost is per file.
- **Design:** the two builds, the same cell, alternating order ABBA so drift cancels, each member a fresh `rdm-bench cell --nodes 500 --history 1` process (its own run copy). Start with 12 pairs, add up to 40 only while the verdict is undecided.
- **Statistic:** per pair, `on / off` of the cell's `median_ns`; the overhead is the median of the pair ratios minus 1, with a 95% percentile bootstrap interval over pairs (10 000 resamples, fixed seed, standard library). The whole-process wall time is reported beside it, not instead.
- **Verdict:** PASS only if the upper bound is 3% or less (the claim is "at most 3%", so it must be shown, not just not refuted). RED, "over", if the lower bound exceeds 3%: this is the expected outcome on the Mac. RED, "undecided", if the interval straddles 3% at 40 pairs. The line is not moved.
- **What a red reports:** a finding, not a loosened line. From the profile-on run's own rows: spans per iteration (`hits` / iterations) for each (stage, track), times the open + close cost of section 5, as a share of the median; this names the spans that cost it. On a warm read the expected suspects are `load_file` and `load_file.stat` (2 spans per file) and `sync_kind`. The report states whether the prediction sums to the measured overhead.
- **Decided (coordinator):** the line is on the cell's `median_ns`; the whole-process wall ratio is reported beside it without a line.
- **Measured, not modelled (coordinator):** hits x open + close cost is only a cross-check. The ignored test `overhead_by_track` runs the same warm read in process on the profile-on build, in rounds that alternate direction, with the tracks switched through `stichotrope::set_track_enabled`: all on, track 0 only, all off. It reports the median ratio of each against all-off with a bootstrap interval over rounds, and the spans per read each track holds; the report names the track that carries the overhead, and the spans in it, from that.

## 5. Open + close cost

Ignored test `open_close_cost_ns` in `seams.rs`, release build, `--ignored --nocapture`: 11 batches of 1 000 000 guard pairs on one registered site (13 M in all, over the 1 M required), the guard and a `black_box` result inside the loop, and the same loop without the guard subtracted. It prints the median batch mean in ns, the minimum and the spread, for a flat site, for a site nested in another (a child's close touches its parent) and for one with `bytes`. Compared with the shortest stage of the small matrix: per-hit exclusive time of each (stage, track) from `matrix_on/stages.csv`, by a throwaway one-liner not committed. Any stage under 20 x the measured cost (about 0.9 µs at 44 ns) that has its own block is a finding; `load_file.rev` is the likely one. The Mac figure is reported in ns; dlb2 and bic-msi come from the pilot, which runs the same command, and the missing "per host" in R01 is reported as a finding against it.

## 6. Timing discipline

Every timed part (the negative control's pairs, the matrix, the `seams.rs` timed tests, `open_close_cost_ns`) first calls one gate: the 1-minute load (`os.getloadavg()[0]`; in Rust, `libc::getloadavg`, which `rdm-bench` already depends on) is below 1.5 **and** `ps -axo pid=,ppid=,comm=` shows no process whose command basename is `cargo` or `rustc` other than this process's own ancestors (the `cargo test` that runs the test is one; an exact basename match, not `pgrep -f`, which matches itself). If not quiet it waits 30 s and retries, 20 times (the matrix's own gate), then fails naming the load and the offending pids (the bound is 120 x 30 s, an hour, by the coordinator's ruling); it never runs timed and never passes silently. Builds finish before the first gate. Untimed work (the `seams.rs` counting tests, `seams.py` on data, the mutants) is done first and the timed parts last. In `seams.rs` the exact counts of `planted_stat_delay_lands_in_load_file_stat` are asserted before its gate, so a counting mutant is red without a quiet machine.

`figures.TODAY` is checked (Step 3, static, in `seams.py`): its keys are exactly the ceiling cells of `cells_expected.csv` and its values are cells of the grid; the two D ceilings are built now (`cells_ceilings` merged at abf5e8a) and map to `cold_open`. Whether each ceiling targets that path is read against `cells/ceilings.rs` and recorded in the report; a mismatch is reported to the coordinator, not edited.

## 7. Not built

No second contract validator (the `designing-tests` script) and no second coverage check; no CSV writer, profiler or engine change (a defect found in `profiler_crate`, `engine_spans` or `bench_cells` is reported); no data-level positive or closure control in `seams.py` (they are in-process, and the pilot reruns the controls on every host); no build of the pilot data (`seams.py` takes `--data`, the pilot re-runs it, and its absence before the pilot is a finding against R01's "pilot data"); no Linux, Windows or CI run; no per-host open + close figures here; (the per-track ablation is built, as `overhead_by_track`).
