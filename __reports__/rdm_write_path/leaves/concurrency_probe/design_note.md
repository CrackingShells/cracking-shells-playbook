# Design note: measuring the writer lock's wait and hold (`concurrency_probe`, step 1)

Report type: architecture (small). Code read at `5914c2c2`: `lock.rs` (`acquire_as`, `Lock::release_inner`,
`observe`), `cells/concurrency.rs` (`writer_main`, `Writing::once`, `procs_window`, `write_loop_at`,
`outcome_of`), `csv.rs` (`Report`, `ThroughputRow`), `matrix.rs` (`Out`), `tests/op_cost.rs`.
Nothing is built yet. Four decisions are asked of the coordinator (section 7).

## What it means for the next step

1. The hold and the wait can be measured per write in the shipped build for two extra clock reads per
   writer-lock take and one thread-local update, and nothing on a read. `lock-trace` cannot do it: it keeps
   a maximum per process, and a build that carries it is not the build the confirmatory cells run.
2. The harness already returns a per-write series (`write_ns=<ns> [refused]` lines) and the cell already
   offers writes at a fixed rate; the new series extends those lines, so no second pipeline.
3. The 30 writes/s cell cannot be 30 writer processes on the Mac or on bic-msi at 16k × 10 (a writer peaks
   at 1.85 GB there, 1.12 GB on Windows; the Mac has 38.7 GB, bic-msi 34 GB with 15.5 GB free now). It fits on
   dlb2 (134 GB). Section 4 proposes the same offered rate from fewer processes where memory says so.
4. Two things the leaf names are outside its ownership entry (`main.rs`, `matrix.rs`) and one cannot be
   found in the tree (`study_contract.py`). Section 7.

## 1. Where wait and hold are timed

| option | what it gives | verdict |
|:--|:--|:--|
| time the call in the writer (what `write_ns` does) | wait + hold + client work, not separable | already there; not enough |
| bench_fix's span hook (profile build, 20 lines, deleted) | wait and hold from spans | needs `profile`, which the confirmatory cells do not run; keep as the P1 probe only |
| extend `lock::observe` (`lock-trace`) | per role counts and maxima | a maximum, not a series; needs the feature in the measured build; rejected |
| **a timer in `lock.rs`, in the shipped build** | per take: wait, hold, outcome | **chosen** |

Design, all inside `lock.rs`:

- `acquire_as` already reads `Instant::now()` once (`deadline = now + timeout`). That value becomes the start
  of the wait: no extra read. On the success path one read after `try_lock` succeeds is both the end of the
  wait and the start of the hold (it is before the holder-record write, which is under the lock and so part of
  the hold). On the refusal path the wait ends at the refusal's own `Instant::now()` that the loop already
  takes. `Lock` carries that `Instant`; `release_inner` reads once more after the holder record is removed and
  before the unlock.
- Only `Role::Writer` is recorded (`Patch`, `Swap` and `Builder` are not a write's hold). A thread-local
  `WriterTimes { takes, refused, wait_ns, hold_ns, hold_max_ns }` accumulates, and a new
  `lock::take_writer_times()` returns and zeroes it. A write that takes the lock several times (the
  retake loop of R2, which `engine_write` adds) is then one record whose `hold_ns` is the sum and `hold_max_ns`
  the longest, so the series stays valid after the engine changes; today `takes` is 1.
- The accessor is public and ungated: it is the only way a process outside the crate can read it, and it
  is a thread-local read. It is read by the bench and nothing else.

**Hot loop and its cost.** The hot loop is the writer-lock take and release, once per write. Cost: 2 clock
reads (about 20 to 40 ns each, `QueryPerformanceCounter` on Windows included) and 5 integer additions into a
thread-local, against a write that is 0.2 to 0.9 s at 16k × 10 today and 3 to 5 ms at the phase A end target.
Reads: none (a read takes no `Writer`). Op count per write: 2 reads, one `LocalKey` access in `acquire_as` and
one in `release_inner`; per refused write: 0 extra reads, one `LocalKey` access.

**Its cost is reported, not argued** (a performance claim is a measurement). Two builds of the same commit,
one with the recording compiled out by a local patch that is not committed, same cells, interleaved in a
random order on one run copy per host: `write_replace_process` p50 (1.6k × 10) and `conc_procs_p30_w1`
reads/s (1.6k × 10), 5 runs per arm per host, against the run-to-run spread of the arm without it. It is
within noise when the difference of medians is inside that spread; otherwise the alternative is the
`lock-trace`-style compile-time gate, which is not the shipped build, and it goes back to you.

## 2. What each write returns, and how

The writer process prints one line per write that called the engine, extending today's `write_ns=` line:

`write=<seq> at_ns=<since go> ask_ns=<call> wait_ns=<> hold_ns=<> takes=<> outcome=<accepted|refused|stale|error> exact=<0|1> kind=<create|replace|move|comment|batch|delete>`

`at_ns` places the write in the window (the lock's utilisation over time can then be read, and a window
spanning a pause is visible). `Writing::once` returns the kind; `outcome_of` becomes the one place that
classifies (it already separates a lock timeout from another error); `take_writer_times()` is read right after
the call. The parent's `Series` gains a `Vec<WriteRow>` (it already holds `write_ns`, which becomes a
projection of it), `main.rs` prints the rows, `Report` in `csv.rs` parses them, and `matrix.rs` writes them
to a new `writes.csv` beside `throughput.csv`, with one row per write: `run_id`, `writer`, `seq`, then those
fields. It reuses the append-per-run writer of `throughput.csv` (`Out`, `append_throughput`) and the dictionary
mechanism (`dictionary.concurrency.json` gains the columns). `CountingFs`, `ProfilerResults` and the
per-second writer are untouched; the per-second `throughput.csv` stays what C12 reads.

## 3. The cells

| contract | cell | writers | readers | writes |
|:--|:--|:--|:--|:--|
| C9, hold against size | `conc_procs_p30_w4` at 160, 500, 1.6k, 5k, 16k × 10 | 4 processes, 1 a second each | 26 | six-kind mix |
| C10, C12 | `conc_procs_p30_w4` and `conc_procs_p30_w1` at 1.6k and 16k × 10 | 4 and 1 | 26 and 29 | six-kind mix |
| C11 | new `conc_procs_c11_r30` at 16k × 10 | processes per section 4 | none | 30 a second offered; 1 in 10 `exact=1` |

The 1-writer and 4-writer cells exist; their new data are the series and the three outcome columns. C9 adds
sizes (160, 500, 5k) to the 4-writer cell and C11 is one new cell. All cells go into `cells_expected.csv`,
the grids, `cost_table.csv` and `planted.json`, which is what `budget.py` prices. The C11 cell has no
readers: the question is whether the lock carries the offered write rate, not what readers lose (C12).

## 4. The 30 writes/s cell (E2, E5)

The consumer model is 30 agents each writing once a second. A writing process holds the whole campaign
(R5 is phase B): `write_replace_process` peaks at 1.85 GB (Mac), 1.68 GB (dlb2), 1.12 GB (Windows) at 16k × 10.
`procs_window` already refuses a window whose handles pass 70 % of the memory available now (reason `memory`).
So the faithful cell is feasible on dlb2 only:

| host | 30 processes need | 70 % of memory | processes that fit |
|:--|--:|--:|--:|
| Mac | 55 GB | 27 GB of 38.7 | 14 at most; 10 with the machine's own use |
| dlb2 | 50 GB | 94 GB of 134 | 30 |
| bic-msi | 34 GB | 24 GB of 34 (15.5 free now) | 21 at most; about 9 with what is free now |

Proposal: the cell asks for `W` writer processes, `W = min(30, what the memory gate allows, rounded down to a
divisor of 30)`, each offering `30 ÷ W` writes a second at a random phase (an independent offset per process,
so the arrivals at the lock are not locked in step). The aggregate offered rate, the mix and the 1 in 10 are
the same on every host; what differs is how many independent arrival streams make it, which is recorded
(`writer_procs`, `writes_per_s_each`) and reported with every C11 figure. The honest caveat: fewer, faster
streams are more regular than 30 slow ones, and a process that is blocked offers nothing, so on a saturated
lock fewer processes understate the offered rate (`write_slots_missed` already counts it). The coordinator
can instead ask for the cell to be refused on the Mac and bic-msi (a `memory` skip); then C11 is judged on
dlb2 only. The price on bic-msi is measured before the grid is fixed: step 5's `--emit-grid` prices the
cell, and a 16k open on bic-msi is the expensive part (cost table: 1 155 s setup, 1 477 s per run for
`conc_procs_p30_w4` there; 65 s on the Mac, 22 s on dlb2).

The exact-revision share. A write presents `expected_tree_rev` on every tenth write of its process
(`seq % 10 == 9`), so each process has exactly 1 in 10, and the class is a single replace in a batch (the
only op that carries the field). The writer presents the `tree_rev` of its own handle, read just before the
call. With 30 writes/s the tree changes between that read and the check under the lock for some writes, and
the engine answers `Stale`. That is the contract working (optimistic concurrency), not a lock refusal. So the
outcome column has a fourth value, `stale`, which C11 reports as the class's conflict rate and does not count
toward "0 refused" (decision D1, section 7). The share is a test setting and can change here, as E5 allows.

## 5. How the guard sees the hold (step 4)

`lock.rs` gets, under `test-support` only, a thread-local probe called at the writer's take and release:
`lock::hold_probe(Some(f))` with `f(HoldEdge::{Taken, Released})`. `op_cost.rs` registers a closure that, at
each edge, drains `rdm_schema::visits::take()` and reads the counted `Fs` calls into either an "outside" or a
"held" accumulator, so the visits and calls made while `Writer` is held are known without changing
`rdm-schema` or `CountingFs`. It reuses `Bench::measure`, `Cost`, `verdict` and `EXPECTED_OPS`; the new row
"write after another writer's one-record write" is added `Red` (two handles on one campaign; the second
writes after the first, so `rebuild_if_stale` runs `Entries::build` under the lock today), and is shown
failing when marked `Green`. It does not need `observe::Held`, so `test-support` turns nothing else on.
The product build has no probe: the hook is `#[cfg(feature = "test-support")]`.

## 6. Probe P1 (step 5), what it will do

Probe code, committed in its own commit so the runs name a SHA and removed by the next one: in a profile and
`lock-trace` build, `writer_main` reads the profiler's per-write span delta (`run.refresh`,
`entries.revalidate*`, `entries.verify_all`, `entries.build`, the names confirmed in `cache.rs` first) and
prints them with the write's row; the reader side prints the `lock-trace` rebuild counters it already prints
(`engine_rebuilds=`) and CPU per role (`getrusage`/process times). 3 runs each of 1 and 4 writers at 1.6k and
16k × 10 on three hosts. It stops before any remote run for the price and the go, as the coordinator said.

## 7. Decisions and flags

| | |
|:--|:--|
| **D1** | A stale `expected_tree_rev` is `stale`, a fourth outcome beside accepted, refused (lock timeout) and error. C11's "0 refused" counts lock timeouts only; stale writes are reported as the class's conflict rate. Without this the line cannot be met by design. |
| **D2** | The 30 writes/s cell uses `W = min(30, memory gate)` processes at `30 ÷ W` each (section 4), or is skipped on the Mac and bic-msi. |
| **D3** | The wait/hold recorder is ungated in the product `lock.rs` (section 1), not behind a feature. |
| **D4, spec defect** | The leaf's deliverables name `cells/{concurrency,mod}.rs`, `csv.rs`, `tests/cells.rs`, but a per-write series needs `main.rs` (prints it) and `matrix.rs` (writes `writes.csv`), which `owned_paths.toml` gives to `bench_cells`. Please add the two files to `[owner.concurrency_probe]` (a narrow edit: one print block, one new file in `Out`), or tell me another route. |
| flag | `study_contract.py check` is named by the gates and is not in this worktree (`git ls-files`); I need its path before step 3. `lock/observe.rs` is not in my globs and I do not need it. |
