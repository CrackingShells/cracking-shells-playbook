# Harness fixes for the rerun

**Goal**: The study contract and the harness carry what the rerun needs, in one change: the four fixes of report 07 section 8, the read setting as a cell factor, the drift-control set and the contract rows of the new ceilings
**Pre-conditions**:
- [ ] `store_read_setting` is merged
**Success Gates**:
- ⬜ [run] `late_reads` is a column of `runs.csv`, recorded by the concurrency cells; the baseline's datasets declare it missing with a declared code, and `study_contract.py compare` shows a baseline manifest and a new sample swappable
- ⬜ [run] The SQ3 window is the larger of 30 s and a stated multiple of the longest read seen in warm-up, written in the manifest; a run whose window holds fewer than a stated number of reads is flagged in the row
- ⬜ [run] `matrix` refuses a process count whose projected memory (per-handle resident from the P4 rows) exceeds the host's free memory, and prints why; the Mac's 30-process cell is a redesign-only reading and its gain is read at 16 processes
- ⬜ [run] `read_setting` is a column of `runs.csv` (baseline value `full`) and a factor of `cells_expected.csv`, and `matrix --read-setting <v>` selects it
- ⬜ [run] The drift-control set (the 1.6k cells on today's path) is a named cell group, `drift_control`
- ⬜ [run] The dictionary and the cost table carry `ceiling_read_unchecked`, `ceiling_reverse_index_incremental` and `ceiling_plan_batch`
- ⬜ [run] `study_contract.py check` prints RESULT=OK on `manifest.json` and every simulated manifest; `check_coverage.py` and `test_budget.py` pass
- ⬜ [static] CI power (steering question 5) is not decided here; the leaf report states what each answer would change
- ⬜ [run] `uv run crates/rdm-bench/study/hygiene.py harness_rerun_fixes` passes
- ⬜ [static] Its consumers (`ceilings_redesign` (its rows), the reruns, `analysis_gain_lens`) can use the output as it is (the coordinator's sanity read of the diff at merge: an existing equivalent of each new helper, leftovers, the hot path's cost)
**References**: [R08 Redesign as gated experiments](../../../../../../../../../../../../__reports__/rdm_read_path_efficiency/08-design_redesign_experiments_v0.md) — R07 section 8 (the four fixes); [R07 Architecture report v0](../../../../../../../../../../../../__reports__/rdm_read_path_efficiency/07-architecture_read_path_v0.md) — the direction; [Campaign README, Gotchas](../../../../../../../../../../../../__roadmap__/rdm-read-path/README.md) — the shared preamble (no leaf is alone), quoted in every brief; [Redesign README, Gotchas](../README.md) — the product-code charter

## Step 1: One change to the contract
**Goal**: Every dataset of the rerun is swappable with the baseline's.
**Implementation Logic**:
Change the dictionary once for `late_reads`, `read_setting` and the three ceilings, and regenerate `cells_expected.csv` from the manifest. Show `compare` passing between a baseline manifest and the new sample.
**Deliverables**: `crates/rdm-bench/study/dictionary.json`, `cells_expected.csv`, `cost_table.csv`, `manifest.json`
**Consistency Checks**: `uv run /Users/hacker/.claude/plugins/cache/cracking-shells/designing-tests/1.1.0/skills/designing-tests/scripts/study_contract.py check crates/rdm-bench/study/manifest.json` (expected: PASS)
**Commit**: `feat(rdm-bench): carry the read setting and late reads in the study contract`

## Step 2: The harness fixes
**Goal**: The rerun's cells are sized and stated, not implied.
**Implementation Logic**:
Record `late_reads`; size the SQ3 window; add the memory refusal; add `--read-setting` and the `drift_control` group, reusing the matrix's projection and its refusal path.
**Deliverables**: `crates/rdm-bench/src/cells/concurrency.rs`, `matrix.rs`, `main.rs`, `csv.rs`, `builders.rs`
**Consistency Checks**: `cargo test -p rdm-bench --locked` (expected: PASS)
**Commit**: `fix(rdm-bench): size the rerun's windows and process counts`
