# Seams: no load gate

**Goal**: `seams.py` and `tests/seams.rs` no longer wait for a quiet machine. They refuse to start while our own builders run, and record the load. Eliott, 2026-12-07: load is a covariate, not a gate.
**Pre-conditions**:
- [x] [M] `seams` is merged; `cargo test -p rdm-bench --features profile --test seams --locked` passes on the tip
**Success Gates**:
- ⬜ [run] `cargo test -p rdm-bench --features profile --test seams --locked` passes with no load wait: the quiet-gate helper and its threshold (load below 1.5, up to an hour of waiting) are gone from `tests/seams.rs`; a start-up check refuses, with the process ids, when our own `cargo`, `rustc` or `rdm-bench generate` runs, and records `load_avg_1m`
- ⬜ [run] `uv run crates/rdm-bench/study/seams.py --data <dir>` and `--negative-control` pass with `wait_quiet`, `GATE_LOAD`, `GATE_TRIES` and `GATE_WAIT_S` removed; the "take turns" lock stays; `--wait-quiet` is removed from the argument parser; `check_data` no longer asks for a kept row below a gate
- ⬜ [run] The negative control stays valid without a quiet machine: it alternates off and on builds in randomized order over at least 10 pairs and reports the interval, so that a loaded pair widens the interval instead of being waited out; the control's verdict (build overhead at most 3%) is unchanged from the ruling at 9e1c0b6
- ⬜ [run] A test seen red: with a planted second builder process the seam run refuses; with load 10 and no builder it runs
- ⬜ [run] `uv run crates/rdm-bench/study/hygiene.py seams_gate_free` passes
- ⬜ [static] Its consumers (`pilot`, every run) can use the output as it is
**References**: [Seams](../seams.md) — the checks this leaf edits; `__reports__/rdm_read_path_efficiency/03-design_harness_budget_v0.md` §9

**Cost.** The seam run is a small Mac matrix; removing the wait removes up to an hour of waiting, and adds 10 pairs of the 1.6k aged control (about 1 s each).

## Step 1: Red first
**Goal**: The two refusals are specified.
**Implementation Logic**:
Add `own_builders_block_the_run` and `load_alone_does_not_block_the_run` to `tests/seams.rs`.
**Deliverables**: `crates/rdm-bench/tests/seams.rs`: tests `own_builders_block_the_run`, `load_alone_does_not_block_the_run`
**Consistency Checks**: `cargo test -p rdm-bench --features profile --test seams --locked own_builders_block_the_run` (expected: FAIL)
**Commit**: `test(rdm-bench): specify the refusal of our own builders and the end of the load wait`

## Step 2: Remove the gate
**Goal**: No wait remains.
**Implementation Logic**:
Delete the gate from `seams.rs` and `seams.py`; keep `other_builders()` as the start-up check; record `load_avg_1m` in the seam output. Randomize the order of the negative control's pairs.
**Deliverables**: `crates/rdm-bench/tests/seams.rs`: the start-up check replaces the quiet gate; `crates/rdm-bench/study/seams.py`: fns `refuse_if_builders`, `negative_control` (randomized pairs); `wait_quiet` removed
**Consistency Checks**: `cargo test -p rdm-bench --features profile --test seams --locked && uv run crates/rdm-bench/study/seams.py --negative-control` (expected: PASS)
**Commit**: `refactor(rdm-bench): refuse our own builders in the seams instead of waiting for quiet`
