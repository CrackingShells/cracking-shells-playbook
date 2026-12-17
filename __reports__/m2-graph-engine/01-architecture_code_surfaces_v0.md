# rdm code surfaces after the read path — Architecture Analysis (v0)

Date: 2026-12-17

Source of the proposed amendment A4 of `__roadmap__/roadmap-mcp-rework/`. Read from the code at `3943c79e`
(`feat/m2-graph-engine` = `main` after PR 8, plus A3) with colgrep and direct reads; nothing was built or run.

## Executive Summary

**What this means for the next steps.** The leaves from M2a to M8 were written before the read-path
redesign and cite `architecture.md`, which still describes the pre-redesign store. Their instructions must not
be followed as written. The ground truth is the code and `store.md` (§Cache, §Snapshot), mapped below.
Amendment A4 rewrites the References and the Implementation Logic of each leaf against this map. It adds no
scope, except for four decisions that the code now forces and that no leaf names.

- **M2 is algorithms over types that already exist.** `rdm-schema` freezes the types for the projections
  (`read.rs`), the 25 status moves (`moves.rs`), and the requests and receipts (`ops.rs`). `rdm-engine`
  implements the store and six write primitives with atomic batch and dry-run. **No function in either crate
  computes a projection, a ready set, a wave, a directory status, a status move, a composite or an impact
  report.** Nothing in the engine or the bench uses `rdm_schema::read` or `rdm_schema::moves`.
- **Four decisions the leaves do not name:**
  1. Where derived graph views live and which read handle serves them.
  2. Whether diagnostics change shape, given that the snapshot stores them.
  3. The cost of a batch: every op clones the campaign and re-derives it.
  4. Which handle M4, M5 and M6 read through.
- **Non-goals.** Re-slicing M2 (A3 stands), and changing scope or gates other than to correct them.
- **Biggest risk.** A slice builds a second derived-view pipeline beside `Entries::build` and the snapshot, and
  the oracle `cached_read_equals_cold_read` does not cover it.
- **Validation.** Six claims were spot-checked against the source (§Evidence). Unchecked claims are marked.

## Current State

```mermaid
graph TD
  subgraph schema["rdm-schema: types, plus three pieces of logic"]
    T["ids · stored · links (LINKS) · error (Rule, StoreError)"]
    OPS["ops: requests and receipts (types)"]
    READ["read: Outline/Node/Ready/Amendments views (types, never built)"]
    MOV["moves: MOVES[25], lookup (data, never used)"]
    CAMP["campaign: Campaign::open, derive, insert, remove_subtree"]
    VAL["validate: check_node (one node, first fault)"]
    DIFF["diff: diff, is_state"]
  end
  subgraph engine["rdm-engine: the store"]
    CC["cache::CachedCampaign (the one write handle)"]
    ENT["cache::Entries::build → store::State"]
    ST["store::Store accessors"]
    W["write: Store::run (lock, intent, plan, apply)"]
    SNAP["snapshot: publisher, LAYOUT 3"]
    SR["snapshot::SnapshotReader (lock-free reads)"]
    WAT["watch: FSEvents / inotify / RDCW"]
  end
  BENCH["rdm-bench (the only consumer today)"]
  CC --> ENT --> CAMP
  CC --> W --> VAL & DIFF & OPS
  W --> SNAP --> SR
  CC --> WAT
  ST --> CAMP
  BENCH --> CC & SR & CAMP
```

## Surface map

Status: **impl** means implemented logic, **type** means a contract with no logic, **none** means it does
not exist.

| Concern | Surface (file) | Status | Who builds next |
|:--|:--|:--|:--|
| Open, read, verify | `CachedCampaign::open`, `read() -> &Store`, `read_verified()` (`cache.rs:884-1087`) | impl | consumers |
| Read state | `Store::campaign, diagnostics, ops, reverse, comments, amendments, rev, tree_rev, subtree_rev` (`store.rs:191-366`) | impl | M2a extends |
| Lock-free reads | `SnapshotReader::node, rev, amendments_of, comments_of, children, subtree_rev, tree_rev, diagnostics` → `Answer{value, stale}` (`snapshot/reader.rs`) | impl, **no whole-tree view, path, depth or projection** | M2a/M4 decide |
| Tree | `Campaign` children by `(order, id)`, `depth`, `path`, `resolve`, `subtree` (`campaign.rs`) | impl; `depth`, `path` and `resolve` have no caller outside tests | M2a, first user |
| Per-node shape rules | `check_node` (`validate.rs:177`) | impl | frozen |
| Cross-file rules | `Campaign::open` (9 rules); `Store::diagnostics` adds `unknown_key` and `mark_target` | impl, **split across three places** | M2a unifies |
| Diagnostic | `{file, rule, detail}`; `Rule` has 41 variants with `.code()` and is non-exhaustive | type | M2a |
| Projections | `OutlineView`, `NodeView`, `ReadyView`, `AmendmentsView`, `Envelope` (`read.rs`) | type, **0 functions** | M2a |
| Ready set, waves, directory status, "next leaf" | — | **none**; "next leaf" is defined in neither the code nor `read-model.md` | M2a |
| Status machine | `MOVES`, `lookup`, `Who`, `ReasonRule`, `ReadyEffect` (`moves.rs`) | data, unused; preconditions are prose | M2b |
| Status move request | — (today a status change is a `ReplaceOp`; `is_state` says no note is needed) | **none** | M2b |
| Writes | `create`, `replace`, `move_node` (Relocate: rename, reparent, reorder), `delete_subtree`, `comment`, `batch{dry_run}` | impl | M2c composes |
| Atomic batch | `Store::run`: a single op is a batch of one; `InBatch{index}`; intent record when there are ≥ 2 effects | impl | M2c reuses |
| Amendments | written by the store for every noted non-state change, with `changes`, plus `snapshot` on delete | impl | M2c verifies, does not rebuild |
| Impact analysis, acknowledgements, dry-run result type | — | **none** | M2c |
| Composites | — | **none** | M2d |
| Replay | `op_id` through `OpIndex`, rule `op_id_reused` | impl, limited (store.md §Cache) | M2b owns the `op_id` choice |

## Key Flows

The write path every M2 slice composes into (`write.rs:311`):

```mermaid
sequenceDiagram
  participant C as caller (M2 op)
  participant S as Store::run
  participant L as .rdm/lock
  participant F as files
  participant P as snapshot
  C->>S: header, ops, expected_tree_rev, dry_run
  S->>L: acquire (sleep-poll, lock_timeout)
  S->>F: recover intents, refresh, replay op_id?
  S->>S: clone Campaign, apply_op per op (Campaign::insert → full derive)
  S->>S: check_whole (note rules, no new structural diagnostic)
  S->>S: plan after-images + amendment
  alt dry_run
    S-->>C: Receipt (post tree_rev, no amendment)
  else apply
    S->>F: intent (≥2 effects), ordered replaces, remove intent
    S->>S: write_through (update views in place)
    S->>P: publish_written: light patch, or NeedFull on structure
    S-->>C: Receipt{result, amendment, tree_rev, replayed}
  end
```

## Contracts & Invariants

**Extension points for a new derived view** (the store's design, not a proposal):
- Add a field to `State` (`store.rs:63`), compute it in `Entries::build` (`cache.rs:688`), and update it in
  `Store::write_through` (`write.rs:959`). A view that is a pure function of `&Store`, as `diagnostics()` is,
  needs no invalidation.
- Every view `Store` returns joins `assert_same_as_cold` (`tests/cache.rs:62`) and with it the oracles
  `cached_read_equals_cold_read`, `a_write_by_this_process_then_a_read_equals_a_cold_read` and the reader
  variants.
- Anything `SnapshotReader` serves needs a `LAYOUT` bump (`snapshot/mod.rs:85`). A cross-file rule that reads a
  stored field must place that field in `shape` (`snapshot/format.rs:384`): that function names every field
  with no `..`, so the compiler enforces it. Otherwise the light republish must return `NeedFull`.

**Invariants a slice must not break:** I10 and the oracles above; `reverse_index_equals_brute_force_scan`;
`diagnostics_are_sorted_across_their_producers`; a write adds no structural diagnostic (`check_whole`);
`expected_rev` may be `None` only for a node the same batch creates; stale refusals change nothing.

**Error model:** `StoreError {Stale, Locked, NewerFormat, Invalid, NotFound, Io, InBatch}` with `.code()`.
`Rule::Cycle` serves both as a load diagnostic and as a relocate refusal, so a diagnostics consumer cannot tell
the two apart.

**Costs that shape the plans:**

| Cost | Where | Consequence |
|:--|:--|:--|
| Every op clones the campaign, and every `insert` or `remove_subtree` re-derives it in full | `write.rs:376`, `campaign.rs:431-449` | A batch of k ops is O(k·n log n). This matters for M2c batches, M2d composites such as wrap, and M3 import. `contracts.md` promises O(depth). |
| A read after an outside change rebuilds every view | `rebuild_if_stale`; notice `09-notice_derived_views_after_change_v0.md` | About 1.1 s at 16k × 10 today. Each view M2a adds to `State` lands here. |
| A writer handle holds the whole store | store.md §Snapshot | About 1 GB at 16k × 10. A cold open takes about 31 s on the Mac (read-path pilot). |
| The lock sleep-polls | `lock.rs:249` | M1 carry-forward S13 is still open for M4. |

## Alternatives Considered

| Option | For | Against |
|:--|:--|:--|
| **A. Amend the leaves now (A4)** to cite this map and `store.md`, and name the four forced decisions | Each slice session starts from the truth, and the integrity gate gets concrete surfaces to check | One amendment commit; this map goes stale as M2 lands (mitigated below) |
| B. Leave the leaves and give this report to each planner | No roadmap edit | The stale References stay binding; every session re-derives the map |
| C. Re-plan M2 from scratch around the code | Could merge slices M2c and M2d, now that batch and amendments exist | A3 was approved 14 days ago; the slices still hold as units of review |

**Recommendation: A.**

## Per-leaf deprecations (the content of A4)

| Leaf | Stale instruction | Replace with |
|:--|:--|:--|
| all M2–M8 | References cite only `architecture.md` for the store, concurrency and the cache | Add `store.md` §Reads, §Cache, §Snapshot and this report; `architecture.md` §Concurrency and §Data Model (`.rdm/cache/`, the hot cache) are pre-redesign |
| M2a | "the `rdm-engine` modules for validation, order and the projections" | Validation extends `check_node`, `Campaign::open` and `Store::diagnostics` behind one entry; the projections are functions over `&Store` (amendments and comments live there, not in `Campaign`) |
| M2a | Decide sibling order (gap report, defect 2) | Settled: the code and `store.md:127` use `(order, id)`; `read-model.md` decision 5 and `traceability.md:145` are stale and get corrected in M2a's integration |
| M2a | Decide the diagnostic shape | The change crosses `Diagnostic` (serialised), the snapshot's JSON list, `shape`, `LAYOUT` and the oracles; it is decided together with forced decision 2 |
| M2a | "golden tests against the worked examples" | The expected outputs exist (`rdm-schema/tests/fixtures/{outline,node,ready,ready_scoped,amendments}.json`); the stored inputs that produce them do not, and M2a builds them |
| M2a | (missing) | Define "next leaf" (the order of `ReadyView.ready`); add read-model cells to `rdm-bench` (none exist; gap report, proposal 4) |
| M2b | The machine "over `MOVES`" | `MOVES` and `lookup` are frozen and unused; a move request type does not exist; a status change today is a `ReplaceOp` with no note (`is_state`); decide history versus amendment. `move_node` already means relocate in the public API (S12) |
| M2c | Primitives "add, remove, set field, rename, move" | The code has `create`, `replace`, `move_node`, `delete_subtree`, `comment` and `batch`; the batch is already atomic with dry-run, and amendments are already written. M2c adds impact analysis, acknowledgements and a dry-run report, and decides the per-op derive cost |
| M2c | "batch semantics (aliases…)" | Ids are minted by the caller (`ids::mint_id`), so aliases may be unnecessary. `dry_run` takes the writer lock and may run recovery |
| M2c | "the trait in `rdm-engine`" (`ops.rs` doc) | No such trait exists; the methods are concrete on `CachedCampaign`. Decide whether one is needed |
| M2d | Composites expand to primitives | Inside one `Store::run`; the k·n log n cost applies |
| M3 | Import "writes nothing" on a dry-run | The store's `batch{dry_run}` gives that, but it still takes the lock. A large import pays the per-op derive cost |
| M4 | One core call per tool (I2), size budgets | The handle is still open (forced decision 4). `SnapshotReader` cannot serve the projections; a `CachedCampaign` costs about 1 GB per handle. Do not wrap bench-shaped surfaces (`digest_for_bench`, `lock::observe`, `ReaderStats` counters). Carry-forwards: S2 done by the read path; S13 open; sS7 changed (diagnostics are recomputed per call, and the snapshot stores them as JSON) |
| M5 | `rdm` verbs | A one-shot process would pay a cold open, about 31 s on the Mac at 16k. The CLI reads through the snapshot, so it depends on forced decision 4 |
| M6 | `ui_snapshot` returns the read model | Same dependency as M4 |
| M7 | "The four crates are published" | The workspace has six crates, all `publish = false`. `rdm-engine` has an optional path dependency on `stichotrope-rs` (feature `profile`), so crates.io needs it published or the dependency dropped from the published manifest |

Also stale, outside the roadmap: `rdm-engine/src/lib.rs:4` ("seven writes"; the code has six plus
`recover`), the `rdm-schema` lib header ("types only"), the "Option B" wording in `rdm-engine/Cargo.toml` and
`Entries::forget`, and store.md's "Persisted form (`.rdm/cache/`)".

## The four forced decisions

1. **Where the graph views live.** Recommended: pure functions over `&Store` in `rdm-engine`, as
   `diagnostics()` is, with no `State` field until a measurement shows the per-call cost matters. This keeps one
   pipeline and the existing oracles.
2. **Diagnostic shape.** Adding a severity and a pointer changes a serialised type and the snapshot. The
   alternative is a projection-level `DiagnosticView` that leaves the stored list as it is. M2a decides.
3. **Batch cost.** Per-op `Campaign::insert` re-derives in full. M2c either makes `insert` incremental (the
   contract's O(depth)) or derives once per batch. Measure in `rdm-bench` first.
4. **The consumers' read handle.** Either the snapshot carries what the projections need (a `LAYOUT` bump,
   fields in `shape`), or M4 and M5 hold a `CachedCampaign`. This decides the memory per agent and the CLI's
   latency. It is decided in M2a's plan, because M2a's functions must be callable from that handle.

## Risks & Mitigations

| Risk | Mitigation |
|:--|:--|
| A slice builds a second view pipeline that the oracles do not cover | A4 names the extension points; each slice's verifier checks that new views join `assert_same_as_cold` |
| This map goes stale as M2 lands | Each slice's knowledge transfer updates the surface table here (a v1 per slice) |
| The map carries a subagent's error | Six claims were checked in the source (below); claims marked unverified are re-checked by the slice that relies on them |
| Decision 4 is pushed to M4 and forces a snapshot redesign late | A4 places it in M2a's Step 1 |

## Evidence

Checked in the source: `shape` names every field with no `..` (`format.rs:378-392`); `LAYOUT = 3`;
`insert` and `remove_subtree` call `derive()`; `read.rs` holds 0 functions; no engine or bench code references
`rdm_schema::moves` or `rdm_schema::read` (colgrep, 0 hits); the lock sleep-polls (`lock.rs:249`); every
crate is `publish = false`.

Not checked: whether `Position::Before/After` is exercised in `write.rs`; the field list of `History`.

## Roadmap Recommendation

Amendment A4 of `__roadmap__/roadmap-mcp-rework/`, applied with `managing-roadmaps` on Eliott's yes:
- edit the References and Implementation Logic of the eleven leaves from M2a to M8 as tabled above;
- add the four forced decisions to M2a's Step 1 (decisions 1, 2, 4) and M2c's Step 1 (decision 3);
- add no gate and no node.

The design-doc corrections (`architecture.md` §Concurrency and §Data Model, `read-model.md` decision 5,
`traceability.md:145`) go in M2a's integration, as its leaf already requires.
