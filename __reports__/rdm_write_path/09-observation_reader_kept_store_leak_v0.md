# Reader kept store: a leak at fleet scale — Observation (v0)

Date: 2026-12-22

---
type: observation
topic: rdm_write_path
spotted-during: reporting derived_views' memory cost to Eliott after its merge
date: 2026-12-22
domain: code
confidence: confirmed
urgency: medium
deferred-because: nobody runs the code before the roadmap ends and the one PR to main lands after phase B, whose snapshot_backing Step 1b removes the mechanism
---

## What Was Noticed

- Since derived_views (commit `81d3ddf1`, merged in 1261f580), a `SnapshotReader` that rebuilds the snapshot keeps
  its whole `CachedCampaign` afterwards, so its next rebuild catches up by the journal instead of reopening.
- One store at 16k nodes, history 10, is **856 MB live in 8.12 M allocations** (Mac, counting allocator).
- The store is freed only when the reader falls back (`give_up_snapshot`) or exits. The builder lock serializes
  rebuilds, but the builder role passes from reader to reader, so every reader that has ever rebuilt holds one.
- Over 30 agents that is up to **≈25.7 GB**, against a transient 0.86 GB before derived_views. Each additional
  rebuild over a long-lived server's life adds a store: a leak at fleet scale.
- This breaks the read-path campaign's first rule: readers share one snapshot file and **hold no store**, and a
  fix "must not make readers hold a store" (R10 §5, first row).

## Context

derived_views made writes, retakes and readers share one apply path. Its ruling 6 let the rebuilding reader keep
its store to avoid a full open on every rebuild (37–46 s on the Mac, 256–287 s on bic-msi at 16k). The cost was
reported per process, as "peak unchanged", and passed two verifications. Eliott flagged it at fleet scale on
2026-12-22. It is routed to phase B (R01 deviation log, 2026-12-22; `snapshot_backing` Step 1b), and phase A's code
keeps it for the after-A battery.

## Location Map

- `crates/rdm-engine/src/snapshot/rebuild.rs`: `Kept`, `Supply::Keep`, `rebuild`
- `crates/rdm-engine/src/snapshot/reader.rs`: field `kept`, `rebuild_and_follow`, `give_up_snapshot`
- `crates/rdm-engine/src/cache.rs` / `store.rs`: `catch_up_from_journal`
- `crates/rdm-engine/tests/snapshot.rs`: `a_reader_that_rebuilds_again_catches_up_through_the_journal_and_opens_the_campaign_once`
- `__reports__/rdm_write_path/leaves/derived_views/report.md` §1.1 row 7, §2.7, §9 item 2
- `__reports__/rdm_read_path_efficiency/10-architecture_concurrency_model_v0.md` §5 (the rule) and §6 (B', one builder)
- `__roadmap__/rdm-write-path/…/phase_b/backing/snapshot_backing.md` Step 1b and the fleet-memory gate
- `__roadmap__/rdm-write-path/…/phase_b/backing/storefree/storefree_write.md`: fleet-memory gate for writers

## Evidence

| Quantity | Value | Source |
|:--|:--|:--|
| live bytes, allocations per store, 16k × 10 | 856 MB, 8.12 M | derived_views §9 item 2 |
| per node | ≈53 KB, ≈500 allocations | same, divided by 16,000 |
| stores held by readers, before derived_views | ≤ 1, only during a build | `rebuild.rs` at 1261f580^1: `Supply::{Open, Held}` only |
| stores held by readers, now | one per reader that ever rebuilt | `Supply::Keep`; freed only at fallback or exit |
| fleet bound at 30 agents | ≈25.7 GB, against ≈0.86 GB transient | 30 × 856 MB |
| writers (separate, unchanged by phase A) | one store per writing process | `storefree_write` removes it |

## Re-observation Steps

1. Run one reader and one writer that creates a node, on a copy of the 16k master.
2. Make the reader rebuild twice (an outside node create each time).
3. Count `RebuildStats.opens` = 1, `journal` ≥ 1, and the process's resident memory after the second rebuild:
   it stays at the store's size instead of falling back.

## Hand-off Questions

Working theory: the fix is not a smarter owner for the store, such as a leader lease, which would add a liveness
risk (an idle holder leaves every reader stale). It is to make the snapshot self-maintainable so that no rebuild
needs a store (report 11).

- Does any test besides the one named above depend on `Supply::Keep`? Delete it with the mechanism.
- After removal, is `catch_up_from_journal` still used by writers? It must stay for them; only the reader's use goes.
- Does the fleet-memory gate measure resident memory per process over a whole battery cell, not only a peak?
- `lock.rs`'s module doc still says the builder lock "keeps memory at one transient store". That has been false
  since derived_views. Step 1b makes it true again; until then it is stale, the reason being this report.

## Scope Boundary

This report authorizes no change to phase A's merged code or to the after-A battery. The fix belongs to
`snapshot_backing` Step 1b.
