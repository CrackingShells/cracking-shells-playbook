# rdm write path: a write costs what it touches, consumers hold no store

## Context
The read-path campaign (PR 8, `bca8dfa9`) made a read cost what it touches. The write path still costs the whole campaign: a content write takes 221 ms on the Mac, 151 ms on dlb2 and 652 ms on bic-msi at 16k × 10, with a slope of 0.94 to 1.02 against size, and every consumer process would hold a 0.96 GB store. This campaign builds phase A (the incremental write path: milestone M1w of `roadmap-mcp-rework`) and phase B (the consumer handle served from the snapshot: M1h), measured with the read-path instruments on three hosts and CI. It is cut from R01, approved by Eliott on 2026-12-17; M2a starts after it lands on `main`.

## Reference Documents
- [R01 Write path design](../../__reports__/rdm_write_path/01-design_write_path_v0.md) — the single source: symbol table per leaf (§4), deletion lists and spans (§5), software test plan (§8), measurement plan and lines (§9), decisions W1 to W6 (§10), deviation log (§11). Every leaf cites it by section
- [R02 Consumer handle](../../__reports__/m2-graph-engine/02-architecture_consumer_handle_v1.md) — why the write path is fixed first, the measured costs, D1 to D5 (approved 2026-12-17) and contracts C1 to C8
- [R03 Store design](../../__design__/rdm/store.md) — §Reads, §Cache, §Snapshot as built by the read path
- [R04 Read-path campaign](../rdm-read-path/README.md) — the instruments, protocol, hosts and harness rulings this campaign reuses
- [R06 Concurrency model](../../__reports__/rdm_write_path/02-architecture_concurrency_model_v0.md) — the write path's rules R1 to R5, contracts C9 to C12, the guard "no O(n) work under the writer lock", probe P1, and Eliott's decisions E1 to E5 (2026-12-20); amendment A1
- [R05 designing-tests](https://github.com/CrackingShells/Pinion) — test roles and the study contract; `study_contract.py` is run from the skill, never copied

## Goal
C1 to C12 hold on the Mac, dlb2, bic-msi and CI: a write's cost has no term in the campaign's size, a write holds the writer lock only for what it touches and what changed since it last looked, and a consumer reads and writes through the snapshot within 32 MB.

## Pre-conditions
- [x] R01 approved by Eliott, with W1 to W6 and the lines C2 δ = 0.10, C5 32 MB, C6 ε = ±10 % (2026-12-17)
- [x] `feat/rdm-write-path` is cut from `feat/m2-graph-engine` at `a77e29eb`
- [ ] Eliott's word on pushing `feat/rdm-write-path` for the CI dispatches

## Success Gates
- ⬜ [run] `cargo test --workspace --locked` and `cargo +1.88 check --workspace --locked` pass on `feat/rdm-write-path`, with and without `--features rdm-engine/profile`, and the op-cost guard has every op `Green`
- ⬜ [run] `study_contract.py check` prints `RESULT=OK` for every simulated manifest and every `data/write_path/<version>/<host>/manifest.json`; `check_coverage.py` finds every cell or its exclusion reason
- ⬜ [static] `03-findings_after_a_v0.md` and `05-findings_write_path_v0.md` judge C1 to C12 against their lines per host, every outcome shown
- ⬜ [static] `review_a` and `review_b` leave no unresolved duplicate, leftover or second pipeline; every deletion list of R01 §5 returns no match
- ⬜ [static] The probes' code, the master copies, the run copies and every target dir and worktree this campaign created are deleted
- ⬜ [static] One PR from `feat/rdm-write-path` to `main` is merged on Eliott's word

## Gotchas
- **Rulings (Eliott, 2026-12-17), not to be reopened by an implementer:** W1 to W6 of R01 §10 (ids as keys, not slots; paths computed by ancestor walk; the change journal; one algorithm written against `TreeRead` for both phases; the modular-sum revision hash; `campaign_index` owning the indexes and their diagnostics). On macOS only a write that presents `expected_tree_rev` pays the node check. C1 is judged on the existing masters, 160 to 16k × 1 and × 10; there is no 160k master. Also (Eliott, 2026-12-20, R06 §10): R1 to R5 of the concurrency model (nothing O(n) under the writer lock; whole-campaign catch-up off the lock, the journal tail under it; waiters in order; a reader's answer never waits on a write; no whole store per writer); λ = 30 writes/s at peak; the margins of C10 and C12 as strict as each host's noise allows, under ceilings of 0.25 and 0.10; `expected_tree_rev` keeps the node check under the lock, reported as its own class. A leaf that finds a ruling wrong reports it as a finding.
- **One design, built as written.** A leaf builds only its rows of R01 §4 and removes its deletion list of §5. A symbol it finds it needs is a flag to the coordinator, recorded as a dated entry of R01's deviation log, never a quiet helper. A spec defect is reported, not built; a defect in a file the leaf does not own is reported, not patched.
- **No leaf is alone (the shared preamble, quoted in every brief: implementer, verifier and session).** Your output lands on M2 to M6, on the 30 agents that will write through it, and on the machine everyone shares.
  - **Your consumers:** your leaf names who uses its output. A green gate is not done; done means they can use it as it is.
  - **Reuse before you write:** search with colgrep scoped to your worktree path (run `index_build` on it first, and pass `paths` on every search) before adding a helper, type or script, and name in your report what you reused. Known reuse: `ReverseIndex::replace_record`, `OpIndex::{add_amendment, add_comment, replace_node}`, `CountingFs` and `Options.fs`, `refuse_watch` and `lock-trace`, `ProfilerResults`, the SQ2 slope estimator in `battery.py`, `study_contract.py`, `dirtree-rdm` for every status change.
  - **Think before you build:** `bench_cells`, `concurrency_probe` and `snapshot_layout4` write a design note first and wait for the go; every implementation leaf names its hot loop and its op count before writing it.
  - **Leave nothing behind:** a failed attempt is deleted, not kept beside the one that works; scratch goes to the scratchpad, never the worktree; the branch's final diff holds only what the leaf delivers.
  - **The cost is part of the design:** a claim about speed is a measurement; a measured gain is never set aside as small.
- **The scaffold freezes the shared interfaces** (`Inverse`, the mutators' signatures, `diagnostics()` as an iterator, `TreeRead`, `Scope`, `ReverseIndex` in `rdm-schema`, `State.revisions`, the journal types), so the leaves of each level change disjoint files. `span_sites.rs` is the one shared file; the coordinator resolves its conflicts.
- **Hygiene gate:** every leaf after `scaffold` passes `uv run crates/rdm-bench/study/hygiene.py <leaf> --base feat/rdm-write-path` (paths within its globs in `owned_paths.toml`; `Cargo.lock` and every `Cargo.toml` unchanged since the scaffold; clippy `-D warnings` with and without `profile`; no added `allow(dead_code)`, `allow(unused…)`, `todo!`, `unimplemented!`, `dbg!`, `TODO`, `FIXME`; ruff on changed Python; no file named like an attempt). The coordinator reruns it at merge.
- **Test roles** (designing-tests): guards are Success Gates and stay, each seen red against a named or injected bug, with a mutant table in the leaf report; confirms are marked `// confirm:` and culled at leaf done; probes stay outside the suite, their answer recorded and their code deleted. The op-cost guard's expectation table is strict: a leaf that makes an op incremental flips its row to `Green`. Its blind spot (a scan that neither allocates nor touches the disk) is covered by `review_a` and `review_b`.
- **Which build measures what:** the battery cells run profile-off; stages run profile-on; `seams.py --negative-control` ties them. The baseline is a probe: exploratory pilot that sizes n; per-leaf Mac runs are probes; only the after-A and after-B reruns carry claims.
- **Execution model:** the main thread coordinates, designs, integrates, runs the Mac and CI matrices and writes the findings; it writes no feature code, only mechanical fixes cheaper than a brief. Every subagent runs with `model: "sonnet"`, passed explicitly. One implementer per leaf on `task/rdm-write-path-<leaf>` in its own worktree under `/Users/hacker/Documents/tmp/claude-worktrees/cracking-shells-playbook/`. Fixes for a verifier's findings go back to the same implementer through `SendMessage`. Verifiers are fresh Sonnet dispatches, never the coordinator, each told to assume something is wrong (design fidelity, duplicated helpers, leftovers and the deletion list, a guard that could not fail, the hot path's op count). Verified leaves: `bench_cells`, `oracles`, `analysis_truth`, `concurrency_probe`, `campaign_index`, `revisions`, `change_journal`, `engine_write`, `derived_views`, `snapshot_layout4`, `fair_lock`, `snapshot_backing`, `storefree_write` and the three findings reports. `scaffold`, `graph_view` and the run leaves merge on the report, `hygiene.py` and a read of the diff. After each level the coordinator checks the values one leaf computes and another persists (revisions and LAYOUT 4, diagnostic deltas and the scoped check, the reverse delta and the snapshot).
- **Environment and frugality:** Rust with local `cargo` (stable; 1.88 for the MSRV check); Python through local `uv`. At most three worktrees build at once, each into its own `target/`, deleted at merge; `df -h /System/Volumes/Data` before each level. Masters are generated once and shipped, never regenerated per host. Gate on exit codes.
- **Hosts:** every dlb2 command starts with `. ~/.cargo/env;`. bic-msi's ssh shell is PowerShell: chain with `;`, never `&`. Remote matrices run detached and their waits re-arm on `.exit` files, so they survive the Mac's sleep; Mac-side runs finish before Eliott leaves. bic-msi runs CrowdStrike Falcon (IT-managed), a fixed condition recorded in each manifest. CI gives per-OS numbers, not gates.
- **A known Windows flake:** `crates/rdm-engine/tests/fs.rs`'s `reader_sees_old_or_new_never_partial` failed once on GitHub's Windows runner (run 47299899532, 2026-12-04). A red Windows engine step is checked against it first. It is a defect, not noise: it goes to Eliott as an engine finding and is not shipped as known.
- **Git:** commits follow `writing-history`. The coordinator rebases each verified branch onto the tip of `feat/rdm-write-path`, re-verifies after any conflict, and merges with `merge --no-ff -F <file>`, confirmed in `git log`. `Cargo.lock` conflicts resolve with `git checkout --ours Cargo.lock`, `cargo update -w --offline`, `cargo build --locked`. No bare `git stash`. Nothing is pushed without Eliott's word; one PR to `main` after `final/`.
- **Runtime and spend:** `budget.py --emit-grid` prices each dataset version per host before it runs, against the caps Mac 1 h, dlb2 1 h, bic-msi 7 h 30; a host over its cap goes to Eliott, priced, before it runs. The USD estimate is made at the scaffold merge from the read-path campaign's per-leaf spend and reported per level; at 80 % of it the coordinator stops and asks Eliott.
- **Progress** is reported at each merge as a small `graph LR` coloured by status, with time.
- **Authored from R01 with two changes, logged in R01's deviation log (2026-12-17):** `derived_views` sits one level below `engine_write`, because it extracts `State::apply` from `Store::commit`; and `analysis_truth` is a third instrument leaf, owning the battery's non-inferiority and TOST tests and their known truth. The run leaves are named `run_*`, `after_a_*` and `after_b_*` so their branches stay distinct.

## Status
```mermaid
graph TD
    scaffold[Scaffold: freeze the shared interfaces]:::done
    instruments[Instruments]:::inprogress
    classDef done       fill:#166534,color:#bbf7d0
    classDef inprogress fill:#854d0e,color:#fef08a
    classDef planned    fill:#374151,color:#e5e7eb
    classDef amendment  fill:#1e3a5f,color:#bfdbfe
    classDef blocked    fill:#7f1d1d,color:#fecaca
```

## Nodes
| Node | Type | Status |
|:-----|:-----|:-------|
| `scaffold.md` | 📄 Leaf Task | ✅ Done |
| `instruments/` | 📁 Directory | 🔄 In Progress |

## Amendment Log
| ID | Date | Source | Nodes Added | Rationale |
|:---|:-----|:-------|:------------|:----------|

## Progress
| Node | Branch | Commits | Notes |
|:-----|:-------|:--------|:------|
