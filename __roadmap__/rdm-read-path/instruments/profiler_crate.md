# Profiler crate (stichotrope-rs)

**Goal**: `crates/stichotrope-rs` implements the profiler behind the scaffold's frozen surface (per-thread accumulators, a never-reset site registry, exclusive-time closure, bytes, CSV export) with G4 and the unit part of G3 seen red against named mutants, and no dependency. **[verifier]** A fresh verifier attacks it (R01 verifier table, plus the sanity line).
**Pre-conditions**:
- [ ] `scaffold` is merged into `feat/rdm-read-path`, so `crates/stichotrope-rs` has its public surface with no-op bodies
- [ ] For Steps 2 to 5: the (sub-)coordinator has read `__reports__/rdm_read_path_efficiency/leaves/profiler_crate/00-design.md` and said "go"
**Success Gates**:
- ✅ [static] The design note `__reports__/rdm_read_path_efficiency/leaves/profiler_crate/00-design.md` exists and answers R01's question: the per-thread accumulator's layout (one slot per cache line or not) and the estimated cost of open + close, with the colgrep hits for what was reused
- ✅ [run] `cargo test -p stichotrope-rs --locked` passes, including `exclusive_closure_nested`, `exclusive_closure_recursion`, `exclusive_closure_other_track_child`, `guard_held_across_sleep_records_sleep`, `mb_per_s_uses_inclusive_seconds` (G4) and `same_site_race_registers_once`, `distinct_sites_never_share_a_slot`, `registry_survives_take`, `overflow_slot_is_reported` (G3, unit part)
- ✅ [run] G4 seen red against each of these mutants, each recorded with its commit and failing test in `__reports__/rdm_read_path_efficiency/leaves/profiler_crate/01-report.md`: a parent whose exclusive time omits its child's subtraction; a macro that binds the guard as `let _ = guard` (dropped at once); a clock that does not advance across a sleep (a CPU-time stand-in, R01 defect a); MB/s computed against the track's seconds instead of the block's inclusive seconds (R01 bug f)
- ✅ [run] G3 unit part seen red against each of these mutants, recorded the same way: two sites mapped to one slot by hashing `(file, line)` without the registry (R01 bug e); `take()` that also clears the registry, so a site first seen afterwards reuses a live slot; a registration that loads then stores instead of a compare-exchange, so two threads racing on one site get two indices; a site whose name is taken from the previously registered site (a mislabelled block)
- ✅ [run] `cargo test -p stichotrope-rs --locked csv_keeps_stichotrope_columns` passes: the first nine columns of `write_csv` are Stichotrope's (`Track, Block Name, Hit Count, Total Time (ns), Avg, Min, Max, % Track, % Total`), followed by `Exclusive Time (ns), Bytes, File, Line`
- ✅ [run] `uv run crates/rdm-bench/study/check_default_build.py` passes (G1: the crate lists no dependency, the default engine build does not see it) and `cargo clippy -p stichotrope-rs --all-targets --locked -- -D warnings` passes
- ✅ [static] Open + close cost is estimated in the design note so that `seams` can measure it against the µs-scale stages; no stage shorter than about 20× that cost gets a block of its own
- ✅ [static] A verifier attacks the G3 and G4 mutants, races when merging threads, the overflow slot and the feature-unification trap (R01 verifier table, plus the sanity line: an equivalent of each new helper that already existed, leftovers in the diff, the hot path's cost, fit to consumers)
- ✅ [run] `uv run crates/rdm-bench/study/hygiene.py profiler_crate` passes
- ✅ [static] Its consumers (`engine_spans`, `bench_cells`, `seams`, the redesign) can use the output as it is
**References**: [R01 Part 2, feature map and Guards](../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — the behaviour to port, bugs (e) and (f), defects (a) to (d), G3 and G4; [R01 Part 3, "A design note first"](../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — the note's contents; [R04 CppProfiler and Stichotrope](https://github.com/LittleCoinCoin/CppProfiler) — the design origin, read with colgrep

## Step 1: Design note
**Goal**: The layout and the cost of the hot path are decided on paper and approved before any body is written.
**Implementation Logic**:
Write one page. Cover: what exists and is reused (the scaffold's surface; the `RecordingFs` shape is not relevant here), with colgrep hits; the data layout, namely the per-thread accumulator array of `BLOCKS` slots of u64 counters, whether a slot is padded to a cache line (and the size consequence at `BLOCKS` = 1024), and the per-site `static` with its `AtomicU16` index; the hot path (one relaxed load of the track mask, one `Instant::now`, a guard on the stack; at close, one subtraction and relaxed load + store per counter) with its cost in ns and, for a 16k × 10× read that opens a few hundred thousand spans, the added time; what is deliberately not built (no proc-macro attribute, no JSON, no repetition profiler, no global profiler pointer). The (sub-)coordinator answers "go" or "change" before Step 2.
**Deliverables**: `__reports__/rdm_read_path_efficiency/leaves/profiler_crate/00-design.md`
**Consistency Checks**: `test -s __reports__/rdm_read_path_efficiency/leaves/profiler_crate/00-design.md && grep -q 'cache line' __reports__/rdm_read_path_efficiency/leaves/profiler_crate/00-design.md` (expected: PASS)
**Commit**: `docs(reports): design the stichotrope-rs accumulators`

## Step 2: Guards first, then guard and exclusive closure
**Goal**: A `Guard` records inclusive and exclusive time, min, max and bytes into its site's slot, and exclusive times close under nesting, recursion and children on other tracks.
**Implementation Logic**:
1. Write the G4 tests first in `crates/stichotrope-rs/tests/closure.rs`: nested blocks, a recursive site, a child on another track, an early return, and a guard held across a known sleep (it must record at least the sleep). Each fails against the no-op bodies.
2. Implement the open and close path: the macro binds the guard to a hidden named variable; the `Guard` keeps `start` in itself; `Drop` adds inclusive time, exclusive time (inclusive minus children, tracked by a per-thread stack of open guards), min, max and bytes through `add_bytes`. Timing uses `std::time::Instant`. Track totals are sums of exclusive times.
3. Add `ProfileBlock::mb_per_s`, the one place bytes over inclusive seconds is computed (R01 bug f); it is an addition to the scaffold's surface and is reported to the coordinator as such.
**References**: [R01 Part 2, defects (a), (c), (d), bug (f)](../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — what the tests must catch
**Deliverables**: `crates/stichotrope-rs/src/lib.rs`: macros `block`, `function`, type `Guard` (`add_bytes`, `Drop`); `crates/stichotrope-rs/src/accum.rs`: type `ThreadAccum`, per-thread stack of open guards; `crates/stichotrope-rs/tests/closure.rs`: tests `exclusive_closure_nested`, `exclusive_closure_recursion`, `exclusive_closure_other_track_child`, `guard_held_across_sleep_records_sleep`, `mb_per_s_uses_inclusive_seconds`
**Consistency Checks**: `cargo test -p stichotrope-rs --locked --test closure` (expected: PASS)
**Commit**: `feat(stichotrope-rs): record inclusive and exclusive time per guard`

## Step 3: Site registry, threads and the overflow slot
**Goal**: Sites get stable slots that no reset clears, threads accumulate without locks on the hot path, and `take()` merges them.
**Implementation Logic**:
1. Write the G3 unit tests first in `crates/stichotrope-rs/tests/registry.rs`: eight threads opening one site register it once; 1 100 distinct sites never share a slot below `BLOCKS` and the rest land in the overflow slot, which the results report; a site first seen after `take()` does not reuse a live slot; every site's name, file, line and track in the results equal what was written at the site.
2. Implement the registry: a `static` per site (`track`, name, `file!()`, `line!()`, `module_path!()`, `AtomicU16` index), an index taken from a global counter with a compare-exchange, a registry no reset clears, and one overflow slot past `BLOCKS`. The per-thread accumulator is allocated on first use and registered once under a mutex; the owning thread writes with relaxed load + store; `take()` merges after the harness joins its threads and zeroes the accumulators, never the registry. `set_track_enabled` is one process-wide atomic mask read with one relaxed load at open; `set_track_name`, `set_name` and `reset` follow the scaffold.
**References**: [R01 Part 2, feature map rows "Call-site identity and slots", "Threads", "Results"](../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — the behaviour; bug (e) — the slot-occupancy defect to avoid
**Deliverables**: `crates/stichotrope-rs/src/registry.rs`: type `Site`, fn `register`, const overflow index; `crates/stichotrope-rs/src/lib.rs`: fns `take`, `reset`, `set_name`, `set_track_name`, `set_track_enabled`; `crates/stichotrope-rs/tests/registry.rs`: tests `same_site_race_registers_once`, `distinct_sites_never_share_a_slot`, `registry_survives_take`, `overflow_slot_is_reported`, `results_carry_what_the_site_wrote`
**Consistency Checks**: `cargo test -p stichotrope-rs --locked --test registry` (expected: PASS)
**Commit**: `feat(stichotrope-rs): register sites once and merge per-thread accumulators`

## Step 4: Results and CSV export
**Goal**: `take()` returns `ProfilerResults` that the harness maps into `stages.csv`, and `write_csv` keeps Stichotrope's readers working.
**Implementation Logic**:
Test first: `csv_keeps_stichotrope_columns` parses the output header and one row. Implement `ProfilerResults { name, wall_ns, tracks, blocks }` assembly (tracks that have hits, proportions left to the export and the analysis) and `write_csv` with Stichotrope's nine columns first, then `Exclusive Time (ns), Bytes, File, Line`. Update the crate README so it credits CppProfiler (MIT) and Stichotrope (AGPL-3.0) and describes what was changed from CppProfiler and why (R01 defects and bugs).
**Deliverables**: `crates/stichotrope-rs/src/lib.rs`: fn `write_csv`, types `ProfilerResults`, `ProfileTrack`, `ProfileBlock`; `crates/stichotrope-rs/tests/csv.rs`: test `csv_keeps_stichotrope_columns`; `crates/stichotrope-rs/README.md`
**Consistency Checks**: `cargo test -p stichotrope-rs --locked --test csv` (expected: PASS)
**Commit**: `feat(stichotrope-rs): export results as Stichotrope-compatible CSV`

## Step 5: Seen red, mutant tables
**Goal**: Each guard is shown to catch its plausible bug, and the evidence is on record.
**Implementation Logic**:
For each mutant in the Success Gates, apply it as a temporary patch, run the named test, record the failure, revert the patch (nothing is left in the tree, and scratch stays in the scratchpad). Write `01-report.md` with two mutant tables (G4, G3 unit part) with columns mutant, commit it was applied on, failing test; the design note's open + close estimate for `seams`; what was reused; and the scaffold-surface additions (`mb_per_s`) as findings.
**Deliverables**: `__reports__/rdm_read_path_efficiency/leaves/profiler_crate/01-report.md`: sections "Mutants G4", "Mutants G3 unit", "Reuse", "Findings"
**Consistency Checks**: `cargo test -p stichotrope-rs --locked && uv run crates/rdm-bench/study/check_default_build.py` (expected: PASS)
**Commit**: `docs(reports): record the stichotrope-rs mutant tables`
