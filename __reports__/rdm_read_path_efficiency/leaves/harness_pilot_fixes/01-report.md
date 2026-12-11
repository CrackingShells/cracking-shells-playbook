# Harness pilot fixes (A4): findings

---
type: findings
topic: rdm_read_path_efficiency/leaves/harness_pilot_fixes
date: 2026-12-08
version: v0
prior-version: none
key-metric: planted stat stage over base, matrix path: +95 us over 1 600 stats before, owed 76 ms (prior: n/a, delta: now passes)
decision-required: none
---

## Result

```mermaid
graph LR
  A[run_session: no plant] -->|guard 1 red| B[counting_fs helper, plant when alone]
  C[unpack: read-only master] -->|guard 2 red, Linux and Mac| D[delay restore on GNU tar, writable until in place]
```

| Step | Commit | State |
|:--|:--|:--|
| 1 plant the stat delay in a matrix session | `61f64d99` (the grid guard change folded in by fixup) | done |
| 2 unpack a read-only master with GNU tar or bsdtar | the commit that carries this report | done |

## Fixes

1. `main.rs`: one helper `counting_fs(stat_delay_us)` builds the `CountingFs` for `run_cell` and `run_session`. A planted cell runs alone (the refusal in the session loop), so the session takes that cell's delay; a multi-cell session plants none. The stale failure message of `matrix::tests::the_grid_has_its_cells_per_host_and_build` now says to regenerate with `budget.py --emit-grid` (counts unchanged).
2. `matrix.rs` `unpack_into`: `--delay-directory-restore` is passed only when `tar --version` says GNU tar, and the extraction is made writable (`make_writable`) before the rename into place. `unpack` already makes the master read-only after the rename, as `generate` leaves it.

3. `matrix.rs` `tar` (shared by `pack` and `unpack`): `COPYFILE_DISABLE=1` is set in tar's environment, so bsdtar on macOS cannot add AppleDouble `._*` entries (GNU tar and Windows ignore it). Folded into the Step 2 commit at the coordinator's request. No test; the dlb2 check below is the evidence. Limit: on this Mac (bsdtar 3.5.3, `--format=pax`, files carrying `com.apple.provenance` and a test xattr) a bare `tar` without the variable already wrote 0 `._` entries (xattrs travel as `LIBARCHIVE.xattr.*` pax headers), so the defect did not reproduce here and the variable is a precaution, not a seen-red fix.

Considered for 2:

| Option | Verdict |
|:--|:--|
| Pass `--delay-directory-restore` always | bsdtar rejects it |
| Try the flag, retry without on failure | hides real tar errors, runs a failing tar every time on macOS and Windows |
| `chmod`/`--mode` on the archive or the extraction | GNU `--mode` acts on creation only; bsdtar has no counterpart |
| Extract as a writable tree by `pack` writing writable modes | changes the archive the pilot already shipped; old archives would still fail |
| Detect GNU tar, flag only there, then `make_writable` on the extraction (chosen) | two small steps; both tars; old archives work |

## Tests changed (none added)

| Test | Keystone it guards |
|:--|:--|
| `the_planted_stat_control_and_the_cold_open_each_run_in_a_session_of_their_own` (`tests/cells.rs`): adds `warm_read_nochange` to the grid, reads both stat stages from `stages.csv`, asserts planted minus base is at least stats x 50 us less 5% | the positive control: the matrix's planted-stat cell carries its delay |
| `pack_unpack_keeps_nanosecond_mtimes` (`tests/cells.rs`): the master is read-only (directories too) when packed, and the unpacked master is asserted read-only | a shipped master, which is read-only, survives pack and unpack and equals the original to the nanosecond |

| `matrix::tests::the_grid_has_its_cells_per_host_and_build` (`matrix.rs`): the pin `runs == 10` on battery rows becomes consistency: the lab hosts' battery and `control_overhead` rows share one runs value of at least 10; CI rows keep 10. The exact n is guarded once, by `budget.py --battery-runs` and its byte-for-byte test, not here | the grid's n is uniform across hosts and cells, so the hosts' batteries stay comparable; it does not break when the pilot sets n = 16 |

A helper `make_tree_read_only` serves the second (a function, not a test). The grid guard's stale message was also updated.

## Mutants

Every Mac run below followed a fresh `cargo build -p rdm-bench --locked` in `rdm-dev-target`, with no other cargo running (12:10 JST, after the coordinator's note about the shared target); the earlier runs of the first pass were discarded.

| Mutant | Diff | Failing test | Red output line | Green |
|:--|:--|:--|:--|:--|
| M1 no plant on the session path | `let fs = Arc::new(CountingFs::new());` in `run_session`, i.e. `ae5cc01b`'s code, on the committed guard (Mac, 12:10:32) | the planted-stat guard | `the planted stat stage grew by 50821 ns over 1600 stats; 76000000 ns are owed` | fixed code 12:10:39 |
| M2 no writable extraction | `make_writable(&extracted)?` removed from `unpack_into` (Mac, 12:10:44) | `pack_unpack_keeps_nanosecond_mtimes` | `rdm-bench: .../masters/.unpack-n160-h10-s20261204-gc6c094b823ae1805-63985/n160-h10-s20261204-gc6c094b823ae1805: Permission denied (os error 13)` | fixed code 12:10:58 |
| M2 on Linux (dlb2, GNU tar 1.35, own build in `~/rdm-fixes-target`, own source copy) | unpack as at `61f64d99` with the strengthened guard | same test | `rdm-bench: /tmp/rdm-bench-test-XjWtGI/masters/.unpack-n160-h10-s20261204-gc6c094b823ae1805-255910/n160-h10-s20261204-gc6c094b823ae1805: Permission denied (os error 13)` | fixed code, same host, `test ... ok` |
| M3 drop the GNU flag | `if false && tar_is_gnu()` (dlb2) | **survives** the test (its archive is made by GNU tar, whose order does not fail); killed by the one-off bsdtar archive check | `tar failed: tar: Ignoring unknown extended header keyword ...` on unpacking the Mac archive | n/a |
| M4 a battery row at n = 11 | `mac,160,1,single_node_read,off,battery,11` in a scratch edit of `cells_expected.csv` (restored by `git checkout` of that file; Mac, 12:09:55) | `the_grid_has_its_cells_per_host_and_build` | `the lab hosts' battery and control_overhead rows share one n of 10 or more: {10, 11}`; green on today's file (n = 10, same minute) | yes |

M3 is a known limit of keeping no bsdtar-on-Linux test: the flag is guarded by the one-off check below, which the leaf forbids keeping as a test.

## dlb2 check of a Mac-made archive (one-off, not kept)

On the Mac: `generate --nodes 160 --history 10` into a scratch `RDM_BENCH_HOME`, then `COPYFILE_DISABLE=1 rdm-bench pack` (bsdtar 3.5.3; the listing starts `dr-xr-xr-x ... n160-.../`), `scp` of the archive and its manifest. On dlb2, system tar (`/usr/bin/tar`, GNU 1.35, no shim), build in `~/rdm-fixes-target`:

`rdm-bench unpack --archive ~/rdm-fixes-ship/m.tar.gz --into ~/rdm-fixes-home` then `rdm-bench verify-copy --master <unpacked master> --campaign <its working copy>`

Rerun after the `COPYFILE_DISABLE` change, with the variable unset in the packing shell: archive and unpack as below, plus `find <unpacked master> -name '._*' | wc -l` = 0 (archive listing also 0 `._` entries). Result: unpack passed (2 080 files, `hash_tree_us_per_file=6.51`, hash equal to the Mac's `master_hash`, master root and `nodes/` left `dr-xr-xr-x`, `.hash` and `.shipped` beside it); `verify-copy` printed `copy=equal`, exit 0. The first two tries stopped at the clock-skew preflight (youngest file 33 s, 43 s, 55 s old against the 60 s minimum): the extraction itself had passed; the third, after a minute, passed.

## Gates run

All on the Mac at the tip of Step 2, after a fresh `cargo build` and with no other cargo running (the pilot's agent had used the shared `rdm-dev-target` between about 11:20 and 12:05, so the earlier gate runs were discarded):

- `uv run crates/rdm-bench/study/hygiene.py harness_pilot_fixes`: ok (12:11); `cargo clippy -p rdm-bench --all-targets --locked`: 0 warnings.
- `cargo test --workspace --locked`: 12:24:49 to 12:30:51, 30 test binaries ok, 0 FAILED or panicked lines.
- `cargo test -p rdm-bench --features profile --locked`: to 12:37:37, 5 test binaries ok, 0 FAILED or panicked lines.
- `pack` then `unpack` of the 160-node master with bsdtar passes (`pack_unpack_keeps_nanosecond_mtimes`).
- dlb2: that test is green on the fixed code.

## Footprint

Removed from dlb2: `~/rdm-fixes-src`, `~/rdm-fixes-target`, `~/rdm-fixes-ship`, `~/rdm-fixes-home`, `~/rdm-fixes-home2` (both checks were run twice; every directory was removed each time; the test's `/tmp/rdm-bench-test-*` dirs clean up themselves). Removed from the Mac: the scratch `fixes-mac` dir under the scratchpad. Nothing of the pilot's was touched. The shared `rdm-dev-target` stays.

## Not changed / for the coordinator

- The consumers (the pilot's controls, `run_*`, `run_ci`) read the same CSVs and CLI; nothing in their format changed.
- Windows `tar.exe` was not run here; the code path there is bsdtar's, as before, plus `make_writable`, which the Windows build already used.
