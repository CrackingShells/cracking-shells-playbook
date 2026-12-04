# rdm read path: the measurement campaign

## Context

M1 merged to `main` (8a0abbd) with a known limit: every rdm read lists and `stat`s every file of the campaign,
history included, so a call costs the whole campaign rather than what it touches
(`__reports__/rdm_read_path_efficiency/`). M2a is gated on the read-path redesign landing on `main`; that gate
(A3) is still only on the unmerged branch `claude/m2-graph-engine-planning-3b76f7`. Eliott's rule is to measure
first, then let an architecture report choose the design from the numbers.

This plan covers the **measurement**: the study (designing-tests, science side), the instruments it needs
(designing-tests, software side), and the roadmap that holds both. The architecture report is the campaign's last
planned leaf. The redesign leaves are added by amendment once Eliott approves that report, and the study's battery
is then rerun on the redesigned store as its closing evidence.

**Decisions so far (Eliott, 2026-12-04):**
- **Option C is dropped.** It stored history as fewer, larger files; no part of the study measures it.
- **Load model:** up to 30 agents on one campaign, about 1 call/s each, campaigns up to 16 000 nodes with 10×
  history.
- **In-engine timing spans** sit behind a `profile` feature that is off by default and stays in the tree.
- **The notification probe (option B) runs from the start.**
- **Quiet baselines on three hosts.** GitHub runners add per-OS ratios and the effect of Windows Defender.

| Host | Machine | State on 2026-12-04 |
|:--|:--|:--|
| this Mac | M3 Pro, 12 cores, APFS | load about 3 |
| `ssh dlb2` | Linux, i9-10940X, 28 threads, ext4 SSD | load 0.1; **no Rust toolchain** |
| `ssh bic-msi` | Windows 11, i7-12700H, NTFS SSD | cargo installed under `%USERPROFILE%\.cargo\bin` but not on the ssh PATH; VS Build Tools 2022 present; **Defender real-time protection off** |

**Facts the exploration added or corrected:**
- The file digest in `load_file` is SipHash (`cache.rs:49`), not SHA-256. SHA-256 is used by `rev` only.
- The writer lock bypasses `Fs`: `lock.rs` calls `std::fs` directly.
- No benchmark code exists. The M1 probe was deleted, and its campaigns had 1 amendment per node and no comments.
- Every `create` writes an amendment, so a campaign made by a real producer has at least 1× history. The study's
  lower level is therefore 1×, not 0×.

---

## Part 1: The study (designing-tests, science procedure)

The skill's vocabulary is kept where it fits. Here the "units" are process runs, not subjects, and most questions
estimate a cost rather than test an effect. Those estimation questions are labelled as probes that feed the design
decision. One confirmatory battery is kept: the claim the redesign must eventually make.

### Research question and hypotheses

**RQ:** Does the cost of an rdm call follow what the call touches, rather than the campaign's size and history? And
where does the cost go today, so that the architecture report can choose among options A, B and D, alone or
combined?

**Statistical questions in the battery (the guard).** It is run on the baseline now, and again on the redesign
later, on the same data contract.

| SQ | Estimand (in words, with its unit) | H0 / H1 | Line it is read against (to be agreed with this plan) |
|:--|:--|:--|:--|
| SQ1 | *b*, the slope of log(single-node warm read latency) against log(campaign files), per OS and history level | **Non-inferiority.** H0: *b* ≥ 0.1. H1: *b* < 0.1 | *b* = 0.1: ten times the files costs at most 1.26 times the time |
| SQ2 | The same slope for a warm read with no change, and for a one-node replace | as SQ1 | as SQ1 |
| SQ3 | Reads/s that one campaign sustains with 30 concurrent readers, at 16k nodes and 10× history | **One-sided.** H0: below 300 reads/s. H1: at least 300 reads/s | 300 reads/s, i.e. 30 agents × 1 call/s × 10 headroom |

- **Baseline:** the expected pattern is "evidence against" on SQ1 to SQ3 (today *b* is about 1, and about 66
  reads/s were measured at 1.6k nodes).
- **Redesign:** the battery must reach "support" on every cell. One-sided tests are justified because a slope
  below the line in the other direction would be treated exactly like a pass.

**Probes (exploratory; their answers feed the architecture decision and confirm nothing):**

| Probe | Question | Decides |
|:--|:--|:--|
| P1 | Where does each path spend its time? Exclusive share of each stage: list, stat, open/read, digest, decode, rev, build, reverse index, op index, clone, plan, encode, intent, publish, fsync, dir sync, lock, tree_rev, diagnostics. Also system calls per operation and MB/s per stage | Which cost each option removes; a stage under 10% of a path at 16k is not a target |
| P2 | Cost of each kind of write by stage (create, replace, move, comment, delete_subtree of 10, batch of 10), at the `Process` and `Fsync` durability tiers | Whether S1 (the full clone), `tree_rev` and the double encode belong in the redesign |
| P3 | Ceilings for each option. **A:** list only, and list plus a stat of node files only. **B:** a read without revalidation. **D:** typed decode from bytes against decode through `Value`; `rev` with one encode against two; digest MB/s | The most each option could gain. An option is worth its cost at 2× or more on the path it targets |
| P4 | Reads/s against T threads on one handle and P processes with their own handles, T and P in {1, 4, 16, 30}, with and without one concurrent writer | Whether S2/S13 (the single mutex, the synchronous API, the sleep-poll lock) or I/O is the limit |
| P5 | Does any real actor rewrite an existing amendment or comment file under the same name? Tried: git merge, rebase, cherry-pick, checkout, stash, conflict resolution, a hand edit | Whether I10 may narrow to checking append-only records by name (option A) |
| P6 | Do FSEvents, inotify and ReadDirectoryChangesW report every change? Cases: `git checkout` bursts of 10, 1k and 16k files, rename-over, in-place edits, same-tick edits | Whether option B can replace the stat walk, and what its fallback must cover |
| P7 | The pilot: spread between runs, timer resolution per host, and the time to generate 16k nodes × 10× | The run count n, and whether CI runs the 16k × 10× cell |

**Pattern-of-outcomes table for the battery.** SQ1 and SQ2 use the 90% CI, as in non-inferiority; SQ3 uses the
lower one-sided 95% bound.

| Pattern | Meaning |
|:--|:--|
| Every SQ1 to SQ3 cell clears its line on all three OS | **Support:** a call costs what it touches (the redesign's closing claim) |
| Any cell's CI lies wholly on the wrong side of its line | **Evidence against** for that path and OS (today's expected result) |
| A CI straddles a line | **Inconclusive:** add runs at the n the pilot fixed. Never read as a pass |
| SQ1 and SQ2 support, SQ3 fails | Cost follows the touch, but the fleet is limited by the handle (S2/S13), not by I/O |

**Multiplicity.** The claim is a conjunction: every cell must clear its line. This is an intersection–union test,
so no alpha correction is needed, but power is sized for the conjunction. The probes are outside the family and
labelled exploratory wherever they appear.

### Test choices, alternatives and validity

| Use | Chosen | Alternatives ruled out, and why | Validity conditions and their evidence | Fallback |
|:--|:--|:--|:--|:--|
| Latency per cell | Median of the per-run medians, with a percentile bootstrap 95% CI that resamples runs (on CI, resamples dispatches as clusters) | Mean ± t-interval: OS jitter gives heavy right tails, and the mean answers "typical call" badly. Pooling iterations: they are not independent (pseudoreplication) | Independent runs: from the design (fresh process, fresh copy, randomized cell order, load gate). Coverage at n = 10 is checked by the known-truth run under heavy-tailed noise | BCa bootstrap, or more runs, if coverage falls below 93% |
| Slope *b* (SQ1, SQ2) | OLS of log(per-run median) on log(files) over **five** sizes (160, 500, 1.6k, 5k, 16k), with a cluster-bootstrap CI over runs | Theil–Sen: only 5 x-levels give few pairwise slopes. Three sizes: linearity could not be diagnosed | Linearity on the log-log scale: residual plot across the five sizes. Homoscedasticity is not needed by the bootstrap; it is checked by simulation | A piecewise fit, with the 16k-versus-1.6k ratio reported, if the residuals curve |
| Reads/s (SQ3) | Throughput per run (reads completed over a fixed window), with a lower one-sided bootstrap bound | Little's-law estimates from latency: contention invalidates the independence between requests | Steady state: the warm-up is discarded and checked from the per-second series | A longer window |
| Stage shares (P1) | Exclusive time per stage over the run's wall time, with a bootstrap CI | Inclusive times: nested spans double-count | Closure: exclusive times sum to the wall time within 5% (a control below) | Report the unattributed share as its own row |

### Protocol and cohort

- **Unit of replication:** one process run on a fresh copy of a master campaign. Iterations within a run are
  technical replicates: warm-up is discarded, then k iterations, summarised by median and p95.
- **Cells:** host or OS × size (5 levels) × history (*fresh*: 1 amendment per node and no comments; *aged*: 10
  amendments and 2 comments per node) × path. The paths are cold open, warm read (aged, racy, after one external
  change), single-node read, `diagnostics()`, `tree_rev`, the write kinds of P2, and the concurrency shapes of P4.
- **Cell order:** randomized per host. Each run records host, OS, filesystem, CPU, AV state, rustc, git SHA, load
  average and the cell.
- **Inclusion:**
  - Load gate: the 1-min load average must be below 1.5 on the Mac and below 1.0 on dlb2, and CPU below 10% on
    bic-msi.
  - A run that starts above the gate is excluded and rerun, and the exclusion is recorded as attrition.
  - The OS page cache is left warm, as agents meet it.
- **Windows Defender:** each CI Windows cell runs twice, in `RUNNER_TEMP` and in the workspace, with Defender's
  state recorded. bic-msi has real-time protection off, so it cannot test this.
- **Controls (kept and reported):**
  - Positive: a planted 50 µs per `stat` (through the `Fs` wrapper) must appear as +50 µs × files in the stat stage,
    within 5%.
  - Negative: a build with the profiler off against one with it on, on the same cell, must differ by 3% or less in
    wall time.
  - Closure: the exclusive times must sum to the wall time within 5%.
- **Known-truth run:** before any inference on real data (it gates the report, and runs at the pilot's spread
  alongside the matrix), the real analysis code runs on simulated datasets in the contract's
  shape.
  - Data: planted *b* = 1 and *b* = 0.05, a planted SQ3 throughput on each side of 300 reads/s, planted stage
    shares, and heavy-tailed noise at the pilot's spread.
  - Over 1 000 simulations it reports CI coverage and the rate of each outcome pattern, with their Monte Carlo
    errors.
  - It also runs one robustness case not generated by the fitted model: log-normal noise with run-level drift.

### Sample size and budget

- n is set from the pilot (P7). Sizing uses the **upper confidence limit** of the run-to-run spread, never the
  pilot's observed effect.
- **Target:** at 16k nodes, the CI half-width is at most 10% of the distance from the expected value to the nearest
  line. The minimum detectable slope at that n is reported with a sensitivity curve.
- **Starting point:** 10 runs per cell on each host, and 3 CI dispatches × 3 runs per OS.
- **Agreement:** the spread, the n and the minimum detectable effect are recorded with who agreed them (Eliott).
- **CI cells:** if generating 16k × 10× through the store exceeds the CI job budget, CI drops that cell and the
  hosts carry it. This is recorded as an evolution-log entry.

### Study contract, figures and evolution log

- **Data format:** the harness writes CSV datasets: `runs.csv` (one row per run × cell) and `stages.csv` (one row
  per run × cell × stage, plus system calls and bytes). The unit is `run_id`.
- **Data location:** a manifest and data dictionary in `crates/rdm-bench/study/`. Each dataset's `origin` is
  `simulated-null`, `simulated-effect`, `pilot` or `real`. `uv run <designing-tests>/scripts/study_contract.py
  check` must print `RESULT=OK` before any analysis runs. The redesign's datasets reuse the same ids, so `compare`
  can show they can be swapped.
- **Planned figures, rendered first on the simulations:**
  - log-log latency against files per path and OS, with the *b* = 0.1 reference slope drawn;
  - reads/s against T and P, with the 300 reads/s line;
  - stacked exclusive stage shares at 16k per path and OS;
  - the option ceilings (P3) beside today's cost.

  Every pre-specified cell is shown, nulls included.
- **Evolution log:** in the manifest. The first entry records the C ruling and 0× becoming 1×.

---

## Part 2: The instruments (designing-tests, software procedure)

### The profiler: `stichotrope-rs`, the Rust member of the CppProfiler / Stichotrope family

I propose porting the **design** of LittleCoinCoin/CppProfiler, aligned with its Python port
LittleCoinCoin/Stichotrope, rather than linking the C++ code. A mixed C++ target would cost a build system, and on
the M3 CppProfiler's timer measures the wrong thing (defect a below).

**Name and shape, ready for a later monorepo.** The crate is `crates/stichotrope-rs` (package `stichotrope-rs`, lib
`stichotrope`, so call sites read `stichotrope::block!`), `publish = false`, with **no dependencies** and nothing
rdm-specific in it. Its public names follow Stichotrope's (`block`, track index, `ProfileBlock`, `ProfileTrack`,
`ProfilerResults`, `set_track_name`, `set_track_enabled`), so moving it into a Stichotrope monorepo later is a
move, not a redesign. Whether and when to do that is your later call; nothing here depends on it.

**License.** The workspace is AGPL-3.0-or-later, Stichotrope is AGPL-3.0 and CppProfiler is MIT, so the port is
compatible both ways. The crate's README credits both projects as the design's origin.

**Feature map.** Studied in both sources with colgrep (`Profiler.hpp`, `Profiler.cpp`, `OSStatistics.cpp`,
`Tests/main.cpp`; `profiler.py`, `types.py`, `export.py`, the glossary and the thread-safety and benchmarking
reports).

| Feature | CppProfiler | Stichotrope (Python) | `stichotrope-rs` |
|:--|:--|:--|:--|
| **Off switch** | `PROFILER_ENABLED` unset: every `PROFILE_*` macro expands to nothing | Level 1: `set_global_enabled(False)` turns the decorator into the identity | Cargo feature. `rdm-engine` defines its own `span!` wrapper: with `profile` off it yields a zero-sized `NoSpan` whose methods are empty, so the call sites compile unchanged and the optional dependency is absent (G1) |
| **Runtime switches** | none | Level 2: `set_track_enabled(track, bool)`, thread-local. Level 3: `start()` / `stop()` per instance | Level 2 kept as one process-wide atomic bit mask, read with one relaxed load at each open, so the negative control can switch the fine-grained tracks off without a rebuild. Level 3 becomes `reset()` / `take()` on the single profiler |
| **Opening and closing** | RAII `ProfileBlock`: the constructor calls `OpenBlock`, which stores `start`, adds 1 to `hitCount` and adds the byte count *in the slot*; the destructor calls `CloseBlock`, which adds `now − start` to the slot and to the track | Decorator (`@profiler.track`) or context manager (`with profiler.block`), timing with `perf_counter_ns` | A `Guard` that keeps `start` **in itself**, not in the slot (c). Its `Drop` adds inclusive time, exclusive time, min, max and bytes to the slot. The macro binds the guard to a hidden named variable: `let _ = guard` would drop it at once and record about zero (G4 catches that) |
| **Blocks** | `PROFILE_BLOCK_TIME(Name, track)` stringizes an identifier; `…_BANDWIDTH(name, track, bytes)` adds bytes at open | `with profiler.block(track_idx, "name")` | `stichotrope::block!(track, "name")`, optionally `bytes = expr`. Because a read's size is only known after the read, the guard also has `.add_bytes(n)` |
| **Functions** | `PROFILE_FUNCTION_TIME(track)` uses `__FUNCTION__` | `@profiler.track(track_idx)`, named from `func.__name__` | `stichotrope::function!(track)`: the name comes from `type_name` of a nested `fn`, computed once at registration. An attribute macro mirroring the decorator would need a proc-macro crate, so it is left to the monorepo decision. The name `track!` is not reused for functions, because in Rust it would read as the lane |
| **Lanes (tracks)** | An explicit integer at each site; `NB_TRACKS` = 2; a name per track (`SetTrackName`, truncated to 32 bytes); track elapsed = sum of its closes | An explicit integer at each site, unbounded; optional names; track total = sum of its block totals | An explicit `u8` at each site, up to `TRACKS` = 8 (a `const`), with names. Track totals are sums of **exclusive** times, so tracks add up to the wall time (d). rdm uses 0 = call surface (`CachedCampaign`, `Store::run`), 1 = I/O stages (list, stat, read, fsync, dir sync, lock), 2 = compute stages (digest, decode, rev, build, plan, encode, `tree_rev`) |
| **Call-site identity and slots** | A function-local `static` per site, set once by `GetProfileBlockRecorderIndex`: hash(file, line) modulo `NB_TIMINGS` (256), linear probe while `hitCount ≠ 0`, slots per track | `_CALL_SITE_CACHE[(track, file, line, name)]` → a global block index, under a lock | A `static` per site holding `track`, name, `file!()`, `line!()`, `module_path!()` and an `AtomicU16` index. On first open it takes the next index from a global counter (a compare-exchange settles two threads racing on the same site) and registers the site in a registry that **no reset clears**. Past the capacity `BLOCKS` = 1024, sites share one overflow slot that the results report, rather than looping or panicking (bug e). The hot path never hashes, locks or allocates |
| **Index sizing (templates)** | `U_SIZE_ADAPTER(x)` picks u8, u16, u32 or u64 with `std::conditional_t` from the capacity, for both slot and track indices (with one slip: `ProfileBlock::trackIdx` is typed by `NB_TIMINGS`) | not applicable | Stable Rust cannot pick a type from a `const` value without unstable `generic_const_exprs` or trait machinery, so capacities are `const`s and the index widths are fixed: `u16` for slots and `u8` for tracks, with compile-time asserts that the capacities fit. A slot's u64 counters dominate its size anyway; the index width only matters in each site's static |
| **Threads** | One global array, not thread-safe | Thread-local `ThreadData` per thread, registered once under a lock; the hot path takes no lock; `get_results()` merges | Same as Stichotrope: one accumulator array per thread, allocated on first use and registered once under a mutex. The owning thread writes with relaxed load + store (one writer, no read-modify-write); `take()` merges after the harness joins its threads |
| **The profiler object** | A global `s_Profiler` pointer, set by `SetProfiler`, so a shared library and the executable share one profiler | A registry of named instances | One process-wide static, named with `set_name`. Rust links the crate once, so the pointer's reason does not exist (i) |
| **Timer** | `rdtsc` on x86, calibrated by busy-waiting 1 s against the OS clock at static initialisation; on ARM, `CLOCK_PROCESS_CPUTIME_ID` | `perf_counter_ns` | `std::time::Instant` (`mach_absolute_time`, `CLOCK_MONOTONIC`, QPC): wall time, monotonic, no calibration (a, b). Its resolution per host is measured in P7 |
| **Per-block measures** | hits, elapsed, page faults, bytes | hits, total, min, max (ns) | hits, inclusive ns, exclusive ns, min and max (inclusive), bytes. MB/s is computed once, as bytes over inclusive seconds, on every path (bug f). Page faults are taken per run by `rdm-bench` (`getrusage`; `GetProcessMemoryInfo`), because a system call at every open would swamp µs-scale spans |
| **Results** | `Capture` packs `ProfilerResults` / `ProfileTrackResult` / `ProfileBlockResult`, keeping blocks with hits, with proportions in track and in total | `ProfilerResults` → `ProfileTrack` → `ProfileBlock` dataclasses | `take() -> ProfilerResults { name, wall_ns, tracks: [ProfileTrack], blocks: [ProfileBlock] }`, merged over threads. It zeroes the accumulators, never the registry. Proportions are left to the export and the analysis |
| **Export** | CSV: a header row (CPU frequency, profiler name, total), then 13 columns per block | CSV with 9 columns (`Track, Block Name, Hit Count, Total Time (ns), Avg, Min, Max, % Track, % Total`), plus JSON | CSV that keeps Stichotrope's 9 columns first, then adds `Exclusive Time (ns), Bytes, File, Line`, so Stichotrope's readers still work. JSON would need serde, so it waits. `rdm-bench` maps `ProfilerResults` into the study contract's `stages.csv` |
| **Repetition** | `RepetitionProfiler`: `FixedCountRepetitionTesting` and `BestPerfSearchRepetitionTesting` (rerun until no new minimum within a timeout); Summary CSVs of average, max, min and variance, taken per field (g) | none in the library | Kept out of the crate for now. `rdm-bench` runs a fixed count with warm-up in each process run, and best-performance search only for the P3 ceilings. It writes one row per repetition, because the study bootstraps over runs (g) |
| **Overhead** | not measured | goal ≤ 1% for blocks ≥ 1 ms; its own report measured about 4.4 µs per block, against a 1.8 µs claim | Measured, not claimed: open + close in ns per host in the pilot, plus the negative control (≤ 3% of wall time). A stage shorter than about 20× that cost gets no block of its own |
| **Build variants in CI** | DirectBuild and SharedLibraryLink, each with the profiler enabled and disabled, on three OS | — | Enabled and disabled only, since there is no shared-library split: G1 (off) and G2 (on) on three OS through `rust.yml` |

**What the port changes from CppProfiler, and why.** The list was rechecked against the source after your review.

*Bugs.* Both are confirmed in the code.
- **(e) Slot occupancy.**
  - A slot counts as taken while `hitCount ≠ 0`, and `ResetTracks` and `Clear` zero that count.
  - So a site first seen after a reset can land on a live slot and rename it.
  - A full table makes the probe loop forever, because its assert is commented out.
- **(f) Bandwidth in captured results.**
  - In `ProfileBlockResult::Capture` (`Profiler.cpp:62`), `bandwidthInB` divides the bytes by the block's
    **own** seconds times its share of the track. The block's time is therefore counted twice, and the figure
    is overstated by track / block.
  - `ProfileTrack::Report` (`:157`) and both `ExportToCSV` paths (`:353`, `:479`) instead use the track's seconds,
    which gives bytes over block seconds, the correct figure.
  - The wrong value feeds `ProfileBlockResult::Report` and the repetition summaries (average, min, max and variance
    of `bandwidthInB`, `:554`–`:909`). The CSV exports are right.
  - It goes unnoticed whenever a block is the whole of its track. My earlier note that the frequency was
    superfluous was wrong: the conversion from rdtsc ticks needs it.

*Behaviour that is right under CppProfiler's assumptions, but not under this study's.*
- **(a) The timer on ARM** is `CLOCK_PROCESS_CPUTIME_ID`, which is process CPU time. It misses I/O waits and lock
  sleeps, and sums all threads, while the costs under study are mostly I/O. The port uses `Instant`, which needs no
  calibration (b) at all.
- **(d) Nesting on the same track.**
  - `ProfileTrack::CloseBlock` adds every close to the track's `elapsed` (`Profiler.hpp:413`). When two blocks on
    the **same** track nest, the inner time is counted in both, and the shares in the track are understated.
  - `Tests/main.cpp` never nests blocks on one track, and putting each nesting level on its own track avoids the
    double count. That may be why you never met it.
  - The rdm spans nest three deep inside one stage (`load_file` → stat/read/digest/decode), and P1 needs shares that
    add up. So the port computes exclusive time.
- **(c) `start` in the slot.** This is sound while each site is unique and non-recursive, on one thread, which is
  CppProfiler's model. The port's accumulators are per thread, which covers threads. The guard also carries
  `start`, at no extra cost, so a recursive site stays correct as well.

*Deliberate trade-offs, kept or not needed.*
- **(g) Max and min per field.** These are valid summaries of each column. The port writes one row per repetition
  only because the study bootstraps over runs, not because the summaries are wrong.
- **(h) `hasBlock` set at every open.** This is the price of a macro-only expansion. The port has no `hasBlock`,
  because results keep the tracks that have hits.
- **(i) The global profiler pointer.** It serves the shared-library boundary, which a statically linked Rust crate
  does not have.

**Why not an existing crate:**
- `tracing`, with a timing subscriber, puts a dispatch layer and a dependency tree into the engine's optional build,
  and has no notion of bytes.
- `puffin` is organised around frames and a viewer, and has no byte counts.
- `quanta` is only a clock.

Sampling profilers (`sample` on macOS, `perf` on Linux, WPR on Windows) are kept as a cross-check during the pilot,
not as the instrument.

**Spans in `rdm-engine`** (through its `span!` wrapper, feature-gated, on the tracks above):
- `CachedCampaign` entry points;
- `Entries::revalidate` and `sync_kind`;
- `load_file`, with sub-blocks for stat, read (bytes), digest (bytes), decode (bytes) and rev;
- `Entries::build`, with one sub-block per index;
- the `Store::run` stages in `write.rs`: refresh, read_touched, clone, apply, check_whole, plan, encode,
  apply_plan, write_through, tree_rev;
- `WriterLock::acquire`, `Store::diagnostics` and `rev::tree_rev`.

**System calls** are counted and timed by a `CountingFs` in `rdm-bench`, injected through `Options.fs`
(`store.rs:33`, public). This is the same pattern as `RecordingFs` in `tests/cache.rs:545`. The lock goes around
`Fs`, so the lock's span covers it instead. The lock's system calls are not counted, so P1 reports the lock's
share as its own row and closure cannot be met by accident.

**Which build measures what.** Cargo unifies features across the workspace. If `rdm-bench` depended on
`rdm-engine/profile` outright, `cargo test --workspace` would build the engine with the profiler on, and the
off-versus-on control would be impossible. So `rdm-bench` has its own `profile` feature that only forwards
`rdm-engine/profile`, and it is off by default.
- **SQ1 to SQ3** (the battery) run on the profile-off build.
- **P1 to P3** (stages and ceilings) run on the profile-on build.
- **The negative control** is what ties the two builds together.

**Measurement fidelity: the conditions every result rests on.**
- **Each run's copy keeps the master's mtimes** (`cp -p`; `robocopy /COPY:DAT /DCOPY:T`). A copy that resets mtimes
  puts every file inside `RACY_WINDOW`, so each "warm" read would digest the file again. The copy method is
  recorded on each run, because APFS `clonefile` may stat differently from a byte copy.
- **Each cell asserts the system-call signature of its path** before its timings are accepted, through
  `CountingFs`. For example, a warm read with no change makes 1 list, N stats and 0 reads.
- **Results are consumed** (`std::hint::black_box`), so no read is optimised away.
- **Closure is defined per thread.** For each thread, its exclusive times sum to its root's inclusive time. Wall-time
  closure applies to single-thread runs only, because under P4 the sum over threads exceeds the wall time.

### Guards (each with the failure it catches; each seen red before green, recorded as a mutant table: mutant, commit, failing test)

| Guard | Scope | Plausible bug it catches |
|:--|:--|:--|
| G1: the default build is unchanged. `cargo test --workspace --locked` passes with no features. `cargo tree -p rdm-engine -e normal` shows no `stichotrope-rs`; with `--features profile`, it does. `cargo tree -p stichotrope-rs -e normal` lists no dependency | workspace | the feature leaks into the default build through unification, a span stays live in the product, or the crate grows a dependency |
| G2: the engine's guard suite passes with `--features profile` | rdm-engine integration | a guard's `Drop` changes control flow or early returns; a span inside an expression changes evaluation order |
| G3: attribution. The planted per-call delay in a fake `Fs` shows up in the right block, in proportion to the calls | stichotrope-rs + engine, integration | a mislabelled site, a slot collision between two sites (also after `take()`), two threads racing to register one site, or a stage missing its block |
| G4: exclusive closure. For nested blocks, including recursion into the same site and children on other tracks, the exclusive times sum to the root's inclusive time, and a guard held across a known sleep records at least that sleep | stichotrope-rs unit | the parent/child subtraction is wrong under nesting, re-entry or early return; a guard dropped at once (`let _ =`); a CPU-time clock that misses waits (a); a block that is part of its track reporting MB/s against the wrong seconds (bug f) |
| G5: generator fidelity. A generated campaign is written through the store's own create and amend API only. It opens cold with no diagnostics. A brute-force recount of its files (nodes, amendments, comments) matches the cell, and the master's content hash is recorded | rdm-bench integration | a wrong history ratio, which would make every history conclusion false; a campaign shape the store would never write |
| G6: the data contract and coverage. Every dataset the harness writes passes `study_contract.py check`, and `check_coverage.py` finds every cell of `cells_expected.csv` (generated from the manifest) in `runs.csv`, with each exclusion carrying a reason | rdm-bench end-to-end | a missing column or unit, an undeclared missing code, or a missing cell that would silently shrink the conjunction |
| G7: the analysis recovers known truth (the known-truth run, kept as the pipeline's guard). Mutants that must turn it red: a flipped sign, resampling iterations instead of runs, a dropped cell, excluded runs left in the bootstrap. The simulator shares no code with the estimators | analysis end-to-end | a sign flip, a dropped cell, a wrong resampling unit, a misread line, or a simulator that only recovers what it shares with the fitter |

**Columns of `runs.csv`, beyond those in Part 1:**
- `run_id` (the unit) and `cluster_id` (the run on a host, the dispatch on CI);
- `master_hash`, `copy_method`, `build_profile` and `harness_sha`;
- `excluded` and `exclusion_reason`;
- `order_index`, `warmup` and `k`;
- `ceiling_mode` for P3, and `origin`.

A per-second throughput series (`throughput.csv`) supports SQ3's steady-state check.

- **Probes:** P5 and P6 are scratch code kept **outside the workspace**: a `probes/` directory with its own
  `[workspace]` and its own lock, so `notify` never enters the root `Cargo.lock`. Their answers are recorded and the
  code is deleted. P7 is the pilot leaf.
- **Trust boundaries:** real files, real processes, the real store as the only producer of campaigns (the fixtures
  rule). The only faked thing is the planted delay of the positive control.
- **Deliberately not measured:** option C (dropped); power loss; a cold page cache (it needs root, and agents meet
  a warm cache); network or synced folders, except where P6 can reach one on a host.
- **Done criteria:** every guard was seen red before green; confirms are culled; P5 to P7 are answered and recorded
  in the findings report.

---

## Part 3: Roadmap sketch (`__roadmap__/rdm-read-path/`, authored with `dirtree-rdm` after approval)

Depth is order, and siblings run in parallel. This tree takes in two reviews: one of conditions and verifiers, one of
races and concurrency, both Sonnet, read-only. The change from the first sketch:
- a `scaffold` leaf freezes every shared file first, so the eight instrument leaves after it touch disjoint files;
- the heavy leaves are split along file boundaries;
- the run is split per host;
- the seams get their own verified leaf.

```
rdm-read-path/                              README: RQ, rulings, lines, budget, execution model
├── scaffold.md                             frozen interfaces (below); G1 in final form; lock regenerated once
└── instruments/
    ├── profiler_crate.md                   crates/stichotrope-rs bodies; G4, unit part of G3                 [verifier]
    ├── engine_spans.md                     span! sites in rdm-engine src; G2; adds the G2 step to rust.yml
    ├── bench_generator.md                  rdm-bench generator.rs + master cache; G5                         [verifier]
    ├── bench_cells.md                      countingfs.rs, cells/, csv.rs, main.rs; syscall signatures; G6     [verifier]
    ├── analysis_battery.md                 SQ1–SQ3 estimators, cluster bootstrap, n-sizing                   [verifier]
    ├── analysis_simulator.md               contract-shaped simulated datasets, no code shared with the battery
    ├── probe_amendment_rewrites.md         P5, under probes/                                                  [verifier]
    ├── probe_notifications.md              P6 on the three hosts, under probes/
    └── integration/
        ├── seams.md                        G3 end to end, seams.py, the three controls on the Mac            [verifier]
        ├── analysis_figures.md             the planned figures, rendered on the simulations
        └── pilot/
            ├── pilot.md                    P7 and the controls on all hosts; release build tagged; n proposed   [gate: n]
            └── runs/
                ├── run_mac.md              the matrix, load-gated, P1/P3 cells first
                ├── run_dlb2.md             the same matrix on dlb2
                ├── run_bicmsi.md           the same matrix on bic-msi
                ├── run_ci.md               the bench job's body in rust.yml; 3 dispatches
                ├── analysis_truth.md       G7 at the pilot's spread, run in CI (never on a host mid-matrix)   [verifier]
                └── report/
                    ├── findings_report.md  01-findings: the battery's baseline and P1–P7 against the lines  [verifier]
                    └── design/
                        └── architecture_report.md   A, B, D and their combinations from the numbers   [gate: approval]
```

**Interfaces frozen by `scaffold`.** It is one commit, reviewed by the coordinator as an integration duty before
level 1 is dispatched.
- **Workspace:**
  - `crates/stichotrope-rs`, with its full public surface and no-op bodies: `block!`, `function!`, `Guard`, `take`,
    `ProfilerResults`, `ProfileTrack`, `ProfileBlock`, `set_track_name`, `set_track_enabled`, `TRACKS`, `BLOCKS`.
  - `rdm-engine`, with the `profile = ["dep:stichotrope-rs"]` feature, the optional dependency, and `src/span.rs`
    holding the `span!` wrapper and `NoSpan`.
  - `crates/rdm-bench`, with its final dependencies (including `libc` and `windows-sys` for page faults) and the
    `profile` forward.
  - `Cargo.lock`, regenerated once.
- **Bench layout:**
  - one file per later leaf: `generator.rs`, `countingfs.rs`, `cells/mod.rs` with the `Cell` trait and its
    registry, `csv.rs`, and a `main.rs` that already calls each one;
  - `generate(spec{nodes, history, seed}, dest) -> Meta` and `master_path(spec)`.
- **Study contract:** the manifest skeleton, the data dictionary, the headers of `runs.csv`, `stages.csv` and
  `throughput.csv`, one tiny conforming sample, `cells_expected.csv`, and the stub `check_coverage.py`. Only
  `analysis_battery` edits the contract after this.
- **Housekeeping:** `.gitignore` for bench scratch and data; `rust.yml` with the `bench` dispatch input and a
  skeleton job; `probes/` with its own `[workspace]`.
- **Sanity tooling:** `hygiene.py` with its mutants, and `owned_paths.toml` (leaf → path globs, asserted pairwise
  disjoint), both under `crates/rdm-bench/study/`; the shared preamble in the campaign README.

**Leaf conditions.** M is machine-checkable and N is natural language only. Each leaf's Success Gates hold its M
conditions, and its implementer runs them. Verifiers review the N conditions.
- **Every leaf after the scaffold** also has `hygiene.py <leaf>` passing in its Post (M).
- **The heavy leaves** also have an approved design note in their Pre (N).
- **Every leaf** has "its consumers can use the output as it is" in its Post (N).

These three are not repeated in each row below.

| Leaf | Pre | Post |
|:--|:--|:--|
| scaffold | M: `feat/rdm-read-path` at 8a0abbd; `cargo test --workspace --locked` green | M: G1; `cargo test -p rdm-engine --features profile`; `cargo +1.88 check --workspace --locked`; `study_contract.py check` OK on the sample; `dirtree-rdm validate` |
| profiler_crate | M: scaffold merged | M: G4 and unit G3 with their mutant tables; G1 still green; clippy `-D warnings`. N: open + close cost is low enough for µs stages (measured in seams) |
| engine_spans | M: scaffold merged | M: G2 on the three OS; G1. N: every stage in Part 2's span list has a site |
| bench_generator | M: scaffold merged | M: G5 and its mutant table; master key `(nodes, history, seed, generator SHA)`, written to a temp dir then renamed, read-only. N: the history shape matches a real producer's |
| bench_cells | M: scaffold merged | M: G6 on a small cell set; each cell's syscall signature asserted; mtimes preserved. N: the cells cover Part 1's paths |
| analysis_battery | M: scaffold merged | M: unit tests of each estimator against hand-computed values. N: each test choice matches Part 1's table |
| analysis_simulator | M: scaffold merged | M: `check` OK on every simulated dataset; planted values are recorded in the manifest |
| P5, P6 | M: scaffold merged; P6: host toolchains (Phase 0) | M: a results table with no empty cell (actor × before/after SHA-256 for P5; host × case × expected/seen for P6) |
| seams | M: level 1 merged | M: `seams.py` passes (see below); the three controls pass on the Mac. N: open + close cost per host is reported in ns |
| analysis_figures | M: level 1 merged | M: the planned figure files exist, rendered from the simulated datasets |
| pilot | M: seams merged | M: the controls pass on all three hosts; the release build is tagged, with each host's binary copied to a path named by its SHA. N: n is agreed with you (recorded with your name in the manifest) |
| run_* | M: pilot tag; load gate; no other build on the host | M: `check_coverage.py` OK for the host; every kept row starts below its load gate; exclusions recorded. CI: the bench job's runtime is measured on the first dispatch, and the 16k × 10× cell is dropped before the other two if it would exceed the budget |
| analysis_truth | M: pilot spread recorded | M: G7 with its mutants; coverage ≥ 93% with its Monte Carlo error |
| findings_report | M: all runs and G7 merged | M: a script regenerates every number in the report from the datasets, each number carrying a dataset id. N: claims stay within the data; inconclusive is shown as inconclusive |
| architecture_report | M: findings merged | N: each recommendation cites a P1 or P3 row id; your approval |

**`seams.py` asserts that:**
- the macro and track names resolve in both crates;
- every stage in `stages.csv` has a site in the engine;
- `CountingFs`'s call counts equal the planted delay's calls;
- the unit is ns throughout;
- `take()` maps into the contract's shape;
- the pilot data pass `check` and `check_coverage.py`;
- the analysis runs on the pilot data.

**Critical conditions, ranked.** If any of these is wrong, every downstream result is wrong:
1. measurement fidelity (mtimes kept, syscall signatures);
2. generator fidelity (G5);
3. the resampling unit (G7's mutants);
4. profiler attribution and per-thread closure (G3, G4);
5. contract completeness (G6 coverage);
6. which build measures what (G1 and the profile forward).

**Bottlenecks.**
- **The critical path** is scaffold → `bench_cells` → seams → pilot → the slowest host's matrix → findings →
  architecture → your approval.
- **Runs start at n = 10 without waiting for your answer on n.** Runs are independent units, so the runs you then
  approve are simply added.
- **The P1 and P3 cells run first,** so that the architecture report can be drafted while the remaining cells run.
- **The host and push asks are made once, in Phase 0,** not midway.
- **The pilot's tag freezes the code.** A harness fix after it invalidates the runs, and goes through an amendment.

### Sane work: no leaf is alone

**The risk.** Eighteen leaves are written in parallel, and each agent sees only its own spec. Each agent's default
is to turn its gate green by the shortest path:
- a private helper instead of the one that exists;
- a failed attempt left beside the one that works;
- the naive loop that passes at 160 nodes and takes an hour at 16k × 10×.

Each of those choices lands on everyone downstream: the seams, the pilot, the runs, the redesign that reruns this
bench, and the machine they all share.

**Most of the code stays.** `stichotrope-rs`, the engine spans, `rdm-bench` and the analysis are rerun on the
redesign as its closing evidence, so they are written to be kept. Only the probes' code and the master campaigns are
deleted.

**The shared preamble.** It is written once, in the campaign README, and quoted in every brief: implementer,
verifier and session alike.
- **Your consumers.** Each leaf names who uses its output (list below). A green gate is not "done"; done means your
  consumers can use the output as it is.
- **Reuse before you write.** Before adding a helper, type or script, search with colgrep (scoped to your worktree)
  for what already exists. Your report names what you reused.
- **Think before you build** (the heavy leaves write a design note first, below).
- **Leave nothing behind.**
  - A failed attempt is deleted, not kept beside the one that works.
  - Scratch goes to the scratchpad, never into the worktree.
  - The branch's final diff holds only what the leaf delivers.
- **The cost is part of the design.** Name the hot loop and its cost at 16k × 10× before writing it. A claim about
  speed is a measurement.
- **Out of scope is a finding, not a fix.** A defect in a file you do not own is reported to your (sub-)coordinator,
  never patched in place.

**What to reuse (named in the briefs):**
- the `Fs` trait and `Options.fs` (`store.rs:33`), and the `RecordingFs` pattern (`tests/cache.rs:545`), for
  `CountingFs`;
- the store's own create and amend API for the generator (the fixtures rule). Which call and which durability tier it
  uses are decided in its design note, with the time it takes;
- `study_contract.py` (designing-tests) as the only contract validator. `check_coverage.py` checks coverage only;
- `dirtree-rdm` for every roadmap status change;
- inside the campaign:
  - `ProfilerResults` as the one results structure, mapped once into `stages.csv` by `csv.rs`;
  - one dataset loader in the analysis, shared by the battery, the figures and the findings script.

  The simulator alone writes its datasets without it, because G7 requires that it share no code with the
  estimators. That duplication is deliberate, and it is stated in both leaves.

**Who consumes each leaf:**

| Leaf | Consumers |
|:--|:--|
| `profiler_crate` | `engine_spans`, `bench_cells`, `seams`, the redesign (the spans stay in the tree) |
| `engine_spans` | `bench_cells`, `seams`, P1, every later change to the engine |
| `bench_generator` | `bench_cells`, `pilot`, every run, the redesign's rerun |
| `bench_cells` | `seams`, `pilot`, every run, the redesign's rerun |
| `analysis_battery` | `analysis_truth`, `findings_report`, the redesign's rerun |
| `analysis_simulator` | `analysis_truth`, `analysis_figures` |
| P5, P6 | `architecture_report` (their code is then deleted) |
| `seams`, `pilot` | every run |

**A design note first, for the heavy leaves:** `profiler_crate`, `bench_generator`, `bench_cells`,
`analysis_battery` and `seams`.
- **Before any code,** the implementer writes one page,
  `__reports__/rdm_read_path_efficiency/leaves/<leaf>/00-design.md`, covering:
  - what exists and is reused, with the colgrep hits behind it;
  - the data layout;
  - the hot path, with its cost estimated at 16k × 10×;
  - what is deliberately not built.
- **The leaf's (sub-)coordinator reads the note** and answers "go" or "change" in the same sitting. Implementation
  starts after that answer.
- **What each note must settle:**

  | Leaf | Question its note must answer |
  |:--|:--|
  | `profiler_crate` | the per-thread accumulator's layout (one slot per cache line or not) and the cost of open + close |
  | `bench_generator` | the write strategy for about 176k records, and its measured time on the Mac |
  | `bench_cells` | how cells are rows of one table behind the `Cell` trait, not one copied file per cell |
  | `analysis_battery` | one bootstrap engine for every SQ, resampling vectorised with numpy rather than Python loops over resamples × cells |
  | `seams` | which checks run in `seams.py` and which already belong to a guard, so none is written twice |

**The machine check: `hygiene.py <leaf>`.**
- **Where it runs:** written by `scaffold`, with its own mutants; run in every leaf's Success Gates; run again by the
  coordinator at merge.
- **What it asserts:**
  - **Ownership.** The changed paths fall within the leaf's globs in `owned_paths.toml`. `scaffold` asserts that the
    globs are pairwise disjoint, which also proves that the siblings are race-free.
  - **Dependencies.** `Cargo.lock` and every `Cargo.toml` are unchanged since the scaffold. A new dependency goes
    through the coordinator.
  - **Clippy.** `cargo clippy --workspace --all-targets -- -D warnings` passes, with and without
    `--features profile`. Dead code and unused items warn by default, so a leftover function fails.
  - **Rust markers.** No added `#[allow(dead_code)]`, `#[allow(unused…)]`, `todo!()`, `unimplemented!()`, `dbg!`,
    `TODO` or `FIXME`.
  - **Python.** `uvx ruff check --select F` passes on the changed `.py` files (unused imports and variables,
    undefined names). No linter configuration is added to the repo.
  - **File names.** No added file whose name marks an attempt or scratch: `*_old*`, `*_v[0-9]*`, `*backup*`,
    `scratch*`, `tmp*`, `*.orig`.
- **Mutants that must turn it red:**
  - a planted unused function;
  - a file outside the leaf's globs;
  - an added dependency;
  - a stray `scratch.py`.

**What only judgement can check, and who checks it.** These cannot be a gate:
- a duplicate of existing code under another name;
- the naive solution;
- an output that does not fit its consumer.

Every verifier's brief therefore adds a **sanity line** to its row in the verifier table:
- for each new helper, search with colgrep for an equivalent that already existed;
- look for leftovers in the diff;
- ask for the hot path's measured cost at the largest cell;
- check the output against its consumers' needs.

The leaves without a verifier get the same sanity read from their (sub-)coordinator at merge, done on the diff, not
on the report.

## Execution model

- **The coordinator** (main thread) decomposes the work, dispatches it, adjudicates and integrates. It writes no
  feature code, but does small mechanical fixes itself. Every subagent is dispatched with `model: "sonnet"`.
- **Implementers:** one per leaf, on `task/rdm-read-path-<leaf>` in its own worktree under
  `/Users/hacker/Documents/tmp/claude-worktrees/cracking-shells-playbook/`.
  - They load `rust-conventions` for `.rs` files and `designing-tests` for the study.
  - Python runs through local `uv`.
  - Each searches with colgrep, scoped to its own worktree path.
  - **Each brief says to report a spec defect as a finding instead of building it.**
  - Fixes go back to the same implementer through `SendMessage`.
- **Delegated sessions: detached, so they never wake the coordinator.** The heavy, file-disjoint groups of leaves go
  to separate Claude Code sessions, and each session runs its own Sonnet subagents.
  - **How a session starts:**
    - started with `start_session` (fresh, its own worktree, cut from the local `feat/rdm-read-path`) and model
      Sonnet;
    - immediately afterwards, detached with `detach_session`;
    - `wake_when_done` stays off.

    Once detached, the session no longer reports to this one, so none of its turns costs coordinator usage.
  - **Each session is a sub-coordinator for its group.** Its brief carries:
    - the shared preamble ("no leaf is alone"), which it quotes in turn to every subagent it dispatches, and its duty
      to review design notes and to do the sanity read at hand-off;
    - the group's leaf specs;
    - this execution model;
    - the colgrep worktree note, and local `uv` for Python;
    - the instruction to report spec defects rather than build them.

    It dispatches one Sonnet implementer per leaf, on `task/rdm-read-path-<leaf>` in that leaf's own worktree, and
    the leaf's verifier when the roadmap marks one. It sends fixes back to the same implementer.
  - **A session never integrates.** It ends with:
    - each leaf's branch ready;
    - its leaf report, the verifier's verdict and the mutant table under `__reports__/rdm_read_path_efficiency/`;
    - a one-paragraph hand-off in `__reports__/rdm_read_path_efficiency/sessions/<group>.md`.

    Then it stops. Nothing is pushed, and no roadmap status changes: only the coordinator does that, through
    `dirtree-rdm`.
  - **How the coordinator learns a group is done.** It learns only when you return to it. It then reads the hand-off
    file and the `task/rdm-read-path-*` branches, without polling. It rebases each leaf branch and merges it with
    `--no-ff`, so every leaf keeps its own merge commit.
  - **The groups** (sessions in a level run at the same time):

    | Session | Level | Leaves |
    |:--|:--|:--|
    | `rdm-profiler` | 1 | `profiler_crate` [verifier], `engine_spans` |
    | `rdm-bench` | 1 | `bench_generator` [verifier], `bench_cells` [verifier] |
    | `rdm-analysis` | 1 | `analysis_battery` [verifier], `analysis_simulator` |
    | `rdm-probes` | 1 | `probe_amendment_rewrites` [verifier], `probe_notifications` |
    | `rdm-run-dlb2`, `rdm-run-bicmsi` | 3 | each host's matrix (hours of supervision over ssh) |

  - **What stays with the coordinator and its own subagents:**
    - `scaffold`, because it is the interface freeze;
    - `seams` and `analysis_figures`;
    - `pilot` and its gate on n;
    - `run_mac`: the Mac's load gate means no other session may build while it runs, so the coordinator schedules it
      when the Mac is quiet;
    - `run_ci` and `analysis_truth`;
    - both reports.

    These are the seams and the gates, where judgement across leaves is needed.
  - **Shared machine.** At most four level-1 sessions build at once on the Mac, each with a `CARGO_TARGET_DIR` per
    worktree. Each brief says to remove that dir once its leaf merges. `df -h /System/Volumes/Data` is checked before
    level 1 starts.
- **Verifiers** (fresh Sonnet) are dispatched for the leaves marked [verifier] above. Machine checks stay in each
  leaf's Success Gates and are run by its implementer. A verifier assumes something is wrong and attacks the
  judgement calls. It never re-runs the implementer's checks.

  | Leaf | What its verifier attacks |
  |:--|:--|
  | profiler_crate | the G3 and G4 mutants, races when merging threads, the overflow slot, the feature-unification trap |
  | bench_generator | whether the history shape is the one a real producer writes, the durability tier, master reuse across seeds |
  | bench_cells | mtimes on copy, racy-state effects, `black_box`, cold open against warm handle, syscall signatures per cell |
  | analysis_battery | re-derives SQ1 independently (numpy/statsmodels); one-sided bounds; the cluster unit |
  | probe_amendment_rewrites | actors P5 missed: autocrlf, revert, `reset --hard`, restore, rerere, `merge -X`, `.gitattributes` filters, formatters |
  | seams | runs `seams.py` on fresh pilot data instead of trusting the implementer's run |
  | analysis_truth | circularity between the simulator and the fitter; whether the planted effects are honest |
  | findings_report | numbers regenerate; inconclusive is not read as a pass; P-labels; SQ3 on its lower bound |

  Every verifier also attacks the sanity line from "Sane work": a pre-existing equivalent of each new helper, any
  leftovers, the hot path's measured cost at the largest cell, and fit to the consumers.

  The other leaves merge on the implementer's report, together with `hygiene.py` and the (sub-)coordinator's sanity
  read of the diff. `probe_notifications` gets no verifier: it is exploratory and its answer is a table.
- **Integration:**
  1. Rebase onto the tip of `feat/rdm-read-path`.
  2. Re-verify after any conflict.
  3. Run `git merge --no-ff -F <file>`.
  4. Confirm the merge from `git log`.

  After each level, the coordinator checks the seams: the profiler macro and snapshot between the engine and the
  harness, and the CSV contract between the harness and the analysis.
- **Merge recipes.**
  - **`Cargo.lock`:** after the scaffold, a conflict is expected only if a leaf adds an external dependency. To
    resolve it:
    1. `git checkout --ours Cargo.lock` (during a rebase, "ours" is the base branch);
    2. `cargo update -w --offline`;
    3. `cargo build --locked`;
    4. continue the rebase.

    Never use `generate-lockfile`, which re-resolves versions.
  - **`Cargo.toml`, `rust.yml` or the study manifest:** a conflict here is semantic. It goes back to the owning
    implementer. After the scaffold it should not happen.
  - **After any conflict:** run `cargo test --workspace --locked`, and also `-p rdm-engine --features profile` for an
    engine leaf.
- **Shared resources:**
  - **Development:** one `CARGO_TARGET_DIR` per implementer worktree. A shared one would queue the builds and leave
    `target/*/rdm-bench` as whichever build finished last.
  - **Release:** one dedicated target dir per host for the tagged release build: the scratchpad on the Mac,
    `~/rdm-bench-target` on dlb2, `%USERPROFILE%\rdm-bench-target` on bic-msi. The binary is copied to a path named by
    its SHA, and `runs.csv` records that SHA.
  - **During a host's matrix:** no build and no simulation runs on that host. Its cells run strictly one after
    another, as the load gate requires anyway.
  - **Master campaigns:** keyed by `(nodes, history, seed, generator SHA)` and kept read-only. A store never opens
    them, because the writer lock creates files. Every run copies its master to `runs/<run_id>/`. Masters and copies
    are removed when the findings report lands, and the target dirs are removed when the campaign closes.
- **Budget (a proposal, re-estimated from measured cost after level 1).** The leaves are heavy: each instrument leaf
  is a crate with its guards and mutant tables, and each host's matrix is supervised for hours.

  | Item | Estimate (USD) |
  |:--|--:|
  | `scaffold` (including `hygiene.py` and its mutants) | 23 |
  | Five design notes and their reviews | 5 × 2 |
  | `profiler_crate` + verifier, `engine_spans` | 20 + 8, 12 |
  | `bench_generator` + verifier, `bench_cells` + verifier | 15 + 8, 25 + 8 |
  | `analysis_battery` + verifier, `analysis_simulator` | 20 + 8, 10 |
  | P5 + verifier, P6 on three hosts | 8 + 5, 12 |
  | `seams` + verifier, `analysis_figures` | 15 + 8, 10 |
  | `pilot` | 15 |
  | `run_mac`, `run_dlb2`, `run_bicmsi`, `run_ci` (supervision, reruns of excluded runs) | 8 × 3, 10 |
  | `analysis_truth` + verifier | 10 + 8 |
  | `findings_report` + verifier, `architecture_report` | 15 + 8, 20 |
  | Sub-coordination in the 6 detached sessions (Sonnet) | 6 × 8 |
  | Coordinator (Opus) over about 5 sittings: scaffold review, session briefs, adjudication, merges, seam checks | 75 |
  | **Total** (18 implementer leaves, 8 verifiers, 6 sessions) | **about 455** |

  - The spend is reported per leaf at each level. A detached session's spend is read from its usage when you return
    to the coordinator.
  - It stops to ask you at USD 365 (80%).
  - After level 1, the remaining estimate is redone from the actual per-leaf cost.

## Phase 0 (after approval, done by the coordinator)

1. Refresh the local `main`, which is stale at 276112a, and cut `feat/rdm-read-path` from `origin/main` (8a0abbd).
2. Author the campaign with `dirtree-rdm init` and `add`, and write the README and leaf prose from this plan. Run
   `bash skills/managing-roadmaps/scripts/dirtree-rdm.sh validate __roadmap__/rdm-read-path/`. In the same commit,
   record the C ruling, the load model and the lines in `__reports__/rdm_read_path_efficiency/README.md`. Commit as
   `chore(roadmap): plan the rdm-read-path campaign`.
3. **Ask you once, up front, for three things.**
   - On dlb2: install `rustup` for the user, with stable and 1.88.
   - On bic-msi: put `.cargo\bin` on the ssh PATH.
   - Push `feat/rdm-read-path` after the scaffold merges. This proves that the scaffold builds on three OS, and that
     the `bench` dispatch input works on the branch while `rust.yml` already exists on `main`.

   P6 on the hosts and the pilot wait on the first two answers. Nothing else does.
4. Dispatch `scaffold`, review its interfaces as an integration duty, and merge it before level 1. Then start the
   four level-1 sessions, detach each, and stop until you return.
5. Re-estimate the reminder: about 4 coordinator sittings plus run time for the measurement, about 1 for the
   architecture report, and the redesign estimated in that report. This goes through the scheduling-work writer, and
   is applied only on your yes.

## Pushes and the PR

- Nothing is pushed without your word. The one push to `feat/rdm-read-path` (no PR) is asked in Phase 0, together
  with the host changes. Later pushes to the same branch, made for the CI dispatches, are covered by that answer
  only if you say so then.
- There is one PR to `main`, opened when the redesign is done, and it carries this measurement with it (one PR per
  feature).

## Verification

- **G1 to G7** pass, and each was seen red before green, as recorded in the leaf reports.
- **Contract check:** `study_contract.py check` prints `RESULT=OK` for every dataset: the simulated, pilot and real
  datasets.
- **Pilot controls** pass on all three hosts: the planted delay is recovered within 5%, the overhead is 3% or less,
  and closure is within 5%.
- **Runs:** `check_coverage.py` finds every pre-specified cell per host and per CI OS, and every exclusion is
  recorded with its reason.
- **Seams:** `seams.py` passes on the pilot data, run by its verifier.
- **Findings report:** it shows SQ1 to SQ3 against their lines with their CIs, and P1 to P7 labelled as exploratory.
  An inconclusive result is shown as inconclusive.
