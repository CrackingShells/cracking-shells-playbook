# bench_cells: leaf report (Steps 2 to 5)

`rdm-bench` measures all 45 paths of R01 Part 1 as rows of one table behind the `Cell` trait, through `CountingFs`; runs
them as a load-gated, seeded, randomized matrix of one child process per run on mtime-preserving run copies; writes
`runs.csv`, `stages.csv` and `throughput.csv`; and `check_coverage.py` sees a missing cell. The design is
`00-design.md`; this report is what was built, what was attacked, what it costs and what the consumers must know.

| Step | Commit | What |
|:--|:--|:--|
| 1 | `5f92a1d` | design note |
| 2 | `0f3229e` | `CountingFs`, with its planted `stat` delay |
| 3 | `b4781ef` | the table of 45 rows, the runner, the run copy |
| 4 | `482862e`, `c6f6fb7` | the matrix, the gate, the CSV mappings; then the `over_coverage` row |
| 5 | `c0b07de`, `fbedfe5`, `8703bfe`, `8f465af` | `check_coverage.py`, G6 end to end, two tests that closed holes the mutants found, `copy_ns`, the report |
| merge | `6649474`, `ab550f3` | the generator's fixes (head `99636fa`: per-key lock, `make_writable`, a `masters/<name>.hash` sidecar checked on reuse, a line-ending-independent `generator_sha`), then its test fix `d083a5f`, stacked |

Tests (`cargo test -p rdm-bench --locked`): 15 in `tests/cells.rs` (about 115 s in debug), 24 unit tests of the bin (25 with
`--features profile`; 4 of the 24 came with the generator's fixes). `tests/generator.rs` is the generator leaf's: 19 tests, all green
on the merged tree since its fix `d083a5f` (see Findings, "The generator's own test"). The whole suite exits 0. Every run of the suite leaves nothing behind: test homes restore the write bit of their
read-only masters before deleting them.

## Mutants G6

Each mutant is a temporary patch to one file, applied on `fbedfe5`, run against the tests that should see it, and reverted
with `git checkout -- <file>`; none was committed (the tree was clean after each, checked). The runner is a script
outside the repository; the names below are the tests that went red.

| Mutant | File | Failing test (all red unless noted) |
|:--|:--|:--|
| a cell dropped from `registry()` (`tree_rev`) | `cells/mod.rs` | `registry_names_equal_cells_expected`; `check_coverage_fails_on_each_thing_it_is_for` (its matrix cannot run the cell) |
| an exclusion row with an empty reason | `matrix.rs` | `small_matrix_is_complete_and_conforms` (`check_coverage.py`: "an exclusion without a reason"); `every_run_is_a_row_and_every_kept_row_held_its_signature` |
| a `runs.csv` column in the wrong unit (`wall_ns` times 10^6) | `matrix.rs` | `small_matrix_is_complete_and_conforms` (`study_contract.py check`: out of the dictionary's range) |
| a `runs.csv` column missing (`page_faults`) | `csv.rs` | `csv::tests::headers_equal_the_dictionaries` |
| an undeclared missing code (`N/A` for `NA`) | `csv.rs` | `small_matrix_is_complete_and_conforms` (contract check) |
| a run copy that resets mtimes | `matrix.rs` | `run_copy_preserves_mtimes`. **Not** `every_run_is_a_row...`: see Findings, "A copy that resets mtimes" |
| a second `fs.stat` inside the engine's `load_file` (engine patch, never committed) | `rdm-engine/src/cache.rs` | `every_run_is_a_row_and_every_kept_row_held_its_signature`: the warm read shows `2 x files` stats, the run is excluded `signature_mismatch`, the matrix exits non-zero |
| Windows without its workspace pass: the checker's windows block removed | `check_coverage.py` | `a_windows_host_needs_both_of_its_passes` |
| a gate that opens at its limit (`<=` for `<`), in the matrix | `matrix.rs` | `matrix::tests::each_gate_opens_below_its_limit_only` |
| the same off-by-one in the checker | `check_coverage.py` | `check_coverage_fails_on_each_thing_it_is_for` |
| the seeded shuffle not applied in `run_matrix` | `matrix.rs` | `every_run_is_a_row...` (the order is the grid's). **Survived the first version**: only the `shuffle` function was tested, not its call; the test now compares the written order with the grid's |
| `CountingFs`: `stat` not counted | `countingfs.rs` | `counting_fs_counts_each_method`, `counting_fs_counts_the_stores_calls_through_options_fs`, `counts_are_exact_across_threads`, `planted_stat_delay_equals_stat_calls`, `planted_stat_delay_stays_on_stat` |
| `CountingFs`: bytes of `read` not summed | `countingfs.rs` | `counting_fs_counts_each_method` |
| `CountingFs`: planted delay not applied | `countingfs.rs` | `planted_stat_delay_equals_stat_calls`, `planted_stat_delay_stays_on_stat` |
| `CountingFs`: planted delay outside the timed section | `countingfs.rs` | the same two |
| `CountingFs`: a failed call not counted | `countingfs.rs` | `counting_fs_counts_each_method`, `counting_fs_counts_the_stores_calls_through_options_fs` |
| `CountingFs`: `reset` forgets `stat` | `countingfs.rs` | `counting_fs_counts_the_stores_calls_through_options_fs` |
| `CountingFs`: the planted delay leaks onto `read` | `countingfs.rs` | `planted_stat_delay_stays_on_stat`. **It survived Step 2**, whose two tests look at `stat` only; the new test plants 20 ms, so a leak onto any other call (a few hundred microseconds each) cannot hide in noise and a loaded machine cannot fake one (24 other calls must cost under 15 ms together) |

`check_coverage_fails_on_each_thing_it_is_for` also shows the checker red, one row edited at a time on a real matrix's
output and each time with the unedited data passing first, for: an absent cell, a blank reason, a load at the Mac's gate
(1.5; 1.49 passes), a load that could not be read on a gated host, a kept row whose `signature_ok` is 0, and bic-msi's
CPU gate (9.9 passes, 10.0 fails).

## Hot loop cost

**Conditions, stated plainly.** The Mac was **not quiet**: its load average was 8 to 10 on 12 cores, from other sessions,
before, during and after (the load gate that the matrix applies would have refused every one of these). Release build,
profile off, `cell` with warm-up 3 and k 20, the largest cheap masters: **5 000 nodes fresh (10 000 files)** and
**500 nodes aged (6 500 files)**; never aged above 500, never 16 000 × 10 (208 000 files). Figures at 208 000 files are
the per-file slope times 208 000, not a measurement; the two sizes agree within about 25%.

| Quantity | 500 × 10 (6 500 files) | 5 000 × 1 (10 000 files) | Per file | At 208 000 files (extrapolated) |
|:--|:--|:--|:--|:--|
| warm read, median | 16.9 ms | 31.9 ms | 2.6 to 3.2 us | **0.54 to 0.66 s** (design estimate 0.25 to 0.6) |
| single-node read, `tree_rev` | 18.5, 15.6 ms | 28.5, 27.8 ms | 2.4 to 2.9 us | 0.5 to 0.6 s |
| `diagnostics()` | 19.0 ms | 45.6 ms | 2.9 to 4.6 us | 0.6 to 0.95 s |
| warm read after one change | 42.0 ms | 87.1 ms | 6.5 to 8.7 us | 1.3 to 1.8 s |
| cold open | 196.5 ms | 576.7 ms (p95 1.16 s) | 30 to 58 us | 6 to 12 s |
| `replace`, `Process` tier | 23.3 ms | 46.4 ms | 3.6 to 4.6 us | 0.75 to 0.97 s |
| `comment`, `Fsync` tier | 26.1 ms | 32.8 ms | 3.3 to 4 us | 0.7 to 0.8 s |
| `ceiling_list_only` (3 lists) | 3.2 ms | 4.2 ms | | |
| `ceiling_list_stat_nodes` | 0.73 ms (500 stats) | 7.3 ms (5 000 stats) | 1.45 us a stat | |
| run copy, `set_modified` | 0.70 to 1.04 s | 1.15 to 1.44 s | **111 to 118 us** | **23 to 25 s** (design estimate 6 to 10 s) |
| peak resident size of a warm handle | 35 MB | 59 MB | 5.4 to 5.9 KB | **1.1 to 1.2 GB** (after one change 1.9 GB; cold open 2.9 to 3.1 GB) |
| master generation (one time per key) | 32.7 s | 82.8 s | 5 to 8 ms | 17 to 29 min |

- **What the time is.** In the warm read at 5 000 × 1, 76% of the 665 ms the loop measured is inside `Fs` calls: 385 ms
  in 200 000 `stat`s (1.9 us each as `CountingFs` times them, which includes the cost of timing) and 123 ms in 60
  `list_dir`s (2 ms each). The read is dominated by `stat`, which is what SQ1 and SQ2 test.
- **The loop's own cost.** Two `Instant::now()` per iteration and one `black_box`: **36 ns** per iteration against 16.9 ms
  or more, about 2 x 10^-6 of the least iteration. It does not matter.
- **`CountingFs`.** Two timer reads and three relaxed `fetch_add`s per call: **32 to 52 ns on a 1.36 to 1.38 us `stat`
  (2.3 and 3.8% in two runs of 700 000 calls each, alternating with a bare `RealFs`)**. It is the same in both builds, so
  it cancels in the negative control and in the slopes, but it is at the 3% that `00-design.md` set as the line for an
  `armed` flag. I did not build the flag: the cancellation is the argument, and the flag costs a relaxed load per call
  of its own. If a verifier reads 3.8% as over the line, the flag is a one-field change to `CountingFs`.
- **Matrix cost on the Mac, n = 10.** With these slopes (copy 118 us per file, open and settle 45 us per file, the cell
  at its measured cost), the 178 rows of the Mac's grid take about 50 minutes per pass and **about 8 hours for n = 10**
  (about 4.6 h profile off, 3.7 h profile on), of which the run copies are about **4 hours**. The design note said about
  5 hours with a copy of 8 s at 16 000 × 10; the copy is 3 times slower than I estimated. Both numbers come from a loaded
  machine; a quiet one may be faster, and a re-measure on one is cheap (`cell --nodes 5000 --history 1` prints
  `copy_ns`). If the copy is the cost to cut, `clonefile` is the option the design note kept: it is a different
  `copy_method` on APFS only, with its own mtime test, and the coordinator's call.
- **Memory at 16 000 × 10.** About 1.2 GB per warm handle. The Mac has 36 GB, so the gate's limit (70%) is 25.7 GB:
  `conc_procs_p30_w*` (31 handles with the writer) is refused with the reason `memory`; `p16` (17 handles, about 20 GB)
  runs. This is an estimate from the peak of a smaller campaign; the gate itself measures the parent's peak at run time.

## Reuse

| Reused | Where |
|:--|:--|
| the `Fs` trait and `Options.fs` / `Options.durability` | `CountingFs` implements the trait; every cell injects it through the store's options and picks the tier of a write |
| the `RecordingFs` shape (test-support only, not linkable here) | the pattern: wrap, forward, record |
| `CachedCampaign` (the one public handle) | every read, write and concurrency cell |
| `codec::decode`, `rev::rev`, `rev::tree_rev` | the ceilings |
| `generate_master`, `master_path`, `Spec`, `Meta`, `SLUG`, `producer_header` (the generator leaf) | the matrix pre-generates each master once, takes `files` and `master_hash` from `Meta`, and checks that `generate_master` and `master_path` agree on where it is; cells open by `SLUG` and write with the generator's header; `generate --dest` calls `generate` |
| `ProfilerResults`, `ProfileBlock::mb_per_s` | mapped once in `csv.rs::span_rows`; `mb_per_s` of a span is `ProfileBlock::mb_per_s` of the summed block, as the dictionary says |
| `RunRow`, `StageRow`, `ThroughputRow`, their headers and the header test | kept; the headers are the contract and were not edited; `master_hash` and `copy_method` became `Option` for the dictionary's `NA` |
| the dictionaries and `cells_expected.csv` | embedded by `include_str!` (the grid); read by the tests |

Written because nothing existed: `CountingFs`, the table, the run copy (`set_modified`), the gate, the seeded order, the
child driver, the report parser. A 5-line FNV-1a of the host name duplicates the generator's private `Fnv1a` (`generator.rs`
is not mine to edit); SplitMix64 is specified in `matrix.rs` because the order is recorded and must repeat on three OSes.

## Findings

Nothing below was fixed by editing a file I do not own. **For the run leaves, first:** every matrix call must pass
`--filesystem` and `--av-state`, and `--run-location` on CI, with `--origin real` for a real run; their defaults are
`unknown`, `na`, `default` and `pilot`, so a call that forgets them writes rows that say so. `--gate-limit` is for
testing the gate and must not appear on a real run (the checker reads the host's own gate regardless).

### Spec defects and gaps

| Id | Finding |
|:--|:--|
| S1 | A warm read is **3 lists**, `files` stats and 0 reads, not "1 list": `revalidate` runs `sync_kind` once per record directory. R01's example and the leaf's gate say 1. The signature asserts 3; a verifier should expect it. |
| C1 | The scaffold looped `SIZES x HISTORIES` over every cell; `cells_expected.csv` is not a cross product (ceilings at 16 000 on the profile build only, writes at 1.6k and 16k, concurrency at 16k x 10x profile off). The matrix reads the CSV. |
| C2 | R01 Part 1 and the leaf's gate list a **racy** warm read; the 45 names have none. Not built. A touch-only variant is a one-field change to the after-change action if `warm_read_racy` is added to the contract. |
| C3 | `signature_ok` is "NA when excluded"; a mismatch is an excluded row with `exclusion_reason signature_mismatch` and `signature_ok 0`. `check_coverage.py` accepts it, and the matrix then exits non-zero. |
| C4 | Not specified, so chosen (each a field of the row or a constant): CI hosts recorded and not gated; 20 attempts of 30 s at the gate; the writer's rate and tier in `_w1` (one `comment()` a second at `Fsync`); the window (35 s, the first 5 discarded); `warmup` and `k` per cell with a 30 s budget (at least 5 timed iterations). |
| C5 | A cell that has rows but none kept (only `load_gate` exclusions, for one) satisfies the leaf's coverage rule. `check_coverage.py` warns, on stderr, for a cell with no kept row and no `ci_budget` skip; it does not fail. |
| C6 | The `Cell` trait grew additively: `def()`, `arm()`, `probe()`, `series()`, `set_window_s()`; `registry()` and `CountingFs::with_stat_delay` keep their signatures. |

### Engine entry points and the frozen `Cargo.toml`

| Id | Finding |
|:--|:--|
| E1 | `ceiling_read_no_revalidate`: `read()` always revalidates and there is no accessor for the store without it. The cell is a **quotient**: 100 000 lookups of the already-open store in one iteration, `k` in `runs.csv` is outer iterations times 100 000, and the time is per lookup. An accessor would make it a sample. |
| E2 | `ceiling_digest`: `cache::digest` is `pub(crate)`. The cell is **Unsupported** (below); a 3-line copy would silently diverge. Needs `pub`, hidden is fine. |
| E3 | The three record directory names are `pub(crate)`; `cells/read.rs` holds them as literals, fixed by the on-disk format, and a test holds them to the directories of a generated campaign. |
| D1 | `ceiling_decode_typed` needs `serde_json` as a normal dependency of `rdm-bench` (it is a dev-dependency). The cell is **Unsupported**. |
| B1 | The Windows `filesystem` (`GetVolumeInformationW`) and free memory need `windows-sys` features that are not in the frozen `Cargo.toml`: `--filesystem` is a flag and Windows has **no memory gate** (`physical_memory_bytes` is `None` there). |

**The Unsupported cells (D1, E2).** `ceiling_decode_typed` and `ceiling_digest` run no measurement. Each of their rows
(at 16 000 x 1 and 16 000 x 10 on the profile build, so four rows a host and `--runs` repeats of each) is an excluded row
with `exclusion_reason` `unsupported: <the reason>`, written after one real attempt per size. A consumer must not expect a
value in these cells until D1 and E2 are resolved; `check_coverage.py` warns about them.

### Resources and structure

| Id | Finding |
|:--|:--|
| R1 | Memory: a process count that needs more than 70% of physical memory is refused, as an excluded row with a reason starting `memory`, instead of swapping a shared machine. About 1.2 GB per handle at 208 000 files, so on this 36 GB Mac `conc_procs_p30_*` at 16 000 x 10 is refused and `p16` runs (Hot loop cost). |
| F1 | The crate has no `lib.rs`: the tests drive the built binary and `#[path]`-include only `countingfs.rs`. A lib would let the redesign's rerun of the bench use `registry()` and `measure()` directly. Recommended, not done (Cargo.toml and the module layout are not mine to restructure). |
| Copy cost | The run copy costs 111 to 118 us a file, 23 to 25 s at 208 000 files, a third of the measured matrix time (Hot loop cost). |
| A copy that resets mtimes | The design note predicted that the warm signature would then show reads. It does not: `prepare` settles the handle (reads until a read makes none, at most 10 times 0.5 s), which absorbs the 2 s racy window. The mutant is caught by `run_copy_preserves_mtimes`, which compares mtimes to the nanosecond, and costs about 2 s of settle per run. The fidelity the copy gives is the same state on every host, not a different measurement. |
| Cleanup | A matrix killed in the middle leaves a run copy under `runs/` and no way to resume; the rows already written stay. Nothing deletes `runs/` of a dead run: `rm -rf` of `$RDM_BENCH_HOME/runs`. A killed `generate` used to leave a read-only `.tmp-*` in `masters/` that the generator refused to remove; since `99636fa` it removes it (`make_writable`, tested by the generator). |
| The generator's own test | At `99636fa`, 3 tests of `tests/generator.rs` (`generated_campaign_opens_cold_with_no_diagnostics`, `master_hash_is_recomputed_from_the_files`, `brute_force_recount_matches_the_cell`) failed on their helper's assertion "exactly one master": the `masters/<name>.hash` sidecar is a second entry of `masters/`. **Fixed upstream by `d083a5f`** (the tests find the master by name), merged in `ab550f3`. |
| Master names | A master is `masters/n<nodes>-h<history>-s<seed>-g<generator_sha>` with a sidecar `<name>.hash`. Nothing of mine hard-codes a name: the matrix and `cell` take the path and `Meta` from `generate_master`, the matrix checks it against `master_path`, and the tests read the path `generate` prints. |
| Contract check on CI | `small_matrix_is_complete_and_conforms` runs `study_contract.py check` when it finds the script (`STUDY_CONTRACT_PY`, else the `designing-tests` plugin cache). CI has neither the script nor `uv` on the test job, so there the step is skipped, and the rest of the test (the matrix and `check_coverage.py`, run with `python`) still runs. `RDM_REQUIRE_CONTRACT_CHECK=1` makes a missing script a failure. Vendoring the script is the coordinator's decision. |

### What the contract's columns hold (the dictionary notes)

- **`unattributed` is one column, `inclusive_ns`.** Its row has `kind unattributed`, `hits` 0 and NA elsewhere. Its value is
  `wall_ns` less the exclusive time of every span (profile build), or less the time in system calls (profile off), **not**
  clamped silently: the dictionary bounds `inclusive_ns` below at 0, so a remainder under 0 (spans that cover more than the
  wall: a nested span counted twice, or threads that ran together) is written 0 and its size is in a row `kind span`,
  `stage harness.over_coverage`, `hits` 1, `inclusive_ns` = `exclusive_ns` = the amount. The closure control reads that row;
  it exists only for a run that over-covers. The threads cells over-cover by construction (their spans add up across
  threads), so closure is a single-thread check.
- **Profile-off rows.** `stages.csv` has the `syscall` rows (calls, time, bytes) and the `unattributed` row in **both**
  builds; `span` rows only in the profile build. A profile-off run has no spans to take away from its wall.
- **`mb_per_s` of a syscall row is NA**: the dictionary says `ProfileBlock::mb_per_s` computes it once, and the parent
  process holds no block. Span rows carry it.
- **The writer's lock wait** (`conc_threads_*_w1`) has no column in the contract: it is a `span` row, `stage
  harness.writer_lock_wait`, no track, file or line, `hits` the times the writer got the lock, `inclusive_ns` =
  `exclusive_ns` the time it waited. The cell also prints `writer_wait_ns` and `writer_locks`.
- **Throughput seconds.** `throughput.csv` holds the seconds of the measurement window, from 0, after the first fifth
  (5 of 35) was dropped; `window_ns` and `reads_completed` cover the same seconds; `k` of a window row is 0, its
  `median_ns` and `p95_ns` are NA.
- **Host facts.** `rustc` and `harness_sha` come from `RDM_BENCH_RUSTC` and `RDM_BENCH_SHA` when the build step sets them
  (the toolchain that runs the bench need not be the one that built it), else `rustc --version` and `git rev-parse`;
  `unknown` if neither. `cpu` from `sysctl`, `/proc/cpuinfo` or `PROCESSOR_IDENTIFIER`.

### The writer lock: a plain mutex, and what it shows

The thread cells share one `CachedCampaign` behind a plain `std::sync::Mutex`, as the engine documents a server would
(`CachedCampaign::read` says "a server shares the handle behind a mutex"); the repository has no other consumer. An
earlier version of mine let the readers yield to a waiting writer; that was a policy the product does not have and it made
`_w1` an upper bound for readers, so it was removed (it is not in the matrix). With the plain lock the writer **starves**:
at 160 nodes aged, 4 and 16 reader threads and one writer, the writer completed **0 writes in 6 s** and waited 6.01 s, the
whole window, for the lock; it gets it when the readers stop. Both are recorded per `_w1` run: the writes per second in
`throughput.csv` (all 0) and the wait in `stages.csv`. That starvation is a fact about S2/S13, the single mutex, and it is
the reason the writer's wait is recorded rather than the writes alone. A verifier should attack the claim that the
reads/s of a `_w1` cell are measured with a writer that really did not run.

### The four analysis items, and the rest

1. **Windows twice.** `check_coverage.py --host windows` requires, for every expected cell, a row for both
   `run_location` `runner_temp` and `workspace`, and rejects a pass anywhere else; tested on a matrix run twice
   (`a_windows_host_needs_both_of_its_passes`) and by the mutant above.
2. **`signature_ok` is 1 for every kept row**, in the matrix (a mismatch is excluded) and in the checker; tested
   (`every_run_is_a_row_and_every_kept_row_held_its_signature`, `check_coverage_fails_on_each_thing_it_is_for`).
3. **Profile-off runs write syscall rows** (above).
4. **`unattributed` has the single column `inclusive_ns`** (above).

`generate --dest DIR` writes a plain campaign of one's own, never inside `masters/` (refused, tested). The seeded order:
SplitMix64 from `SEED` xor FNV-1a of the host, one shuffle of every run of the host, `order_index` its position; the
masters are generated first, so no generation falls between two measurements. The generator's fix commits are merged
(`6649474`). The product code removes only run copies, which are writable, so it has no use for `make_writable`. `tests/cells.rs`
keeps one small copy of it for its test homes: including `generator.rs` in a second test crate makes five of its items dead
code there, and `allow(dead_code)` is barred by the hygiene gate.
