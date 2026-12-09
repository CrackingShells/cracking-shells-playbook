# Store read setting

**Goal**: The store's `Options` gains a read setting chosen at handle open, with today's full check as its only variant and the default, the I10 oracle runs once per variant, and the design note fixes the one seam where options A and B plug in, and states what E would also change (what a read returns), left open for `store_e_snapshot`
**Pre-conditions**:
- [ ] Amendment A6 approved (2026-12-09)
**Success Gates**:
- ⬜ [static] Design note `__reports__/rdm_read_path_efficiency/leaves/store_read_setting/00-design.md` (what is reused, with its colgrep hits; the data layout; the hot path and its cost at 16 000 x 10x; the slot it fills in the read seam of `store_read_setting`; what is not built) has the coordinator's go before any code
- ⬜ [static] The design note settles, for the whole level: the one fork point of the read path (one place, not one per option); what A, B over A and E over B each keep per handle, and its size at 16 000 x 10x; how B composes over A (B supplies the change set, A is its fallback) and E over B (the snapshot's one writer runs B or A); the hot loop of each and its cost; how the setting is deleted at the end
- ⬜ [run] `cargo test --workspace --locked` passes and every existing caller compiles unchanged: the setting has a default, and the default is today's path
- ⬜ [run] The I10 oracle tests in `crates/rdm-engine/tests/cache.rs` run once per variant of the setting through a parameter, not a copy: adding a variant to the setting's enum adds it to the oracle with no new test function (seen: a planted second variant that returns a stale view turns the oracle red)
- ⬜ [run] A profile-gated `read_unchecked_for_bench` returns the handle's current view without revalidation, for `ceilings_redesign`; `uv run crates/rdm-bench/study/check_default_build.py` shows it absent from the default build
- ⬜ [run] CI runs the oracle per variant on the three OS (`.github/workflows/rust.yml`), and the leaf report states the Windows job's time against its 29 min
- ⬜ [run] `uv run crates/rdm-bench/study/hygiene.py store_read_setting` passes
- ⬜ [static] Its consumers (`store_a_check`, `ceilings_redesign`, `store_b_notifications`, `store_e_snapshot`, `harness_rerun_fixes` (the setting as a cell factor), `prune_to_chosen_mix`) can use the output as it is (attacked by a fresh verifier, who also does the sanity read: an existing equivalent of each new helper, leftovers in the diff, the hot path's measured cost at the largest cell)
**References**: [R08 Redesign as gated experiments](../../../../../../../../../../../__reports__/rdm_read_path_efficiency/08-design_redesign_experiments_v0.md) — R08 sections 2 and 3; R07 sections 3 to 5; [R07 Architecture report v0](../../../../../../../../../../../__reports__/rdm_read_path_efficiency/07-architecture_read_path_v0.md) — the direction; [Campaign README, Gotchas](../../../../../../../../../../../__roadmap__/rdm-read-path/README.md) — the shared preamble (no leaf is alone), quoted in every brief; [Redesign README, Gotchas](README.md) — the product-code charter

## Step 1: The seam, designed once
**Goal**: One design for every option, so later leaves fill slots rather than add paths.
**Implementation Logic**:
Read R07 sections 3 to 5 and R08 sections 2 and 3, then `crates/rdm-engine/src/cache.rs` (`revalidate`, `sync_kind`, `CachedCampaign::read`) and `store.rs` (`Options`). Write the design note named in the gates; it is reviewed by the verifier as well as the coordinator. Name what is not built: no option's logic lands here.
**Deliverables**: `__reports__/rdm_read_path_efficiency/leaves/store_read_setting/00-design.md`
**Consistency Checks**: `test -s __reports__/rdm_read_path_efficiency/leaves/store_read_setting/00-design.md` (expected: PASS)
**Commit**: `docs(reports): design the read setting and its seam`

## Step 2: The setting, with today's path as default
**Goal**: A handle chooses its read path at open; nothing else changes.
**Implementation Logic**:
Add the setting to `Options` (an enum with one variant, today's full check, and `Default`), carry it into `CachedCampaign`, and route `revalidate` through the fork point of the design note. No behaviour change.
**Deliverables**: `crates/rdm-engine/src/store.rs`: the setting's enum and its `Options` field; `crates/rdm-engine/src/cache.rs`: the fork point
**Consistency Checks**: `cargo test --workspace --locked` (expected: PASS)
**Commit**: `feat(rdm-engine): choose the read path at handle open`

## Step 3: The oracle per variant, and the bench hook
**Goal**: Every variant added later is checked by the existing guards on three OS.
**Implementation Logic**:
Parameterise the I10 oracle tests over the setting's variants (one iteration list, derived from the enum). Add the profile-gated `read_unchecked_for_bench` beside `digest_for_bench`. Add the per-variant oracle step to `rust.yml`. Show the planted stale variant turning the oracle red, then delete the plant.
**Deliverables**: `crates/rdm-engine/tests/cache.rs`: the parameterised oracle; `crates/rdm-engine/src/cache.rs`: `read_unchecked_for_bench`; `.github/workflows/rust.yml`: the step
**Consistency Checks**: `cargo test -p rdm-engine --features profile --locked` (expected: PASS)
**Commit**: `test(rdm-engine): run the cache oracle once per read setting`
