# rdm rework — meta-roadmap

## Context
The milestone graph for implementing `__design__/rdm/architecture.md`: the `managing-roadmaps` tooling moves from the `dirtree-rdm` script to a Rust core (`rdm-engine`) with an MCP server (`rdm-mcp`) and a CLI (`rdm-cli`). Each node is one milestone. Its detailed roadmap is not here: the milestone's own session, started by Eliott in plan mode with the milestone's reminder (list "Agent Skills") and a link to its leaf, writes it as a separate campaign `__roadmap__/<milestone>/`.

## Reference Documents
- [R01 Architecture](../../__design__/rdm/architecture.md) — the design every milestone implements; updated together with the code when a decision changes
- [R02 Plugin binaries observation](../../__reports__/dirtree_rdm_plugin_binaries/00-observation_v0.md) — the darwin-only binaries problem the new distribution removes, input to M7
- [R03 Creation-time bugs audit](../../__reports__/managing_roadmaps_audit/00-creation_time_bugs_v0.md) — defects of the current tool and skill text, input to M2 and M8
- [R04 Domain model review](../../__reports__/rdm_domain_model_review/01-gap_analysis_v0.md) — why M0b exists, what it owns and which leaves amendment A1 edited
- [R05 M1 rescoping](../../__reports__/m1-core-foundation/00-gap_analysis_v0.md) — the rulings of 2026-11-25 (flat id-addressed layout, types as the contract, version chain, declared links) and which leaves amendment A2 edited
- [R06 M2 slicing](../../__reports__/m2-graph-engine/00-gap_analysis_v0.md) — why M2 is four sub-milestones in a depth chain, the defects they inherit, and the coordinator's proposals each slice's session accepts or drops
- [R07 Code surfaces after the read path](../../__reports__/m2-graph-engine/01-architecture_code_surfaces_v0.md) — the code M2 to M8 build on, and the leaf instructions amendment A4 corrected
- [R08 Consumer handle](../../__reports__/m2-graph-engine/02-architecture_consumer_handle_v1.md) — why writes are made incremental and consumers served from the snapshot before M2 (D1 to D5, 2026-12-17), and contracts C1 to C8
- [R09 Write path design](../../__reports__/rdm_write_path/01-design_write_path_v0.md) — the design `__roadmap__/rdm-write-path/` is cut from: `TreeRead`, the undo log, scoped checks, the change journal, `GraphView`

## Goal
`managing-roadmaps` ships as a plugin whose tools are a published Rust MCP server and CLI over one core, with JSON roadmaps, full CRUD under an amendment log, and a graph view.

## Pre-conditions
- [x] Design approved by Eliott and written as `__design__/rdm/architecture.md` (2026-11-11)
- [x] MCP Apps rendering from a local server confirmed in the desktop app by Eliott (2026-11-11)

## Success Gates
- ⬜ Every milestone leaf below is `done`
- ⬜ `rdm-schema`, `rdm-engine`, `rdm-mcp` and `rdm-cli` are published and the `managing-roadmaps` plugin pins the server it starts
- ⬜ `__design__/rdm/architecture.md` describes what is built, with no decision left marked provisional unless deliberately carried on

## Gotchas
- Depth is ordering, so the tree over-sequences one edge: M6 needs only M4 but also waits on M5. The reminders' `after:` fields keep the exact edges; a milestone may start early on them if Eliott says so.
- The consumer rule: `rdm-mcp` and `rdm-cli` hold no roadmap logic. M1 to M3 complete the core before either consumer starts, which is why M4 and M5 can run in parallel.
- Ownership of shared pieces: M0 owns the workspace skeleton; M4 owns the pinned `rmcp` (the M0 spike crate was deleted at M1, 6bf8b92); M0b owns the schemas, the read model and the status meanings; M1 owns the contracts beyond the stored types (campaign model, move table as data, store operation types, declared links), the id format and minting, the error type and the version chain; M2 owns amendments and diagnostic codes; M4 owns the tool list (R01's table is a suggestion); M6 owns the app-only tool and the built HTML; M7 owns every release and manifest file; M8 owns the skill text and the removal of `dirtree-rdm`.
- Two milestones run before M2 (amendment A4): M1w, the incremental write path, and M1h, the consumer handle (H4: consumers read and write through the snapshot with no store). Both are built by one campaign, `__roadmap__/rdm-write-path/`, on `feat/rdm-write-path`, with one PR to `main` at the end of M1h. M2 writes its projections and rules against their interfaces, `GraphView` and the undo-logged write.
- M2 is four slices (amendment A3): M2a read side, M2b status machine, M2c edits and batch, M2d restructuring, then `m2_graph_engine.md` lands them on `main` once. Each slice leaf has the three steps below, except that step 2 integrates onto `feat/m2-graph-engine` instead of landing; each slice's own session plans it from the previous slice's knowledge transfer. Every slice keeps the codebase whole: it extends what exists before adding, leaves no duplicate, and reports its growth.
- Each milestone leaf has the same three steps: plan (its campaign, approved by Eliott), build and land (on `feat/<milestone>`, one merge commit on `main`), close out (knowledge-transfer report, this leaf marked `done`, reminder reconciliation proposed). The milestone's own plan decides how the work inside it is run.
- Until M8 lands, roadmaps are authored with `bash skills/managing-roadmaps/scripts/dirtree-rdm.sh` from the repository root; leaf paths passed to `add` need the `.md` suffix. From M8 on, with `rdm`.
- Environment: Rust with local `cargo` (1.99; MSRV 1.88 from `rmcp`); Node pinned by the M6 plan for the view; Python tooling through `uv`. This machine is shared: one `CARGO_TARGET_DIR` for all agents of a milestone, removed when the milestone lands.
- Git management follows the `writing-history` skill, and anything reaching `main` follows `writing-release`. Nothing is pushed until Eliott says so. Publishing to crates.io is Eliott's call.
- Reminder notes are append-only: changes go through the scheduling-work skill's writer, and only on Eliott's yes.
- A change that invalidates `__design__/rdm/architecture.md`, CONTRIBUTING or the README updates it in the same merge.

## Status
```mermaid
graph TD
    m0_feasibility_spike[M0 Feasibility spike]:::done
    core[Core]:::planned
    m0b_domain_model_spec[M0b Domain model spec]:::done
    classDef done       fill:#166534,color:#bbf7d0
    classDef inprogress fill:#854d0e,color:#fef08a
    classDef planned    fill:#374151,color:#e5e7eb
    classDef amendment  fill:#1e3a5f,color:#bfdbfe
    classDef blocked    fill:#7f1d1d,color:#fecaca
```

## Nodes
| Node | Type | Status |
|:-----|:-----|:-------|
| `m0_feasibility_spike.md` | 📄 Leaf Task | ✅ Done |
| `core/` | 📁 Directory | ⬜ Planned |
| `m0b_domain_model_spec.md` | 📄 Leaf Task | ✅ Done |

## Amendment Log
| ID | Date | Source | Nodes Added | Rationale |
|:---|:-----|:-------|:------------|:----------|
| A1 | 2026-11-16 | __reports__/rdm_domain_model_review/01-gap_analysis_v0.md | [ "m0b_domain_model_spec.md" ] | No milestone owned the domain model; also edits the planned leaves m0, m1, m2, m4, m6, m7 and this README, and Eliott chose to keep the label M0b |
| A2 | 2026-11-25 | __reports__/m1-core-foundation/00-gap_analysis_v0.md | [ ] | The M1 leaf predated M0 and M0b; edits the planned leaves m1, m2, m4, m7 and this README for the flat id-addressed layout, the contracts and the version chain |
| A3 | 2026-12-03 | __reports__/m2-graph-engine/00-gap_analysis_v0.md | [ "core/engine/m2a_graph_read_side.md", "core/engine/status_machine/", "core/engine/status_machine/m2b_status_machine.md", "core/engine/status_machine/edits/", "core/engine/status_machine/edits/m2c_graph_edits.md", "core/engine/status_machine/edits/restructuring/", "core/engine/status_machine/edits/restructuring/m2d_graph_restructuring.md", "core/engine/status_machine/edits/restructuring/landing/" ] | M2 was too large for one campaign; it becomes four slices run in depth order, gated on the read-path redesign. Moves `m2_graph_engine.md` (now the landing leaf) and `interchange/` under `landing/`, relinks the moved leaves, and edits the M2 leaf, `engine/README.md` and this README |
| A4 | 2026-12-17 | __reports__/rdm_write_path/01-design_write_path_v0.md; __reports__/m2-graph-engine/02-architecture_consumer_handle_v1.md; __reports__/m2-graph-engine/01-architecture_code_surfaces_v0.md | [ "core/engine/m1w_incremental_write_path.md", "core/engine/handle/", "core/engine/handle/m1h_consumer_handle.md", "core/engine/handle/graph/" ] | Writes cost the whole campaign and every consumer would hold a 1 GB store (02, D1 to D5); the write path (M1w) and the consumer handle (M1h) go ahead of M2a, built by `__roadmap__/rdm-write-path/`. Moves `m2a_graph_read_side.md` and `status_machine/` under `handle/graph/`, relinks the moved leaves, and edits M2a to M8 against the code surfaces after the read path (01) and the settled handle (02) |

## Progress
| Node | Branch | Commits | Notes |
|:-----|:-------|:--------|:------|
