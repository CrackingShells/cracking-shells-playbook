# stichotrope-rs: design note (leaf `profiler_crate`, Step 1)

Date: 2026-12-04. Status: waiting for the sub-coordinator's "go". Numbers marked (M) were measured on this Mac
(Apple M3 Pro, release build, `Instant`, load average about 20 at the time, so read them as upper bounds); the
throwaway benches live in the scratchpad, not in the tree.

## 1. Reused, and not built

- **Reused:** the scaffold's frozen surface in `crates/stichotrope-rs/src/lib.rs` (names, signatures, `CSV_COLUMNS`,
  `ProfileBlock::mb_per_s`, `ProfilerResults` as the one results structure), its README, `check_default_build.py`
  (G1) and the `profiler_crate` globs in `owned_paths.toml`. The one consumer already in the tree,
  `rdm-engine/src/span.rs`, forwards `span!($($args)*)` to `block!`, so **the three macro forms are the contract**,
  not `Guard::new`. colgrep found no other accumulator, registry, thread-local or clock code in `crates/`; the only
  atomics are `fs.rs::TEMP_COUNTER` (a temp-file counter, in another crate, so nothing to share) and test hooks.
  `RecordingFs` is not relevant. Everything else is `std`: `Arc`, `Mutex`, `OnceLock`, `thread_local!`, atomics,
  `Instant`.
- **Not built:** a proc-macro attribute, JSON, a repetition profiler, a global profiler pointer, any dependency, any
  `unsafe` (`#![forbid(unsafe_code)]`), CPU-time or `rdtsc` timers, a per-site hash, a lock or an allocation on the hot path.

## 2. Data layout

**Slot** = six `AtomicU64` counters: hits, inclusive ns, exclusive ns, min, max, bytes = 48 B. Minimum starts at
`u64::MAX`, and a slot with 0 hits is not reported.

**Per-thread accumulator** = `Box<[Slot]>` of `BLOCKS + TRACKS` = 1 032 slots: 1 024 site slots plus one overflow slot
per track, so the overflow block keeps its track and the track totals still add up.

**Decision: `#[repr(align(64))]` on the slot (64 B, 16 B unused), not packed 48 B, not 128 B.**

| Layout | Slot | Array at 1 032 slots | Straddles a line (64 B / 128 B) | Hot ns per close (M, 40 hot sites) |
|:--|--:|--:|:--|--:|
| packed | 48 B | 49 536 B | 50% / 25% of slots | 1.26 |
| aligned 64 | 64 B | 66 048 B | never / never | 1.20 |
| aligned 128 | 128 B | 132 096 B | never / never | 1.19 |

- The owning thread is the **only writer** of its accumulator. No other thread touches a slot on the hot path, so false
  sharing between threads cannot arise whatever the slot size. `take()` reads only after the harness joined the threads.
- What padding buys is therefore only about one thread's own adjacent sites: with 48 B slots, half of the slots
  straddle a 64 B **cache line** (a quarter on the M-series' 128 B line), so a close touches two lines. Aligning to 64 B
  removes that on both line sizes, because 64 divides 128.
- What padding costs is footprint. The hot set is the sites actually opened (about 40 to 60 in the engine), not
  1 032: 60 slots are 3.8 KB at 64 B and 7.7 KB at 128 B, both far below the M3's 128 KiB L1d. The allocation is
  cold: 64 KiB per thread against 48 KiB (128 B would be 129 KiB per thread, all of an M-series L1d, so it is out).
- (M) The speed difference between the three is within noise (1.19 to 1.30 ns per close at 8 to 1 024 hot sites;
  4 and 8 threads with a slot array each: 1.24 to 1.50 ns, identical across layouts). The decision rests on
  never straddling a line on either line size, at 16 KB of extra memory per thread, rather than on speed.

**Per-site `static`** (made by the macro): `Site { track: u8, name: fn() -> &'static str, file, line, module_path,
index: AtomicU16 }`. `index` starts at `UNSET` and takes `CLAIMING` while registering; both are above `BLOCKS + TRACKS`,
so the hot path tests one comparison.

**Registry** (process-wide, no reset clears it): `Mutex<Vec<Entry>>`, where `Entry` is `&'static Site` plus the
name resolved once at registration, before the claim, so a panicking name cannot strand the site (`function!` computes it from `type_name`, cold only). **Counter:** one `AtomicU16`
`NEXT`.

**Registration** (cold, once per site per process):
1. Compare-exchange `index` from `UNSET` to `CLAIMING`; exactly one thread wins. A loser waits (`yield_now`) until
   `index` is a real slot.
2. The winner takes `n = NEXT.fetch_add(1)`, which only winners do, so no slot is wasted. If `n < BLOCKS`, it pushes
   the entry under the mutex and publishes `index = n`. Otherwise it publishes `index = BLOCKS + track` (the overflow
   slot of its track) and increments `OVERFLOWED`.
3. Results report the overflow slots as blocks named `<overflow>`, one per track that has hits, so a table that
   overflowed is visible and the track totals stay exact.

The CAS is what stops two threads racing on one site from getting two indices (mutant "load then store"), and the
counter is what stops two sites sharing a slot (bug e) or a site first seen after `take()` reusing a live one:
`take()` never touches `NEXT` or the registry.

**Thread accumulators:** `thread_local!` holds `Arc<Accum>` and one `Cell<u64>`. The first open on a thread allocates the
`Accum` and pushes a clone of its `Arc` into `ACCUMS: Mutex<Vec<Arc<Accum>>>`, once per thread. Sharing with `take()`
needs no `unsafe`: both sides hold an `Arc` to atomics.
**`take()`:** lock `ACCUMS`; for each accumulator, read `Arc::strong_count` first; merge every slot with hits (sums;
min of mins; max of maxes) and zero it; if the count was 1 the thread has ended, so drop the accumulator after
merging (no writer is left, so nothing is lost; the accumulator, about 66 KB and measured about 80 KB per thread, stays in the list until that next `take()`, so a program that starts waves of threads calls `take()` between the waves). **Thread exit before `take()`:** the
thread's `Arc` drops, the registry's stays, and the next `take()` reads the data. Then build tracks (sums of exclusive
times, hits) and blocks from the registry. `take()` also restarts the wall clock (finding 3). A
`take()` that runs while owners are still writing can lose or resurrect a count at the boundary (a plain load then
store on the owner's side); it is not unsafe, and the contract is "after the harness joined".
**`set_track_enabled`:** one `AtomicU32` mask, read with one relaxed load at open; the decision is made at open, so a
guard opened enabled still records at close.

## 3. Exclusive time: no stack of guards

The spec says "a per-thread stack of open guards". A stack is not needed. Each `Guard` stores the parent's running
child total (`saved`), and the thread holds one `Cell<u64>` child total:
- **open:** `saved = child.replace(0)`, then `start = now()`;
- **close:** `end = now()`, `incl = end - start`, `excl = incl.saturating_sub(child)`, `child = saved + incl`, then add
  to the slot.

This is a stack held in the guards themselves: no `Vec`, no push, no allocation. It is correct for **recursion** (each
instance owns its `saved`, the slot is shared), for **children on other tracks** (the subtraction ignores the
track, which is what makes the track totals add up, to the exclusive time of the root spans open, summed over threads, and not to the wall time), and for **early return** (`Drop` runs). Exclusive times telescope,
so over one root they sum to the root's inclusive time. A recursive site's inclusive time counts re-entered time once
per level, its exclusive time does not. A guard dropped out of LIFO order (an explicit `drop(outer)` before the
inner) degrades to a saturated, never negative, exclusive time. `Guard` is made `!Send` (a private marker), because it
closes into the accumulator of the thread that opened it. `try_with` guards a close during thread teardown.

## 4. Cost of open + close, and at 16k nodes with 10x history

| Component | ns (M) |
|:--|--:|
| `Instant::now`, one call (a pair, open + close: 35.1 to 37.4) | 17 to 21 |
| relaxed load of the track mask; load of `site.index`; two thread-local accesses | about 2 |
| child-total swap and the six relaxed load + store of the slot (layout, above) | about 1.2 |
| **prototype open + close, whole (one leaf guard, 3 runs, 4 nested guards)** | **37 to 42 per guard** |
| a disabled track (one load, no clock) | 1.9 |

So the clock is about 90% of the cost: about 40 ns a span on this Mac, set by `Instant::now`, which is
`mach_absolute_time`. **The tick is 41.7 ns (24 MHz): the smallest step I saw was 41 ns**, so one span's duration is
quantised to that, and a span shorter than a few ticks reads as 0 or 42 ns (sums over many spans stay unbiased). Linux
(`CLOCK_MONOTONIC`) and Windows (QPC) are not measured here; P7 measures them per host.

**Rule for `seams`:** no stage shorter than 20x the cost, about 0.8 µs on this Mac, gets a block of its own; read it
as 1 µs. A per-file stat or read (a few µs) clears it; a digest of a small file may not.

**At 16k nodes, 10x history:** a node has 1 + 10 amendments + 2 comments = 13 files, so 208 000 files. R02 measured a
warm read at about 4.5 µs per file (linear), so about 0.94 s. **Assumption: 300 000 spans per read** (one stat span per
file, plus per-read stage spans: about 1.4 per file). Added time: 300 000 x 40 ns = **12 ms, about 1.3% of the read**.
The negative control's 3% budget (28 ms) is exhausted at about 700 000 spans, so `engine_spans` should stay below
about 3 spans per file on the warm path. A cold read with about 6 spans per file (1.25 M spans) adds about 50 ms.

## 5. Findings for the sub-coordinator (answer with "go" or "change")

1. **`Guard::new(track, name, file, line)` cannot carry the per-site `static`** the spec and R01 require (an index
   cached in the site, not looked up). Without it, each open must hash `(file, line)`, which is the thing bug (e) and
   "the hot path never hashes" rule out. I propose replacing the `#[doc(hidden)]` constructor with `Guard::open(&'static
   Site)` and having the macros expand to a `static SITE`. The macro forms and every public item stay. Only the hidden
   constructor changes, and `rdm-engine` calls only the macros.
2. The spec's "per-thread stack of open guards" is replaced by section 3 (same result, no stack). The `accum.rs` deliverable then holds `Accum`, `Slot` and the child total.
3. I propose that `take()` restarts the wall clock as well as zeroing, so successive `take()` calls are windows and `wall_ns` matches the sums. The scaffold's doc says "from the last `reset` (or the start)", which would leave `wall_ns` growing across takes. Say "change" if you want the doc followed as written.
4. The frozen `ProfileBlock::mb_per_s` already exists in the stub, so Step 2 item 3 reduces to a test (`mb_per_s_uses_inclusive_seconds`) and no new method.
5. The overflow report is one `<overflow>` block per track (a new name, no new public item).
