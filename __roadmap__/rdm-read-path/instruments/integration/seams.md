# Seams

**Goal**: The joints between the profiler, the engine spans, the harness and the analysis are checked end to end on the Mac: G3 (a planted per-call delay lands in the right block, in proportion to the calls), `seams.py`, the three controls, and the open + close cost in ns. **[verifier]** A fresh verifier attacks it and runs `seams.py` on data it produces itself (R01 verifier table, plus the sanity line).
**Pre-conditions**:
- [ ] Every level-1 leaf is merged into `feat/rdm-read-path`, and `cargo test --workspace --locked` and `cargo test -p rdm-engine --features profile --locked` pass on that tip
- [ ] For Steps 2 to 4: the (sub-)coordinator has read `__reports__/rdm_read_path_efficiency/leaves/seams/00-design.md` and said "go"
- [ ] The Mac is quiet (load below 1.5, nothing else building), because the controls time things
**Success Gates**:
- ✅ [static] The design note `__reports__/rdm_read_path_efficiency/leaves/seams/00-design.md` exists and answers R01's question: which checks run in `seams.py` and which already belong to a guard, so none is written twice
- ✅ [run] `cargo test -p rdm-bench --features profile --test seams --locked` passes: G3 end to end (a delay planted on `stat` through `CountingFs::with_stat_delay` appears in the block `load_file.stat`, in proportion to the calls made, and in no other block), the positive control (+50 µs per `stat` appears as +50 µs × files in the stat stage within 5%) and the closure control (on a single-thread run, exclusive times sum to the root's inclusive time within 5%, per thread)
- ✅ [run] G3 end to end seen red against each of these mutants, recorded with commit and failing test in `__reports__/rdm_read_path_efficiency/leaves/seams/01-report.md`: the `load_file.stat` span moved to wrap the digest (a mislabelled block); the `rev.tree_rev` span removed (a stage missing its block); `CountingFs` counting only node-file `stat`s (counts differ from the planted delay's calls); a span block name that differs between the engine and the stage list
- ✅ [run] `uv run crates/rdm-bench/study/seams.py --data <dir>` passes on a small matrix the implementer produces on the Mac, and it asserts that the macro and track names resolve in both crates, that every stage in `stages.csv` has a site in the engine or is a `CountingFs` row, that `CountingFs`'s call counts equal the planted delay's calls, that the unit is ns throughout, that `take()` maps into the contract's shape, that the data pass `study_contract.py check` and `check_coverage.py --cells`, and that the analysis (`run_battery`) runs on them
- ✅ [run] `uv run crates/rdm-bench/study/seams.py --negative-control` passes on the Mac: the same warm-read cell on the profile-off and the profile-on build differs by 3% or less in wall time — **met in another form (coordinator ruling 9e1c0b6, open to Eliott's veto):** the whole-build comparison is red (+5.76% [5.24, 6.54]); the build overhead with every track off passes (+0.62% [-0.33, 1.04]), and the span overhead (+5.04%, about 37 ns per span) is corrected per path in P1 and P3
- ✅ [run] seams.py seen red against each of these mutants: a stage name in the data with no site; a duration in µs; a `take()` row with a missing column
- ✅ [static] The open + close cost on the Mac is reported in ns in the leaf report, from a measurement of at least one million pairs; the figures for dlb2 and bic-msi come from the pilot, because `seams` runs only here (a gap in R01's "per host", reported as a finding)
- ✅ [static] A verifier runs `seams.py` on fresh data instead of trusting the implementer's run, and attacks whether each check duplicates a guard (R01 verifier table, plus the sanity line)
- ✅ [run] `uv run crates/rdm-bench/study/hygiene.py seams` passes (at ea4b4aa)
- ✅ [static] Its consumers (`pilot`, every run) can use the output as it is
**References**: [R01 Part 3, "`seams.py` asserts that"](../../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — the seven checks; [R01 Part 1, Controls](../../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — the positive, negative and closure controls; [R01 Part 2, G3 and "Measurement fidelity"](../../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — attribution and per-thread closure

## Step 1: Design note
**Goal**: Each check has one home, decided and approved before code.
**Implementation Logic**:
Write one page. Cover: what exists and is reused (G3's unit part and G4 in `stichotrope-rs`, G2 in the engine, G5 and G6 in `rdm-bench`, `CountingFs::with_stat_delay`, `check_coverage.py`, `study_contract.py`, `run_battery`), with colgrep hits; a table of the seven `seams.py` checks and the three controls against the guard that already covers each, so that only the uncovered ones are written here; the data layout of the small matrix the seam check runs on; the cost of the open + close measurement; what is not built (no second contract validator, no second coverage check). Pilot data do not exist before this leaf, so `seams.py` takes a data directory: it runs here on a small matrix produced on the Mac, and the pilot re-runs it on the pilot data (reported as a finding against R01, which lists "pilot data" among its checks). The (sub-)coordinator answers "go" or "change" before Step 2.
**Deliverables**: `__reports__/rdm_read_path_efficiency/leaves/seams/00-design.md`
**Consistency Checks**: `test -s __reports__/rdm_read_path_efficiency/leaves/seams/00-design.md && grep -q 'with_stat_delay' __reports__/rdm_read_path_efficiency/leaves/seams/00-design.md` (expected: PASS)
**Commit**: `docs(reports): design the seam checks`

## Step 2: G3 end to end and the in-process controls
**Goal**: Attribution is proved with the real engine, the real profiler and a planted delay.
**Implementation Logic**:
Write `crates/rdm-bench/tests/seams.rs` first, under the `profile` feature: `planted_stat_delay_lands_in_load_file_stat` (a campaign of 160 aged nodes opened and read through a `CountingFs` with a planted delay; after `take()`, the block's exclusive time grows by the delay times the `stat` calls, within 5%, and the other blocks do not), `every_listed_stage_has_a_block`, `positive_control_recovers_the_planted_delay` and `closure_control_sums_to_the_root`. Then fix whatever the test shows: a defect in `profiler_crate`, `engine_spans` or `bench_cells` code is reported to the coordinator, not patched here.
**Deliverables**: `crates/rdm-bench/tests/seams.rs`: tests `planted_stat_delay_lands_in_load_file_stat`, `every_listed_stage_has_a_block`, `positive_control_recovers_the_planted_delay`, `closure_control_sums_to_the_root`
**Consistency Checks**: `cargo test -p rdm-bench --features profile --test seams --locked` (expected: PASS)
**Commit**: `test(rdm-bench): prove attribution end to end with a planted delay`

## Step 3: seams.py and the negative control
**Goal**: One script checks every seam on any data directory and runs the negative control.
**Implementation Logic**:
Write `crates/rdm-bench/study/seams.py` (PEP 723, standard library plus `uv run` of the analysis project and of `study_contract.py`): the checks the design note left to it, `--data <dir>` for the data under test, and `--negative-control`, which builds the bench with and without `--features profile` in separate target directories under the scratchpad, runs the `control_overhead` cell on each, and fails if the wall times differ by more than 3%. Exit code only, each failure naming its check. Run it on a small Mac matrix, then plant each mutant (a stage name with no site, a µs duration, a missing column) in a copy of the data in the scratchpad and see it fail.
**Deliverables**: `crates/rdm-bench/study/seams.py`: fns `check_names`, `check_stage_sites`, `check_units`, `check_take_shape`, `check_data`, `check_analysis_runs`, `negative_control`, `main`
**Consistency Checks**: `uv run crates/rdm-bench/study/seams.py --data <scratchpad-matrix-dir>` (expected: PASS)
**Commit**: `test(rdm-bench): check the seams on any data directory`

## Step 4: Cost, mutants and report
**Goal**: The open + close cost and the mutant evidence are on record.
**Implementation Logic**:
Measure open + close on the Mac with an ignored test, `open_close_cost_ns` in `seams.rs` run explicitly with `--ignored --nocapture` in release mode, over at least a million pairs, and compare it against the shortest stage in the stage list (a stage shorter than about 20× that cost gets no block of its own: any that does is a finding). Apply the G3 mutants as temporary patches, record each failing test, revert. Write `01-report.md` with the mutant tables (mutant, commit, failing test) for G3 and for `seams.py`, the controls' results with their numbers, the open + close cost in ns, what was reused, and the findings.
**Deliverables**: `crates/rdm-bench/tests/seams.rs`: test `open_close_cost_ns` (ignored); `__reports__/rdm_read_path_efficiency/leaves/seams/01-report.md`: sections "Mutants G3", "Mutants seams.py", "Controls", "Open and close cost", "Findings"
**Consistency Checks**: `cargo test --release -p rdm-bench --features profile --test seams --locked open_close_cost_ns -- --ignored --nocapture` (expected: PASS)
**Commit**: `docs(reports): record the seam mutants, controls and profiler cost`
