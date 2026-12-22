# A self-maintainable snapshot: patch a change of shape, never keep a store — Architecture Analysis (v0)

Date: 2026-12-22

**So what.** Today a reader that meets an outside change of shape (a node created, deleted or moved) has only two
options. It keeps a whole store, which leaks up to ≈25.7 GB over 30 agents (report 09), or it reopens every file,
which takes 37 to 277 s at 16k. Database theory already answers this case: a materialized view stays current from
its own content plus the change once it carries the right auxiliary indexes (a *self-maintainable* view). Phase B's
layout 4 already plans those indexes. This report fixes what is still missing: the reader must patch a change of
shape in place using them, with no store and no rebuild. That brings the cost to at most milliseconds per changed
file, a target that is not yet measured, against tens to hundreds of seconds. It lands as `snapshot_backing`
Step 1b (commit 54d865ec). Phase A's code is left as merged.

## Executive Summary

- **Problem.** A reader cannot recompute the cross-file diagnostics after a change of shape without a whole campaign,
  so it rebuilds the snapshot. derived_views made the rebuilding reader keep that campaign: a fleet-scale leak that
  breaks R10 §5 ("readers hold no store").
- **Proposed change.** Treat the snapshot as a self-maintainable view. Layout 4's sections (children, names,
  parentless, cycles, reverse) are the auxiliary indexes. Recompute each cross-file rule only for the changed nodes
  and their neighbours, under the patch lock. Delete the kept store. Check a change of shape again under the lock.
- **Non-goals.** No change to the writer's lock protocol (R1 to R5). No change to phase A's merged code before the
  battery. No new process role (lease or daemon).
- **Biggest risks.** A rule left non-local, giving a wrong diagnostic. A large outside change (a `git checkout` of
  thousands of files) costing more in patches than one build. Layout 4 sections drifting from the files.
- **Validation.** Every patched outcome must equal a cold publish (an equivalence guard, seen red against a mutant
  that returns `NeedFull`), plus fleet memory and patch-cost gates measured at 16k on three hosts.

## Current State

```mermaid
graph TD
    R[Reader call] -->|stat: a file differs| D{Change of shape?<br/>checked before any lock}
    D -->|no| P[Patch the snapshot<br/>under the patch lock]
    D -->|yes, or patch says NeedFull| B[Builder lock, no wait]
    B -->|busy| S[Answer from the current snapshot, hold off]
    B -->|held| K{Kept store?}
    K -->|first rebuild| O[Open every file<br/>37 s to 277 s at 16k]
    K -->|later| J[Journal catch-up]
    O --> W[Write snapshot.new, swap]
    J --> W
    W --> KEEP[Keep the 856 MB store<br/>until the process exits]
    classDef bad fill:#7f1d1d,color:#fecaca
    class O,KEEP bad
```

## Proposed State

```mermaid
graph TD
    R[Reader call] -->|stat: a file differs| L[Take the patch lock, try once]
    L -->|busy: a writer is mid-write| S[Answer from the snapshot, look again later]
    L -->|held| D{Change of shape?<br/>checked under the lock}
    D -->|no| P[Patch records, per-file diagnostics]
    D -->|yes| SM[Patch the shape:<br/>layout 4 sections by delta,<br/>cross-file rules for the changed neighbourhood]
    SM --> DONE[Snapshot current, no store held]
    P --> DONE
    D -->|no usable snapshot,<br/>or layout changed| B[Builder lock, transient store,<br/>dropped after the swap]
    classDef good fill:#166534,color:#bbf7d0
    class SM,DONE good
```

## Key Flows

```mermaid
sequenceDiagram
    participant G as git checkout (outside edit)
    participant Rd as Reader
    participant Lk as .rdm/lock (patch, try once)
    participant Sn as Snapshot (layout 4)
    G->>G: create n7, delete n3, move n9
    Rd->>Rd: stats differ for 3 node files
    Rd->>Lk: try
    Lk-->>Rd: held
    Rd->>Sn: id lookup n7, n3, n9 and their parents
    Rd->>Sn: children of n3 (ParentMissing), names under the parents (NameCollision)
    Rd->>Sn: walk up from n9's new parent (Cycle), reverse refs of n3 and n7 (DanglingReference)
    Rd->>Sn: write records and section deltas, diagnostics edit, tree_rev from accumulators
    Rd->>Lk: release
```

## Contracts & Invariants

**Interfaces (signatures only).**

| Item | Shape | Note |
|:--|:--|:--|
| `commit_outcome(txn, fs, root, files, swept, source)` | unchanged signature; `Source::Reader` may return `Done` for a change of shape | today returns `NeedFull` |
| `ShapeDelta { created, deleted, moved: Vec<NodeId> }` | computed from the stats under the lock | input of the rule pass |
| `cross_file_delta(txn, &ShapeDelta) -> DiagEdit` | reads layout 4 sections only | replaces `store.campaign().diagnostics()` in the patch |
| `rebuild(root, timeout, Supply)` | `Supply::{Open, Held}` only; `Keep` deleted | the store is dropped at return |

**Which neighbourhood each cross-file rule needs.**

| Rule | Recomputed for | Section used | Cost |
|:--|:--|:--|:--|
| `DuplicateId` | changed ids | node index | O(k log n) |
| `ParentMissing` | changed nodes; children of a deleted node | node index, children | O(k log n + children) |
| `ParentNotDirectory` | changed nodes and their parents; children of a node turned leaf | node index, children | same |
| `NameCollision` | names under the old and new parent | names | O(siblings) |
| `Cycle` | moved nodes: walk up from the new parent | node index (parent ids), cycles | O(depth) |
| `RootCount`, `RootNameMismatch` | parentless set | parentless | O(1) to O(roots) |
| `DanglingReference` | referrers of created and deleted ids; references of changed nodes | reverse | O(in-degree + out-degree) |

Here k is the number of changed node files. Every other rule is about one file, and the patch already replaces it.

**Invariants.**

1. *Equivalence.* After any patch the snapshot equals what a cold publish of the files would write: records,
   sections and diagnostics. This is the existing oracle of `tests/snapshot.rs`, extended to changes of shape.
2. *No store across calls.* No reader holds a `CachedCampaign` when a call returns. At most one transient store
   exists fleet-wide, during a full build. Measured by the fleet-memory gate.
3. *Lock discipline.* The shape decision is made under `.rdm/lock`, so it never sees a writer mid-write.
   A reader never waits for that lock (R4).
4. *Bounded fallback.* A full build happens only for no usable snapshot or a layout change, and for a change set
   larger than the crossover (risk 2). Each one is counted.

**Error model.** A section that disagrees with the files (a corrupt or stale page) gives `NeedFull`, counted, so the
reader falls back to one transient build as today. An I/O error surfaces as `Fault::Store`, unchanged. A rule
pass that cannot finish returns `NeedFull`; it never writes a partial diagnostics list.

**Pseudo-code (shape patch).**

```
under patch lock:
  delta := stat changed node files vs node index            # O(k)
  if delta is empty -> ordinary patch
  if k > crossover(n) -> return NeedFull                     # risk 2
  write node records and children/names/parentless/reverse deltas
  edit := union over rules of rule.recompute(neighbourhood(delta))
  apply edit to diagnostics; tree_rev from accumulators
```

## Alternatives Considered

| Option | What | Memory at 30 agents, 16k | Rebuild after a change of shape | Verdict |
|:--|:--|:--|:--|:--|
| A. Kept store (derived_views, today) | each rebuilding reader keeps its store | up to ≈25.7 GB, growing with process life | journal catch-up, fast | rejected: fleet-scale leak, breaks R10 §5 |
| B. Transient store (before derived_views) | open, build, drop | ≤ 0.86 GB, only during a build | 37–277 s each | fallback only; its cost stays for no-snapshot cases |
| C. Leader lease | one long-lived process keeps the store and does every rebuild | one store | fast | rejected: liveness risk (an idle or slow holder leaves every reader stale) and a new role to fail over |
| D. Checkpoint plus log replay (ARIES, SQLite WAL) | rebuild = last snapshot + journal since | one transient | O(changes) replay | contained in E: the snapshot is the checkpoint and the journal is the log; replay still needs the rules to be local |
| **E. Self-maintainable snapshot** | patch by delta using auxiliary sections | no store | O(k × neighbourhood), target ≤ 1 ms per file | **chosen** |
| F. Rebuild faster (parallel open, fewer allocations) | keep B, make it cheaper | ≤ 0.86 GB | maybe 2–5× faster | complementary for the remaining full builds; does not remove the O(n) |

**Why E wins.** It removes the O(n) work instead of moving it or caching it, and holds no state between calls. It
reuses sections layout 4 already plans for `GraphView`, and the same delta discipline phase A applied to writes
(`State::apply`). The theory is standard: Gupta and Mumick's survey of materialized view maintenance (1995), and
Quass, Gupta, Mumick and Widom on making views self-maintainable with auxiliary views (PDIS 1996). Recent
incremental engines (differential dataflow, McSherry et al., CIDR 2013; DBSP, Budiu et al., VLDB 2023) generalize
the idea. `Cycle` under edge insertions is the incremental cycle-detection problem (Bender, Fineman, Gilbert and
Tarjan, 2015). In our case the parent pointers form a forest, so a walk up from the new parent costs O(depth).

**Trade-offs accepted.** The publish writes more sections (layout 4's cost, priced in that leaf). A large outside
change can still fall back to one transient build. Diagnostics now depend on the sections being correct, which the
equivalence oracle guards.

## Risks & Mitigations

| # | Risk | Mitigation |
|:--|:--|:--|
| 1 | A cross-file rule is not truly local (one missed, or a neighbourhood too small), giving wrong diagnostics | equivalence guard against a cold publish for create, delete, move, kind change, rename to a colliding name and a cycle-making move; property test over random shape edits |
| 2 | A `git checkout` touching thousands of files costs more in patches than one build | crossover k measured at 16k on 3 hosts; above it, `NeedFull` with one transient build, counted |
| 3 | Sections drift from the files (a crash mid-patch, a corrupt page) | copy-on-write pages and an atomic root swap as today; any disagreement gives `NeedFull` |
| 4 | The race of report 10 survives in another path | the shape decision lives only after the patch lock; a guard injects a delay between a writer's file save and its patch |
| 5 | Removing the kept store makes the remaining full builds visible again on bic-msi (≈277 s) | they remain only for no snapshot or a layout change; option F is a later lever, priced if those cases matter |

## Roadmap Recommendation

Already in the roadmap; no new nodes:

- `phase_b/snapshot_layout4.md`: the sections (children, names, parentless, cycles, reverse, accumulators),
  maintained by delta. This is a precondition.
- `phase_b/backing/snapshot_backing.md` **Step 1b**: the shape patch, deleting `Kept`/`Supply::Keep` and the
  reader's catch-up and barrier, the recheck under the lock, and copy-based compaction and slack growth. Its gates
  are patch-not-rebuild (cost per changed file against 37–277 s, full-build count over the crowded cells) and fleet
  memory (no reader store; per process and summed over 30).
- `phase_b/backing/storefree/storefree_write.md`: the writers' half of fleet memory (no store per writer).
- Pre-battery exception: only if the after-A pilot shows needless rebuilds dominate `conc_procs_p30_w4` on bic-msi,
  move point 4 (the recheck under the lock, about 40 minutes) ahead of the battery.
