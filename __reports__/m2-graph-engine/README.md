# m2-graph-engine

Planning and close-out reports for M2, the rdm graph engine, built as four slices (M2a to M2d) on
`feat/m2-graph-engine` and landed on `main` once.

## Documents

- [00-gap_analysis_v0.md](00-gap_analysis_v0.md) (latest, 2026-12-03): why M2 is four campaigns, the design
  defects the slices inherit and the coordinator's proposals; source of amendment A3.
- [01-architecture_code_surfaces_v0.md](01-architecture_code_surfaces_v0.md) (latest, 2026-12-17): the code
  surfaces after the read-path redesign, the leaf instructions they deprecate and the four decisions the code
  forces; source of the proposed amendment A4.

## Status

A3 is applied on `feat/m2-graph-engine` (3943c79e, not pushed). A4 awaits Eliott's approval; M2a starts after it.
