# Option A in the store

**Goal**: Option A (check only the node files; trust history by name, with the guard) as a variant of the read setting: node files checked by stat (listing metadata on Windows, with one stat confirming a rename-published file), history files trusted by name and verified at the next git operation or diagnostics call
**Pre-conditions**:
- [ ] `store_read_setting` is merged
- [ ] Eliott answered steering question 1 of report 07 (narrowing I10 for history files), recorded in the reports README rulings
**Success Gates**:
- ⬜ [static] Design note `__reports__/rdm_read_path_efficiency/leaves/store_a_check/00-design.md` (what is reused, with its colgrep hits; the data layout; the hot path and its cost at 16 000 x 10x; the slot it fills in the read seam of `store_read_setting`; what is not built) has the coordinator's go before any code
- ⬜ [run] The I10 oracle passes for the A variant on the three OS over every change class P5 found a real actor makes (autocrlf and eol filters, clean/smudge, hand edit, revert, `reset --hard`, rerere, `merge -X`); for the classes the narrowed I10 defers, the oracle asserts equality after the next git operation or `diagnostics()`
- ⬜ [run] A value-changing same-name rewrite of a history file is detected by the next git operation or `diagnostics()` (the history guard), seen red with the guard removed
- ⬜ [run] On Windows, a rename-published file's listing metadata is either current or caught by the one-stat confirmation (guard), seen red with the confirmation removed, on the CI Windows runner and bic-msi
- ⬜ [run] The A variant's warm read and warm read with no change at 16 000 x 10x, with the existing cells and 3 runs per host, against the baseline rows and A's ceiling (the `list_only` plus `list_stat_nodes` rows): within 1.5x of the ceiling, or the gap explained by stage
- ⬜ [static] `__design__/rdm/store.md` §Cache states the narrowed I10 in Eliott's words
- ⬜ [run] `cargo test --workspace --locked` and `cargo test -p rdm-engine --features profile --locked` pass; CI is green on the three OS
- ⬜ [static] The verdict against R08 section 3: A kept, or blocked with its numbers
- ⬜ [run] `uv run crates/rdm-bench/study/hygiene.py store_a_check` passes
- ⬜ [static] Its consumers (`store_b_notifications`, `store_e_snapshot`, the reruns, `architecture_v1`) can use the output as it is (attacked by a fresh verifier, who also does the sanity read: an existing equivalent of each new helper, leftovers in the diff, the hot path's measured cost at the largest cell)
**References**: [R08 Redesign as gated experiments](../../../../../../../../../../../../__reports__/rdm_read_path_efficiency/08-design_redesign_experiments_v0.md) — R07 sections 3 and 5; R08 section 3; P5's report; [R07 Architecture report v0](../../../../../../../../../../../../__reports__/rdm_read_path_efficiency/07-architecture_read_path_v0.md) — the direction; [Campaign README, Gotchas](../../../../../../../../../../../../__roadmap__/rdm-read-path/README.md) — the shared preamble (no leaf is alone), quoted in every brief; [Redesign README, Gotchas](../README.md) — the product-code charter

## Step 1: Design note
**Goal**: A fills its slot in the seam.
**Implementation Logic**:
Write the design note (gates). Reuse the listing metadata cells' code paths in `crates/rdm-bench/src/cells/ceilings.rs` as the reference for what is cheap per OS; do not copy them into the engine without the note saying why.
**Deliverables**: `__reports__/rdm_read_path_efficiency/leaves/store_a_check/00-design.md`
**Consistency Checks**: `test -s __reports__/rdm_read_path_efficiency/leaves/store_a_check/00-design.md` (expected: PASS)
**Commit**: `docs(reports): design option A in the store`

## Step 2: A behind the setting, with its guards
**Goal**: A is exact for what the narrowed promise covers, and the gaps are guarded.
**Implementation Logic**:
Add the A variant at the fork point. Add the history guard and the Windows listing-metadata guard, each seen red. The oracle picks the variant up by parameter.
**Deliverables**: `crates/rdm-engine/src/cache.rs`: the A variant; `crates/rdm-engine/tests/`: the two guards; `__design__/rdm/store.md` §Cache
**Consistency Checks**: `cargo test --workspace --locked` (expected: PASS)
**Commit**: `feat(rdm-engine): check only the node files under the A read setting`

## Step 3: Measure A
**Goal**: A's gain is a measurement on three hosts.
**Implementation Logic**:
Run the warm-read cells on the A variant (3 runs per host) with the released bench binary built from this branch, and compare against the baseline rows and A's ceiling.
**Deliverables**: `__reports__/rdm_read_path_efficiency/leaves/store_a_check/01-report.md`
**Consistency Checks**: `uv run /Users/hacker/.claude/plugins/cache/cracking-shells/designing-tests/1.1.0/skills/designing-tests/scripts/study_contract.py check crates/rdm-bench/study/manifest.json` (expected: PASS)
**Commit**: `docs(reports): measure option A in the store`
