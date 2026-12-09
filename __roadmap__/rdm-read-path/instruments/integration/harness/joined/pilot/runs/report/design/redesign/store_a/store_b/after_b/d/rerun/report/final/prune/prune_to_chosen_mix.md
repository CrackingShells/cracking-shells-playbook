# Prune to the chosen mix

**Goal**: Every dropped option and the read setting are deleted: the chosen mix becomes the store's one read path, and the branch is ready for the one PR
**Pre-conditions**:
- [ ] Eliott approved `architecture_v1`
**Success Gates**:
- ⬜ [run] The read setting is gone from `Options`, and the I10 oracle runs on the one path; `cargo test --workspace --locked` and `cargo +1.88 check --workspace --locked` pass; CI is green on the three OS
- ⬜ [run] No code of a dropped option remains: `hygiene.py prune_to_chosen_mix` and clippy `-D warnings` pass, and a colgrep search for each dropped option's names finds nothing outside the reports
- ⬜ [run] The drift-control cells on the Mac with the pruned build lie within the chosen mix's rerun interval: the pruning changed no behaviour
- ⬜ [static] `__design__/rdm/store.md` describes the one path; the bench keeps `read_setting` as a column with the chosen mix's value, so later datasets stay swappable
- ⬜ [run] `uv run crates/rdm-bench/study/hygiene.py prune_to_chosen_mix` passes
- ⬜ [static] Its consumers (the one PR to `main`, M2a) can use the output as it is (attacked by a fresh verifier, who also does the sanity read: an existing equivalent of each new helper, leftovers in the diff, the hot path's measured cost at the largest cell)
**References**: [R08 Redesign as gated experiments](../../../../../../../../../../../../../../../../../../../__reports__/rdm_read_path_efficiency/08-design_redesign_experiments_v0.md) — R08 sections 2 and 6; [R07 Architecture report v0](../../../../../../../../../../../../../../../../../../../__reports__/rdm_read_path_efficiency/07-architecture_read_path_v0.md) — the direction; [Campaign README, Gotchas](../../../../../../../../../../../../../../../../../../../__roadmap__/rdm-read-path/README.md) — the shared preamble (no leaf is alone), quoted in every brief; [Redesign README, Gotchas](../../../../../../../../README.md) — the product-code charter

## Step 1: Prune
**Goal**: Only what won reaches `main`.
**Implementation Logic**:
Delete the dropped variants, the setting and its oracle parameter; keep the chosen mix's code and guards.
**Deliverables**: `crates/rdm-engine/src/`, `crates/rdm-engine/tests/`, `crates/rdm-bench/src/`, `.github/workflows/rust.yml`, `__design__/rdm/store.md`
**Consistency Checks**: `cargo test --workspace --locked` (expected: PASS)
**Commit**: `refactor(rdm-engine): keep only the chosen read path`
