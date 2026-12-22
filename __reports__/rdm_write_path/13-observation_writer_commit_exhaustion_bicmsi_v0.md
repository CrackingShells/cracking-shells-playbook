# Thirty writers exhaust Windows commit memory at 16k — Observation (v0)

Date: 2026-12-23

---
type: observation
topic: rdm_write_path
spotted-during: diagnosing the one failed run of the after-A battery on bic-msi
date: 2026-12-23
domain: code
confidence: confirmed
urgency: high
deferred-because: the cause is the writer's whole `Store`, which `storefree_write` removes; phase A's code keeps it, and the one PR to main lands after phase B
---

## What Was Noticed

- **The failure:** in the after-A battery on bic-msi, run `off-00087-01` of the capacity cell `conc_procs_c11_r30`
  (C11: 30 writer processes, no reader) at 16k × 10 failed with "a writer did not get ready: \"\"".
- **What the empty line means:** a writer that fails to open prints `failed: <error>` (`writer_main`). An empty
  line means the process died before writing anything, so this was not a lock timeout and not an open error.
- **How it died:**
  - At 21:53:24 Windows logged an Application Error for `rdm-bench-off.exe` with exception 0xc0000409. That is
    the fast-fail code Rust's abort raises, which matches an allocation failure (`handle_alloc_error`).
  - At 16:40:59 the System log had already recorded "Virtual Memory Minimum Too Low … memory requests for some
    applications may be denied".
- **The arithmetic:** each writer process holds the campaign's whole `Store`, about 1 GB at 16k × 10
  (`peak_rss_bytes` 1.01 GB in this cell). Thirty of them commit about 30 GB. bic-msi's commit limit is
  31.7 GB of RAM plus a 5.5 GB page file, about 37 GB, shared with the OS, CrowdStrike and the harness.
- **The difference from the other hosts:** Windows does not overcommit, so it refuses the allocation outright.
  Linux and macOS overcommit, so the same footprint shows up as paging there, not as a crash.
- **This is a capacity result, not a flake.** C11 asks whether 30 writing agents can work at once. On a 32 GB
  Windows machine at 16k they cannot reliably: 1 run in 4 lost a writer. The battery's rerun completes the
  coverage, but it must not hide the result.

## Context

The writer's store predates phase A (report 09, "Evidence", last row). Phase A removed the build under the lock
and the reader's per-call cost, not the writer's memory. The fleet-memory rule (memory `memory-footprint-is-scaling`,
R10 §5) prices memory × 30 agents. This is that rule measured to failure on a real host.

## Location Map

- `crates/rdm-bench/src/cells/concurrency.rs`:
  - `Writers::start`, which reports "a writer did not get ready";
  - `Writing::open_with`, which opens the `CachedCampaign` and so holds the store;
  - `writer_main`, which prints `failed:` on an open error.
- `crates/rdm-bench/study/data/write_path/after_a/bicmsi/` (branch `task/rdm-write-path-after_a_bicmsi`):
  - `runs.csv`, row `off-00087-01`, excluded with its reason;
  - `logs/matrix_off.log`, line 44;
  - `logs/matrix_rerun.log`.
- `__roadmap__/rdm-write-path/…/phase_b/backing/storefree/storefree_write.md`: the fleet-memory gate.

## Evidence

| Quantity | Value | Source |
|:--|:--|:--|
| failed runs of `conc_procs_c11_r30` at 16k on bic-msi | 1 of 4 (plus 1 rerun, passed) | `runs.csv`, `matrix_rerun.log` |
| exception | 0xc0000409 in `rdm-bench-off.exe`, 21:53:24 JST | Windows Application log, event 1000 and WER 1001 |
| earlier warning | "Virtual Memory Minimum Too Low", 16:40:59 JST | Windows System log, Application Popup 26 |
| resident memory per process in the cell | ≈1.01 GB | `runs.csv` `peak_rss_bytes` |
| commit limit | 31.7 GB RAM + 5.5 GB page file ≈ 37 GB | `Win32_ComputerSystem`, `Win32_PageFileUsage` |
| 30 writers' stores | ≈30 GB | 30 × 1.01 GB |

## Re-observation Steps

1. On bic-msi, run `conc_procs_c11_r30` at 16k × 10 several times from the after-A tag.
2. Watch `\Memory\Committed Bytes` against `\Memory\Commit Limit` during each run.
3. A run that loses a writer coincides with commit at the limit and an event-1000 entry for `rdm-bench-off.exe`.

## Hand-off Questions

Working theory: the remedy is `storefree_write`, where no process holds a `Store` between calls. Raising the
page file or lowering the cell's process count would hide the result instead of fixing it.

- Does phase B's writer bound its peak (during a write), not only its resident memory between calls? Thirty
  writers at a write peak at the same moment are what C11 exercises.
- Should `findings_a` judge C11 on bic-msi at 16k as failed (a lost writer is a lost agent), with this report
  as the stage evidence? Recommended: yes. C11's contract is "no refusal", and a crashed writer is worse than a
  refusal.
- Should the harness read the writer's exit status when it gets an empty line, so the next such failure names
  the abort instead of saying "did not get ready"? That is a one-line diagnostic improvement for phase B's
  leaf that touches the harness.

## Scope Boundary

This report changes neither phase A's code nor the after-A dataset. The excluded row and the rerun stand as
recorded. The verdict belongs to `findings_a`, and the fix belongs to `storefree_write`.
