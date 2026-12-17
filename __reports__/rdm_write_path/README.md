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

## Status

Approved (2026-12-17). The roadmap is `__roadmap__/rdm-write-path/`; amendment A4 to
`__roadmap__/roadmap-mcp-rework/core/engine/` points M2a at it. No code yet.
