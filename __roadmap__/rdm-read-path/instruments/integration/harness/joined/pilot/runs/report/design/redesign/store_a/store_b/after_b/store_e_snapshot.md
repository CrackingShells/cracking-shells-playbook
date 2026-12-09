# Snapshot reader

**Goal**: Option E (the shared snapshot) as a reader variant of the read setting: readers map a shared page-aligned snapshot with no lock, and one writer per campaign publishes it page by page, using B (or A, if B is blocked) to learn what changed
**Pre-conditions**:
- [ ] `snapshot_probe` kept E; otherwise this leaf is marked blocked with the probe's numbers
- [ ] `store_b_notifications` is merged or blocked
**Success Gates**:
- ⬜ [static] Design note `__reports__/rdm_read_path_efficiency/leaves/store_e_snapshot/00-design.md` (what is reused, with its colgrep hits; the data layout; the hot path and its cost at 16 000 x 10x; the slot it fills in the read seam of `store_read_setting`; what is not built) has the coordinator's go before any code
- ⬜ [run] The I10 oracle passes for the E variant on the three OS
- ⬜ [run] The torn-read guard: a planted torn page write is detected, seen red with the stamp check removed
- ⬜ [run] Reads/s with 30 readers and their total memory on the real store, per host, against the 300 line and the probe's numbers
- ⬜ [static] The reader's hot path takes no mutex (named in the design note, and checked by the verifier on the diff)
- ⬜ [static] The verdict against R08 section 3: E kept, or blocked with its numbers
- ⬜ [run] `uv run crates/rdm-bench/study/hygiene.py store_e_snapshot` passes
- ⬜ [static] Its consumers (the reruns, `architecture_v1`) can use the output as it is (attacked by a fresh verifier, who also does the sanity read: an existing equivalent of each new helper, leftovers in the diff, the hot path's measured cost at the largest cell)
**References**: [R08 Redesign as gated experiments](../../../../../../../../../../../../../../__reports__/rdm_read_path_efficiency/08-design_redesign_experiments_v0.md) — R07 sections 3 and 9 (R5, R6); `snapshot_probe`'s report; [R07 Architecture report v0](../../../../../../../../../../../../../../__reports__/rdm_read_path_efficiency/07-architecture_read_path_v0.md) — the direction; [Campaign README, Gotchas](../../../../../../../../../../../../../../__roadmap__/rdm-read-path/README.md) — the shared preamble (no leaf is alone), quoted in every brief; [Redesign README, Gotchas](../../../README.md) — the product-code charter

## Step 1: Design note
**Goal**: E ships the design the probe bounded.
**Implementation Logic**:
Write the design note (gates) from the probe's report, including who is the writer and what happens when it dies.
**Deliverables**: `__reports__/rdm_read_path_efficiency/leaves/store_e_snapshot/00-design.md`
**Consistency Checks**: `test -s __reports__/rdm_read_path_efficiency/leaves/store_e_snapshot/00-design.md` (expected: PASS)
**Commit**: `docs(reports): design the shared snapshot reader`

## Step 2: E behind the setting
**Goal**: Readers share one snapshot and never wait on each other.
**Implementation Logic**:
Add the snapshot writer and the reader variant at the fork point, with the torn-read guard.
**Deliverables**: `crates/rdm-engine/src/`: the snapshot and its reader; `crates/rdm-engine/tests/`: the torn-read guard; `__design__/rdm/store.md`
**Consistency Checks**: `cargo test --workspace --locked` (expected: PASS)
**Commit**: `feat(rdm-engine): read from a shared snapshot under the E read setting`

## Step 3: Measure E
**Goal**: E's throughput and memory are measured on three hosts.
**Implementation Logic**:
Run the 30-reader cell and memory per host (3 runs).
**Deliverables**: `__reports__/rdm_read_path_efficiency/leaves/store_e_snapshot/01-report.md`
**Consistency Checks**: `uv run /Users/hacker/.claude/plugins/cache/cracking-shells/designing-tests/1.1.0/skills/designing-tests/scripts/study_contract.py check crates/rdm-bench/study/manifest.json` (expected: PASS)
**Commit**: `docs(reports): measure the shared snapshot reader`
