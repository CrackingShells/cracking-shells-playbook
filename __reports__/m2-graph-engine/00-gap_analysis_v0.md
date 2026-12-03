# Gap Analysis: roadmap-mcp-rework — M2 is four campaigns, not one (v0)

Date: 2026-12-03

This report is the source of amendment A3 of `__roadmap__/roadmap-mcp-rework/`. Eliott approved the restructure
below on 2026-12-03, in the session that planned M2. A3 adds four milestone leaves and four directories under
`core/engine/`. It moves the M2 leaf and the `interchange/` subtree beneath them, and it edits the prose of the M2
leaf, `engine/README.md` and the meta-roadmap README.

## Problem Statement

The M2 leaf asks one campaign to build the whole graph engine:
- validation and order;
- the read-model projections;
- the status machine;
- every create, read, update and delete operation;
- every restructuring composite;
- impact analysis and batch;
- the amendment record.

The M0b design documents, written after the leaf, turned each of these into a specified surface of its own. For
example, `statuses.md` alone fixes 25 moves, the criterion marks, the directory operations and the correction rule.
M1, which was smaller, cost USD 60 and three review rounds. One M2 campaign of that shape is too large to plan,
budget and review in one pass. Eliott ruled that it be cut into sections that are easier to digest. Each section
is planned, budgeted and closed with its own knowledge transfer before the next one is planned.

## Evidence

| What | Where |
|:--|:--|
| M2's scope as the spec states it: six gates, eleven decisions in Step 1 | `core/engine/m2_graph_engine.md` |
| The design M2 must implement, written after the leaf | `__design__/rdm/architecture.md` §Graph operations, `statuses.md`, `read-model.md`, `contracts.md` |
| M1's cost and the lessons carried to M2 | `__reports__/m1-core-foundation/04-knowledge_transfer_v0.md` |
| The read path, ruled to be redesigned in its own PR before M2 (Eliott, 2026-11-26) | `__reports__/rdm_read_path_efficiency/README.md` (status: open) |

Defects in the leaf and the design that the slices inherit:
- **Wrong gate reference.** Gate 1 checks the wave semantics "against
  `skills/managing-roadmaps/references/dirtree-execution.md`". That file states no ready or wave rule. The legacy
  rule is in `graph-model.md` §Edge Semantics, and the binding rule is `statuses.md` §Ready set (the scoped rule,
  decision 1 of `read-model.md`). A3 corrects the citation.
- **Sibling order.** In `read-model.md`, §Ordering (lines 42-44) orders siblings by the stored `(order, id)` key,
  as `Campaign::children` does. Decision 5 (line 560) says that sibling order is not stored, and that projections
  put leaves before directories, then order by path. M2a resolves this conflict when it plans.
- **Diagnostics.** R01 promises diagnostics "with a stable code, a severity, a path and a JSON pointer".
  `rdm_schema::campaign::Diagnostic` has `file`, `rule` and `detail` only. M2a decides the addition.
- **No fixture tells the two ready rules apart.** The meta-roadmap is a pure chain, so the scoped rule and the
  global rule give the same answer on it. Only the five-leaf example of `read-model.md:389-417` separates them.
  M2a builds that example as a fixture.

## Root Cause

The M2 leaf was written as one milestone over a design that did not yet exist. A1 and A2 corrected its
references, but neither resized it. The meta-roadmap had no way to express "M2 is several campaigns run one
after another" except by depth.

## Impact Assessment

- **Scope.** Nothing is added to or removed from M2. Every slice goal is the spec's own wording, with pointers to
  the design sections that hold the detail. The detail is derived by each slice's own session, not here.
- **Ordering.** Depth is ordering, under the legacy BFS rule and under the scoped rule alike. The slices must
  therefore form a depth chain, and M3 to M8 must sit under its end. Otherwise a consumer could start after M2a
  alone.
- **Cost of the move.** `interchange/` moves four levels deeper, and every relative link in its seven files gains
  four `../`. The worked examples of `read-model.md`, and the `rdm-schema` fixtures `outline.json` and `ready.json` taken from them, keep the old paths: they are an M0b snapshot that M2a's
  goldens reproduce from the example, not from the live meta-roadmap.
- **Risk.** A slice planned from this report alone could add detail the design does not hold. Each slice leaf
  points at its design sections and carries an integrity line, and its verifier checks the slice against both.

## Proposed Solution

```
core/engine/
├── m2a_graph_read_side.md                 validation, order, projections
└── status_machine/
    ├── m2b_status_machine.md              transitions over MOVES
    └── edits/
        ├── m2c_graph_edits.md             CRUD, impact analysis, batch, amendments
        └── restructuring/
            ├── m2d_graph_restructuring.md the composites, "run X after Y"
            └── landing/
                ├── m2_graph_engine.md     moved: checks the six gates and lands M2 on main once
                └── interchange/           moved: M3 to M8, content unchanged except links
```

The M2 leaf is kept, not replaced, for three reasons:
- amendments never delete or rename a node;
- M3's pre-condition `../m2_graph_engine.md` stays true;
- reminder `skills-rdm-M2` keeps its meaning, "M2 is on `main`".

M2a waits on the read-path redesign being merged into `main`.

## Recommendations

Coordinator proposals, recorded here rather than in the leaves. Each slice's session accepts or drops them when
it plans:
1. **How the gates split across slices:**
   - gate 3 (property tests) is covered for the primitives in M2c and for the composites in M2d;
   - gate 6 is split: I8 in M2b, and I9 in M2c, though the reopen acknowledgement may belong to M2b.
2. **Where the carry-overs go (M1 KT §Carried forward to M2):**
   - T8 and one `tests/common` go to M2a;
   - S12 and the `op_id` ownership go to M2b;
   - S10, S9, sS3 to sS5 and S1(c) go to M2c.
3. **Extra adversarial verification:** M2a's validation, order and projections, and M2c's batch. The spec does not
   require it, but M4 will consume these outputs, and a fault in them is silent.
4. **A throughput measurement in M2a**, following the M1 lesson that a performance claim is a measurement.
5. **Budgets:** USD 30, 30, 35 and 30, with the coordinator asking at 80 %. The umbrella leaf is covered by M2d's
   budget.
6. **Reminders:** split `skills-rdm-M2` into `skills-rdm-M2a` to `M2d`, estimated at 150, 150, 240 and 180 minutes,
   each `after:` the one before it. M2a is also `after:` the read-path work, and `skills-rdm-M2` stays as the
   landing reminder.

Applied on 2026-12-03 with two changes from Eliott. `skills-rdm-M2` became the planning item for this session and
was completed. The landing went to a new reminder, `skills-rdm-M2-land`, which M3 now waits on. The read-path
redesign got its own reminder, `skills-rdm-read-path`, which M2a waits on.
