# store_d_typed_decode: gate result (report)

**What this means for the next step.** **Kept on Eliott's decision (2026-12-10):** the gain is measured, so the change is restored (revert of 213d13da) and merged although the 2x gate is not met; the gate below is reported as measured. The typed decode does not reach the 2x gate on any host at 16 000 x 10x, so under the spec the change is deleted and the leaf is blocked. Decode gained 1.77x on Linux (the path that triggered the leaf), 1.85x on macOS and 1.70x on Windows. The probe in the design note projected 2.1x, 2.2x to 2.5x and 2.9x; it overestimated everywhere, most on Windows. One variant could still clear the gate on Linux and the Mac (section 3); it touches `rdm-schema`, which is the coordinator's decision. What went in and out: the code was commit 14adb820 (`perf(rdm-engine): decode records into typed nodes`), the deletion is 213d13da, and the branch tree equals the design-note commit 16b47ee5 again.

## 1. The gate, per host

Cell `cold_open` at 16 000 x 10x, 3 runs per host, profile-on release build of `rdm-bench` at the code commit (harness sha 933e4f454415, the commit's hash before a message-only amend), read setting `notify`, the same grid row as the P1 rerun. "Before" is `crates/rdm-bench/study/data/p1_after_ab` (feat 678516af), the 3 runs of the same cell. Stage `load_file.decode`, seconds per cold open (208 000 files, 100.5 MB), then the median ratio. Only the cold-open cell was run: decode is under 0.1 % of every other P1 path.

| Host | Before (3 runs) | After (3 runs) | Median before / after | Gate 2x |
|:--|:--|:--|--:|:--|
| Linux (dlb2) | 1.436, 1.438, 1.432 | 0.810, 0.813, 0.818 | **1.77x** | not met |
| macOS (Mac) | 1.195, 1.182, 1.277 | 0.615, 0.649, 0.647 | **1.85x** | not met |
| Windows (bic-msi) | 16.67, 12.30, 12.16 | 8.12, 7.21, 7.22 | **1.70x** (1.5x pairing the slowest before run with the slowest after) | not met |

`load_file.rev` (reported beside the stage, not gated): Linux 0.247 to 0.129 s (1.91x), Mac 0.113 to 0.045 s (2.52x), Windows 0.485 to 0.194 s (2.5x). Covariates: the Mac load average was 7.9 to 16 before and 4.7 after (other agents), so its figure is the least clean; dlb2 0.84 to 0.88 (it was idle); bic-msi CPU 4 % before, 1 % after. Each host's matrix exited 0 with 3 jobs and no failures.

## 2. Why the probe overestimated

Per file, dlb2: the probe measured 2.96 us for pre-pass plus typed pass (2.18x against today's 6.44 us); in the stage it was 3.9 us. A temporary instrumented build (deleted) split one cold open on dlb2 into pre-pass 0.26 s (1.27 us per file against 0.90 in the probe), typed pass 0.54 s (2.6 us against 1.96), unknown-key scan 0.011 s (negligible). The probe drops each record after decoding it; the store keeps all 208 000, so the real stage also pays for the fresh memory they occupy, which the probe cannot see. On Windows the gap is larger (probe 2.9x, stage 1.7x), consistent with the system heap charging for that memory. Sizing the pre-pass's two vectors once, tried on dlb2 and not kept, moved 0.813 to 0.796 s (1.80x).

## 3. What would clear it, and does not

The head-only variant (D-2 of the design note) replaces the pre-pass by an early-stopping head read. Scaling the probe's difference (pre-pass 0.90 us against head 0.42 us on dlb2) to the stage's per-file cost, Linux would go from 0.80 s to about 0.66 s (about 2.2x) and the Mac to about 2.06x; Windows would stay under (about 1.8x). These are projections from a probe that has just been shown to overestimate, so the margin is thin, and D-2 moves the duplicate-key refusal into `rdm-schema/src/stored.rs`. I did not build it.

## 4. Tests of the deleted change, for the record

`cargo test --workspace --locked` passed in full; `cargo clippy -p rdm-engine --all-targets --locked` was clean. Two mutants were killed: a pre-pass that never refuses a duplicate failed `refused_files_name_their_rule_and_file`; a `rev` that hashed one extra byte failed `rev_tracks_value_not_formatting` and `tree_rev_changes_on_node_ops_not_comments`. The writer's four extra `rev` encodes (design note section 4) remain unbuilt, as a finding.

## 5. Deleted

The probe (source, scratch and its build in the shared target) after section 8 of the design note; on dlb2 `~/rdm-redesign/store_d_typed_decode`; on bic-msi `%USERPROFILE%\rdm-redesign\store_d_typed_decode` (including a stray `._.` file); the Mac scratchpad `store_d_host*`, `sd` and the gate outputs under `~/.local/share/rdm-read-path/store_d_typed_decode/gate`. Nothing of the P1 data or of option E's directories was touched. The rdm-bench binary built into the shared target at `release/rdm-bench` is the default build product shared with other worktrees and was left.
