# Derived views

**Goal**: A read after another process's change applies only the changed records, through the same function a write commits with.
**Pre-conditions**:
- [ ] `../engine_write.md` is `done`
**Success Gates**:
- ⬜ [run] `cargo test --workspace --locked`, `cargo test --workspace --features rdm-engine/profile --locked` and `cargo +1.88 check --workspace --locked` pass
- ⬜ [run] `uv run crates/rdm-bench/study/hygiene.py derived_views --base feat/rdm-write-path` passes
- ⬜ [static] Every guard this leaf adds or strengthens was seen red against a named or injected bug; the leaf report's mutant table lists mutant, commit and failing test
- ⬜ [static] Deletion list (R01 §5): a `colgrep` search scoped to the worktree finds none of this leaf's deleted symbols on the named path; confirms marked `// confirm:` are culled; probe code is deleted and its answer recorded
- ⬜ [static] The leaf built only its rows of R01 §4; any other symbol is an entry of R01's deviation log, dated and agreed by the coordinator. The leaf report gives lines added and removed
- ⬜ [run] The guards of R01 §8.2 listed as unchanged pass unmodified
- ⬜ [run] `cached_read_equals_cold_read` passes unmodified and now exercises `State::apply`; it went red against a mutant that skips the reverse-index delta
- ⬜ [run] The op-cost row "read after one outside change" is `Green`
- ⬜ [static] `Entries::build` is called only by `Store::open` and by the counted unknown-change fallback, and never while `Writer` is held (A1, R1 of R06)
- ⬜ [run] A reader whose shared snapshot is stale catches up through `journal::since` and `State::apply`, loading only the changed files; a whole rebuild happens only on `Gap` or a first open, and is counted. Seen red against a mutant that rebuilds on every stale snapshot. The bic-msi per-leaf run at 16k with 4 writers compares the Builder reader's longest call with `concurrency_probe`'s (added 2026-12-20: 256 to 287 s on bic-msi, 37 to 46 s on the Mac, 11.5 to 13.2 s on dlb2, 208,046 `load_file` calls, 94 % of the call; `__reports__/rdm_write_path/leaves/concurrency_probe/report.md`)
- ⬜ [run] The guard "no O(n) work under the writer lock" has every row `Green`: "write after another writer's write" flipped here, seen red against a mutant that calls `Entries::build` in `rebuild_if_stale`
- ⬜ [run] The engine's `State.reverse` is not a second `ReverseIndex` built from scratch on open or rebuild: it reuses `Campaign.refs` (built in bulk by `Campaign::open` since campaign_index) or derives only what `Campaign.refs` lacks, and the duplicated full build is deleted; cold open at 16k is measured before and after (campaign_index's verification, 2026-12-20)
- ⬜ [run] A refresh never runs `Revisions::build` (1.07–1.13 ms at 16k, about 1.8× the full fold's 0.62 ms, from its 16k leaf slot probes): revisions are kept by `Revisions::restructure` from the change, and `build` runs only on a first open or a counted `Gap` (revisions' verification, 2026-12-20)
- ⬜ [run] `validate_reads` costs a stat per read-set file, not a reread, when `engine_write`'s `run.validate_reads` p50 on any host exceeds its stat cost by more than the noise floor: `Entries` records each file's stat; or the leaf report shows, per OS, that the digest reread is within noise of a stat (engine_write deviation, 2026-12-20)
- ⬜ [run] The op-cost rows' `VisitKind::Shift` count (the cache tables' sorted-insert memmove in `Table::put`/`take`, 15 991 at 16k for one create) is constant from 160 to 16k nodes, seen red on today's `Table`; `engine_write` leaves those assertions `Red` for this leaf (engine_write's state-counter probe, 2026-12-20)
**References**: [R01 §4.6](../../../../../../../../__reports__/rdm_write_path/01-design_write_path_v0.md) — `Entries::changes`, `State::apply`, `State::marks`, `Store::diagnostics`; [R06 §5, §6](../../../../../../../../__reports__/rdm_write_path/02-architecture_concurrency_model_v0.md) — R1, R2, gap G1 (amended 2026-12-20, A1); `crates/rdm-engine/src/cache.rs`, `crates/rdm-engine/src/store.rs`

## Step 1: One apply path
**Goal**: Reads and writes patch `State` through `State::apply`.
**Implementation Logic**:
`Entries::changes` collects the records `walk`, `reread` and the journal catch-up saw `New` or `Gone`. Extract `State::apply` from `Store::commit`'s per-record patching, adding `Campaign::insert` or `remove`; `commit` calls it, leaving no copy behind. `rebuild_if_stale` calls `State::apply(entries.changes())`; `Entries::build` stays for `Store::open` and a counted fallback when the change set is unknown, and that fallback runs with the writer lock released, inside `engine_write`'s R2 loop (amended 2026-12-20). Flip the guard's last row. Add `refresh.apply`.
**Deliverables**: `crates/rdm-engine/src/cache.rs`: fn `Entries::changes`, `rebuild_if_stale`; `crates/rdm-engine/src/store.rs`: fn `State::apply`; `Store::commit` calling it
**Consistency Checks**: `cargo test -p rdm-engine --test cache --locked` (expected: PASS)
**Commit**: `perf(rdm-engine): apply outside changes instead of rebuilding`

## Step 2: Marks and diagnostics
**Goal**: `Store::diagnostics()` costs its answer.
**Implementation Logic**:
`State::marks` holds each node's mark diagnostics and the amendment-removed set, append-only since the store never deletes amendments; a node or an amendment naming it recomputes that node. `Store::diagnostics()` merges `file_diags`, `campaign.diagnostics()` and `marks`, three sorted sources. Delete `Store::mark_diagnostics` and its per-call pass, and `ReverseIndex::build` outside `Store::open`.
**Deliverables**: `crates/rdm-engine/src/store.rs`: field `State::marks`, fn `Store::diagnostics`; `mark_diagnostics` gone
**Consistency Checks**: `cargo test --workspace --features rdm-engine/test-support --locked` (expected: PASS)
**Commit**: `perf(rdm-engine): maintain mark diagnostics instead of recomputing them`

## Step 3: Per-leaf probe and leaf report
**Goal**: The coordinator sees whether this leaf's stages dropped as R01 §4 says.
**Implementation Logic**:
Probe, exploratory (R01 §9.1): on the Mac, `rdm-bench matrix --grid write_leaf_probe` (profile-on write cells at 1.6k and 16k × 10, n = 3) on this leaf's head, then `python -m rdm_analysis.gain_table --per-stage` against the Mac baseline. A stage that did not drop as the design says is a finding for the coordinator, not a gate failure. The probe's CSVs stay in the scratchpad; only the table goes in the report. Write the leaf report: rows built, deletion list checked, mutant table, stage deltas, lines added and removed, flags raised.
**Deliverables**: `__reports__/rdm_write_path/leaves/derived_views/report.md`
**Consistency Checks**: `uv run crates/rdm-bench/study/hygiene.py derived_views --base feat/rdm-write-path` (expected: PASS)
**Commit**: `docs(reports): record the derived_views leaf and its stage deltas`
