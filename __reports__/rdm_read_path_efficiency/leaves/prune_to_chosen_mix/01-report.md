# prune_to_chosen_mix: the store keeps one read path

**What this means for the next step.**
- **The store has one read path: OS notifications, with the per-node check as the fallback and every store publishing its snapshot.** The read setting is gone from `Options`; the bench writes `snapshot` in the `read_setting` column, so later datasets stay comparable with the redesign's.
- **The prune changed no measured behaviour on the Mac.** Reads at 16 000 nodes sit at clock resolution, as in the rerun. Interleaved with the rerun's own binary, the pruned build's write cell takes 0.987× its time (95 % interval 0.931 to 1.011).
- **The bench now starts each cell on proof that the OS delivered the previous restore's notifications, not on a quiet period or a fixed sleep.** That removed the flake behind the earlier soak failures. The proof sits behind a `delivery` cargo feature that is off in the product build, guarded by the default-build check.
- **Two test flakes found on the way were fixed, not set aside.** See Defects found and fixed.
- **Not yet observed: the delivery wait on Linux and Windows.** CI on the merge is its first real run there (the Windows build type-checks).

## What changed

| commit | what |
|---|---|
| `refactor(rdm-engine): keep only the chosen read path` | the read setting, the full-walk read and the dropped options' code leave the engine; the full walk stays for verification only; `store.md` describes one path |
| `fix(rdm-bench): start each cell on proof of delivery, not on quiet or a fixed sleep` | `delivery` feature (engine, off by default, on in the bench and under `test-support`); `await_delivery` on a handle and in the reader protocol; the marker is a directory, so the root filter is the same in the product and the bench on every OS; 300 ms sleeps in tests become delivery waits; wall-clock bounds become relative; planted-process waits poll the process name; one shared `wait_until_running_as` in `crates/rdm-bench/tests/common/mod.rs` |
| `test(rdm-engine): kill crash workers after they start, not on a clock` | see Defects found and fixed |

Diff against `feat/rdm-read-path`: 40 files, +1 418 / −1 902.

Ownership grants (Eliott): the two `Cargo.toml`, `check_default_build.py` (2026-12-11, "Do what you need to do") and `crates/rdm-bench/tests/common/mod.rs` (2026-12-12, no duplicated code).

## Gates

| gate | result |
|---|---|
| `cargo test --workspace --locked` | green, but for one `crash_kill.rs` failure in one full run, fixed below and re-run |
| `cargo +1.88 check --workspace --locked` | ok |
| clippy `-D warnings`, default and `--features rdm-bench/profile` | clean |
| Windows `cargo check --target x86_64-pc-windows-msvc --tests` (engine with `delivery`, bench) | builds |
| `check_default_build.py` | ok: `delivery` off for the engine alone, on with the feature and under the bench |
| `hygiene.py prune_to_chosen_mix` | ok with `--skip dependencies` (waiver below) |
| search for the dropped names | none in code; what remains is the bench's `read_setting` CSV column (kept by design) and history comments on earlier leaves' grants in `owned_paths.toml` |
| analysis pytest (the CI line) and `regenerate_findings.py --check`, `--baseline --check` | ok |
| bench tests under load: `cells.rs` 3 of 3, `snapshot.rs` 3 of 3 | green |
| Mac drift cells within the rerun interval | met (below) |
| fresh verifier | one blocker and three weaknesses, all resolved (below) |
| CI on three OS | after the merge |

**Hygiene waiver (coordinator).** The dependencies check fires on any `Cargo.toml` change. The change adds a feature and enables it in the bench: no new crate, no `Cargo.lock` change.

## Drift control on the Mac, 16 000 nodes

| cell | rerun (b51157e4, snapshot) | pruned build | reading |
|---|---|---|---|
| warm reads | clock resolution | clock resolution | same |
| write (n = 10, run apart) | median 228 ms | median 239 ms, ratio 1.048 [1.016, 1.062] | confounded by load (4.8 to 6.9 against 4.6) |
| write, interleaved A/B (5 rounds, 2 runs each, load 3.5 to 7.8) | — | ratio 0.987 [0.931, 1.011]; 0 excluded, 0 bad signatures | no change |

The run-apart ratio was load: alternating both binaries in one sitting removes it. Ratios are medians with bootstrap intervals. Outputs are outside the repository (`~/.local/share/rdm-read-path/prune/`) and are deleted after this report.

## Fresh verifier

| finding | resolution |
|---|---|
| Blocker: on Windows the root watch reports directory names only, so a file marker was never delivered | the marker is a directory |
| ReaderPool children were not delivered after a restore | a `delivery` request in the reader protocol |
| `wait_until_running_as` written twice | one copy in `tests/common/mod.rs` |
| `control_planted_stat` branches in `budget.py` look dead | kept: `pilot_check` reads the pilot data through them |

## Defects found and fixed

- **`settled_handle` started a cell before the restore's events had arrived** (a quiet period is not delivery). It now waits for delivery on both branches.
- **`crash_kill.rs` checked nothing once under load.** Its kill schedule was clock-only, about 2.3 s in all. On a loaded host a restarted worker could take longer than a round to start, so every incarnation could die before its first acknowledgement. Now:
  - each round's random 30 to 150 ms clock starts once some worker has begun an operation;
  - before the last kill, the parent waits for at least one acknowledgement. The `acknowledged > 0` guard stays.
  - **Cost.** A first version waited for *every* worker before each round. That cost 24 to 29 s for the default 25 rounds, against 3.7 s before, and would have added about one worker start-up per round to the 1 000-round soak. Waiting for one live worker costs 2.8 s (load 12).
  - **Strength.** Kills now land in work at least as often as before the fix.
