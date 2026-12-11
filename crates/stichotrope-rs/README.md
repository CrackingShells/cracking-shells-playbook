# stichotrope-rs

A block profiler for Rust in the CppProfiler / Stichotrope family. The package is `stichotrope-rs`
and the library is `stichotrope`, so a call site reads `stichotrope::block!(track, "name")`.
It has no dependencies and nothing in it is specific to rdm.

## Credits

The design is ported, not linked:

- [CppProfiler](https://github.com/LittleCoinCoin/CppProfiler) (MIT) is the origin of the
  block, track and slot model and of the byte-counting blocks.
- [Stichotrope](https://github.com/LittleCoinCoin/Stichotrope) (AGPL-3.0) is the Python port
  whose names (`block`, track index, `ProfileBlock`, `ProfileTrack`, `ProfilerResults`,
  `set_track_name`, `set_track_enabled`) and 9-column CSV this crate keeps.

The workspace is AGPL-3.0-or-later, so the port is compatible with both.

## Surface

| Item | Meaning |
|:--|:--|
| `block!(track, "name")`, `block!(track, "name", bytes = n)` | time the rest of the enclosing scope; the guard is bound to a hidden variable |
| `block!(let mut g = track, "name")` | the same, with the guard named `g` so `g.add_bytes(n)` can be called once a size is known |
| `function!(track)` | a block named after the enclosing function |
| `Guard` | the RAII value; `Drop` closes the block |
| `take()` / `reset()` | merge and zero the accumulators (the site registry is never cleared) |
| `set_name`, `set_track_name`, `set_track_enabled` | label the profiler and its tracks; switch a track off at run time |
| `TRACKS` = 8, `BLOCKS` = 1024 | capacities; past `BLOCKS`, sites share one overflow slot that the results report |
| `ProfilerResults`, `ProfileTrack`, `ProfileBlock` | what `take()` returns; every time is in nanoseconds |
| `ProfileBlock::mb_per_s` | bytes over inclusive seconds: the one place MB/s is computed |
| `write_csv` | Stichotrope's nine columns, then `Exclusive Time (ns), Bytes, File, Line` |

The timer is `std::time::Instant` (wall time). A track's total is the sum of its blocks' exclusive times, so the
tracks add up to the exclusive time of the root spans that were open, summed over threads. With several threads
that sum can exceed the wall time, and time outside any span is not counted. An ended thread's accumulator
(about 66 KB) is kept until the next `take()`, so call `take()` between waves of threads.

## What was changed from CppProfiler, and why

The port keeps CppProfiler's model (blocks on tracks, RAII guards, a slot per call site, results with
hits, time and bytes) and Stichotrope's names and CSV. It changes what was wrong for a study of wall-clock
I/O cost, found by reading CppProfiler's source:

| Change | Why |
|:--|:--|
| Timing is `std::time::Instant`, wall time, with no calibration | on ARM CppProfiler's timer is process CPU time, which misses I/O waits and lock sleeps and sums all threads (defect a) |
| A slot belongs to a site for the life of the process: a `static` per call site takes the next index with a compare-exchange from a counter, and `take()` and `reset()` never clear the registry | CppProfiler counts a slot as taken while its hit count is not zero, and a reset zeroes that count, so a site first seen later lands on a live slot and renames it; a full table loops forever (bug e) |
| Past `BLOCKS` sites, the rest share one overflow slot per track, reported as `<overflow>` blocks | a full table must not loop, panic or drop data silently, and a track's total must still add up |
| The `Guard` keeps `start` in itself, not in the slot | the slot's `start` is only sound for a unique, non-recursive site on one thread (defect c) |
| Each block has an exclusive time (inclusive less its children's), and a track's time is the sum of its blocks' exclusive times | CppProfiler adds every close to its track, so two nested blocks on one track count the inner time twice and the shares understate (defect d) |
| MB/s is `ProfileBlock::mb_per_s`: bytes over the block's **inclusive** seconds, in one place | CppProfiler's captured result divides by the block's seconds times its share of the track, which overstates it by track over block (bug f) |
| One accumulator per thread, written only by its owner with relaxed loads and stores, merged by `take()` | CppProfiler's global array is not thread-safe |
| A track can be switched off at run time with one relaxed load per open, and a guard on a disabled track is inert | the negative control must switch the fine-grained spans off without a rebuild |
| No global profiler pointer, no repetition profiler, no JSON, no `rdtsc` | a statically linked Rust crate has no shared-library boundary; repetition belongs to the harness; JSON needs a dependency |

## Cost and layout

- A slot is six `u64` counters (hits, inclusive, exclusive, min, max, bytes) aligned to 64 bytes, so it never
  straddles a cache line on 64-byte or 128-byte hardware. A thread's accumulator is `BLOCKS` + `TRACKS` slots,
  66 048 bytes. Only the owning thread writes it, so there is no false sharing between threads.
- One open + close is two `Instant::now` calls and a few ns of bookkeeping. Measured on an Apple M3 Pro in
  release, it is about 43 ns, of which the two clock reads are about 38; a disabled track costs about 2 ns.
  The clock's tick there is 41.7 ns.
  A stage shorter than about 20 times the cost (1 µs there) should not get a block of its own. Measure it
  on each host: the design note and the campaign's pilot give the method and the numbers.
- `block!` and `function!` take a `track` known at compile time, because each expansion owns a `static`.

## Status

The behaviour is implemented and guarded by the tests in `tests/`: `closure.rs` (exclusive closure, G4),
`registry.rs` and `overflow.rs` (attribution, G3), and `csv.rs` (the export). The process-wide state means a
test binary's tests take turns, and the tests that use up every slot are in their own binary.
