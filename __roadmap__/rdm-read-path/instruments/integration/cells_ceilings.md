# Cells: the two D ceilings

**Goal**: The two P3 ceilings of option D that `bench_cells` left `Unsupported` measure what R01 asks: `ceiling_decode_typed` decodes the sampled record bytes straight into `rdm-schema`'s types with `serde_json`, beside `ceiling_decode_value` (decode through `serde_json::Value`, today's path); `ceiling_digest` times `rdm_engine::cache::digest_for_bench`, the cache's own hash, over the same bytes, and reports MB/s. Added by amendment A1 at the `rdm-bench` merge.
**Pre-conditions**:
- [x] `serde_json` is a normal dependency of `rdm-bench` and `rdm_engine::cache::digest_for_bench` exists in profile builds (coordinator commit at the `rdm-bench` merge; `Cargo.lock` unchanged)
- [x] `bench_cells` is merged into `feat/rdm-read-path`
**Success Gates**:
- ✅ [run] `cargo test -p rdm-bench --features profile --test cells --locked` passes, with a test showing that each of the two cells runs on a small aged campaign, makes the system-call signature its `PathDef` declares (no store calls during the timed region, as for `ceiling_decode_value`), and writes a kept row instead of an `unsupported:` excluded row
- ✅ [run] `ceiling_decode_typed` decodes into the same record types the engine decodes into, and a test asserts that the typed decode and the `Value` decode of the same sample give equal records, so the two ceilings compare the same work (met in `prepare`, which fails the run on any unequal record; `Bytes` gives a test no way to read a cell's output, so the typed-into-`Value` mutant shows as a failed run)
- ✅ [run] Each new test seen red against a plausible mutant, recorded in `__reports__/rdm_read_path_efficiency/leaves/cells_ceilings/01-report.md` (mutant, commit, failing test): the typed cell decoding into `Value` instead; the digest cell hashing an empty slice; the bytes left out of the digest row (no MB/s)
- ✅ [run] `uv run crates/rdm-bench/study/check_coverage.py` on a small matrix that includes both cells passes **without** `--allow-unsupported`
- ✅ [run] `uv run crates/rdm-bench/study/hygiene.py cells_ceilings` passes
- ✅ [static] Its consumers (`seams`, `pilot`, the runs, `architecture_report` weighing option D) can use the output as it is
**References**: [R01 Part 1, P3](../../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — the ceilings for option D; `__reports__/rdm_read_path_efficiency/leaves/bench_cells/01-report.md` — findings D1 and E2; `crates/rdm-bench/src/cells/ceilings.rs` — the `Unsupported` stubs and `ceiling_decode_value`

## Step 1: Build the two cells and their tests
**Goal**: Both ceilings measure, each held to its signature and to the work it claims.
**Implementation Logic**:
Replace `typed_unsupported` and `digest_unsupported` in `ceilings.rs`, reusing the sample `ceiling_decode_value` already prepares (`State::Bytes`), its `black_box` discipline and its byte accounting. The digest ceiling compiles only in profile builds (where `digest_for_bench` exists); in a profile-off build it keeps answering `Unsupported`, which is right, since every ceiling cell is a `build_profile = on` row of `cells_expected.csv`. Tests go in `tests/cells.rs` beside the other ceiling tests. A defect in a file outside this leaf's globs is reported to the coordinator, not patched.
**Deliverables**: `crates/rdm-bench/src/cells/ceilings.rs`: fns `decode_typed`, `digest_bytes` (replacing `typed_unsupported`, `digest_unsupported`); `crates/rdm-bench/tests/cells.rs`: tests `ceiling_decode_typed_matches_value_decode`, `ceiling_digest_reports_bytes`
**Consistency Checks**: `cargo test -p rdm-bench --features profile --test cells --locked ceiling_` (expected: PASS)
**Commit**: `feat(rdm-bench): measure the typed-decode and digest ceilings`

## Step 2: Mutants and report
**Goal**: The evidence is on record.
**Implementation Logic**:
Apply each mutant as a temporary patch, record the failing test, revert. Write `01-report.md` with the mutant table, the per-record time of both decode ceilings and the digest MB/s on a 1.6k aged campaign (profile-on, release), and what was reused.
**Deliverables**: `__reports__/rdm_read_path_efficiency/leaves/cells_ceilings/01-report.md`: sections "Mutants", "First numbers", "Reused"
**Consistency Checks**: `test -s __reports__/rdm_read_path_efficiency/leaves/cells_ceilings/01-report.md` (expected: PASS)
**Commit**: `docs(reports): record the D ceilings' mutants and first numbers`
