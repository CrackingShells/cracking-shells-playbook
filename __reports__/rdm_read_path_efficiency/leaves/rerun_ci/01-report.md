# rerun_ci: the redesign's read settings on GitHub's three runners

**What this means for the next step.**
- **Notify and snapshot make the warm read flat on all three OS.** It costs about 2 to 3 µs on Linux and macOS and about 20 µs on Windows, from 160 to 16 000 nodes and at history 1 or 10. Check_nodes (option A) still grows with the campaign.
- **On Windows, A gains 26× at 16 000 nodes,** against about 2× on Linux and 1.5× on macOS. Ruling Q6 can therefore apply on Windows: A ships there.
- **A read after a change is not flat.** On Windows it costs 37 ms at 1 600 nodes and 0.46 s at 16 000, and it is the same under A, notify and snapshot. That cost is not the revalidation walk. Architecture v1 must name it: it is the open line for a read that follows a write.
- **The results are per-OS numbers, not gates,** by Eliott's ruling. A gain is read inside this run, setting against `full` on the same VMs, because the default path itself moved between the baseline's dispatch and this one.

## Provenance

- **Dispatch:** run [48733018802](https://github.com/CrackingShells/cracking-shells-playbook/actions/runs/48733018802), `workflow_dispatch` with bench on, head 500decce, harness version `af514617ec3a` on every row. It ran on 2026-12-11 from 07:02 to 07:24 UTC.
- **The first dispatch (48731284501) was refused before it measured anything.** Its harness pin was still the baseline's (`1bbe4f395ce5`), and the job refused to run because the harness sources differed. It was cancelled. Commit 500decce moves the pin and adds one pass per read setting.
- **Replicates:** nine per OS, one VM each, one run of every CI cell per pass.
  - Passes: `on` (listing ceilings), `off` (setting `full`, the drift control), then `off-check_nodes`, `off-notify` and `off-snapshot`.
  - Windows adds `off-rt`, the Defender cells under `RUNNER_TEMP`, which runs under `full` only.
- **Assembly:** per OS, `runs.csv` and `stages.csv` are concatenated by header, replicate r1 to r9 and pass by pass, with headers checked identical. No row is dropped or edited. Logs and the Defender json are in `logs/r<rep>-<name>`. Binaries are not kept.
- **Datasets:** `crates/rdm-bench/study/data/real_redesign/ci/{ubuntu,macos,windows}/`.

| OS | rows | excluded | bad signature | late reads | peak RSS (max) | bench job time (projection: cell-step timeout) |
|---|---|---|---|---|---|---|
| ubuntu | 459 | 0 | 0 | 0 | 238 MB | 1 to 2 min (16) |
| macos | 459 | 0 | 0 | 0 | 252 MB | 4 to 7 min (26) |
| windows | 585 | 0 | 0 | 0 | 335 MB | 4 to 7 min (55) |

## Gates

| gate | result |
|---|---|
| `study_contract.py check`, per OS | RESULT=OK on all three |
| `study_contract.py compare` against the baseline's `real/ci/<os>` | RESULT=DIFFERS 5 on all three. Three columns are new (`read_setting`, `late_reads`, `peak_rss_bytes`) and two value lists are wider (new paths and ceiling modes). Both are additive and accepted, as for the host reruns. |
| `check_coverage.py --read-setting full` | 0 problems: 15 cells on ubuntu and macos, 17 on windows |
| `check_coverage.py`, the three new settings | 3 problems on ubuntu and macos, 9 on windows. Every one is a cell that does not depend on the setting and ran once under `full`: the profile-on listing ceilings and, on Windows, the `RUNNER_TEMP` pass. This is by design, not a gap. |
| `hygiene.py rerun_ci` | hygiene ok |

## Median of the per-run medians, µs (off build, workspace)

At 16 000 nodes, history 1, with the 1 600-node value in brackets where the slope matters:

| OS | path | baseline CI | full | check_nodes (A) | notify (B) | snapshot (E) |
|---|---|---|---|---|---|---|
| ubuntu | warm read, no change | 113 739 (8 795) | 116 350 | 56 646 (4 168) | 3.3 (3.2) | 3.2 (3.1) |
| macos | warm read, no change | 169 993 (18 857) | 177 776 | 104 478 (9 285) | 2.4 (2.1) | 2.1 (2.0) |
| windows | warm read, no change | 669 110 (62 722) | 486 336 | 18 348 (1 633) | 20.8 (20.6) | 20.2 (20.8) |
| windows | read after a change | 1 189 296 (110 106) | 969 979 | 474 995 (39 703) | 459 875 (37 365) | 456 301 (36 929) |
| ubuntu | cold open | 982 700 | 853 614 | 732 992 | 733 257 | 739 308 |
| macos | cold open | 5 075 184 | 5 297 516 | 2 636 763 | 1 834 688 | 1 592 955 |
| windows | cold open | 3 497 191 | 1 978 617 | 1 989 378 | 1 986 371 | 2 003 735 |

- **History 10 under A** is about 2× to 5× slower than history 1 at 1 600 nodes; it trusts history files by name, not one stat each. Under notify and snapshot, history 10 costs the same as history 1.
- **The drift control does not hold across dispatches.** `full` against the baseline's CI runs 0.56× to 0.82× on Windows (cold open most), 0.86× to 1.02× on Linux and 0.80× to 1.15× on macOS. These are hosted VMs from different pools on different days. So gains are read against `full` inside this run, never against the baseline's CI numbers.
- **Linux and macOS have no read-after-a-change cell on CI.** That cell is a Windows Defender cell, so on those OS the lab hosts' cells are the evidence.

## Left for findings_redesign

- The per-arm gain tables with intervals, from these datasets (`gain_*` columns for `ci/<os>`).
- The read after a change at 16 000 nodes, to set beside the lab hosts' cells.
