# Concurrency probe: lock hold, C9 to C12, probe P1

**Goal**: The bench measures how long each write holds and waits for the writer lock, the battery judges C9 to C12 against known truth, and probe P1 says where today's multi-writer holds go on three hosts, before the level that builds the journal.
**Pre-conditions**:
- [ ] The four baseline runs are `done`
- [ ] `budget.py --emit-grid` prices P1's grid per host within its cap (the concurrency model estimated the 4-writer cells once at about 40 min on bic-msi and 15 min on the Mac and dlb2; the 1-writer cells and the repeats are priced here); a projection over a cap went to Eliott, priced
**Success Gates**:
- ⬜ [run] `cargo test --workspace --locked`, `cargo test --workspace --features rdm-engine/profile --locked` and `cargo +1.88 check --workspace --locked` pass
- ⬜ [run] `uv run crates/rdm-bench/study/hygiene.py concurrency_probe --base feat/rdm-write-path` passes
- ⬜ [run] `uv run --project crates/rdm-bench/analysis pytest` passes
- ⬜ [static] The design note was approved by the coordinator before any code
- ⬜ [static] Every guard this leaf adds was seen red against a named or injected bug; the leaf report's mutant table lists mutant, commit and failing test
- ⬜ [run] The concurrency cells record, per write of each writer process, its lock wait, its lock hold, its outcome (accepted, refused, error) and whether it presented `expected_tree_rev`; the cells exist for C9 (4 writers at 160, 500, 1.6k, 5k and 16k × 10), C10 and C12 (1 and 4 writers at 1.6k and 16k × 10) and C11 (30 writes/s at 16k × 10, 1 write in 10 presenting `expected_tree_rev`); `check_coverage.py` and `study_contract.py check` accept the new columns and cells, and `planted.json` plants them
- ⬜ [static] The confirmatory C9 to C12 cells run profile-off in the build the bench ships. The hold timer's cost in that build is reported per host against a build without it, on the same cells (write p50 and reads/s), and is within that build's run-to-run noise; otherwise the note's alternative was approved by the coordinator
- ⬜ [static] The known-truth report gives, for C9 (slope 0.1 and 0), C10 (ratio 1 + δ and 1), C11 (one planted refusal and none; hold p99 at the line and below it) and C12 (ratio 1 − δ and 1), the false-pass rate and the power, each with its Monte Carlo interval; `study_contract.py check` prints `RESULT=OK` on each simulated manifest
- ⬜ [run] `rdm_analysis.sizing` computes the margins of C10 and C12 by E3's rule (R06 §10) from a manifest's runs at a given n, as the `after_a` leaves will; a test checks it against a hand-computed case
- ⬜ [static] A first estimate of those margins per host at candidate n, from today's engine (P1 and `baseline_v2`), labelled as an estimate for pricing n, with the 0.25 and 0.10 ceilings marked and the runtime of each n from `budget.py`
- ⬜ [run] `crates/rdm-engine/tests/op_cost.rs` has the row "write after another writer's one-record write", visits and `Fs` calls counted only while `Writer` is held, `Red` today and seen failing as `Green`
- ⬜ [static] P1 answered on the Mac, dlb2 and bic-msi, each answer with its recorded counters: the hold per write and the path its catch-up took (watcher report, node check after a gap, `verify_all` with `verify_pending` and the git stamp), `entries.build` per write; on the reader side patch misses, builder rebuilds, builds dropped at `Swap`, and CPU per role. It says what the Mac's 1.6k failure is, what Windows' 261 to 284 s overrun is, whether a watcher gap must go through R2 (read by `engine_write`), and the records per write and longest off-lock pass that size `JOURNAL_CAP` (read by `change_journal`)
- ⬜ [static] P1's code is deleted; its data stay under `crates/rdm-bench/study/data/write_path/probe_p1/<host>/` with a manifest that passes `study_contract.py check`, since the first margin estimate is computed from them
**References**: [R06 Concurrency model §3, §5 to §10](../../../../../__reports__/rdm_write_path/02-architecture_concurrency_model_v0.md) — the rules R1 to R5, the contracts C9 to C12, the guard, probe P1 and Eliott's decisions E1 to E5; [R01 §9](../../../../../__reports__/rdm_write_path/01-design_write_path_v0.md) — the battery and its protocol; [bench_fix's report](../../../../../__reports__/rdm_write_path/leaves/bench_fix/report.md) — the span hook it probed and deleted; `crates/rdm-engine/src/lock.rs` (`lock-trace`, `observe`), `crates/rdm-bench/src/cells/concurrency.rs`, `crates/rdm-bench/analysis/rdm_analysis/{battery,simulate,truth,sizing}.py`

## Step 1: Design note
**Goal**: The coordinator approves how holds are measured before any code.
**Implementation Logic**:
A short note. Where the hold and wait are timed: a clock read at the `Writer` guard's take and drop in the shipped build, or `lock::observe` and the `lock-trace` feature if that costs less; bench_fix probed a 20-line span hook and deleted it, so start from its report. How the writer processes return the series to the harness. The 30 writes/s cell (E2): for example 30 agent processes each reading and writing at 1/s, as the consumer model has it, priced on bic-msi before it is chosen, with 1 write in 10 presenting `expected_tree_rev` (E5; Eliott may change that share until this note is approved). Name the hot loop and its cost: two clock reads per lock take, nothing per read.
**Deliverables**: `__reports__/rdm_write_path/leaves/concurrency_probe/design_note.md`
**Consistency Checks**: `test -s __reports__/rdm_write_path/leaves/concurrency_probe/design_note.md` (expected: PASS)
**Commit**: `docs(reports): design the lock-hold measurement`

## Step 2: The hold series and the cells
**Goal**: Every concurrency cell reports wait, hold and outcome per write, and the cells C9 to C12 need exist and are priced.
**Implementation Logic**:
As the note says. One row per write in the 1-writer, 4-writer and 30 writes/s cells. Reuse `CountingFs`, `ProfilerResults` and the existing per-second throughput writer rather than a second pipeline. New columns go into the dictionaries; new cells into `cells_expected.csv`, the grids, `cost_table.csv` and `planted.json`, so `budget.py` prices them and the analysis suite stays green. Report the hold timer's cost.
**Deliverables**: `crates/rdm-bench/src/cells/{concurrency,mod}.rs`, `crates/rdm-bench/src/csv.rs`, `crates/rdm-bench/tests/cells.rs`; `crates/rdm-bench/study/{cells_expected.csv,cost_table.csv,planted.json,check_coverage.py}`, `crates/rdm-bench/study/grids/write_path*.csv`, `crates/rdm-bench/study/dictionary.json` (shared), `crates/rdm-bench/study/data/dictionary.concurrency.json`; the symbols named in the approved note
**Consistency Checks**: `cargo test -p rdm-bench --locked` (expected: PASS)
**Commit**: `feat(rdm-bench): record each write's lock wait and hold`

## Step 3: C9 to C12, their known truth and E3's rule
**Goal**: The battery judges the four lines, is seen failing and passing on simulated data first, and computes the margins the `after_a` leaves will fix.
**Implementation Logic**:
C9 with the SQ2 slope estimator on the hold. C10 and C12 with `analysis_truth`'s one-sided non-inferiority test on the mean log ratio over runs, the margin read per host from the manifest's evolution log, never a constant. C11: the refusal count over all writes and the upper bound of the hold p99 over the writes without `expected_tree_rev`, that class reported on its own by its p90 and maximum (about 90 writes per cell, too few for a p99), and the share of `expected_tree_rev` writes at which the lock saturates, s* = (1 − λ·h̄) ÷ (λ·(h̄ₑ − h̄)) from the measured mean holds h̄ₑ of that class and h̄ of the others, so any future usage share can be read against it without a rerun (descriptive, per host and size; 1 in 10 is a test setting, not a forecast). Simulate H0 and the effect for each. Extend `sizing` with E3's rule: from both arms' spreads at n, δ = exp((t₀.₉₅ + t₀.₈₀) · SE) − 1 for C10 and 1 − exp(−(t₀.₉₅ + t₀.₈₀) · SE) for C12, with SE = √(s₄²/n + s₁²/n) and Welch's degrees of freedom computed from those spreads at the confirmatory n, plus the power at the upper 80 % bound of the spreads.
**Deliverables**: `crates/rdm-bench/analysis/rdm_analysis/{battery,simulate,truth,sizing}.py` and their tests; `__reports__/rdm_write_path/leaves/concurrency_probe/known_truth.md`
**Consistency Checks**: `uv run --project crates/rdm-bench/analysis pytest` (expected: PASS)
**Commit**: `feat(rdm-analysis): judge lock hold, capacity and readers under writers`

## Step 4: The guard's first row
**Goal**: The op-cost guard sees work done under the writer lock.
**Implementation Logic**:
Scope the visit and `Fs` counts to the `Writer` hold, behind `test-support` and compiled out of the product build (if it needs `lock-trace`'s `observe::Held` span, `test-support` turns that on). Add the row "write after another writer's one-record write" as `Red`: today `rebuild_if_stale` runs `Entries::build` there. Show it failing when marked `Green`. `engine_write` adds the overrun and outside-create rows; `derived_views` flips this one.
**Deliverables**: `crates/rdm-engine/tests/op_cost.rs`: the row and the scoped counts; the test-support hook in `crates/rdm-engine/src/lock.rs`
**Consistency Checks**: `cargo test -p rdm-engine --features test-support --test op_cost --locked` (expected: PASS)
**Commit**: `test(rdm-engine): count the work a write does under the lock`

## Step 5: Probe P1 and the leaf report
**Goal**: The journal level starts from measured causes, and n is priced knowing roughly what margin it buys.
**Implementation Logic**:
Probe, exploratory: the 4-writer and 1-writer cells at 1.6k and 16k × 10, 3 runs each, with the counters above, on the Mac, dlb2 and bic-msi, today's engine, `lock-trace` and profile build. Remote runs detached with `.exit` files, waited on per `waiting-on-processes`. Write the leaf report: what each host's hold is made of, the answers to P1's questions, the first margin estimates and their cost, rows built, mutant table, lines added and removed. The coordinator shows the margin estimates beside `findings_baseline`'s n table once both leaves are done; the binding margins are fixed later, in each `after_a` leaf (E3).
**Deliverables**: `__reports__/rdm_write_path/leaves/concurrency_probe/report.md`; `crates/rdm-bench/study/data/write_path/probe_p1/<host>/`
**Consistency Checks**: `uv run crates/rdm-bench/study/hygiene.py concurrency_probe --base feat/rdm-write-path` (expected: PASS)
**Commit**: `docs(reports): record where multi-writer holds go on three hosts`
