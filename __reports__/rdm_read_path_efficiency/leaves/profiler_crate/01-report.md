# stichotrope-rs: leaf report (leaf `profiler_crate`)

Date: 2026-12-04. Branch `task/rdm-read-path-profiler_crate`. The design note is `00-design.md`; the
sub-coordinator answered "go" with the rulings and conditions it records in section "Findings" below.

## Mutants G4

Each mutant was applied as a temporary patch on the commit named, the named test binary run, and the patch
reverted (`git diff` clean after each). "Failing tests" are the tests that went red.

| Mutant | Applied on | Failing tests |
|:--|:--|:--|
| a parent's exclusive time omits its child's subtraction (`excl = incl`) | `82ab2c3` | `exclusive_closure_nested`, `exclusive_closure_other_track_child`, `exclusive_closure_recursion`, `mb_per_s_uses_inclusive_seconds` |
| the macro binds `let _ = guard`, so the guard drops at once | `82ab2c3` | `guard_held_across_sleep_records_sleep`, `exclusive_closure_nested`, `exclusive_closure_other_track_child`, `exclusive_closure_recursion`, `disabled_track_child_stays_in_parent_exclusive` |
| a clock that does not advance across a sleep (a tick counter, the stand-in for process CPU time, R01 defect a) | `82ab2c3` | `guard_held_across_sleep_records_sleep`, `exclusive_closure_nested`, `exclusive_closure_recursion`, `disabled_track_child_stays_in_parent_exclusive` |
| MB/s over the block's exclusive seconds instead of its inclusive seconds (R01 bug f; a block has no track seconds, so the exclusive time is the stand-in) | `82ab2c3` | `mb_per_s_uses_inclusive_seconds` |
| (extra, condition b) a plain `-` instead of `saturating_sub` in the close | `82ab2c3` | `non_lifo_drop_never_panics_and_never_goes_negative` |

## Mutants G3 unit

| Mutant | Applied on | Failing tests |
|:--|:--|:--|
| two sites mapped to one slot by hashing `(file, line)`, no registry (R01 bug e) | `82ab2c3` | `distinct_sites_never_share_a_slot`, `overflow_slot_is_reported`, `same_site_race_registers_once` |
| `take()` also clears the registry, so a site first seen afterwards reuses a live slot | `82ab2c3` | `registry_survives_take`, `results_carry_what_the_site_wrote`, `same_site_race_registers_once`, `reset_discards_data_and_keeps_the_registry`, `thread_exit_before_take_keeps_data`, `names_are_carried_and_track_names_are_cut_to_32_bytes` |
| registration loads then stores instead of a compare-exchange | `82ab2c3` | `same_site_race_registers_once` |
| a site's name is taken from the previously registered site | `82ab2c3` | `results_carry_what_the_site_wrote`, `registry_survives_take`, `reset_discards_data_and_keeps_the_registry`, `thread_exit_before_take_keeps_data` |
| (extra, condition d) `take()` drops the accumulator of an ended thread without merging it | `82ab2c3` | `thread_exit_before_take_keeps_data`, `same_site_race_registers_once` |

All tests were also seen red against the scaffold's no-op bodies before any body was written (21 of 21 tests).
The first run of the non-LIFO test did not catch the plain `-` mutant (its inner guard outlived the outer one, so
nothing underflowed); the test was rewritten so the outer guard outlives the inner by 5 ms, and that mutant is
now red. That fix was folded into the Step 2 commit.

## Cost, for `engine_spans` and `seams`

Measured on an Apple M3 Pro, release build, with the real crate (scratch bench, not in the tree):

| What | ns |
|:--|--:|
| `Instant::now` (one call) | 17 to 21 |
| a `now` + `elapsed` pair | 35 to 38 |
| one open + close of a leaf guard (3 runs of 20 M) | 43.4 to 43.5 |
| four nested guards, per guard | 42.9 |
| a disabled track (one relaxed load, no clock) | 1.9 |
| smallest clock step seen (24 MHz tick) | 41 |

- **Rule:** no stage shorter than 20 times that cost, about 0.9 µs on this Mac (read it as 1 µs), gets a block of its
  own. Linux and Windows are not measured here; P7 measures them per host.
- **Span budget at 16k nodes with 10x history:** 13 files per node, 208 000 files; a warm read costs about
  4.5 µs per file, about 0.94 s (R02). **`engine_spans` and `seams` should assume 300 000 spans per read** (about
  1.4 per file) and **stay below about 3 spans per file on the warm path**: at 43 ns, 300 000 spans add about 13 ms
  (1.4%), and the negative control's 3% budget (28 ms) is reached at about 650 000 spans. A cold read at about 6
  spans per file (1.25 M spans) adds about 54 ms.
- The tick is 41.7 ns, so one span's duration is quantised to it. Sums over many spans stay unbiased; a single
  short span reads as 0 or 42 ns.

## Reuse

- The scaffold's frozen surface, README and `CSV_COLUMNS`, kept as written; `ProfileBlock::mb_per_s` already existed
  and is kept, with its test `mb_per_s_uses_inclusive_seconds`.
- `rdm-engine/src/span.rs` (colgrep): `span!` forwards its arguments to `block!`, so the macro forms are the
  contract and were not changed.
- `check_default_build.py` (G1) and the `profiler_crate` globs of `owned_paths.toml`.
- Everything else is `std` (`Arc`, `Mutex`, `OnceLock`, `thread_local!`, atomics, `Instant`). colgrep found no
  existing accumulator, registry, thread-local or clock code in `crates/`; `fs.rs::TEMP_COUNTER` is a temp-file
  counter in another crate, so nothing was shared. One helper module in the tests, `tests/common/mod.rs`
  (`fresh`, `block`, `repeat10!`), is shared by the four test binaries rather than copied.

## Findings

For the coordinator.

1. **A change to a frozen hidden item (ruling 1).** `#[doc(hidden)] Guard::new(track, name, file, line)` is replaced
   by `#[doc(hidden)] Guard::open(&'static Site)`, because the per-site `static` has to carry the cached slot. The three macro
   forms and every documented public item are unchanged. Two hidden items are new: the type `Site` and the macro
   `__site!` (it keeps the four macro arms from repeating the `static`). `function_name` is unchanged.
2. **The `track` argument of `block!`, `function!` and so of `span!` must now be a compile-time constant**, because
   each expansion owns a `static`. A track at or above `TRACKS` fails to compile. `rdm-engine`'s `CALL`, `IO` and
   `COMPUTE` are constants, so nothing there changes; a call site that passed a runtime `u8` would stop compiling.
   The `name` argument is likewise a constant expression.
3. **A semantic change to the scaffold's doc (ruling 3).** `take()` also restarts the wall clock, so `wall_ns` is the
   length of the window since the last `take()` or `reset()` (or the first use of the profiler). The doc comments of
   `take`, `reset` and `ProfilerResults::wall_ns` say so, and `wall_ns_restarts_at_take` guards it.
4. **`ProfileBlock::mb_per_s` was already in the scaffold's stub**, so Step 2 item 3 added only its test.
5. **The overflow report (ruling 5):** one block named `<overflow>` per track that has hits, with an empty `file` and
   line 0; track totals include it. `overflow_slot_is_reported` asserts the name, the track, and the totals.
6. **The exclusion tests are in their own binary.** The registry is process-wide and the 1 100-site tests use every
   slot, so `distinct_sites_never_share_a_slot` and `overflow_slot_is_reported` are in `tests/overflow.rs` (sharing
   one workload through a `OnceLock`), not in `tests/registry.rs` as the spec lists. The consistency check for Step 3
   is `--test registry --test overflow`.
7. **Spec items not built as written.** (a) The spec's "per-thread stack of open guards" is the stack-free
   scheme of the design note (ruling 2). (b) `Site` has no `module_path` field: the frozen `ProfileBlock` has no
   field for it, so it would be dead data, and the hygiene gate forbids `allow(dead_code)`. (c) `Site::name` is a
   function pointer called once at registration, so `function!` can compute its name from `type_name`.
8. **Condition notes.** A guard on a disabled track is inert (`start` is `None`: no clock, no thread state). The
   index load on the hot path is `Acquire`, not `Relaxed` as the spec says, so a thread that sees a slot also sees its
   registry entry (free on x86 and arm64). Registration has no panic path between the claim and the publish, takes a
   poisoned mutex over with `into_inner`, and its losers wait with `yield_now`, which ends because the winner's
   only steps are an atomic add, a lock and a write. `Guard` is `!Send` and `!Sync`. Thread-local access is `try_with`
   in open and close.
9. **Step order.** The Step 2 commit holds the registry, `take()` and `set_track_enabled` too, because the closure
   tests read their results through `take()`; Step 3 adds the wall-clock window, the names, `reset`, and the G3 tests.
10. **Not covered by a test, on purpose (condition f).** The speed claim; `seams` measures it.
11. **Scratch.** The benches for the design note and for this report were in the scratchpad and are deleted.
