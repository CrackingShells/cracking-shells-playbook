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

## Status

Approved (2026-12-17), amended by the concurrency model's decisions (2026-12-20). The roadmap is `__roadmap__/rdm-write-path/`; amendment A4 to
`__roadmap__/roadmap-mcp-rework/core/engine/` points M2a at it. The instruments and the baseline (four hosts, report 03) are merged; phase A has not started.
