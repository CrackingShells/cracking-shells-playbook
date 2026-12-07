# seams_gate_free: leaf report

Branch `task/rdm-read-path-seams_gate_free`, from 0d2b524. Commits: 62e00ee (red tests), 8252f3c (gate removed),
f63ca3f (Windows listing, Rust), c185c5f (Windows listing, Python), and this report.

## What changed

- `tests/seams.rs`: the quiet helper and its threshold (load 1.5, up to an hour) are gone. `start_up()` runs before
  every timed test: it lists the processes, refuses with the pids when our own `cargo`, `rustc` or `rdm-bench generate`
  runs (this process, its ancestors and its descendants excluded), and prints `load_avg_1m`. Load never refuses.
- `seams.py`: `wait_quiet`, `GATE_*`, `--wait-quiet`, `--gate-tries` removed; `refuse_if_builders` refuses with exit 2;
  the negative control draws each pair's order at random (`--seed`) over at least 10 pairs (`--pairs`) and prints the
  load at the start of each pair; its verdict is unchanged. `check_data` drops check_coverage's "at or above the gate"
  lines (finding below). `--self-test` checks the refusal on canned listings.
- Platform split behind one function, `scan()`: `ps` on Unix, `Get-CimInstance Win32_Process` through PowerShell on
  Windows, one parsed type (`Proc` / tuple). Names compare lower case without `.exe`. A listing that fails or comes back
  empty refuses with the reason; it never passes silently.

## Mutant table

Rust mutants are throwaway edits to `tests/seams.rs`, restored with `git checkout`. Python mutants are throwaway edits
to `seams.py`, restored from a copy.

| Mutant | Applied against | Failing test |
|---|---|---|
| refuse also on load of 1.5 or more | 8252f3c | `load_alone_does_not_block_the_run` |
| match any `rdm-bench`, not only `generate` | 8252f3c | `own_builders_block_the_run` |
| no exclusion of ancestors or descendants | 8252f3c | `own_builders_block_the_run` |
| exclude ancestors only | 8252f3c | `own_builders_block_the_run` |
| names matched by prefix (`cargo-watch`) | 8252f3c | `own_builders_block_the_run` |
| Windows listing ignored (parser returns nothing) | f63ca3f | `a_windows_listing_names_our_builders` |
| name case not folded | f63ca3f | `a_windows_listing_names_our_builders` |
| `.exe` not stripped | f63ca3f | `a_windows_listing_names_our_builders` |
| Python: Windows listing ignored | c185c5f | `seams.py --self-test` (2 FAIL lines) |
| Python: `.exe` not stripped | c185c5f | `seams.py --self-test` |
| Python: case not folded | c185c5f | `seams.py --self-test` |

`a_planted_process_named_rustc_is_seen` plants a real `rustc` process (a copied `sleep`, ad-hoc signed on macOS,
started by a shell that exits so it is nobody's descendant); it passes and was not itself mutated.

## Measurements and runs

- Refusal seen live: three full seam runs were refused mid-run by sibling cargo/rustc pids (32989; 34640 and 34678;
  36291 and others), with `load_avg_1m` 3 to 6 recorded. The full seam test and the negative control were not run to green
  on this Mac; the coordinator runs both once no sibling build runs.
- One negative-control run at load_avg_1m 10.0 to 11.1 (40 pairs, seed 0, off first 23, on first 17): median overhead
  +3.35%, 95% interval [+2.46%, +5.41%] against the 3% line, RESULT undecided. The loaded pairs widened the interval as
  designed; it is not evidence against the build.
- `seams.py --data matrix_on --data-off matrix_off` on the pilot data (`pilot/out-mac`, read only): check_inputs,
  check_names, check_stage_sites, check_units, check_take_shape, check_calls, check_today, check_off and
  check_analysis_runs PASS; check_data FAILS with 324 "absent" cells only (the pilot ran a subset of the grid: no
  write_move, write_batch, concurrent-process, and most write cells). That is a property of the data, not of this leaf;
  check_coverage.py and the contract are unchanged from 0d2b524.
- Cost of the check: one `ps` plus one per `rdm-bench` process, independent of campaign size (O(processes), at
  16k x 10x as at 160 nodes).

## Findings

- `check_coverage.py` (owned by `bench_sessions`) still holds the `GATES` table that fails a kept row at a load at or
  above the gate (1.5 mac, 1.0 dlb2, 10 percent CPU bicmsi). Remove it there; the filter in `seams.py` carries a comment
  naming this and goes with it.
- Windows records no `load_avg_1m` (`load_1m()` is `None` there); the CPU share is `analysis_load_sensitivity`'s and the
  matrix's concern. The Windows listing was tested only on a canned listing, not on a Windows host.

## Coordinator run (2026-12-07, feat at b111872, no sibling build)

- `cargo test -p rdm-bench --features profile --test seams --locked`: 8 passed, 2 ignored (the two timed tests),
  78.7 s, with no load wait; `load_avg_1m` 5.2 at the start.
- `seams.py --negative-control --seed 1`: `control_overhead` 500 x 1, 12 pairs in randomized order (off first 6,
  on first 6), k = 20, load 7.9 to 8.3. Cell `median_ns` on/off: **+7.44%, 95% interval [+4.06%, +10.26%]**,
  RESULT over, exit 1. Whole-process wall +6.17% [+3.70%, +10.66%]. Spans per read: `load_file` 1 000 (track 0),
  `load_file.stat` 1 000 (track 1), modelled at 44 ns each as 2.54% + 2.54% of the off median.
- **Reading, under the ruling at 9e1c0b6.** `seams.py --negative-control` compares the build with every track on
  against the profile-off build. That is the whole-build line the ruling keeps reported and red where it exceeds
  3%: +7.44% here, against +5.76% and +6.64% at the seams verification and +3.35% at load 10 to 11 in this
  leaf's own run. The modelled span work (about 5.1% at 2 spans per file) accounts for most of it. The 3% verdict is
  the build with every track off against the off build (+0.62% at 9e1c0b6), which the pilot measures on each host
  through `tests/seams.rs`. So this run neither moves the verdict nor finds a new cost; the gate's mechanics
  (randomized pairs, at least 10, an interval instead of a wait) are met.
- The `GATES` finding is carried by `bench_sessions`'s "No gate remains" gate, which also removes the interim filter
  in `seams.py`.
- Scratch at `negctl/` in the coordinator's scratchpad was made read-only by the master's permissions; the
  coordinator removes it with the write bit restored.
