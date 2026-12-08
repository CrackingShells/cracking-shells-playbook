# run_mac: the full matrix on the Mac (findings)

---
type: findings
topic: rdm_read_path_efficiency/leaves/run_mac
date: 2026-12-08
version: v0
key-metric: kept runs at the role's n (battery 16, probes 3): 788 of 813 rows; 25 excluded with a recorded reason
decision-required: none
---

Data: `crates/rdm-bench/study/data/real/mac/` (`runs.csv` 813 rows, `stages.csv` 7 534, `throughput.csv` 1 260, `manifest.json`, `logs/`). Origin `real`, every row `harness_sha` a719dac9a040, one `master_hash` per master, `copy_method` clonefile (790) or NA (23: the excluded rows). Nothing in `crates/` was touched; `git diff --quiet rdm-bench-pilot HEAD -- crates/rdm-bench/src crates/rdm-engine crates/stichotrope-rs Cargo.lock` passes.

## Host

| | |
|:--|:--|
| OS, FS, CPU, RAM | macOS 26.7.3, APFS, Apple M3 Pro, 38 654 MB (36 GB) |
| Antivirus | CrowdStrike Falcon (IT-managed, untouched); `av_state` na, as in the pilot |
| Load at start | `load_avg_1m` 5.50 (14:37, other agents and the desktop); at the end of the last matrix 2.88 (16:25) |
| Load per kept row | median 3.55 (on), 4.10 (off); max 6.9 (on), 27.8 (off). The off maximum is the matrix's own: 12 kept rows above 10 sit in `conc_procs_p4/p16/p30` at 16000x10 (30 processes) and in the cells that followed within a minute, so it is self-load, recorded as a covariate and never waited for |
| Run | gate-free, order randomized, one matrix per profile, `--max-hours 2`, no other flag (`--filesystem apfs --av-state na --origin real`) |

## Build and binaries

Tagged binaries built before the leaf from `rdm-bench-pilot` (a719dac9a040), rustc 1.99.0 (b940084d7 2026-09-28), `RDM_BENCH_SHA=a719dac9a040`. `version` prints `harness_sha=a719dac9a040` for all three:

- `/private/tmp/claude-501/s/360458750224/scratchpad/rdm-bench-a719dac9a040-on` (profile): ran the P1 to P3 cells first (14:37:32 to 14:59:13), 79 cells, 250 runs, 64 sessions.
- `/private/tmp/claude-501/s/360458750224/scratchpad/rdm-bench-a719dac9a040-off`: ran the battery, probes and P4 (14:59:13 to 16:23:57), 47 cells, 557 runs, 339 sessions.
- `/private/tmp/claude-501/s/360458750224/scratchpad/rdm-bench-a719dac9a040-mimalloc` (`--features profile,mimalloc`), built after the off matrix from `git archive rdm-bench-pilot` into the scratchpad release target dir (7 s, no other cargo running), used only as `--bin-mimalloc` of `matrix --cell ceiling_decode_value_mimalloc` run with the `on` binary (16:24:33 to 16:25:15, 2 sizes x 3 runs, run id `mim`).

Working copies: clonefile, masters keyed and read-only in `RDM_BENCH_HOME` (pilot masters reused, key suffix `s20261204-gc6c094b823ae1805`).

Projected against actual: on 13 min against 21 min (ratio 1.51; ceiling 47 s against 160 s, write 438 s against 678 s); off 1h24 against 1h23 (0.99); mimalloc 5 s against 8 s. Total wall about 1h48 including the mimalloc step, against the coordinator's 1h38 projection.

## Attrition

| Reason | Rows | Cells | Rerun? |
|:--|--:|:--|:--|
| `allocator` (on matrix, `ceiling_decode_value_mimalloc`, no mimalloc binary passed) | 6 | 1600x10 and 16000x10, 3 each | yes, through the harness with `--bin-mimalloc`: the `mim-` rows (6 kept) |
| `memory: the handles need about 29 787 MB, over 70% of the 38 654 MB of the machine` | 16 | `conc_procs_p30_w0` 16000x10 | no: the harness's own guard, deterministic; same answer on a rerun |
| `memory: ... about 33 620 MB ...` | 3 | `conc_procs_p30_w1` 16000x10 | no, same |
| `load_gate`, `copy_dirty`, signature mismatch | 0 | | none occurred; all 788 kept rows have `signature_ok` 1 and `load_avg_1m` recorded |

The 6 `allocator` rows are kept beside their reruns as recorded attrition (`excluded` 1), never pooled as data. `check_coverage.py --host mac --data crates/rdm-bench/study/data/real/mac` prints `host=mac expected=126 rows=813 problems=0 warnings=12`, without `--allow-unsupported`. Kept cells: 92 at n 3 and 32 at n 16.

## Findings

1. **The matrix is complete at the grid's n except two cells that cannot run on this machine.** `conc_procs_p30` at 16000x10 (writer and no writer) is unsupported by the harness's memory guard (30 processes' handles, 29.8 and 33.6 GB of 38.7 GB). SQ3's process-concurrency curve on the Mac therefore stops at p16 at 16k; it is a measurement limit of the host, not a defect.
2. **The 12 coverage warnings: "the writer wrote nothing" in `conc_threads_t{1,4,16,30}_w1` runs** (`off-00109-02`, `-04`, `-06`, `-07`, `off-00210-02`, `-04`, `-05`, `-06`, `off-00335-00`, `-02`, `-04`, `-07`). In those runs the concurrent writer did not complete a write, so the w1 shape was not exercised for them. They are kept (the coverage check accepts them); SQ3 should look at `throughput.csv` for these run ids before pooling w1 with w0.
3. **System allocator against mimalloc, decode of the value:** the median per read is 17.1 ms (system, 1600x10) and 17.0 ms (16000x10) against 10.5 ms and 10.6 ms (mimalloc), three runs each, about 38% less with mimalloc, the same at both sizes. Evidence: `runs.csv` rows `path` `ceiling_decode_value` and `ceiling_decode_value_mimalloc`, `median_ns`. Three runs, ceiling probe: a size of effect, not a test.
4. **The cost model under-projected the `on` matrix by 1.51x** (ceiling and write cells), and matched the `off` matrix (0.99), per `logs/on.log` and `logs/off.log`.
5. **Self-load**: the `conc_procs` cells raise `load_avg_1m` to 10 to 28, and neighbouring cells inherit the 1-minute average (rows `off-00157-06` to `off-00162-00`). The covariate is therefore not independent of the cell for the cells right after a 30-process cell; whoever models load should use `cpu_busy_pct` or exclude these neighbours.

## Notes

No other build or simulation ran on the host during the matrices; the mimalloc build was the only cargo job and ran after the off matrix. Scratch (`run_mac/out_*`, logs) stays in the scratchpad until the report is read; the working copies of the run (1.3 GB) were deleted, masters (1.3 GB) and the three binaries kept.
