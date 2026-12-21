# bench_features: the six bench tests are not a feature-unification defect

**So what:** nothing in `feat/rdm-write-path` (ab3e2a09) needs fixing. The six tests are green there under
`cargo test --workspace --locked -j4` and under `-p rdm-bench --features rdm-engine/test-support`. They fail on
the `engine_write` branch (2da6a344), with or without `test-support`. They are engine_write's changes meeting
bench expectations, to be settled when that leaf merges.

## Evidence

| Run | Result |
|:--|:--|
| base, `-p rdm-bench --features rdm-engine/test-support --test cells --test generator` | 53 + 38 passed |
| base, `cargo test --workspace --locked -j4 --no-fail-fast` | exit 0, no failure (cargo tree confirms `test-support` is unified into rdm-engine) |
| engine_write 2da6a344, same feature flag | 5 cells tests + 1 generator test fail |
| engine_write 2da6a344, no feature | the same six fail |

## Causes at engine_write's head

| Test | Cause |
|:--|:--|
| counting_fs_counts_the_stores_calls_through_options_fs | `Store::open` now takes a journal baseline with `settled_dir_stats` (3 record-directory stats), so a cold open stats 4, not 1. The expected value must follow the engine's `RECORD_DIRS`. |
| signature_of_every_cell_holds_on_a_small_campaign | same: `cold_open` signature stat +3 per open (2080 against 2083). |
| the_cold_open_runs_in_a_session_of_its_own, the_k_rule_decides_after_the_first_iteration | same: the cold-open run breaks its signature (stat 320 against 323), is excluded and ends with k = 0. The "no model" line is ordinary stdout, not the failure. |
| every_write_of_a_window_of_writers_... | a refused write now holds the lock (takes 3, hold 5.5 ms): the test's refused = (0, 0) no longer holds. Decide whether engine_write meant that. |
| sharded_master_opens_cold_with_no_diagnostics | "the spine of sNN is not the spine of the first shard", a different shard on each run (s04, s37): it looks load-dependent. Not explained; passes on base. |

## Not done

No test was edited: an assertion of +3 stats fails on base, so the change belongs after engine_write merges,
and the last row is a possible flake that needs its own probe.
