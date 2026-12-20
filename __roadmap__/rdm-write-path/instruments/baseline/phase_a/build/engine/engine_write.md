# Engine write

**Goal**: `Store::run` mutates the campaign in place under an undo log, checks only what the batch changed, and validates what it read instead of statting every node.
**Pre-conditions**:
- [ ] `../campaign_index.md`, `../revisions.md` and `../change_journal.md` are `done`
- [ ] `concurrency_probe`'s answer on watcher gaps is read: if a watcher gap must go through R2, the retake loop takes it too and the guard gets the row "write after a watcher gap"
**Success Gates**:
- ⬜ [run] `cargo test --workspace --locked`, `cargo test --workspace --features rdm-engine/profile --locked` and `cargo +1.88 check --workspace --locked` pass
- ⬜ [run] `uv run crates/rdm-bench/study/hygiene.py engine_write --base feat/rdm-write-path` passes
- ⬜ [run] Windows' fixed write cost is owned here (report 03: of a 108 ms replace at 1.6k on bic-msi, `apply_plan.publish` is 18.4 ms, `apply_plan.intent` 11.5 ms and `lock.acquire` 7.6 ms). The leaf report gives the file operations per write (creates, writes, flushes, renames, deletes) for intent, publish and lock, and the op_cost test holds each at a constant independent of the campaign. Each operation that remains is justified by the crash-safety contract it serves, or removed. The bic-msi per-leaf run reports these three spans' change against `baseline_v3/bicmsi`
- ⬜ [static] Every guard this leaf adds or strengthens was seen red against a named or injected bug; the leaf report's mutant table lists mutant, commit and failing test
- ⬜ [static] Deletion list (R01 §5): a `colgrep` search scoped to the worktree finds none of this leaf's deleted symbols on the named path; confirms marked `// confirm:` are culled; probe code is deleted and its answer recorded
- ⬜ [static] The leaf built only its rows of R01 §4; any other symbol is an entry of R01's deviation log, dated and agreed by the coordinator. The leaf report gives lines added and removed
- ⬜ [run] The guards of R01 §8.2 listed as unchanged pass unmodified
- ⬜ [run] O2 still passes, and went red against a mutant that replays the undo log oldest first
- ⬜ [run] A refused batch leaves no file behind even when the plan fails part-way: a guard where a create collides with a file an external writer made after the lock was taken, red on today's `apply_plan` (found by `refusal_fix`, 2026-12-18), green after; recovery of that intent record is checked in the same guard
- ⬜ [run] Delete X then create X in one batch stays refused with `duplicate_id` before any file is written (the committed case in `tests/oracles.proptest-regressions` stays green); supporting it instead requires the plan to order the delete first, recorded as a deviation
- ⬜ [run] O3 (`scoped_equals_whole`) passes, and went red against a mutant that drops one rule from `is_structural`
- ⬜ [run] The read-set guard passes, and went red against two mutants: validating only the touched files, and recovery not appending to the journal
- ⬜ [run] The op-cost rows replace, create, rename, move, comment, delete a leaf, batch of 10, refused create and dry run are `Green`
- ⬜ [static] FSEvents probe answered: on the Mac under load, with real notifications, does any injected edit escape `validate_reads`?
- ⬜ [run] The guard "no O(n) work under the writer lock" (R01 §8.1, A1) has the rows "write after a journal overrun" and "write after an outside create" `Green`, each seen red against a mutant that runs the fallback under the lock; the row "write after another writer's write" stays `Red` for `derived_views`
- ⬜ [run] A write whose catch-up meets a second overrun is refused with `Locked` and counted in `journal.retries`; no write is lost or acknowledged twice (a guard with two handles and a journal forced to wrap during the off-lock pass)
- ⬜ [static] `lock.rs`'s module doc states R1 to R5 beside the read side's table (doc only; E1)
- ⬜ [run] The journal append follows the write's effects and precedes the removal of its intent record, and recovery re-appends a recovered intent's effects; seen red against a mutant that removes the intent first (added 2026-12-20, change_journal deviation 5)
- ⬜ [run] On Windows, before taking the directory stats it records, a write waits out NTFS's mtime tick when the directory's mtime is within 2 ms of now (option B of `leaves/change_journal/probe_dir_stat.md`: 821 of 2000 tight creates left the stat unchanged); the wait is spanned and its p99 reported on bic-msi; an outside create 0.5 ms after a write is seen by the next writer in a test that runs on every OS (added 2026-12-20)
- ⬜ [run] An `append` that returns `JournalPoisoned` (the journal could be neither deleted nor made unreadable) makes the store treat every held position as a `Gap`, so no later catch-up reads "nothing changed"; seen red against a mutant that ignores the error (added 2026-12-20, change_journal verification)
**References**: [R01 §4.5, §2, §3.2, §3.3](../../../../../../../__reports__/rdm_write_path/01-design_write_path_v0.md) — `Working`, `rollback`, `check_scoped`, `read_set`, `validate_reads`, `commit`, the journal's error model; [R06 §5, §6, §10](../../../../../../../__reports__/rdm_write_path/02-architecture_concurrency_model_v0.md) — R1, R2 and E5 (amended 2026-12-20, A1); `crates/rdm-engine/src/write.rs`, `crates/rdm-engine/src/store.rs`

## Step 1: The undo log
**Goal**: No write clones the campaign.
**Implementation Logic**:
`Working` drops `campaign` and `disk_revs` and gains `undo: Vec<Inverse>`, `touched` and `mark`. The batch mutates `self.state.campaign` in place; `revs` are read from `state.revisions`, untouched until commit (I7). `Store::rollback` replays the inverses newest first, for a refusal and a dry run. `rebalance` rewrites each sibling with one `insert`. Add `run.rollback`; remove `run.clone`.
**Deliverables**: `crates/rdm-engine/src/write.rs`: type `Working` (fields `undo`, `touched`, `mark`), fn `Store::rollback`; spans
**Consistency Checks**: `cargo test -p rdm-engine --features test-support --test oracles --locked` (expected: PASS)
**Commit**: `perf(rdm-engine): apply a batch in place under an undo log`

## Step 2: The scoped check
**Goal**: "No write adds a defect" costs the batch's diagnostic delta.
**Implementation Logic**:
Write O3 first, with `check_whole` copied into the test as the reference. `Store::check_scoped`: header rules unchanged; for each `(file, rule)` the batch netted in with `is_structural(rule)`, refuse unless present before (`count_now − net_added + net_removed > 0`); the root-family skip as today. Delete `check_whole` and `structural_rule`; `run.check_scoped` replaces `run.check_whole`.
**Deliverables**: `crates/rdm-engine/src/write.rs`: fn `Store::check_scoped`; `crates/rdm-engine/tests/oracles.rs`: test `scoped_equals_whole`
**Consistency Checks**: `cargo test -p rdm-engine --features test-support --test oracles --locked` (expected: PASS)
**Commit**: `perf(rdm-engine): check only the diagnostics a batch changed`

## Step 3: Validating what a write read
**Goal**: A write is exact against other agents' writes without the node check.
**Implementation Logic**:
Write the read-set guard first (notifications suppressed, two handles: a read-set file changed, a phantom sibling created, a write through rdm, a torn and an overrun journal). `Store::read_set` replaces `touched`. `Store::validate_reads`: journal catch-up and reread; three directory stats against the journal header (a difference lists that directory by name only); stat of the read set; git stamp. A `Gap` follows R2 (amended 2026-12-20): release the lock, record `Journal::position()`, catch up off the lock (today's node check or stat pass, then `rebuild_if_stale`), queue, retake, apply `since(position)`; one repeat on a second overrun, then `Locked`, counted in `journal.fallbacks` and `journal.retries`. `refresh_for_write` on macOS keeps `revalidate_nodes` under the lock only for a batch with `expected_tree_rev` (E5: the ruling stands; those writes stay out of C11's hold line and are reported as their own class). Add the guard's overrun and outside-create rows; write R1 to R5 into `lock.rs`'s module doc. `Journal::append` after `apply_plan` and in `recover_locked`. Run the FSEvents probe; delete its code.
**Deliverables**: `crates/rdm-engine/src/write.rs`: fns `Store::read_set`, `Store::validate_reads` (with R2's retake loop); `crates/rdm-engine/src/store.rs`: fn `refresh_for_write`, `recover_locked`'s append; `crates/rdm-engine/src/lock.rs`: module doc only; `crates/rdm-engine/tests/op_cost.rs`: the two rows; `crates/rdm-engine/tests/read_set.rs`: test `a_write_sees_what_other_writers_changed`; spans `run.validate_reads`
**Consistency Checks**: `cargo test -p rdm-engine --features test-support --test read_set --locked` (expected: PASS)
**Commit**: `perf(rdm-engine): validate the files a write read, not every node`

## Step 4: Plan and commit from the touched set
**Goal**: Nothing after the check visits untouched nodes.
**Implementation Logic**:
`plan()` puts the touched nodes whose value differs from the inverse's prior value. `write_through` becomes `Store::commit`: no campaign move or drop; patches `revisions`, `reverse`, `ops` and `file_diags` per touched record, as today. `replay` reads `tree_rev()` from the accumulator. `run.commit` replaces `run.write_through`. Flip the op-cost rows.
**Deliverables**: `crates/rdm-engine/src/write.rs`: fns `plan`, `Store::commit`, `replay`; `write_through` gone; `crates/rdm-engine/tests/op_cost.rs`: rows flipped
**Consistency Checks**: `cargo test --workspace --features rdm-engine/test-support --locked` (expected: PASS)
**Commit**: `perf(rdm-engine): plan and commit only the touched records`

## Step 5: Per-leaf probe and leaf report
**Goal**: The coordinator sees whether this leaf's stages dropped as R01 §4 says.
**Implementation Logic**:
Probe, exploratory (R01 §9.1): on the Mac, `rdm-bench matrix --grid write_leaf_probe` (profile-on write cells at 1.6k and 16k × 10, n = 3) on this leaf's head, then `python -m rdm_analysis.gain_table --per-stage` against the Mac baseline. A stage that did not drop as the design says is a finding for the coordinator, not a gate failure. The probe's CSVs stay in the scratchpad; only the table goes in the report. Write the leaf report: rows built, deletion list checked, mutant table, stage deltas, lines added and removed, flags raised.
**Deliverables**: `__reports__/rdm_write_path/leaves/engine_write/report.md`
**Consistency Checks**: `uv run crates/rdm-bench/study/hygiene.py engine_write --base feat/rdm-write-path` (expected: PASS)
**Commit**: `docs(reports): record the engine_write leaf and its stage deltas`
