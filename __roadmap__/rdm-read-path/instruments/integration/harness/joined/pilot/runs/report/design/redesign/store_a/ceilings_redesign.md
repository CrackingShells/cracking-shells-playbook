# Ceilings for B and the uncovered stages

**Goal**: Option B (ask the OS what changed, A as fallback) gets a real ceiling, and the two stages no option covers (the reverse index after a change, plan application in a batch) get theirs, each as a P3 row beside today's path
**Pre-conditions**:
- [ ] `store_read_setting` is merged (its `read_unchecked_for_bench`)
- [ ] Host runs start after `harness_rerun_fixes` merges, since it adds the three cells' contract rows
**Success Gates**:
- ⬜ [run] `ceiling_read_unchecked` times what a B read still does once the walk is gone: the call through `read_unchecked_for_bench` and the cell's own use of the result, as `warm_read_nochange` uses it; its system-call signature asserts 0 lists, 0 stats and 0 reads. A row at 16 000 x 10x on the Mac, dlb2 and bic-msi (3 runs), as a ratio against `warm_read_nochange` with its interval
- ⬜ [run] `ceiling_reverse_index_incremental` (update the reverse index for one changed node, against rebuilding it) and `ceiling_plan_batch` (apply a 10-op plan in one pass, against today's application per op) at 16 000 x 10x on the three hosts, each beside today's stage share from the P1 rows
- ⬜ [static] The defective `ceiling_read_no_revalidate` mode (it timed a map lookup) is deleted from `ceilings.rs`; its baseline rows stay and the leaf report marks them superseded
- ⬜ [static] B's gate is read: 2x or more on the warm read on every OS, or not
- ⬜ [run] `uv run crates/rdm-bench/study/hygiene.py ceilings_redesign` passes
- ⬜ [static] Its consumers (`store_b_notifications` (its gate), `p1_rerun_after_ab`, `architecture_v1`) can use the output as it is (the coordinator's sanity read of the diff at merge: an existing equivalent of each new helper, leftovers, the hot path's cost)
**References**: [R08 Redesign as gated experiments](../../../../../../../../../../../../__reports__/rdm_read_path_efficiency/08-design_redesign_experiments_v0.md) — R07 section 8 (leaves 1a and 1d); [R07 Architecture report v0](../../../../../../../../../../../../__reports__/rdm_read_path_efficiency/07-architecture_read_path_v0.md) — the direction; [Campaign README, Gotchas](../../../../../../../../../../../../__roadmap__/rdm-read-path/README.md) — the shared preamble (no leaf is alone), quoted in every brief; [Redesign README, Gotchas](../README.md) — the product-code charter

## Step 1: Write the three cells
**Goal**: Each ceiling times the work its option would leave, on the real data.
**Implementation Logic**:
Add the three modes to `crates/rdm-bench/src/cells/ceilings.rs` as rows of its existing table, reusing `prepare_*`, `State` and the signature checks; delete `no_revalidate`. Name the hot loop of each and its cost at 16 000 x 10x before writing it.
**Deliverables**: `crates/rdm-bench/src/cells/ceilings.rs`: `read_unchecked`, `reverse_index_incremental`, `plan_batch`
**Consistency Checks**: `cargo test -p rdm-bench --features profile --locked` (expected: PASS)
**Commit**: `feat(rdm-bench): measure B's real ceiling and the uncovered stages`

## Step 2: Run them on three hosts
**Goal**: B's gate and the floors after A and B are measured.
**Implementation Logic**:
Run the three cells (3 runs, profile-on) per host, one host at a time.
**Deliverables**: `__reports__/rdm_read_path_efficiency/leaves/ceilings_redesign/01-report.md`: the rows and B's verdict
**Consistency Checks**: `uv run /Users/hacker/.claude/plugins/cache/cracking-shells/designing-tests/1.1.0/skills/designing-tests/scripts/study_contract.py check crates/rdm-bench/study/manifest.json` (expected: PASS)
**Commit**: `docs(reports): read B's gate from its real ceiling`
