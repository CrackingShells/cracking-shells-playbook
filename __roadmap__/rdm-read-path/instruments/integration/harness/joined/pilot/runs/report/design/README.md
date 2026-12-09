# Design

## Context
Level 6, the last planned level of the `rdm-read-path` campaign. The architecture report chooses among options A, B and D, alone or combined, from the findings' numbers. Eliott's approval is the gate that opens the redesign leaves, which are added by amendment.

## Reference Documents
- [R01 Measurement plan](../../../../../../../../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — Part 1 (RQ, P1 and P3 definitions), Part 3 (`architecture_report` row)
- [R02 Read-path findings and open question](../../../../../../../../../../__reports__/rdm_read_path_efficiency/) — options A, B and D as first framed

## Goal
`07-architecture_read_path_v0.md` recommends a design in which each recommendation cites a P1 or P3 row of the findings report, and Eliott has approved it.

## Pre-conditions
- [ ] `findings_report` is merged with its verifier's verdict

## Success Gates
- ✅ Every recommendation in the report cites a P1 or P3 row id of `06-findings_baseline_v0.md`
- ✅ Eliott has approved the report, recorded in its header
- ✅ The redesign leaves and the rerun of the battery as closing evidence are listed for the amendment that follows

## Gotchas
- The redesign itself is not planned here. A rejected report goes back to its author, not to an amendment.
- **From P6 (`rdm-probes` hand-off, 2026-12-04), for option B:**
  - inotify loses files written into just-created directories, with no overflow flag, so on Linux option B needs a walk of every newly reported directory.
  - `notify` 8 (`notify-types` 2.3.1) needs rustc 1.91 or newer, against the 1.88 MSRV that `cargo +1.88 check` holds. Adopting it in the engine means raising the MSRV, an older `notify`, or another crate. Say which, and why.
  - Overflow on Windows is untested: `notify` 8.2.2 cannot report one, and `git checkout` was too slow to provoke one. If the report needs Windows decided, a small follow-up probe with a faster writer comes first.
  - The store stages a replace in `.rdm/tmp/`, not the target's directory; P6 ran both rename variants and labels them.
- **From level 2, P5 (report `__reports__/rdm_read_path_efficiency/leaves/probe_amendment_rewrites/01-report.md`), for option A and I10:**
  - Git does rewrite an existing record under its name: `core.autocrlf=true` (the Git for Windows default) or an eol or clean/smudge filter on checkout, stash pop or renormalize; a committed or hand edit carried, reverted or discarded; a same-name collision resolved by `-X theirs` or rerere. The first run's "no git actor rewrites" was an artefact of byte-equal sides and an ignored config.
  - Option A (append-only records checked by name) holds for line-ending and whitespace changes only (the decoder reads CRLF and any indent, `tests/codec.rs:162-175`). A value-changing filter or edit keeps the name and changes the value: it needs the signature or a content check, or a declaration that it is out of scope. Say which, and why.
  - Delete-and-recreate with identical bytes (checkout round trips, rebase, stash pop, sparse-checkout, `jq .`) changes the inode, so the cache signature reports a change where the value has none, and the record is read and digested again. That is a cost of the signature (after a checkout, possibly the whole campaign), not a correctness issue.
- **From level 2, `cells_ceilings` (report `__reports__/rdm_read_path_efficiency/leaves/cells_ceilings/01-report.md`), for option D:**
  - `ceiling_decode_typed` decodes into `Leaf` and falls back to `Directory`, because `Node` has no `Deserialize`. It is the cheapest correct ordering, not a measured tagged enum: adopting typed decode means giving the engine a tagged form, which the report costs separately.
  - The typed ceiling leaves out the engine's unknown-key scan, and includes pushing each record into a kept `Vec` and dropping the previous iteration's records.
  - First numbers (1.6k × 10×, profile-on, Mac at load about 5, orders of magnitude only): typed decode about 4× faster than the `Value` decode; the digest 4.2 GB/s, about 2% of the `Value` decode of the same bytes. Read the real ones from the runs.
- **From level 2, `seams`, for `architecture_report` (Eliott, 2026-12-06):** the profile build costs +5.76% [5.24, 6.54] over the off build on `warm_read_nochange` at 500 aged, almost all of it span work (about 37 ns per span, 2 spans per file). Eliott accepts it as it is for this campaign; keep it tracked as a possible optimisation of `stichotrope-rs` (cheaper open + close, or fewer spans on the warm path), not a redesign target.

## Status
```mermaid
graph TD
    architecture_report[Architecture report]:::done
    redesign[Redesign as gated experiments (A6)]:::amendment
    classDef done       fill:#166534,color:#bbf7d0
    classDef inprogress fill:#854d0e,color:#fef08a
    classDef planned    fill:#374151,color:#e5e7eb
    classDef amendment  fill:#1e3a5f,color:#bfdbfe
    classDef blocked    fill:#7f1d1d,color:#fecaca
```

## Nodes
| Node | Type | Status |
|:-----|:-----|:-------|
| `architecture_report.md` | 📄 Leaf Task | ✅ Done |
| `redesign/` | 📁 Directory | 🔵 Amendment |

## Amendment Log
| ID | Date | Source | Nodes Added | Rationale |
|:---|:-----|:-------|:------------|:----------|
| A6 | 2026-12-09 | 08-design_redesign_experiments_v0.md | ["redesign/", "snapshot_probe.md", "probe_notifications_linux_fix.md", "store_read_setting.md", "store_a/", "store_a_check.md", "ceilings_redesign.md", "harness_rerun_fixes.md", "analysis_gain_lens.md", "store_b/", "store_b_notifications.md", "after_b/", "store_e_snapshot.md", "p1_rerun_after_ab.md", "d/", "store_d_typed_decode.md", "rerun/", "rerun_mac.md", "rerun_dlb2.md", "rerun_bicmsi.md", "rerun_ci.md", "report/", "findings_redesign.md", "final/", "architecture_v1.md", "prune/", "prune_to_chosen_mix.md"] | Report 07 is the direction; the redesign runs as gated experiments behind a store read setting, ending in architecture v1 and pruning to the chosen mix (Eliott, 2026-12-09) |

## Progress
| Node | Branch | Commits | Notes |
|:-----|:-------|:--------|:------|
