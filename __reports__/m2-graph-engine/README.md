# m2-graph-engine

Planning and close-out reports for M2, the rdm graph engine, built as four slices (M2a to M2d) on
`feat/m2-graph-engine` and landed on `main` once.

## Documents

- [00-gap_analysis_v0.md](00-gap_analysis_v0.md) (latest, 2026-12-03): why M2 is four campaigns, the design
  defects the slices inherit and the coordinator's proposals; source of amendment A3.
- [01-architecture_code_surfaces_v0.md](01-architecture_code_surfaces_v0.md) (latest, 2026-12-17): the code
  surfaces after the read-path redesign, the leaf instructions they deprecate and the four decisions the code
  forces; source of the proposed amendment A4. Its decisions 1 and 3 are replaced, and 2 and 4 settled, by 02.
- [02-architecture_consumer_handle_v0.md](02-architecture_consumer_handle_v0.md) (latest, 2026-12-17): what
  each MCP, CLI and view process holds. Writes from every agent would bring back a 1 GB store per process,
  so writes and projections are served from the snapshot with no store (H4), adding one M2 sub-milestone.
  Proposed, awaiting decisions D1 to D4. Superseded by v1.
- [02-architecture_consumer_handle_v1.md](02-architecture_consumer_handle_v1.md) (latest, 2026-12-17): the
  write path is fixed first (phase A: undo log, maintained indexes, scoped rules, delta revisions, macOS
  writes validating what they read), then the snapshot-served handle (phase B), both before M2a. The shared
  server is weighed and not recommended. Awaiting decisions D1 to D5.

## Status

A3 is applied on `feat/m2-graph-engine` (3943c79e, not pushed). `__design__/rdm/architecture.md` is refreshed against the code (2026-12-17), with the consumer handle marked as proposed. A4 is drafted from 01 and 02 once Eliott rules on D1 to D5 of 02 v1; M2a starts after it.
