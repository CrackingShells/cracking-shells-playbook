# The write path first, then the consumer handle (v1)

---
type: architecture
topic: m2-graph-engine
date: 2026-12-17
version: v1
prior-version: 02-architecture_consumer_handle_v0.md
changes: write path fixed before M2a (Eliott, 2026-12-17); a named algorithm per derived structure; macOS writes made exact by validating what they read instead of checking every node; the shared server weighed properly; v0's D2 withdrawn and replaced
status: proposed
decision-required: D1 to D5, section 8
---

## What this means for the next step

**A write costs 151 to 652 ms at 16 000 nodes x 10x history, but only about 3 ms of it depends on what the write touches.** Everything else is whole-campaign work, and none of it is parsing:

- each write clones the decoded campaign;
- each op re-derives every cross-file structure from scratch;
- on macOS, each write stats every node file.

Each of these has a textbook incremental replacement that stays exact (section 4). Eliott ruled on 2026-12-17 that this gets fixed before M2 goes on.

**Two phases, both before M2a:**

- **Phase A, the incremental write path.**
  - An undo log replaces the clone.
  - Maintained indexes replace `derive()`.
  - Every validation rule declares the scope it reads.
  - `tree_rev` and `subtree_rev` are updated by delta.
  - macOS writes validate exactly the files they depend on, instead of every node file.
  - It lands inside today's store, behind the existing oracles.
- **Phase B, the consumer handle (H4).** The same indexes are stored in the snapshot, with the layout phase A gives them in memory. Each MCP, CLI or view process then reads and writes through the snapshot with no store: about 10 MB per process instead of about 1 GB.

**A shared server is weighed and not recommended (section 6).** Writes would cost the same in it, and the server would serialize them. Worktrees are separate copies, so it shares less than it seems. It also brings a daemon's lifecycle, security and version problems.

## 1. Where a write's time goes, measured

Profiled stages per write: 16000x10, three runs, from the pre-redesign matrix (`crates/rdm-bench/study/data/real/<host>/stages.csv`, joined to `runs.csv`). The redesign removed `run.refresh` (815 ms) and left these stages unchanged.

| Stage | Work | Mac, 1 op | dlb2, 1 op | Mac, 10 ops | dlb2, 10 ops | Scales with |
|:--|:--|:--|:--|:--|:--|:--|
| `run.apply` | `Campaign::insert` / `remove_subtree`, each calling `derive()` | 50 ms | 76 ms | 489 ms | 725 ms | ops x nodes |
| `run.clone` | `Campaign` cloned as the working state | 15 ms | 29 ms | 15 ms | 30 ms | nodes |
| `run.write_through` | entries updated | 10 ms | 38 ms | 10 ms | 41 ms | to profile in phase A |
| `run.plan` | effects built | 5 ms | 13 ms | 4 ms | 14 ms | to profile in phase A |
| `run.tree_rev` | hash of 16 000 revisions | 2 ms | 3 ms | 2 ms | 3 ms | nodes |
| lock, touched reads, intent, publish | the write's own I/O | under 1.5 ms | under 1 ms | under 3 ms | under 2 ms | the write |

- **After the redesign:** 221 ms on the Mac, 151 ms on dlb2 and 652 ms on bic-msi (`store_e_snapshot` §3).
- **On dlb2** the stages above add up to 159 ms.
- **On the Mac** they add up to about 82 ms. The remaining ~140 ms fits the node check a macOS write runs under the 2026-12-10 ruling: 0.15 s for the node files (`store.md` §Cache). This attribution is inferred; phase A's first leaf profiles it.
- **The write slope**, log latency against log files, is 0.94 to 1.02 on all three hosts against a line below 0.1 (E-SQ2-*-wrp-h10).

`derive()` (`rdm-schema/src/campaign.rs:125`) walks the in-memory nodes. It rebuilds:

- the children map and its `(order, id)` sort;
- duplicate ids;
- the root;
- orphans;
- cycles and the validated set;
- name collisions;
- the cross-file diagnostics.

`check_whole` then compares two whole-campaign diagnostic sets (`write.rs:775`). The doc comment of `insert` states the design: "the result equals a fresh `Campaign::open`". That was correct by construction and linear by construction. It was carried to M2 as S1, and the read-path architecture listed it under what the redesign did not fix (`10-architecture_read_path_v1.md`, "What it does not buy").

## 2. Phase A: one incremental algorithm per derived structure

Notation: n nodes; k children of a parent; d depth; |S| size of a moved subtree; r references changed.

| Derived structure | Today | Replacement | Named algorithm | Cost per op |
|:--|:--|:--|:--|:--|
| Working state of a write or batch | clone of the campaign | apply in place, log the inverse of each change, roll back on refusal or dry run | undo logging, as in transaction recovery (ARIES, Mohan et al. 1992) | O(touched) |
| Children in `(order, id)` | map rebuilt and sorted | one ordered index keyed `(parent, order, id)`; children are a range | B-tree secondary index | O(log n) |
| Root | scan for parentless nodes | set of parentless nodes, kept on insert, remove and move | maintained set | O(1) |
| Orphans | scan for missing parents | waiting list keyed by the missing parent id, resolved when that id appears | unresolved-reference table, as a linker keeps | O(1) |
| Name collisions | scan per parent | multiset of names per parent | hash multiset | O(1) |
| Cycle on a move | full cycle search | refuse when the new parent has the moved node among its ancestors | ancestor walk, the precondition of `link` in dynamic forests | O(d); link-cut trees (Sleator and Tarjan 1983) give O(log n) if measured depths call for it |
| Validated set (traces to the root) | recomputed | changes only for the moved or inserted subtree; re-derive that subtree | DRed, delete-and-rederive for recursive views (Gupta, Mumick and Subrahmanian 1993) | O(\|S\|) |
| Cross-file diagnostics | recomputed, then two whole sets compared | a map keyed `(file, rule)`, updated from each structure's delta; "no write adds a defect" compares only the keys the write's scopes produced | counting algorithm for incremental view maintenance (same authors) | O(scope) |
| Reverse index | rebuilt (0.5 to 3.9 s on a read after a change) | diff a record's outgoing references, apply the delta | inverted-index maintenance; measured 6 to 44 µs (`ceilings_redesign`) | O(r) |
| Op index | rebuilt with the reverse index | append on write | append-only map | O(1) |
| `tree_rev` | hash over 16 000 sorted lines | sum of per-node line hashes in a multiset hash; add the new line and remove the old | incremental multiset hash (Clarke et al. 2003); LtHash (Bellare and Micciancio 1997) where collision resistance matters | O(1) |
| `subtree_rev` | hash over the subtree's sorted lines, O(n) per call | the same multiset hash kept on every directory; a change adds its delta to each ancestor, and a move subtracts the subtree's hash on the old path and adds it on the new | Merkle-style aggregation up the parent chain | O(d) |

**Rule scopes are data.** Each rule of the 41 `Rule` variants is declared with the scope it reads: the node, its siblings, its ancestors, its subtree, its referrers, or the campaign. The table sits beside `MOVES` and `LINKS`. An op touches some scopes, and only the rules of those scopes run. A rule that reads the whole campaign shows up as a row the review can see.

**Layout is the contract.** Phase A gives each index a flat layout: fixed-width columns plus a string area, ids as dense indices. Phase B writes that layout into the snapshot as it is, so the two phases share one design and one set of oracles.

**Oracles,** reusing today's pattern of comparing with a cold build:

- **O1.** After every op of a random sequence (inserts, moves, renames, deletes, damage that a merge leaves), every maintained structure equals what `Campaign::open` derives from the same nodes. This turns `insert`'s doc comment into a property test; it extends `reverse_index_equals_brute_force_scan`.
- **O2.** A refused op and a dry run leave every structure byte-equal to the state before them.
- **O3.** A scoped check accepts exactly what the whole check accepts, on the same sequences.

## 3. macOS writes: exact without checking every node

**What was measured and ruled.** FSEvents delivers about 12 ms late (12.2 ms median and 12.5 ms max through the engine). Under load it delivered past 100 ms once and took up to 1 s once. On 2026-12-10 Eliott ruled that macOS writes run the node check: "even at a latency cost, I think it's better to guarantee mutation correctness". On 2026-12-17 he judged that trade-off too expensive.

**A notification fence is not enough on macOS.** Watchman synchronizes a query by writing a cookie file and waiting for its event, plus `FSEventStreamFlushSync`. Its documentation says that under load, events from a `git checkout` arrived after the cookie. It also says FSEvents gives no ordering guarantee, and "As far as we can tell, there is no reliable way to synchronize queries on macOS" (`meta/watchman`, `watchman/docs/sync.md`, `website/docs/cookies.md`). Apple's suggested route is Endpoint Security, which needs an entitlement a CLI tool cannot assume.

**Proposed: validate what the write read (optimistic concurrency with read-set validation, Kung and Robinson 1981).**

- **The read set.** A write's correctness depends on the files its checks read. These are the touched files, which are already read from disk under the lock, plus the files of the scopes in section 2: siblings for a name collision, ancestors for a cycle, referrers for a link.
- **Validation.** Under the lock, the write stats each read-set file and compares it with the signature it used, settling a moved signature by digest. This is the per-read check the snapshot already runs for one node.
- **Cost and exactness.** It costs O(read set) stats rather than O(n). It is exact on every OS, against notifications that are late, lost or never delivered.
- **The git stamp.** It is two stats and is already read on every read. It catches a `git checkout`, `merge` or `reset` exactly and runs the verification.

**What is not exact, named.** `expected_tree_rev` is a promise about every node, not about what the write read. A hand edit outside the write's read set, outside git, made within the FSEvents delay before the write, may not fail `expected_tree_rev`. It cannot falsify any check the write depends on, because those files are validated. The next read sees it, and `read_verified` always does. If Eliott wants `expected_tree_rev` exact too, a write that presents it can pay the node check alone, and writes that present `expected_rev` or `expected_subtree_rev` stay O(read set).

## 4. Phase B: the consumer handle (H4)

Unchanged from v0 in substance:

- **One `GraphView`, two backings.** The snapshot backs it for consumers; a `Store` backs it for the cold build, `read_verified` and the fallback, and serves as the oracle.
- **The snapshot gains phase A's indexes.** One `LAYOUT` bump adds node columns, a string area, the reverse and op indexes, a ULID-ordered amendment log, multiset-hash revisions, and diagnostics with severity and pointer.
- **Writes run phase A's algorithm,** with the snapshot as the base and the undo log as the working state.
- **A process holds the reader:** 7.6 to 10.1 MB measured, versus 0.96 GB for a store.
- **Today's snapshot writer still asks a store for whole-campaign facts.** `create_node` takes referrers from `store.reverse()`. A reshaped node replaces the cross-file diagnostics with those of the writer's campaign (`snapshot/publish.rs`). Phase B replaces both with the stored indexes.

## 5. Contracts and lines

| # | Contract | Line or oracle | Phase |
|:--|:--|:--|:--|
| C1 | A write costs in proportion to what it touches and the scopes it checks | SQ2 write slope below 0.1 on all three hosts, at 1.6k, 16k and 160k nodes x 10x (today 0.94 to 1.02) | A |
| C2 | A batch of k ops costs O(k x touched); a dry run and a refusal cost the same as an accepted batch, with no clone | batch cells of 1, 10 and 100 ops; O2 | A |
| C3 | Maintained structures equal a cold derivation after every op | O1, O3 | A |
| C4 | A macOS write is exact for everything it read | a probe that edits read-set files during the FSEvents delay, on the Mac; O1 under that injection | A |
| C5 | No consumer process materialises a campaign outside a cold build, a verification or a counted fallback | 30 processes, peak RSS each, three hosts | B |
| C6 | A projection has no history term; scoped calls cost in proportion to their answer | projection cell; line D4 | B |
| C7 | Snapshot-served answers equal store-served ones, and a store-free write leaves the same files and snapshot | v0's C4 and C5 | B |
| C8 | 30 agents at 1 call/s, mixing projections and writes, with no torn read | SQ3 process cell with writers every second | B |

## 6. Options for the handle, including a shared server

| | Each process holds | Memory, 30 agents on one checkout | Writes | Verdict |
|:--|:--|:--|:--|:--|
| H1 | a store (today's plan) | about 29 GB; first answer 4 to 207 s | 151 to 652 ms each | rejected |
| H2 | a reader, a store opened per write | 0.3 to 0.5 GB | a cold open each: 4 to 207 s | rejected |
| H3 | a reader, a store kept after the first write | becomes H1 within one leaf | as H1 | rejected |
| **H4** | a reader that writes through the snapshot | 0.3 to 0.5 GB measured for readers | phase A's cost | **recommended** |
| H5 | a client of one shared server per checkout (HTTP, or stdio processes forwarding over a local socket) | one store, about 1 GB | phase A's cost, serialized in one process | not recommended |

Why not H5, given phase A is needed by both:

- **Worktrees.** Each worktree is a separate copy of the campaign (architecture, §Concurrency). Thirty implementers in thirty worktrees would need thirty servers of about 1 GB; under H4 each costs a 10 MB reader and a 160 MB snapshot on disk.
- **Serialization.** One process holds the store, so every agent's reads queue behind writes in it. H4's readers never wait on a writer (E-SQ3-*-procs_p30_w1: 21 450 and 359 326 reads/s with a writer running).
- **Operations.**
  - Who starts and stops the server.
  - A localhost port needs authentication and DNS-rebinding protection.
  - Agents on different plugin versions would share one server, which complicates M7's pinned launch.
  - One crash stops every agent.
  - M0 tested stdio with the three hosts, not HTTP.

The forwarding variant keeps the hosts' stdio configuration but keeps every other cost. **What H5 would buy:** no snapshot format to maintain for writes. Phase B's cost is that format work, and its oracles (C7) are how it is kept honest.

## 7. Effect on the roadmap

| Milestone | Change |
|:--|:--|
| **New, first: the incremental write path (phase A)** | Undo log, maintained indexes, rule scopes, multiset-hash revisions, read-set validation on macOS, a profile of `write_through` and `plan`. Gates C1 to C4 on three hosts. Absorbs S1, both notices deferred on 2026-12-11, and decision 3 of report 01 |
| **New, second: the consumer handle (phase B)** | `GraphView` and its two backings, `LAYOUT` 4, store-free writes, the growth fix for writes closer than 2 s apart (`store_e_snapshot` finding 12), a fairer lock. Gates C5, C7, C8 |
| M2a | Projections and validation over `GraphView`, with severity and pointer; gate C6 |
| M2b, M2c, M2d | Ops and rules written against the undo-logged working state, each rule with its scope |
| M3 | Import as one batch |
| M4, M5, M6 | The H4 handle; `roadmap_validate` serves snapshot diagnostics, with `read_verified` as an explicit verified mode |
| M7, M8 | Unchanged |

## 8. Eliott decides

1. **D1, order and handle.** Phase A, then phase B, both before M2a; H4 as the handle; H5 not pursued.
2. **D2, macOS writes.** This replaces the node check per write with read-set validation (section 3), superseding the 2026-12-10 ruling. Also decide whether `expected_tree_rev` stays exact against outside hand edits. If yes, only writes that present it pay the node check.
3. **D3, revision values change once.** `tree_rev` and `subtree_rev` become multiset hashes. They are opaque, so no consumer parses them, but values held across the upgrade come back `Stale` once. LtHash or a plain modular sum is settled by a measurement and by Wagner's generalized birthday attack (2002), which matters only if revisions must resist a chosen collision.
4. **D4, projection line.** Proposed: at most 5 ms per whole-campaign outline or ready set at 16k nodes on Linux and the Mac, and at most 50 ms on Windows. There is no history term, and scoped calls cost in proportion to their answer. The basis: 30 calls/s x 5 ms is 0.15 of one core; Windows ran about ten times slower throughout the read path.
5. **D5, placement.** Phases A and B become two milestones ahead of M2a in the `core/engine/` chain (amendment A4). M2's landing waits for them.

## Evidence

- Measurements: `__reports__/rdm_read_path_efficiency/` (`10-architecture_read_path_v1.md`, `09-findings_redesign_v0.md`, `leaves/store_e_snapshot/`, `leaves/store_e_incremental_publish/`, `leaves/ceilings_redesign/`, `leaves/p1_rerun_after_ab/`, both `09-notice_*`); stage data `crates/rdm-bench/study/data/real/{mac,dlb2}/stages.csv`.
- Rulings: `__design__/rdm/store.md` §Cache (FSEvents window; macOS writes, commit be62ca6f, 2026-12-10); Eliott in this session, 2026-12-17 (write path first; the macOS trade-off too expensive).
- Code: `rdm-schema/src/campaign.rs` (`derive`, `insert`, `remove_subtree`), `rdm-engine/src/write.rs` (`run`, `check_whole`), `rdm-engine/src/snapshot/publish.rs` (`refresh_node`, `create_node`), `rdm-engine/src/cache.rs` (the six writes).
- External: Watchman query synchronization and its macOS limitation (`github.com/meta/watchman`, docs `sync.md`, `cookies.md`).
