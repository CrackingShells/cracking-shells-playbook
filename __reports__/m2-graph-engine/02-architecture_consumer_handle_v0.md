# What each MCP process holds: the consumer handle (v0)

---
type: architecture
topic: m2-graph-engine
date: 2026-12-17
version: v0
prior: 01-architecture_code_surfaces_v0.md (its decision 4; it also replaces decisions 1 and 3)
status: proposed
decision-required: D1 to D4, section 7
---

## What this means for the next step

**The read path is safe for readers and nobody else.** Thirty reader processes cost 0.3 to 0.5 GB in all. They serve 5 000 to 390 000 reads/s against a line of 300. But every agent also writes: at least three times per leaf (start, record a step, finish). A write still needs a full store. That store holds about 1 GB and takes 25 s to open on the Mac, 4 s on Linux and 207 s on Windows at 16 000 nodes with 10x history. As the roadmap stands, M4 gives each MCP process a store "behind a mutex" (`store.md` §Cache). Thirty agents would then hold 29 GB, and each would wait 25 to 207 s before its first answer. That is the slow, heavy server the read path was built to prevent, back through the write side.

**Recommendation: writes and projections served from the snapshot, with no store (H4).** Each MCP process holds a `SnapshotReader` and writes through the same snapshot. Under the lock, a write reads the files it touches, as it does today. It takes every fact about the rest of the campaign from tables in the snapshot, then patches the snapshot. The full store stays as the cold build, the verifier and the fallback. That is the role the read path already gives it.

**What it costs the roadmap.** Three changes, set out in section 6:

- The two deferred notices (update the derived views in place; recompute only the revisions a write touches) and M1's carried item S1 (a batch clones the campaign and re-derives it once per op) stop being "someday". They become M4's foundation.
- M2a builds its projections and validation over a view the snapshot can serve, not over `Campaign`.
- M2 gains one sub-milestone, placed between M2a and M2b.

M3 and M5 to M8 keep their scope.

## 1. Current state, measured

All figures are at 16 000 nodes x 10x history, the reference size ruled on 2026-12-04. Rows are cited by their study ids and leaf reports under `__reports__/rdm_read_path_efficiency/`.

| What | Mac | dlb2 (Linux) | bic-msi (Windows) | Source |
|:--|:--|:--|:--|:--|
| Reader: open on an existing snapshot | 1.4 to 2.3 ms | not measured | not measured | `store_e_snapshot` §7 |
| Reader: memory per process | 9.9 to 10.1 MB | 161 MB RSS for 30 | 7.6 to 7.8 MB | `store_e_incremental_publish` §2, `store_e_snapshot` §1 |
| 30 readers, `node` reads/s (line: 300) | 23 187 | 386 792 | 4 989 | E-SQ3-*-procs_p30_w0 |
| Full store: cold open | 25.4 s | 4.16 s | 207 s | `p1_rerun_after_ab` |
| Full store: peak memory | 0.96 GB | about 1 GB | not sampled | `store_e_snapshot` §1 |
| Read after a change, full store | 1.10 s | 1.41 s | 6.30 s (66% reverse index) | `store_b_notifications` §3; P1-bicmsi-warm_read_after_change-16000x10 |
| Content write (replace) | 221 ms | 151 ms | 652 ms | `store_e_snapshot` §3 |
| Write slope, log latency against log files (line: below 0.1) | 0.94 | 1.02 | 1.01 | E-SQ2-*-wrp-h10 |

**Where a write's time goes.** These are profiled stages per write, from the pre-redesign matrix (`crates/rdm-bench/study/data/real/<host>/stages.csv`, `write_*_process`, 16000x10, three runs). The redesign removed the 815 ms `run.refresh` and left the compute stages below unchanged.

| Stage | What it does | Mac, 1 op | dlb2, 1 op | Mac, batch of 10 | dlb2, batch of 10 |
|:--|:--|:--|:--|:--|:--|
| `run.apply` | each `Campaign::insert` runs a full `derive()` | 50 ms | 76 ms | 489 ms | 725 ms |
| `run.clone` | clones the whole campaign | 15 ms | 29 ms | 15 ms | 30 ms |
| `run.write_through` | updates the entries | 10 ms | 38 ms | 10 ms | 41 ms |
| `run.plan` | builds the effects | 5 ms | 13 ms | 4 ms | 14 ms |
| `run.tree_rev` | hashes 16 000 revisions | 2 ms | 3 ms | 2 ms | 3 ms |
| lock, read touched files, publish | the parts that scale with the write | under 1.5 ms | under 1 ms | under 3 ms | under 2 ms |

On dlb2 these stages add up to 159 ms, against 151 ms measured after the redesign. On the Mac they add up to about 82 ms of the 221 ms. The rest fits the node check that a macOS write makes instead of trusting FSEvents: 0.15 s for the node files (`store.md` §Cache; Eliott's ruling, 2026-12-10). That attribution is inferred; the redesign build was never profiled at 16k on the Mac. **The part of a write that depends on what it touches costs under 3 ms on every host. Everything else is a pass over the whole campaign.**

## 2. The question

M4 (MCP server), M5 (CLI) and M6 (graph view) each run as many processes. Each process answers four projections (outline, node detail, ready set, amendment log), the diagnostics, and the writes. What does each process hold, so that 30 agents at about 1 call/s on a 16k x 10x campaign stay within the read path's numbers?

```mermaid
graph LR
  subgraph today [what exists]
    R[SnapshotReader<br/>node, rev, children,<br/>tree_rev, diagnostics,<br/>amendments_of, comments_of]
    S[CachedCampaign<br/>6 writes, read, read_verified]
  end
  P[projections<br/>outline, ready, node, log] -.->|need whole-tree data| S
  W[writes] -->|only path| S
  R -.->|no campaign, no status column,<br/>no reverse or op index| P
  classDef gap fill:#fde2e1,stroke:#c0392b
  class P,W gap
```

## 3. Options

| | Each process holds | Memory, 30 processes | First answer | Write | Verdict |
|:--|:--|:--|:--|:--|:--|
| **H1** | a full store (today's plan) | about 29 GB | 25 s, 4 s, 207 s | 151 to 652 ms, linear | rejected: it is the memory and the open cost the snapshot removed |
| **H2** | a reader; a store opened per write | readers' 0.3 to 0.5 GB | ms | a cold open per write: 4 to 207 s | rejected |
| **H3** | a reader; a store kept from the first write on | H1 within one leaf, because every executing agent writes | ms | as H1 | rejected: H1 with a delay |
| **H4** | a reader that also writes, with no store | readers' envelope plus a write overlay | ms (1.4 to 2.3 ms on the Mac) | touched files plus a snapshot patch; target flat | **recommended** |
| **H5** | a client of one shared daemon | one store | daemon start-up | serialized in one process | excluded: the design has no daemon and one stdio process per agent (`store.md` §Snapshot "Not offered"; architecture "Transport") |

## 4. The proposal (H4)

```mermaid
graph TD
  subgraph proc [each MCP / CLI / view process]
    T[tool call] --> V[GraphView]
    T --> WR[write: run over an Overlay]
  end
  V -->|columns, bundles, indexes| SN[(.rdm/snapshot)]
  WR -->|under .rdm/lock: touched files from disk| F[(records)]
  WR -->|patch: columns, indexes, tree_rev, diagnostics| SN
  ST[Store: cold build, read_verified, fallback] -->|full publish| SN
  ST -.->|oracle| V
  ST -.->|oracle| WR
```

1. **One view, two backings.** Projections and validation are written once, as functions over a `GraphView`. The view gives node columns, children in `(order, id)`, parent chain, bundle access, referrers and op lookup. A `Store` backs it for the cold build, the verifier and the fallback. The snapshot backs it for every consumer. This replaces decision 1 of report 01 ("pure functions over `&Store`"): a function over `&Store` can only run where a store is materialised, which is what H4 removes.
2. **Node columns in the snapshot** (one `LAYOUT` bump). Today a `NodeRec` is 96 bytes: id, parent, order key, flags, `rev`, and the bundle address. It has no status, name or title, so an outline over it would decode all 16 000 bundles. Proposed: a column section per node (kind, status, step counts done and total, `added_by`) and a string area (name, title, `status_reason`). These cover every per-node field the outline and ready set list (`read-model.md`). At 16 000 nodes that is a few MB, and history adds nothing to it. A content write patches the fixed fields in place and appends strings. That keeps such writes on the light republish path.
3. **Derived indexes in the snapshot, updated in place.**
   - The reverse index, whose in-place update measured 6 to 44 µs against a 0.5 to 3.9 s rebuild (`ceilings_redesign`).
   - The op index, for replay.
   - A campaign-wide amendment log ordered by ULID; today amendments sit only in the bundles of the nodes they name.
   - `tree_rev` maintained from the changed revisions only; it is 74 to 89% of a structural publish today (`store_e_incremental_publish` §3).
   - Diagnostics carrying severity and pointer. This settles decision 2 of report 01: the shape changes once, with this layout bump.
4. **Writes over an overlay, with no clone.**
   - `run` keeps its algorithm: lock, recover, replay, read the touched files, check revisions, apply, check, plan, intent, effects, publish. The working state becomes an overlay of touched nodes over the snapshot's columns, not a cloned `Campaign`.
   - Each validation rule declares its scope (the node, its siblings, its ancestors, its subtree, its referrers), as a data table beside `MOVES` and `LINKS`. "A write never adds a defect" is then checked over the scopes the write touched.
   - A batch accumulates ops in one overlay. This resolves S1 and decision 3 of report 01: a batch of k ops costs O(k x touched), not O(k x n log n).
5. **The store keeps its three roles.**
   - The cold build of a missing snapshot. It runs off the writer's lock already (`11-design_offlock_rebuild_v0.md`).
   - `read_verified`, the diagnostics call of Eliott's 2026-12-10 ruling.
   - The fallback when the snapshot cannot be used. Its oracle tests become the oracle of the snapshot backing.

**What a process holds:** the reader's table and buffer, measured at 7.6 to 10.1 MB per process; the node columns it reads, a few MB, shared through the page cache; and, during a write, the overlay. No process outside a cold build or a verification materialises the campaign.

## 5. Contracts, lines and oracles

| # | Contract | Measured by |
|:--|:--|:--|
| C1 | No consumer process materialises a `Campaign`, except a cold build, `read_verified` or a counted fallback | a memory cell: 30 processes on 16k x 10x, peak RSS per process, three hosts |
| C2 | A write's cost has no history term, and no node term outside the macOS node check (D2) | the SQ2 write slope, line below 0.1 (unmet today: 0.94 to 1.02) |
| C3 | A projection has no history term; a whole-campaign outline or ready set is one pass over the node columns; a scoped or paged call costs in proportion to its answer | a new projection cell at 1.6k, 16k and 160k nodes x 10x; line proposed in D3 |
| C4 | A projection served from the snapshot equals the same projection computed from a cold store | the op sequences of `cached_read_equals_cold_read`, extended to the four projections and the diagnostics |
| C5 | A store-free write leaves the same files, byte for byte, and the same snapshot contents as a store write followed by a full publish | the same sequences, with kill injection at every prefix (`every_write_prefix_loads_and_recovers_to_pre_or_post`) |
| C6 | 30 agents at 1 call/s, mixing projections and writes, stay at or above SQ3's 300 calls/s headroom with no torn read | SQ3's process cell, extended with writers that write every second |

## 6. Effect on the roadmap

| Milestone | Change |
|:--|:--|
| M2a (graph read side) | Defines `GraphView` and builds validation (with rule scopes), order and the four projections over it, backed by `Store`. Diagnostics gain severity and pointer |
| **New, between M2a and M2b: store-free serving** | The snapshot backing of `GraphView` (LAYOUT 4: node columns, string area, reverse index, op index, amendment log, incremental `tree_rev`), `run` over an overlay, batch without a clone, oracles C4 and C5, and cells C1, C2, C3 and C6 on three hosts. It absorbs both deferred notices, S1, and the two snapshot findings that a writing fleet would hit: the file grows without bound under writes closer than 2 s apart (`store_e_snapshot` finding 12), and the polled lock is unfair |
| M2b, M2c, M2d | Their ops and rules are written against the overlay and declare their scope. No rework, because the overlay exists before them |
| M3 (interchange) | Import should be one batch: bulk creation through single writes is about 30% slower on the Mac since every write publishes (`prune_to_chosen_mix`) |
| M4 (MCP server) | Each process holds the H4 handle; the "behind a mutex" sentence in `store.md` §Cache is dropped. `roadmap_validate` serves snapshot diagnostics, and a verified mode calls `read_verified` explicitly (a full walk: 1.27 s Mac, 0.64 s dlb2, 43 s bic-msi at 16k x 10x, `09-findings_redesign_v0.md` baseline column) |
| M5 (CLI) | The same handle. A one-shot process pays the first tree-call sweep each time (about 0.6 s on the Mac) |
| M6 (view) | Reads projections from the same handle |
| M7, M8 | Unchanged |

This adds a milestone, which is the "re-plan only if the structure changes" case of step 3. It is confined to M2: M3 to M8 keep their scopes, and only M4's and M5's handle sentences change.

## 7. Eliott decides

1. **D1, the handle.** Approve H4. This also moves the two notices you deferred on 2026-12-11 (derived views, `tree_rev`) and S1 into the new sub-milestone, as prerequisites of M4. Your deferral said "not needed for the MCP server today". It was given before writes from every agent process were counted; section 1 is that count.
2. **D2, macOS writes.** Today a macOS write runs the node check (about 0.15 s at 16k, linear in nodes), so its cross-file checks see outside changes FSEvents has not yet delivered. The files a write touches are read from disk either way. Options:
   - (a) keep the check. Exact, and the one node term left in C2.
   - (b) let a write trust FSEvents as reads do. Changes made through `rdm` are exact, because they go through the lock and the snapshot; a hand edit made within about 12 ms before a write can escape its cross-file checks, and `read_verified` still sees it.
3. **D3, the projection line.** Proposed: a whole-campaign outline or ready set over 16k nodes at most 5 ms per call on Linux and the Mac and at most 50 ms on Windows, with no history term. Scoped calls in proportion to their answer. The basis is the load model: 30 calls/s x 5 ms is 0.15 of one core for the whole fleet. Windows gets ten times that because the read path ran about ten times slower there (E-SQ3-bicmsi against E-SQ3-mac). These are lines to rule on, not predictions of a result.
4. **D4, placement.** The new sub-milestone sits between M2a and M2b, in the current `core/engine/` chain (amendment A4), and M2's landing waits for it as it waits for the others.

## 8. Risks

| Risk | Mitigation |
|:--|:--|
| Two backings drift | One set of functions over `GraphView`; C4 and C5 compare them on every op sequence |
| A rule's declared scope is too narrow, so a defect slips in | The cold `Campaign::open` stays the oracle; property tests over random op sequences compare scoped checks with a full validation |
| Snapshot growth under a steady write stream | In scope of the new sub-milestone (finding 12), with a growth cell under 30 writers |
| Lock unfairness with many writers | In scope; the lock-trace cells (K-*) gain writers |
| The node columns change shape as M2b to M2d add fields | `shape()` names every stored field with no `..` (`snapshot/format.rs`), so a new field fails to compile until it is classified; each change is a `LAYOUT` bump, rebuilt on open |

## Evidence

- `__reports__/rdm_read_path_efficiency/`: `10-architecture_read_path_v1.md` (approved 2026-12-11), `09-findings_redesign_v0.md`, `leaves/store_e_snapshot/01-report.md`, `leaves/store_e_incremental_publish/01-report.md`, `leaves/ceilings_redesign/01-report.md`, `leaves/p1_rerun_after_ab/01-report.md`, `09-notice_derived_views_after_change_v0.md`, `09-notice_tree_rev_per_write_v0.md`.
- Stage profile: `crates/rdm-bench/study/data/real/{mac,dlb2}/stages.csv`, joined to `runs.csv` on `run_id` (`build_profile=on`, 16000 nodes, history 10).
- Code: `crates/rdm-engine/src/cache.rs` (the six writes live on `CachedCampaign` only), `snapshot/reader.rs` (the reader's eight calls), `snapshot/format.rs` (`NodeRec` 96 bytes, `shape()`), `write.rs` (`run`, `check_whole` over two whole-campaign diagnostic sets).
