# rdm Apps view inputs — Progress graphs in chat (v0)

Date: 2026-12-11

---
type: observation
topic: rdm_apps_view_inputs
spotted-during: Coordinating the rdm read-path redesign (amendment A6), where progress was reported in chat as Mermaid graphs
date: 2026-12-11
domain: other
confidence: confirmed
urgency: low
deferred-because: The view is milestone M6's to design; this campaign only produced the practice and its record
---

**What this means for M6.** In practice, a small coloured graph worked as an overview of the
roadmap. It showed the step just finished, what is in progress and what comes next, and the text
around it carried the detail. That is a third direction next to the levels carousel and the leaf
detail from the November sketches. The carousel navigates the waves, the detail pane goes deep,
and this graph lets a reviewer see where things stand at a glance. Its cost in chat was a few
model tokens and a lot of vertical space. In an Apps view the token cost disappears, because the
server draws the graph from the read model. What remains is the space and the choice of which
part of the roadmap to show, and those are what M6 has to design.

## What Was Noticed

- The coordinator reported progress as Mermaid graphs written in its messages, 68 graphs over
  two sessions (2026-12-08 to 12-11). The Claude desktop app rendered them in the transcript when
  the syntax was valid.
- Eliott found the graph the fastest way to understand the state. He took in the graph first,
  then read the text around it for detail.
- The form changed three times in response to his comments: left-to-right, then coloured with
  two kinds of graph, then top-to-bottom with left-to-right groups.
- The cost he sees is space. A 13- to 20-node graph is tall on a laptop, and he often had to
  expand it to read it.
- The graph was written by hand from what the coordinator remembered of the state, not generated
  from the roadmap, and it drifted. Most early graphs had no colour, until he asked for it.

## Context

The read-path campaign ran several days with many agents and remote hosts. On 2026-12-08 Eliott
asked for the state of each step as a graph instead of a table. The practice was then kept and
refined. The roadmap rework (`roadmap-mcp-rework`) plans an MCP Apps view (M6). Its design
so far comes from a 2026-11-15 brainstorm: a levels carousel, a leaf detail pane, a
since-last-check-in digest and others. Eliott asked for this record so that M6's design can weigh
the graph practice against those sketches. A final view will probably combine several of them.

## How the practice evolved

```mermaid
graph TB
  subgraph p1 [Phase 1, 12-08 to 12-09: 37 graphs]
    direction LR
    a1[graph LR, no groups]:::done --> a2[median 5 nodes, 212 chars]:::done --> a3[7 of 37 coloured]:::fail
  end
  subgraph p2 [Phase 2, 12-09 15:48: 5 graphs]
    direction LR
    b1[colour on every graph]:::done --> b2[two kinds: roadmap and one leaf]:::done --> b3[up to 25 nodes, too wide]:::fail
  end
  subgraph p3 [Phase 3, 12-09 16:05 to now: 26 graphs]
    direction LR
    c1[graph TB, groups set LR]:::done --> c2[median 13 nodes, 708 chars]:::done --> c3[tall on a laptop]:::wait
  end
  p1 --> p2 --> p3
  classDef done fill:#2e7d32,color:#fff
  classDef wait fill:#c62828,color:#fff
  classDef fail fill:#6a1b9a,color:#fff
```

| When | Eliott's comment (his words) | What changed |
|:--|:--|:--|
| 12-08 01:52 | "rather than doing it in a table in the chat like this, a small mermaid graph, not in the top to bottom order, but from left to right" | `graph LR`, a handful of nodes, sent at each event |
| 12-09 15:48 | "keep coloring the mermaid graphs to give me the status of where you are" | A `classDef` per status on every graph |
| 12-09 15:59 | "two type of graphs, depending on the transition": the roadmap leaves for progression, and "atomic decomposition of the steps with pre-conditions, implementation and success gates" | Roadmap graph for a milestone; leaf graph for a step inside one leaf |
| 12-09 ~16:00 | "mix horizontal and vertical to be more easily legible on a laptop screen" | `graph TB` with each group (subgraph) set to `direction LR`: done, in progress and left stacked as rows |
| 12-11 01:21 | The overview is very useful; size is the trade-off, it clutters a laptop display and often needs expanding | This report |

Status colours settled as green done, amber in progress, red waiting on Eliott, purple failed or
being fixed, and grey left. Nodes carried times (actual or projected) when the event was about
time.

## Costs

| Cost | Measured | In chat | In an Apps view |
|:--|:--|:--|:--|
| Model output | 68 graphs, 30,958 characters in all. At an assumed 3 to 4 characters per token (not counted) that is about 8 to 10 k tokens, against 1.83 M output tokens in the two sessions: about 0.5 % | Small | None: the server builds the graph from the read model |
| Share of the message | Median 11 % of the message text in phase 1, 34 % in phase 2, 23 % in phase 3 | Takes reading space | Not in the message at all |
| Vertical space | Phase 3 median 13 nodes in 3 groups; up to 20 nodes | Tall; often needs expanding | The main design constraint, on a narrow panel |
| Faithfulness | Drawn from the coordinator's memory of the state; 30 of 37 phase-1 graphs lacked colour until asked | Can drift from the roadmap | Exact, if drawn from the read model |
| Rendering | Mermaid in the desktop app; one invalid line loses the whole graph | Host's renderer | Page size and draw time; M6 gates zero network requests and a size budget. Not measured |

A Mermaid rule caused part of the height. A group keeps its own direction only when no edge
leaves it from a node inside it. When such an edge exists, the group falls back to the parent's
direction (Mermaid flowchart docs, "Direction in subgraphs", Limitation). 4 of the 26 phase-3
graphs had a node-to-node edge across groups, so those groups were laid out top-to-bottom and
drew taller than intended. Linking group to group (`p1 --> p2`) keeps the direction.

## Location Map

- Practice rules: `~/.claude/projects/-Users-hacker-Documents-src-CrackingShells-cracking-shells-playbook/memory/progress-as-lr-mermaid.md`
- Transcripts with the 68 graphs: `~/.claude/projects/*m0-milestones-8bc366/36bd5c64-37d6-494c-9449-b588f8c3a995.jsonl` (phase 1); `~/.claude/projects/*rdm-profiler-coord-c13f4f/e9566e58-0ca3-49e3-9494-550e6f9c9762.jsonl` (phases 1 to 3)
- M6 leaf: `__roadmap__/roadmap-mcp-rework/core/engine/interchange/consumers/delivery/m6_apps_view.md`
- Graph view design: `__design__/rdm/architecture.md` § Graph view (Svelte page, waves as columns, inlined HTML)
- November UI sketches and the positions stated then: `__reports__/rdm_domain_model_review/00-observation_v0.md` § Context
- M0 spike's Svelte graph view, readable with `git show 58a4a30:crates/rdm-mcp/…`

## Evidence

- Counts come from the two transcripts: every fenced `mermaid` block in assistant text, its time, its length, its node count, whether it has `classDef` and how many subgraphs it has. Phase boundaries are the times of Eliott's comments above.
- The output-token total is the sum of `usage.output_tokens` over unique assistant messages in both transcripts. The token estimate for the graphs uses a characters-per-token ratio that was assumed, not counted.
- The subgraph-direction rule was read in the Mermaid docs (`packages/docs/syntax/flowchart.md`).

## Re-observation Steps

1. Run the extraction over the transcripts in the Location Map (assistant text blocks, fenced `mermaid`).
2. Open the coordinator's latest message in the desktop app, at laptop width, to see the height.

## Hand-off Questions

Working theory: the graph is the overview, the carousel is navigation and the detail pane is
depth. The view's default is centred on what the calling tool touched (Eliott, 2026-11-15:
"default is to center on the ongoing leaves"). It shows one level done (collapsed), the
current level and the next, with the rest folded into counts.

- What does the overview show by default: the levels before and after the ongoing ones, or only the ongoing leaves and their gates? How is the rest folded away (counts per level, a "+12 done" node)?
- The chat practice used a "waiting on a human" colour more than any other non-done one. The settled statuses are planned, ongoing, paused, cancelled and done (`crates/rdm-schema/src/stored.rs`, `Status`), and the ready view lists stalled leaves (`ready_view.schema.json`, `StalledLeaf`). Is "waiting on a human" a reason for stalling or pausing that the view shows, or a status of its own?
- The leaf graph (pre-conditions, steps, gates) needs each criterion's state. The settled schema carries `met` per criterion (`leaf.schema.json`, `Criterion`), so the leaf graph can be drawn from it. Which criteria does it show when a leaf has many?
- Times on nodes (actual, projected, remaining) were asked for. The schemas carry only `done_at`. Are durations derived from the journal, or does the view leave time out?
- Draw with Mermaid inside the page, or with a dedicated Svelte layout of the small window? Measure both against the M6 size budget and draw time.
- How does the view stay short on a narrow panel: horizontal rows of a few nodes, grouping and collapse, then expand on click?

## Scope Boundary

This report records a practice and its costs. It does not change the M6 leaf, the
architecture or the `rdm` schema; any such change goes through Eliott as an amendment.
