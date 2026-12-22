# rdm_write_path

Design and findings reports for the `rdm-write-path` campaign: the incremental write path (phase A) and the
store-free consumer handle (phase B), both ahead of M2a. Decided by D1 to D5 of
`../m2-graph-engine/02-architecture_consumer_handle_v1.md` (2026-12-17). Work lands on `feat/rdm-write-path`,
with one PR to `main` when phase B is done.

## Documents

- [01-design_write_path_v0.md](01-design_write_path_v0.md) (latest, 2026-12-17): the integration design the
  campaign is cut from. It holds the symbol table per leaf, the deletion lists, the software test plan (guards,
  probes, confirms culled) and the measurement plan (what the instruments and the baseline answer, the battery
  and its lines). It adds a change journal (macOS phantoms), computed paths, and one algorithm written against
  `TreeRead` for both phases. W1 to W6 and the three lines approved as proposed on 2026-12-17.
- [02-architecture_concurrency_model_v0.md](02-architecture_concurrency_model_v0.md) (latest, 2026-12-20): the
  write path's concurrency model. With several writers a write holds the lock for work that grows with the
  campaign and with the number of writers (a full rebuild whenever another writer wrote first), which explains
  the 4-writer refusals on three hosts. It sets rules R1 to R5 (the hold costs the write; whole-campaign
  catch-up off the lock; FIFO waiters; readers unchanged; no whole store per writer), names design 01's gaps
  (fallbacks under the lock, the journal ring's size), and adds contracts C9 to C12, a guard and probe P1.
  Eliott decided E1 to E5 on 2026-12-20 (section 10); design 01 and the roadmap carry them (amendment A1).
- [03-findings_baseline_v1.md](03-findings_baseline_v1.md) (latest, 2026-12-20): where a write's time goes
  on each host before phase A. Stacked stages per host (Mac's revalidation is 63 % of a write, Linux and Windows
  at 16000 nodes are apply plus clone-and-write-through, Windows at 1600 nodes is 58 % publish, intent and lock),
  descriptive slopes and variance (exploratory), n by simulation with its sensitivity curve, battery runtime per
  n and host, and the known-truth rerun with the baseline's spreads. n is a method, with today's floors Mac 12 or 17, dlb2 32, Windows 12 for the slopes only,
  not agreed; its evolution-log entry is a TODO for the coordinator.
- [04-findings_sibling_reread_pricing_v0.md](04-findings_sibling_reread_pricing_v0.md) (latest, 2026-12-20): what
  the exact sibling reread costs. A create or move rereads every sibling file under the writer lock, which is
  O(k) in the parent's fan-out. Real campaigns on this machine (167 campaigns, 2 440 nodes) have fan-out p50 2,
  p99 10 and max 19; the generator uses 20; k = n is a stress shape of the op-cost tests only. It prices
  (A) the exact reread, (B) a stat-gated reread (the signature rule reads already use), (C) notifications only
  and (D) a hybrid, per OS, and what a miss causes: a `name_collision` diagnostic, not corruption. Its recommendation
  (B) is withdrawn (correction at the top): the fan-out data come from legacy trees the flat, id-addressed store
  replaced, so k is unbounded, and the Windows prices measure the flat layout's large-directory cost.
- [05-findings_macos_delivery_barrier_v0.md](05-findings_macos_delivery_barrier_v0.md) (2026-12-20): the probe of an exact
  "delivered" barrier on macOS, and the coordinator's ruling. A write validates its read set by draining its
  watcher under the lock, so it costs O(changes) at any width. On macOS the marker barrier runs before the lock:
  0 misses in 7 751 trials, 11 to 13 ms of latency and none of hold. Raw data in `data/macos_barrier/`.
- [06-findings_commit_step_shift_v0.md](06-findings_commit_step_shift_v0.md) (2026-12-21): the commit step's O(n) is the
  sorted amendments table's insert, a memmove that today's masters trigger because their ULIDs are future-dated. Ruling:
  `derived_views` makes the insert's cost independent of its position, and the bench mints from a clock it sets.
- [07-findings_windows_delivery_v0.md](07-findings_windows_delivery_v0.md) (2026-12-21): whether Windows needs a
  delivery barrier. It does not: a drain with no waiting held every completed edit, 0 misses in 2 800 trials on
  bic-msi at 160 and 4 000 entries. The only miss is a writer still running with an unflushed open handle, which
  is concurrent by definition. Raw data in `data/windows_delivery/`.

- [08-findings_phase_a_engine_v0.md](08-findings_phase_a_engine_v0.md) (latest, 2026-12-22): what a write costs
  after phase A's engine leaves. The lock hold after another writer's write fell from 351 to 17 ms p50, `run.apply`
  from 178 to 0.25 ms, there are no refusals under load and no build under the lock. Two reader-side costs remain and
  go to phase B. Chart and data in `data/phase_a/`.
- [09-observation_reader_kept_store_leak_v0.md](09-observation_reader_kept_store_leak_v0.md) (2026-12-22): since
  derived_views, every reader that rebuilds keeps an 856 MB store until it exits, up to ≈25.7 GB over 30 agents.
  It breaks the read path's "readers hold no store". Confirmed; routed to `snapshot_backing` Step 1b.
- [10-observation_reader_rebuild_race_v0.md](10-observation_reader_rebuild_race_v0.md) (2026-12-22): a reader
  decides "change of shape" before taking the lock, so it can see a writer's new node file before the writer's
  snapshot patch lands, and start a needless full rebuild. Plausible; fixed ahead of the battery only if the
  after-A pilot shows such rebuilds dominate a cell.
- [11-architecture_self_maintainable_snapshot_v0.md](11-architecture_self_maintainable_snapshot_v0.md) (latest,
  2026-12-22): phase B's answer to both. Layout 4's sections make the snapshot a self-maintainable view, so a
  reader patches a change of shape by delta (each cross-file rule recomputed for the changed neighbourhood) with no
  store and no rebuild. It compares kept store, transient store, leader lease, checkpoint plus log, and faster
  rebuilds. It lands as `snapshot_backing` Step 1b.
- [12-knowledge_transfer_phase_a_engine_v0.md](12-knowledge_transfer_phase_a_engine_v0.md) (2026-12-22): why
  engine_write took 12 rounds and derived_views 4, the root causes, and the coordinator's pre-dispatch checklist
  and fleet-scale memory review that address them.
- [13-observation_writer_commit_exhaustion_bicmsi_v0.md](13-observation_writer_commit_exhaustion_bicmsi_v0.md)
  (2026-12-23): in the after-A battery, 30 writer processes at 16k exhausted bic-msi's commit memory (≈30 GB of
  stores against a ≈37 GB limit), and one writer aborted, in 1 run of 4 of the C11 capacity cell. A capacity
  result, not a flake. Confirmed; routed to `storefree_write` and judged in `findings_a`.

## Status

Phase A's engine leaves are merged (`engine_write`, `derived_views`; local tag `rdm-write-path-after-a`). The
after-A battery has run on the Mac (n = 13), dlb2 (n = 9) and bic-msi (n = 4). All gates pass, and the CI run
and `close_a` follow. The reader's kept store and full rebuild (reports 09–11), and the writers' store at fleet
scale (report 13), stay in phase A's code and are fixed in phase B. The one PR to `main` lands after phase B.
