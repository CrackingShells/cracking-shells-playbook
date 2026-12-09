# rdm read path: the redesign as gated experiments (amendment A6, v0)

---
type: architecture
topic: rdm_read_path_efficiency
date: 2026-12-09
version: v0
prior-version: none
status: approved by Eliott, 2026-12-09 ("I approve amendment but it's a big roadmap"); added to the roadmap as amendment A6. One change from section 4: `ceilings_redesign` runs at level 10, not 9, because B's real ceiling needs the bench hook `store_read_setting` adds to the engine
source: `07-architecture_read_path_v0.md` (the direction report, approved 2026-12-09), and Eliott's ruling of the same day that the redesign is run as gated experiments
---

## 1. In plain language

**What this changes.** The architecture report (07) is a *direction*: it names what is worth trying and in which
order, from upper bounds. It commits to nothing. Commitment moves to a **final architecture report (version 1)**,
written at the end from the battery rerun on the built store.

**How the experiments run.**

- **Every option is built behind a store setting.** The setting is chosen when a handle opens, and today's path
  stays the default. One build can then run the same benchmarks on today's path and on each mix, on the same data
  and on every OS.
- **Each option merges only through its gate.** The store's promise has to hold, checked by the cached-equals-cold
  oracle, and its gain has to be measured on its target path.
- **The probes come first.** They bound option B, the shared snapshot and the Linux fix before any store code
  depends on them.
- **At the end, the version-1 report picks the mix from what was measured.** A last leaf deletes every option that
  was dropped, and the setting with it. Only the chosen mix reaches `main`, in the one PR.

**One simplification against what I said before.** No new branch is needed. `feat/rdm-read-path` already plays the
role you described: agents' work merges there, nothing reaches `main` before the end, and the pruning leaf removes
what lost. A second branch would only duplicate the merge work.

**What you decide** (section 7): this tree and its gates, the runtime budget, and the USD budget.

## 2. The model

```mermaid
graph LR
    P[Probes<br/>B ceiling, snapshot,<br/>Linux fix, uncovered stages] --> G{Gate per option}
    G -->|passes| S[Option in the store<br/>behind a setting,<br/>today's path default]
    G -->|fails| X[Option blocked,<br/>recorded with its numbers]
    S --> M[Battery per mix<br/>same build, three OS]
    M --> V1[Final architecture report v1<br/>picks the mix: Eliott approves]
    V1 --> PR[Prune the losers and the setting<br/>then the one PR]
```

**The setting** (a contract, not code). `Options` gains one field that names the read path: today's full check,
option A, B over A, and, if its probe passes, a snapshot reader. The default is today's path, so every existing test
and caller is unchanged. The store's existing oracle tests (I10, cached read equals cold read) run once per variant
in CI on the three OS. That extends a parameter of the existing guards and adds no new test. The setting is
temporary by design: the pruning leaf deletes it, and `hygiene.py` keeps no dead variant.

## 3. Gates: what keeps or drops each option

| Option | Kept for the store when | Dropped (marked blocked, never deleted from the roadmap) when |
|:--|:--|:--|
| A: check only the node files, trust history by name with the guard | The oracle passes on three OS; the same-name rewrite is caught at the next git operation or diagnostics | The oracle fails and the guard cannot be fixed within its leaf |
| B: ask the OS what changed, A as fallback | Its real ceiling (probe 1a) is 2x or more on the warm read on every OS, and the Linux fix (probe 1c) shows zero missing files | Either fails; then the flat-cost line is reported unmet, not tuned |
| E: the shared snapshot | The snapshot probe (1b) reaches 300 reads/s with 30 readers, total memory falls clearly below 30 GB, and no torn read is seen | Any of these fails (your question 3, answered yes, so the stop is at the probe) |
| D: typed decode, one `rev` encode | The profile after A and B shows decode at 10% or more of a path, and the built change gains 2x or more on that stage | Otherwise |

A gain is always read through both lenses: the study's lines, and the gain per OS against the baseline.

## 4. The tree (under `report/design/`, after `architecture_report`)

Depth is order, and siblings run in parallel on disjoint files.

```
design/
├── architecture_report.md                   (done when A6 is approved)
└── redesign/                                level 9
    ├── ceilings_redesign.md                 1a + 1d: a real ceiling for B (a read with the check removed, empty of stats),
    │                                         and ceilings for an incremental reverse index and batch plan application
    ├── snapshot_probe.md                    1b, under probes/: 30 reader processes on a mapped 16k x 10x snapshot,
    │                                         one page-by-page writer, pages a multiple of the OS page size; three hosts
    ├── probe_notifications_linux_fix.md     1c, under probes/: watch-then-list on Linux; provoke a Windows overflow
    ├── store_read_setting.md                the setting, with today's path as its only variant; the oracles parameterised
    └── store_a/                             level 10
        ├── store_a_check.md                 A in the store, with the history guard and listing metadata on Windows
        ├── harness_rerun_fixes.md           late_reads, an SQ3 window longer than one read, the Mac 30-process cell sized
        ├── analysis_gain_lens.md            the ratio estimator, baseline over redesign, with its coverage measured
        └── store_b/                         level 11
            ├── store_b_notifications.md     B over A (only if 1a and 1c passed; otherwise blocked)
            └── after_b/                     level 12
                ├── store_e_snapshot.md      the snapshot reader (only if 1b passed)
                ├── p1_rerun_after_ab.md     the stage profile on A and B; decides D
                └── d/                       level 13
                    ├── store_d_typed_decode.md   (only if p1_rerun names it)
                    └── rerun/               level 14
                        ├── rerun_mac.md, rerun_dlb2.md, rerun_bicmsi.md, rerun_ci.md   the battery per mix
                        └── report/          level 15
                            ├── findings_redesign.md
                            └── final/       level 16
                                ├── architecture_v1.md        picks the mix from the measurements; Eliott's approval
                                └── prune/   level 17
                                    └── prune_to_chosen_mix.md    deletes the losers and the setting; CI green; then the PR
```

- Leaves 1a and 1d share `ceilings.rs`, so they are one leaf.
- A leaf whose option failed its gate is marked blocked with its numbers, and the level below it runs without it.
- `owned_paths.toml` gains one entry per leaf. Its levels are checked disjoint, as before.

## 5. Runtime, designed up front

The baseline's profile-off battery took 1 h 24 on the Mac, about 1 h on dlb2 and 15 h 10 on bic-msi, nearly all
of it spent in today's slow read.

- **Today's path is not rerun in full.** Its datasets are the baseline's, swappable by the data contract. A small
  control set (the 1.6k cells) runs on today's path in the new build, to show that the build did not drift from the
  baseline.
- **Mixes measured:** up to four (A; B over A; B over A with the snapshot; plus D if kept). Fewer if the gates drop
  options.
- **Estimate per mix:** about 40 min on the Mac and on dlb2, and 1 to 3 h on bic-msi. The fixed-length throughput
  windows dominate once reads are fast. In all: about 6 to 14 h of host time, against the baseline's 18 h. The
  binary prints its projection from the cost table before each matrix and refuses above the host's budget, as in
  the baseline.
- **Probes:** the snapshot probe about 1 h per host, the Linux fix about 1 h on dlb2 plus about 30 min on bic-msi.

## 6. Risks specific to this model

| Risk | Mitigation |
|:--|:--|
| The setting leaks into the product or survives the end | It is deleted by the pruning leaf, and `hygiene.py` plus clippy fail on a dead variant |
| Variants multiply the CI time (the oracle suite per variant) | The oracle suite runs per variant, the rest of the suite once; the Windows job is watched against its 29 min |
| A mix interacts badly (the snapshot's writer still runs A or B) | Each mix is measured as built, never as a sum of options |
| An option is kept because it was built (sunk cost) | The gates are fixed here, before any store code, and the version-1 report reads them as written |

## 7. Decisions for Eliott

1. Approve this tree and its gates, including the stop at the snapshot probe if it fails.
2. Approve the runtime: up to four mixes, about 6 to 14 h of host time, and today's path reused from the baseline
   with a small drift-control set.
3. Budget: the measurement campaign's USD estimate is re-done from the spend so far before level 9 starts, and
   brought to you with level 9's dispatch.
