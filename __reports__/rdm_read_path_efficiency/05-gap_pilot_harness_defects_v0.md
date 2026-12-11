# Gap analysis: rdm-read-path — two harness defects found by the pilot (A4)

Approved by Eliott on 2026-12-08 ("Proceed"), with one condition: no growth of the test catalog. Each fix
strengthens the guard that should have caught it; confirms are deleted.

## Problem statement

The pilot (on the A2 harness, `d5ce18a8`) found two defects in `bench_sessions`' code, a leaf marked done:

1. **The planted-delay control is not planted on the matrix path.** `run_session` (`crates/rdm-bench/src/main.rs`)
   builds its `CountingFs` without `with_stat_delay`, whereas `run_cell` plants it. Through `rdm-bench matrix`,
   `control_planted_stat` recovers +24 ns per stat instead of +50 µs (Mac and dlb2). Through `rdm-bench cell`
   it recovers +50.2 to +50.5 µs (+0.4 to +1.0 %).
2. **`unpack` fails on Linux with an archive made on the Mac.** GNU tar cannot write into the read-only
   directories that bsdtar's archive lists first, and the rename of a read-only directory is then refused. The
   pilot worked around it with a tar shim on dlb2's PATH, without changing any code.

## Impact

- (1) corrupts data: every host's matrix and the CI job run `control_planted_stat`, and each would record a
  positive control that fails for a reason that is not the instrument's. That is the control that ties the
  stat stage to its cost.
- (2) blocks shipping masters to a Linux host without a workaround outside the code.
- Both are in the binary, so they land before the pilot's tag. The controls then re-run on the tagged binary
  (A3's diff gate already requires it).

## Root cause

- (1) The session path was written after the cell path; the guard
  `the_planted_stat_control_and_the_cold_open_each_run_in_a_session_of_their_own` checks that the cell runs alone
  and is kept, not that the delay is planted.
- (2) `pack_unpack_keeps_nanosecond_mtimes` round-trips a master whose directories are writable; real masters
  are read-only.

## Proposed solution

One leaf `harness_pilot_fixes`, a sibling of `pilot.md` (its Step 3 waits for it): plant the delay on the
session path, make `unpack` work on a read-only master from either tar, and strengthen the two guards above to
the real input (a planted delay visible in the matrix's stat stage; a read-only master). No new test.

## Not changed

The profile-overhead control on dlb2 (+5.1 % against 3 %) is a finding of the pilot's report, judged on its
confidence interval and load, not a code change here.
