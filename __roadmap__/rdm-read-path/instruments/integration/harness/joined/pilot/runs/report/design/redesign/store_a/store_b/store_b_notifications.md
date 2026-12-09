# Option B over A

**Goal**: Option B (ask the OS what changed, A as fallback) as a variant of the read setting over A: the handle asks the OS what changed and falls back to A's check on an overflow, after a burst, and after any gap it cannot account for
**Pre-conditions**:
- [ ] `store_a_check` is merged and A kept
- [ ] `ceilings_redesign` shows B at 2x or more on the warm read on every OS, and `probe_notifications_linux_fix` shows zero missing files on Linux; otherwise this leaf is marked blocked with those numbers
- [ ] Eliott answered steering question 2 of report 07 (how B stays exact on Linux)
- [ ] The coordinator settled the notification crate and the MSRV with Eliott, and made the `Cargo.toml` change
**Success Gates**:
- ⬜ [static] Design note `__reports__/rdm_read_path_efficiency/leaves/store_b_notifications/00-design.md` (what is reused, with its colgrep hits; the data layout; the hot path and its cost at 16 000 x 10x; the slot it fills in the read seam of `store_read_setting`; what is not built) has the coordinator's go before any code
- ⬜ [run] The I10 oracle passes for the B variant on the three OS, including a `git checkout` burst into new directories on Linux and a provoked overflow on Windows, each seen falling back to A
- ⬜ [run] The fallback's cost is measured: a read after a burst at 16 000 x 10x, per host
- ⬜ [run] A dropped handle stops its watcher (a test seen red with the stop removed)
- ⬜ [run] Exploratory slopes (SQ1, SQ2) from a 3-run matrix over the five sizes on the B variant, per host, read against 0.1; the battery itself is the rerun's
- ⬜ [static] The verdict against R08 section 3: B kept, or blocked with its numbers
- ⬜ [run] `uv run crates/rdm-bench/study/hygiene.py store_b_notifications` passes
- ⬜ [static] Its consumers (`store_e_snapshot`, `p1_rerun_after_ab`, the reruns, `architecture_v1`) can use the output as it is (attacked by a fresh verifier, who also does the sanity read: an existing equivalent of each new helper, leftovers in the diff, the hot path's measured cost at the largest cell)
**References**: [R08 Redesign as gated experiments](../../../../../../../../../../../../../__reports__/rdm_read_path_efficiency/08-design_redesign_experiments_v0.md) — R07 sections 3, 5 and 9 (R2 to R4); R08 section 3; [R07 Architecture report v0](../../../../../../../../../../../../../__reports__/rdm_read_path_efficiency/07-architecture_read_path_v0.md) — the direction; [Campaign README, Gotchas](../../../../../../../../../../../../../__roadmap__/rdm-read-path/README.md) — the shared preamble (no leaf is alone), quoted in every brief; [Redesign README, Gotchas](../../README.md) — the product-code charter

## Step 1: Design note
**Goal**: B fills its slot over A.
**Implementation Logic**:
Write the design note (gates), including the watcher's lifetime and what a gap is.
**Deliverables**: `__reports__/rdm_read_path_efficiency/leaves/store_b_notifications/00-design.md`
**Consistency Checks**: `test -s __reports__/rdm_read_path_efficiency/leaves/store_b_notifications/00-design.md` (expected: PASS)
**Commit**: `docs(reports): design option B over A`

## Step 2: B behind the setting
**Goal**: B is exact because its fallback is A.
**Implementation Logic**:
Add the B variant at the fork point, with the watcher owned by the handle. The oracle picks it up by parameter.
**Deliverables**: `crates/rdm-engine/src/`: the B variant and its watcher; `__design__/rdm/store.md` §Cache
**Consistency Checks**: `cargo test --workspace --locked` (expected: PASS)
**Commit**: `feat(rdm-engine): read what the OS reports changed under the B read setting`

## Step 3: Measure B
**Goal**: B's gain and its fallback are measured on three hosts.
**Implementation Logic**:
Run the warm-read cells and the slope matrix on the B variant (3 runs per host).
**Deliverables**: `__reports__/rdm_read_path_efficiency/leaves/store_b_notifications/01-report.md`
**Consistency Checks**: `uv run /Users/hacker/.claude/plugins/cache/cracking-shells/designing-tests/1.1.0/skills/designing-tests/scripts/study_contract.py check crates/rdm-bench/study/manifest.json` (expected: PASS)
**Commit**: `docs(reports): measure option B over A`
