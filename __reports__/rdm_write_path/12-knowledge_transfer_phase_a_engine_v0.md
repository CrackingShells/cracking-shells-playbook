# Phase A engine leaves — Knowledge Transfer (v0)

Date: 2026-12-22

## Executive Summary

- **What shipped.** `engine_write` (12 rounds, merged a63de027) and `derived_views` (4 rounds, merged 1261f580)
  on `feat/rdm-write-path`, local tag `rdm-write-path-after-a`. A write does only O(touched) work while it holds
  the lock. Writes, retakes and readers share one apply path. No refusals under load. Numbers are in report 08.
- **Primary outcomes.** The write-path gains hold on three hosts. Two reader-side defects (a fleet-scale leak, and
  a 37–277 s rebuild after a change of shape) are documented and routed to phase B (reports 09 to 11). The leaf
  process cost more coordinator rounds than it needed to.

## Wins

- **Guards first, each seen red.** 15 named mutants in derived_views (A to N, with K2) and engine_write's own table,
  each with its failing test. Two real pre-existing bugs fell out of it: the duplicate marks in the writer's snapshot patch, and
  a refused batch leaving an intent record no recovery could finish.
- **Measuring before ruling.** B-tree against `Vec` (within noise at 16k), stat against reread (≤1.4 % of a write),
  and the delivery barrier on Windows (not needed, 0 of 2,800) were each settled by a probe, not by argument.
- **The lock-trace counter as a structural guard.** `Event::LockedBuild` turned "no build under the lock" from a
  review claim into a number: 0 in every 4-writer run.
- **Detached remote runs with `.exit` files** survived Mac sleeps and travel without losing a measurement.

## Pain Points

- **12 rounds for engine_write.** Rounds 1–4 were planned. Rounds 5–7 fixed implementer errors that I overruled.
  Round 8 found the real cause of the refusals. Rounds 9–11 closed concurrency holes that verifiers found. Round 12
  fixed an old flaky Windows test.
- **Ownership globs too narrow.** derived_views rounds 1 and 2 stopped at, or edited, files outside the globs:
  tests, cells, grids, dictionaries, `simulate.py`, `planted.json`, `budget.py`, `span_sites.rs`. The merge gate
  then failed on a missing `span_sites` entry.
- **Resources not named.** Round 1 missed the Mac masters' location. AppleDouble `._*` files in a tarball broke a
  test on dlb2.
- **Scratch shared with verifiers.** A verifier's cleanup emptied the session scratchpad and deleted `gates.sh`.
- **A memory cost judged per process.** The kept store passed two verifications as "peak unchanged". Eliott caught
  it at fleet scale (report 09).

## Root Causes

| Symptom | Root cause |
|:--|:--|
| concurrency rounds 5–11 | interleavings were not written down before the code, so verifiers found them one round at a time |
| glob stops and out-of-glob edits | briefs listed source files, not the deliverables' full footprint |
| missing masters, `._*` files | resources and their gotchas lived in older reports, not in the brief |
| deleted `gates.sh` | coordinator scripts in a directory other agents were told to clean |
| the leak passed review | verifier briefs asked about per-call cost and peak, not resident memory × processes × lifetime |

## Next-Cycle Changes

- **Instruction changes**, now in the coordinator's pre-dispatch checklist (memory `avoidable-rounds-are-the-waste`):
  write interleavings first for concurrency work and have a verifier attack them before code; walk every
  deliverable against `owned_paths.toml` (tests, cells, grids, dictionaries, simulate, planted, budget, span list);
  name resources (masters path, `COPYFILE_DISABLE=1`, vcvars, `Invoke-CimMethod`); list the exact merge gates,
  including the profile span test.
- **Workflow changes.** No agent edits a worktree while the coordinator's gates build it: gate at a fixed SHA, or
  hold the agent. Coordinator scripts live outside the shared scratchpad, or verifiers delete only what they made.
- **Review process changes.** Every verifier brief prices memory at fleet scale: resident bytes per process ×
  30 agents × process lifetime, plus a bound on how many processes may hold any state kept between calls (memory
  `memory-footprint-is-scaling`). Phase B's `snapshot_backing` and `storefree_write` now gate on it.

## Artifacts to Preserve

- [08-findings_phase_a_engine_v0.md](08-findings_phase_a_engine_v0.md) and [data/phase_a/gains.csv](data/phase_a/gains.csv)
- [11-architecture_self_maintainable_snapshot_v0.md](11-architecture_self_maintainable_snapshot_v0.md): the rule-to-neighbourhood table
- Mutant tables: [leaves/engine_write/report.md](leaves/engine_write/report.md), [leaves/derived_views/report.md](leaves/derived_views/report.md) §2.4 and §9.1
- R01 deviation log rows dated 2026-12-22 ([01-design_write_path_v0.md](01-design_write_path_v0.md))
- Merge-gate sequence: workspace tests with and without profile, lock-trace `read_set`, MSRV 1.88, clippy (also
  with `rdm-bench/profile`), fmt, hygiene, G1

## Open Questions

- Do needless reader rebuilds dominate bic-msi's crowded 16k cell? The after-A pilot answers this, and the answer
  decides whether the report 10 fix moves ahead of the battery.
- Runs per cell (n) for the after-A battery: pilot margins at n = 8, 12, 16, priced per host. Eliott's decision.
- The first write of a handle (232–253 ms under load, 7–15× later writes on the Mac): explained in `after_a_mac`.
- Is one store per writer (≈856 MB at 16k) acceptable until `storefree_write`? Nobody runs the code before then,
  so the question is phase B's gate, not a phase A fix.
