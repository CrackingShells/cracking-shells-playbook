# Linux notification fix probe

**Goal**: Rerun the Linux notification case of P6 with the watch-then-list fix (watch each newly reported directory, then list it once), and provoke an overflow on Windows with a writer fast enough, so that option B's gate can be read
**Pre-conditions**:
- [ ] Amendment A6 approved (2026-12-09)
**Success Gates**:
- ⬜ [run] dlb2: zero missing files over at least the baseline's number of repeats at 16 000 files, for `git checkout` bursts into new directories; with the fix off, the same run reproduces the baseline's misses (31 of 250, 158 of 4 000 in the worst repeats)
- ⬜ [run] bic-msi: a fast writer provokes a `ReadDirectoryChangesW` overflow, or the report states the highest rate tried without one; how an overflow reaches the caller (reported by the crate or not) is stated
- ⬜ [static] Which notification crate and version builds under the 1.88 MSRV, or what MSRV the chosen one needs, is stated for the coordinator's dependency decision before `store_b_notifications`
- ⬜ [static] The answer is recorded in the leaf report and the probe's code is deleted
- ⬜ [run] `uv run crates/rdm-bench/study/hygiene.py probe_notifications_linux_fix` passes
- ⬜ [static] Its consumers (`store_b_notifications`, the coordinator's dependency decision) can use the output as it is (the coordinator's sanity read of the diff at merge: an existing equivalent of each new helper, leftovers, the hot path's cost)
**References**: [R08 Redesign as gated experiments](../../../../../../../../../../../__reports__/rdm_read_path_efficiency/08-design_redesign_experiments_v0.md) — R07 sections 5 and 9 (R2, R3); the design README's P6 gotchas; [R07 Architecture report v0](../../../../../../../../../../../__reports__/rdm_read_path_efficiency/07-architecture_read_path_v0.md) — the direction; [Campaign README, Gotchas](../../../../../../../../../../../__roadmap__/rdm-read-path/README.md) — the shared preamble (no leaf is alone), quoted in every brief; [Redesign README, Gotchas](README.md) — the product-code charter

## Step 1: Rerun with the fix
**Goal**: B's Linux exactness rests on a measured fix.
**Implementation Logic**:
Rebuild P6's Linux case in `probes/notifications/` (its own `[workspace]`), add the watch-then-list fix behind a switch, and run fix-on and fix-off in the same session on dlb2. Then the Windows overflow on bic-msi.
**Deliverables**: `__reports__/rdm_read_path_efficiency/leaves/probe_notifications_linux_fix/01-report.md`: tables host x case x expected/seen
**Consistency Checks**: `test -s __reports__/rdm_read_path_efficiency/leaves/probe_notifications_linux_fix/01-report.md` (expected: PASS)
**Commit**: `docs(reports): measure the Linux notification fix and the Windows overflow`

## Step 2: Delete the probe's code
**Goal**: A probe's answer stays; its code does not.
**Implementation Logic**:
Delete the code under `probes/notifications/`, keep its README pointing to the report, and remove the host scratch the probe made.
**Deliverables**: `probes/notifications/README.md`
**Consistency Checks**: `test ! -e probes/notifications/Cargo.toml` (expected: PASS)
**Commit**: `chore(probes): delete the notification fix probe's code`
