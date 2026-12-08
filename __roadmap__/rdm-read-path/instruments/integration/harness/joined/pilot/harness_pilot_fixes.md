# Harness pilot fixes

**Goal**: The two harness defects the pilot found are fixed before its tag: the matrix plants the stat delay of `control_planted_stat`, and `unpack` works on a read-only master packed by either tar. Each fix strengthens the guard that should have caught it; no test is added. (Amendment A4)
**Pre-conditions**:
- [ ] [M] `grid_ci_rows` is merged into `feat/rdm-read-path`, and `cargo test -p rdm-bench --locked` passes on that tip
- [ ] [N] Nothing of ours runs on dlb2 while this leaf checks `unpack` there: the coordinator says when the host is free
**Success Gates**:
- ⬜ [run] The guard `the_planted_stat_control_and_the_cold_open_each_run_in_a_session_of_their_own` (`tests/cells.rs`) also asserts that the planted cell's stat stage exceeds the base cell's by at least stat calls × `stat_delay_us` (less 5%), and was seen red on today's `run_session` (no plant) before green
- ⬜ [run] The guard `pack_unpack_keeps_nanosecond_mtimes` round-trips a master whose directories are read-only, as `generate` leaves them, and was seen red before green on Linux (dlb2, or the ubuntu job of `rust.yml`) on today's `unpack`
- ⬜ [run] On dlb2, `rdm-bench unpack` of an archive packed on the Mac (bsdtar) passes with the system tar and no shim on `PATH`, and `verify-copy` passes on the result. A one-off check, recorded in the report, never kept as a test
- ⬜ [run] On the Mac, `pack` then `unpack` of a 160-node master still passes with bsdtar; `cargo test --workspace --locked` and `cargo test -p rdm-bench --features profile --locked` pass
- ⬜ [static] The report lists every test this leaf changed, and for each the keystone it guards; it adds no test function, and every confirm written while building is deleted
- ⬜ [run] `uv run crates/rdm-bench/study/hygiene.py harness_pilot_fixes` passes
- ⬜ [static] Its consumers (the pilot's controls re-run on the tagged binary, `run_*`, `run_ci`) can use the output as it is
**References**: [Gap analysis A4](../../../../../../../__reports__/rdm_read_path_efficiency/05-gap_pilot_harness_defects_v0.md) — why; `__reports__/rdm_read_path_efficiency/leaves/pilot/01-report.md` (on `task/rdm-read-path-pilot`), Findings 1 and 2 — the evidence, the error lines and the shim the pilot used on dlb2; `crates/rdm-bench/src/main.rs` `run_cell` — how the cell path plants the delay

## Step 1: Plant the stat delay on the session path
**Goal**: `control_planted_stat` run by `rdm-bench matrix` (one cell per session) plants its delay as `rdm-bench cell` does.
**Implementation Logic**:
`run_session` builds `CountingFs::new()`; `run_cell` builds it `.with_stat_delay(...)` from the cell's `stat_delay_us`. A planted cell already runs alone in its session (the refusal at the top of `run_session`), so the session's `CountingFs` takes that cell's delay. Reuse `run_cell`'s construction rather than writing a second one. First strengthen the guard named in the gates so that it fails on today's code (the matrix at 160 nodes, the planted cell against its base, both read from the rows the matrix writes), see it red, then fix. While here, update the stale failure message of `matrix::tests::the_grid_has_its_cells_per_host_and_build` (it says to keep the CI rows by hand until `budget.py` writes them; `grid_ci_rows` made it do so); the counts it checks do not change.
**Deliverables**: `crates/rdm-bench/src/main.rs`: `run_session` (planted delay); `crates/rdm-bench/tests/cells.rs`: the strengthened guard; `crates/rdm-bench/src/matrix.rs`: the message of `the_grid_has_its_cells_per_host_and_build`
**Consistency Checks**: `cargo test -p rdm-bench --locked --test cells the_planted_stat_control` (expected: PASS, after it was seen FAIL on the unfixed `run_session`)
**Commit**: `fix(rdm-bench): plant the stat delay in a matrix session`

## Step 2: Unpack a read-only master with either tar
**Goal**: `unpack` works on Linux with GNU tar on an archive made by bsdtar, and still works with bsdtar on macOS and Windows.
**Implementation Logic**:
Two failures, both in `unpack` (`matrix.rs`): bsdtar lists every directory first with mode `dr-xr-xr-x`, so GNU tar cannot create files in them; and once extracted, Linux refuses to rename a read-only directory to another parent. The pilot's shim (GNU tar's `--delay-directory-restore`, then `chmod -R u+w`) shows what is needed, but bsdtar rejects that flag, so the fix cannot be a flag passed blindly. Choose the smallest change that works with both tars and leaves the unpacked master read-only as `generate` leaves it; say in the report what was considered. First make `pack_unpack_keeps_nanosecond_mtimes` round-trip a read-only master and see it red on Linux, then fix. The archive-order failure only shows with a bsdtar archive on Linux: check it once on dlb2 with a Mac-made archive (build in `~/rdm-fixes-target`, delete it after) and record the result; do not keep that as a test.
**Deliverables**: `crates/rdm-bench/src/matrix.rs`: `unpack` (and `unpack_into` or `remove_unpack_leftovers` if they change); `crates/rdm-bench/tests/cells.rs`: the strengthened `pack_unpack_keeps_nanosecond_mtimes`; `__reports__/rdm_read_path_efficiency/leaves/harness_pilot_fixes/01-report.md`: the fixes, the mutant table (mutant, commit, failing test), each changed test with the keystone it guards, the dlb2 check, and what was left on dlb2 (nothing)
**Consistency Checks**: `cargo test --workspace --locked && cargo test -p rdm-bench --features profile --locked && uv run crates/rdm-bench/study/hygiene.py harness_pilot_fixes` (expected: PASS)
**Commit**: `fix(rdm-bench): unpack a read-only master with GNU tar or bsdtar`
