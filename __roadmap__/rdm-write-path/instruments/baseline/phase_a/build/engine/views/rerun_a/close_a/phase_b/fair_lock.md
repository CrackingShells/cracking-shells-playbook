# Fair lock

**Goal**: Writers take the lock in arrival order, and a dead waiter never blocks the queue.
**Pre-conditions**:
- [ ] `../findings_a.md` and `../review_a.md` are `done`, and Eliott has read them
**Success Gates**:
- ⬜ [run] `cargo test --workspace --locked`, `cargo test --workspace --features rdm-engine/profile --locked` and `cargo +1.88 check --workspace --locked` pass
- ⬜ [run] `uv run crates/rdm-bench/study/hygiene.py fair_lock --base feat/rdm-write-path` passes
- ⬜ [static] Every guard this leaf adds or strengthens was seen red against a named or injected bug; the leaf report's mutant table lists mutant, commit and failing test
- ⬜ [static] Deletion list (R01 §5): a `colgrep` search scoped to the worktree finds none of this leaf's deleted symbols on the named path; confirms marked `// confirm:` are culled; probe code is deleted and its answer recorded
- ⬜ [static] The leaf built only its rows of R01 §4; any other symbol is an entry of R01's deviation log, dated and agreed by the coordinator. The leaf report gives lines added and removed
- ⬜ [run] The guards of R01 §8.2 listed as unchanged pass unmodified
- ⬜ [run] `cargo test -p rdm-engine --test lock` passes with two new guards: N waiter processes acquire in FIFO order, and a killed waiter is skipped and removed; each went red against today's backoff poll
- ⬜ [run] `lock-trace` shows queue waits on a Mac run of `conc_procs_p30_w4`
**References**: [R01 §4.7](../../../../../../../../../../../__reports__/rdm_write_path/01-design_write_path_v0.md) — the lock-queue recipe (Hunt et al. 2010); `crates/rdm-engine/src/lock.rs`, `crates/rdm-engine/src/lock/observe.rs`

## Step 1: The waiter queue
**Goal**: The lock is fair.
**Implementation Logic**:
Sequential waiter files `.rdm/queue/<seq>-<pid>`, each held with an advisory lock while its process lives; the head of the live queue takes `.rdm/lock`; dead waiters are skipped and removed. `Patch` keeps its single try. Replace the 5 to 50 ms backoff poll for writers; waits are counted by `lock-trace`.
**Deliverables**: `crates/rdm-engine/src/lock.rs`: the queue (fns `enqueue`, `await_head`); `crates/rdm-engine/src/layout.rs`: const `QUEUE_DIR`; `crates/rdm-engine/tests/lock.rs`
**Consistency Checks**: `cargo test -p rdm-engine --test lock --locked` (expected: PASS)
**Commit**: `feat(rdm-engine): hand the writer lock over in arrival order`

## Step 2: Leaf report
**Goal**: The coordinator has the leaf's record.
**Implementation Logic**:
Mutant table, lock waits from `lock-trace` before and after, lines added and removed.
**Deliverables**: `__reports__/rdm_write_path/leaves/fair_lock/report.md`
**Consistency Checks**: `uv run crates/rdm-bench/study/hygiene.py fair_lock --base feat/rdm-write-path` (expected: PASS)
**Commit**: `docs(reports): record the fair_lock leaf`
