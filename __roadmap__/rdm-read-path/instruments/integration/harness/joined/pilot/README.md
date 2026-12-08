# Pilot

## Context
Level 3 of the `rdm-read-path` campaign. The pilot (probe P7) runs the controls on all three hosts, measures the run-to-run spread, the timer resolution and the generation time, tags the release build that freezes the harness, and proposes the run count n. It needs `seams` merged and Eliott's Phase 0 answers for the two remote hosts; it feeds every run leaf and the known-truth run.

## Reference Documents
- [R01 Measurement plan](../../../../../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — Part 1 (P7, sample size and budget, controls), Part 3 ("The pilot's tag freezes the code")

## Goal
The harness is frozen under a tag, the controls pass on dlb2, bic-msi and the Mac, the spread and a proposed n are recorded in the manifest, and Eliott has agreed n.

## Pre-conditions
- [ ] `seams` is merged and its verifier's verdict is in its leaf report
- [ ] Eliott has answered the Phase 0 asks for dlb2 (rustup, stable and 1.88) and bic-msi (`.cargo\bin` on the ssh PATH)
- [ ] The redesigned harness is merged (`bench_sessions` and the level-3 leaves of `harness/`, amendment A2), so the tag freezes it

## Success Gates
- ✅ The controls pass on all three hosts: the planted delay is recovered within 5%, the profiler overhead is at most 3% of wall time, and closure is within 5%
- ✅ The release build is tagged, and each host's binary sits at a path named by its SHA
- ✅ The manifest records the spread, n and the minimum detectable effect, with Eliott's agreement
- ✅ `uv run crates/rdm-bench/study/hygiene.py pilot` passes

## Gotchas
- The tag freezes `crates/rdm-bench/src`, `crates/rdm-engine`, `crates/stichotrope-rs` and `Cargo.lock`. A fix after it does not invalidate the runs (Eliott, 2026-12-06): it starts a new version. Runs stay comparable on every platform the fix does not touch, and runs on a platform it touches are read under the version they ran on (`harness_sha`), never pooled across it. The fix itself still goes through an amendment.
- Runs start at n = 10 at the tag without waiting for the answer on n; the runs Eliott then approves are added.
- No push happens without Eliott's word.
- **From level 1, `rdm-bench` (hand-off `__reports__/rdm_read_path_efficiency/sessions/rdm-bench.md`), for `pilot`:**
  - Generating 16k × 10× through the store is extrapolated at about 8 h per host (7 to 10 h; the read path is paid on every write). The pilot generates it on each host and records the true time: that is the part of the generator's gate still open. A master is keyed without the engine version, so one generation serves the baseline and the redesign's rerun; never delete it before the redesign reruns.
  - The run copy costs about 24 s per 208k files (3× the design estimate), about half of the 8 h matrix at 16k × 10× and n = 10 on the Mac. `clonefile` would cut it but starts with a cold page cache, which changes what `cold_open` means: not built.
  - 16k aged is 208 000 files (13 per node: R01's "176k records" left out the 32 000 comments); 16k fresh is 32 000.
  - Generated records are small and uniform (479 B average, one 20-ary breadth-first tree for every seed): `seed` is no replicate for depth- or fan-out-dependent effects, and byte-proportional stages (P1 shares, P3 digest MB/s) are read at that record size.
- **From level 2, `seams` (report `__reports__/rdm_read_path_efficiency/leaves/seams/01-report.md`), for `pilot` and every run:**
  - The negative control is split (manifest evolution log, coordinator ruling at 9e1c0b6, open to Eliott's veto): the build overhead, the profile build with every track off against the off build, is held to 3% on each host by rerunning `cargo test -p rdm-bench --features profile --test seams --locked` there (the `on_none` arm lives only in that test; `measure()` has no track mask). The span overhead is reported per path as hits × the host's open + close cost; the whole-build comparison is reported and may stay red.
  - `seams.py --data` needs a window cell (`conc_*`, or `throughput.csv` is empty and the contract refuses it) and at least two sizes of a build-off path; `check_inputs` names what is missing. One dataset per host merges the profile-on and profile-off rows under distinct `--run-id`s.
  - `check_units` skips window cells and `check_calls` skips runs that wrote: wall-time closure and the stat-hit tie hold for single-thread read runs only. Closure per thread was checked only with the threads serialised; no parallel run was measured.
  - Write cells need a fresh campaign, and a master is usable about 3 s after `generate` (the racy window is 2 s).
  - **Fidelity note, mechanism unknown:** a campaign written by `generate --dest` reads `warm_read_nochange` at about 2.9 ms where the master copy reads at 1.54 ms (500 aged, Mac). Runs read the master copy, as designed; never compare a number taken on a `--dest` campaign with one taken on a copy.
  - The quiet gate is implemented three times (`seams.py`, `tests/seams.rs`, `matrix.rs`); a change to the load threshold changes all three.
- **Superseded by amendment A2 (2026-12-07), where the pilot began on the older harness:** the bullets above that say the pilot generates 16k × 10× on each host, that the run copy costs about 24 s per 208k files, and that the quiet gate is implemented three times describe the harness before the redesign. Now: the masters are generated once on the Mac (sharded) and shipped; there is one working copy per master per host; there is no load gate, only recorded load and a randomized order. The pilot's data taken under the old harness stay as measured rows of the cost model, under their own `harness_sha`, and are never pooled with the baseline. bic-msi's antivirus state is CrowdStrike Falcon active with Defender real-time protection off (the pilot recorded Defender only): the manifest's evolution log says so (`analysis_load_sensitivity`). Eliott, 2026-12-07: the Windows store will revalidate from the listing; it lands with the redesign leaves after the architecture report, and the baseline runs keep today's path so the gain is measured.

## Status
```mermaid
graph TD
    pilot[Pilot (P7)]:::inprogress
    runs[Runs]:::planned
    harness_pilot_fixes[Harness pilot fixes]:::amendment
    classDef done       fill:#166534,color:#bbf7d0
    classDef inprogress fill:#854d0e,color:#fef08a
    classDef planned    fill:#374151,color:#e5e7eb
    classDef amendment  fill:#1e3a5f,color:#bfdbfe
    classDef blocked    fill:#7f1d1d,color:#fecaca
```

## Nodes
| Node | Type | Status |
|:-----|:-----|:-------|
| `pilot.md` | 📄 Leaf Task | 🔄 In Progress |
| `runs/` | 📁 Directory | ⬜ Planned |
| `harness_pilot_fixes.md` | 📄 Leaf Task | 🔵 Amendment |

## Amendment Log
| ID | Date | Source | Nodes Added | Rationale |
|:---|:-----|:-------|:------------|:----------|

## Progress
| Node | Branch | Commits | Notes |
|:-----|:-------|:--------|:------|
