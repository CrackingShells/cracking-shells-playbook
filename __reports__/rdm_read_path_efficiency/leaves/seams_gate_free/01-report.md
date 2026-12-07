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
