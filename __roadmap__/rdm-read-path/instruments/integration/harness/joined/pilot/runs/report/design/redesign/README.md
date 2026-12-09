# Redesign as gated experiments (A6)

## Context
Amendment A6 (Eliott, 2026-12-09), from `08-design_redesign_experiments_v0.md`. The architecture report (07) is the direction: it says what is worth trying and in which order, from upper bounds, and commits to nothing. This level builds options A, B, E and (if the profile names it) D in the store, each behind a read setting chosen at handle open with today's path as the default, keeps or drops each through a gate fixed before any store code, measures the built mixes on three OS, and ends with the final architecture report (v1), which picks the mix. A pruning leaf then deletes every option that lost and the setting with it; only the chosen mix reaches `main`, in the one PR.

## Reference Documents
- [R08 Redesign as gated experiments](../../../../../../../../../../../__reports__/rdm_read_path_efficiency/08-design_redesign_experiments_v0.md) — the model, the tree, the gates (section 3), the runtime (section 5), the risks of the model (section 6)
- [R07 Architecture report v0](../../../../../../../../../../../__reports__/rdm_read_path_efficiency/07-architecture_read_path_v0.md) — the direction: where the cost goes, each option's ceiling, the contracts changed (section 5), the redesign leaves (section 8), the risk register (section 9), the steering questions (section 10)
- [R06 Baseline findings](../../../../../../../../../../../__reports__/rdm_read_path_efficiency/06-findings_baseline_v0.md) — the row ids every gain is read against
- [R03 Store design](../../../../../../../../../../../__design__/rdm/store.md) — §Cache, I10 and the racily-clean rule: the contract the options change

## Goal
The read path's mix is chosen from measurements of the built options on three OS, approved by Eliott in the final architecture report (v1), and `feat/rdm-read-path` holds only that mix, with CI green, ready for the one PR.

## Pre-conditions
- [x] Eliott approved report 07 as direction (2026-12-09) and amendment A6 (2026-12-09)
- [x] The USD estimate for this level is redone from the spend so far and brought to Eliott with level 9's dispatch (R08 section 7, decision 3). Measured spend of the measurement: about USD 496 (coordinator 191, Sonnet 304) against 455 planned. Redesign: about USD 360 (Sonnet 239, coordinator 120), stop and ask at USD 288; about 250 if the gates drop B, E and D. Approved by Eliott with the level 9 plan, 2026-12-09

## Success Gates
- ⬜ [static] Each option was kept or blocked by its gate as written in R08 section 3, with its numbers in its leaf report; a blocked option's leaf is marked `blocked`, never deleted
- ⬜ [run] The battery rerun on each built mix passes `study_contract.py check` (RESULT=OK) and `compare` shows its datasets swappable with the baseline's
- ⬜ [behavioral] Eliott approved the final architecture report (v1), recorded in its header
- ⬜ [run] After the pruning leaf, the read setting and every dropped option are gone (`hygiene.py prune_to_chosen_mix` and clippy `-D warnings`), and `cargo test --workspace --locked` passes on the three OS in CI

## Gotchas
- **The campaign's shared preamble ("No leaf is alone") applies to every brief here, quoted in full** (campaign README, Gotchas). This level adds what product code needs, because the store is not a bench: what lands here ships to every agent that uses rdm, and every later milestone (M2a) builds on it.
  - **One seam, designed once.** `store_read_setting` writes the design note for the whole level: where the read path forks (one place, not one per option), the data each option keeps per handle, and how B composes over A and E over B. Every later store leaf fills its slot in that seam and says so in its own design note; a leaf that needs a second fork point stops and reports it as a finding.
  - **Every store leaf writes a design note first and waits for the coordinator's go:** `__reports__/rdm_read_path_efficiency/leaves/<leaf>/00-design.md`, with what exists and is reused (colgrep hits), the data layout, the hot path and its cost at 16 000 x 10x, and what is not built. The coordinator answers in the same sitting.
  - **Measure with what exists.** Gains are measured with `rdm-bench`'s existing cells and the battery, never with a new bench or a private timing loop. A cell that is missing goes through `harness_rerun_fixes` or the coordinator.
  - **The store's oracles are the guards.** I10's cached-equals-cold oracle (`crates/rdm-engine/tests/cache.rs`) and the existing invariant tests are extended by parameter (one run per read setting), never copied. A new guard is added only where a contract changes (the history guard of A, the listing-metadata guard on Windows, the snapshot's torn-read guard), and is seen red before green.
  - **A failed attempt is deleted the day it fails,** not left behind a flag. The read setting is the only switch, and it is temporary.
  - **No new dependency without the coordinator** (`Cargo.toml` and `Cargo.lock` belong to no leaf). B's notification crate raises the MSRV question first (design README, Gotchas, from P6).
- **Gates are fixed (R08 section 3), and read as written.** An option is never kept because it was built. Every gain is read through both lenses: the study's lines, and the gain per OS against the baseline.
- **Steering questions of report 07 still open** (section 10), each a Pre-condition of the leaf that needs it: 1 (narrowing I10 for history files) before `store_a_check`; 2 (how B stays exact on Linux) before `store_b_notifications`; 5 (CI power) before `rerun_ci`; 6 (Windows when the lenses disagree) and 7 (the Windows 16k cell) before `findings_redesign`. Question 3 is answered (stop at the snapshot probe if it fails); question 4 is answered by the gate on D.
- **Execution:** one coordinator session drives this level (brief: `~/.local/share/rdm-read-path/brief_redesign_coordinator.md`). Every subagent runs on Sonnet. Implementers work on `task/rdm-read-path-<leaf>` in their own worktree, and merge into `feat/rdm-read-path` through the coordinator with `--no-ff`; nothing reaches `main` before the pruning leaf and the one PR. Verifiers attack `store_read_setting`, `store_a_check`, `store_b_notifications`, `store_e_snapshot`, `analysis_gain_lens` and `prune_to_chosen_mix`.
- **Runtime (R08 section 5):** today's path is reused from the baseline with a drift-control set of the 1.6k cells; up to four mixes; about 6 to 14 h of host time. Each matrix prints its projection and refuses above the host's budget.

## Status
```mermaid
graph TD
    snapshot_probe[Snapshot probe]:::inprogress
    probe_notifications_linux_fix[Linux notification fix probe]:::inprogress
    store_read_setting[Store read setting]:::inprogress
    store_a[Option A in the store]:::amendment
    classDef done       fill:#166534,color:#bbf7d0
    classDef inprogress fill:#854d0e,color:#fef08a
    classDef planned    fill:#374151,color:#e5e7eb
    classDef amendment  fill:#1e3a5f,color:#bfdbfe
    classDef blocked    fill:#7f1d1d,color:#fecaca
```

## Nodes
| Node | Type | Status |
|:-----|:-----|:-------|
| `snapshot_probe.md` | 📄 Leaf Task | 🔄 In Progress |
| `probe_notifications_linux_fix.md` | 📄 Leaf Task | 🔄 In Progress |
| `store_read_setting.md` | 📄 Leaf Task | 🔄 In Progress |
| `store_a/` | 📁 Directory | 🔵 Amendment |

## Amendment Log
| ID | Date | Source | Nodes Added | Rationale |
|:---|:-----|:-------|:------------|:----------|

## Progress
| Node | Branch | Commits | Notes |
|:-----|:-------|:--------|:------|
