# Pilot

## Context
Level 3 of the `rdm-read-path` campaign. The pilot (probe P7) runs the controls on all three hosts, measures the run-to-run spread, the timer resolution and the generation time, tags the release build that freezes the harness, and proposes the run count n. It needs `seams` merged and Eliott's Phase 0 answers for the two remote hosts; it feeds every run leaf and the known-truth run.

## Reference Documents
- [R01 Measurement plan](../../../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — Part 1 (P7, sample size and budget, controls), Part 3 ("The pilot's tag freezes the code")

## Goal
The harness is frozen under a tag, the controls pass on dlb2, bic-msi and the Mac, the spread and a proposed n are recorded in the manifest, and Eliott has agreed n.

## Pre-conditions
- [ ] `seams` is merged and its verifier's verdict is in its leaf report
- [ ] Eliott has answered the Phase 0 asks for dlb2 (rustup, stable and 1.88) and bic-msi (`.cargo\bin` on the ssh PATH)

## Success Gates
- ✅ The controls pass on all three hosts: the planted delay is recovered within 5%, the profiler overhead is at most 3% of wall time, and closure is within 5%
- ✅ The release build is tagged, and each host's binary sits at a path named by its SHA
- ✅ The manifest records the spread, n and the minimum detectable effect, with Eliott's agreement
- ✅ `uv run crates/rdm-bench/study/hygiene.py pilot` passes

## Gotchas
- The tag freezes `crates/rdm-bench/src`, `crates/rdm-engine`, `crates/stichotrope-rs` and `Cargo.lock`. A harness fix after it invalidates the runs and goes through an amendment.
- Runs start at n = 10 at the tag without waiting for the answer on n; the runs Eliott then approves are added.
- No push happens without Eliott's word.
- **From level 1, `rdm-bench` (hand-off `__reports__/rdm_read_path_efficiency/sessions/rdm-bench.md`), for `pilot`:**
  - Generating 16k × 10× through the store is extrapolated at about 8 h per host (7 to 10 h; the read path is paid on every write). The pilot generates it on each host and records the true time: that is the part of the generator's gate still open. A master is keyed without the engine version, so one generation serves the baseline and the redesign's rerun; never delete it before the redesign reruns.
  - The run copy costs about 24 s per 208k files (3× the design estimate), about half of the 8 h matrix at 16k × 10× and n = 10 on the Mac. `clonefile` would cut it but starts with a cold page cache, which changes what `cold_open` means: not built.
  - 16k aged is 208 000 files (13 per node: R01's "176k records" left out the 32 000 comments); 16k fresh is 32 000.
  - Generated records are small and uniform (479 B average, one 20-ary breadth-first tree for every seed): `seed` is no replicate for depth- or fan-out-dependent effects, and byte-proportional stages (P1 shares, P3 digest MB/s) are read at that record size.

## Status
```mermaid
graph TD
    pilot[Pilot (P7)]:::planned
    runs[Runs]:::planned
    classDef done       fill:#166534,color:#bbf7d0
    classDef inprogress fill:#854d0e,color:#fef08a
    classDef planned    fill:#374151,color:#e5e7eb
    classDef amendment  fill:#1e3a5f,color:#bfdbfe
    classDef blocked    fill:#7f1d1d,color:#fecaca
```

## Nodes
| Node | Type | Status |
|:-----|:-----|:-------|
| `pilot.md` | 📄 Leaf Task | ⬜ Planned |
| `runs/` | 📁 Directory | ⬜ Planned |

## Amendment Log
| ID | Date | Source | Nodes Added | Rationale |
|:---|:-----|:-------|:------------|:----------|

## Progress
| Node | Branch | Commits | Notes |
|:-----|:-------|:--------|:------|
