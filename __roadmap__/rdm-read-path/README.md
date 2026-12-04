# rdm read path: measure first

## Context
M1 merged to `main` (8a0abbd) with a known limit: every rdm read lists and stats every file of the campaign, history included, so a call costs the whole campaign rather than what it touches. This campaign measures where that cost goes, on three OS, and ends with an architecture report that chooses the redesign from the numbers. The redesign leaves are added by amendment once Eliott approves that report, and the battery built here is rerun on the redesigned store as its closing evidence. M2a is gated on that redesign.

## Reference Documents
- [R01 Measurement plan](../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — the approved plan: Part 1 the study, Part 2 the instruments and guards G1 to G7, Part 3 the leaf conditions, "Sane work", the execution model and the budget. Every leaf cites it by section
- [R02 Read-path findings and open question](../../__reports__/rdm_read_path_efficiency/) — `00-findings_read_path_v0.md` and `00-open_question_read_path_v0.md`: the evidence so far and options A, B and D
- [R03 Store design](../../__design__/rdm/store.md) — §Cache: revalidation, the racily-clean rule, write-through
- [R04 CppProfiler](https://github.com/LittleCoinCoin/CppProfiler) and [Stichotrope](https://github.com/LittleCoinCoin/Stichotrope) — the profiler design `stichotrope-rs` ports (R01 Part 2, feature map)
- [R05 designing-tests](https://github.com/CrackingShells/Pinion) — the plugin skill behind the study and the guards; `study_contract.py` is run from it, never copied

## Goal
The baseline battery (SQ1 to SQ3) and probes P1 to P7 are measured on the Mac, dlb2, bic-msi and CI, reported against their lines, and an architecture report recommends A, B, D or a combination from those numbers.

## Pre-conditions
- [x] Plan approved by Eliott (2026-12-04)
- [x] `feat/rdm-read-path` is cut from `origin/main` at 8a0abbd
- [x] Eliott answered the Phase 0 asks (2026-12-04): rustup (stable and 1.88) on dlb2, `.cargo\bin` on bic-msi's user PATH, and the push of `feat/rdm-read-path` after `scaffold` merges plus later pushes for the CI dispatches

## Success Gates
- ✅ [run] `cargo test --workspace --locked` and `cargo +1.88 check --workspace --locked` pass on `feat/rdm-read-path`, with and without `-p rdm-engine --features profile`
- ✅ [run] `uv run <designing-tests>/scripts/study_contract.py check crates/rdm-bench/study/<m>` prints `RESULT=OK` for every manifest `<m>`: `manifest.json` (the sample), `manifest.sim_null.json`, `manifest.sim_effect.json`, `manifest.sim_robust.json`, `data/pilot/manifest.json` and `data/real/<host>/manifest.json` for each host and CI
- ✅ [run] `uv run crates/rdm-bench/study/check_coverage.py` finds every cell of `cells_expected.csv` for each host and CI OS, each exclusion with its reason
- ✅ [static] G1 to G7 were each seen red before green, with a mutant table in the leaf reports (R01 Part 2, Guards)
- ✅ [static] `__reports__/rdm_read_path_efficiency/` holds the findings report (SQ1 to SQ3 against their lines, P1 to P7 labelled exploratory) and the architecture report, which Eliott has approved
- ✅ [static] The probes' code, the master campaigns and every target dir this campaign created are deleted

## Gotchas
- **Rulings (Eliott, 2026-12-04), not to be reopened by an implementer:** option C is dropped; load model 30 agents × 1 call/s, 16k nodes, 10× history; history levels are 1× and 10×; the spans are feature-gated and stay in the tree; the profiler is `stichotrope-rs` (package `stichotrope-rs`, lib `stichotrope`, no dependencies, names follow Stichotrope's); timing uses `Instant`, wall time. A leaf that finds one of these wrong reports it as a finding.
- **No leaf is alone (the shared preamble, quoted in every brief: implementer, verifier and session).** Your output lands on everyone downstream: the seams, the pilot, the runs, the redesign that reruns this bench, and the machine everyone shares. `stichotrope-rs`, the spans, `rdm-bench` and the analysis are kept and rerun on the redesign, so write them to be kept.
  - **Your consumers:** your leaf names who uses its output. A green gate is not done; done means they can use it as it is.
  - **Reuse before you write:** search with colgrep, scoped to your worktree path, before adding a helper, type or script, and name in your report what you reused. Known reuse: the `Fs` trait and `Options.fs` (`crates/rdm-engine/src/store.rs`); the `RecordingFs<F>` wrapper shape in `crates/rdm-engine/src/fs.rs` for `CountingFs`; the store's own create and amend API for the generator; `study_contract.py` as the only contract validator; `dirtree-rdm` for every status change; `ProfilerResults` as the one results structure; one dataset loader in the analysis (the simulator alone does without it, by G7).
  - **Think before you build:** `profiler_crate`, `bench_generator`, `bench_cells`, `analysis_battery` and `seams` write a one-page design note first, `__reports__/rdm_read_path_efficiency/leaves/<leaf>/00-design.md` (what is reused, the data layout, the hot path and its cost at 16k × 10×, what is not built), and wait for their (sub-)coordinator's go.
  - **Leave nothing behind:** a failed attempt is deleted, not kept beside the one that works; scratch goes to the scratchpad, never the worktree; the branch's final diff holds only what the leaf delivers.
  - **The cost is part of the design:** name the hot loop and its cost at 16k × 10× before writing it. A claim about speed is a measurement.
  - **Out of scope is a finding, not a fix:** a defect in a file you do not own is reported, never patched in place. A spec defect is reported, not built.
- **Hygiene gate:** every leaf after `scaffold` passes `uv run crates/rdm-bench/study/hygiene.py <leaf>` (paths within the leaf's globs in `owned_paths.toml`; `Cargo.lock` and every `Cargo.toml` unchanged since the scaffold; clippy `-D warnings` with and without `profile`; no added `allow(dead_code)`, `allow(unused…)`, `todo!`, `unimplemented!`, `dbg!`, `TODO`, `FIXME`; `uvx ruff check --select F` on changed Python; no file named like an attempt or scratch). The coordinator reruns it at merge. A session commits its hand-off on its last leaf's branch, outside that leaf's globs, so the coordinator runs that leaf's `hygiene.py` at the leaf's own head, below the hand-off commit (settled at the `rdm-profiler` merge, 2026-12-04).
- **Which build measures what:** `rdm-bench` has its own `profile` feature that only forwards `rdm-engine/profile`, off by default, because Cargo unifies features across the workspace. SQ1 to SQ3 run on the profile-off build; P1 to P3 on the profile-on build; the negative control ties them.
- **Measurement fidelity:** run copies keep the master's mtimes (`cp -p`, `robocopy /COPY:DAT /DCOPY:T`) or every warm read re-digests inside `RACY_WINDOW`; each cell asserts its system-call signature through `CountingFs` before its timings count; results are consumed with `black_box`; closure is per thread.
- **Test roles** (designing-tests): guards are Success Gates and stay; confirms are culled at leaf done; probes stay outside the suite, their answer recorded and their code deleted. Every guard is seen red before green and its leaf report carries a mutant table (mutant, commit, failing test).
- **Execution model (R01, Execution model):** the main thread coordinates, integrates and checks the seams; it writes no feature code. Every subagent runs with `model: "sonnet"`. One implementer per leaf on `task/rdm-read-path-<leaf>` in its own worktree under `/Users/hacker/Documents/tmp/claude-worktrees/cracking-shells-playbook/`. Verifiers (fresh Sonnet) attack `profiler_crate`, `bench_generator`, `bench_cells`, `analysis_battery`, `probe_amendment_rewrites`, `seams`, `analysis_truth` and `findings_report`, each also on the sanity line (pre-existing equivalents, leftovers, hot-path cost at the largest cell, fit to consumers); the other leaves merge on the implementer's report, `hygiene.py` and a sanity read of the diff.
- **Detached sessions:** after `scaffold` merges, the level-1 groups `rdm-profiler` (`profiler_crate`, `engine_spans`), `rdm-bench` (`bench_generator`, `bench_cells`), `rdm-analysis` (`analysis_battery`, `analysis_simulator`) and `rdm-probes` (P6) each run in their own Claude Code session, started fresh in its own worktree, on Sonnet, and detached at once so they never wake the coordinator. `rdm-run-dlb2` and `rdm-run-bicmsi` follow at level 3. A session is a sub-coordinator: it dispatches its leaves' implementers and verifiers, reviews design notes, never integrates or pushes, changes no roadmap status, and ends with a hand-off in `__reports__/rdm_read_path_efficiency/sessions/<group>.md`. The coordinator keeps `scaffold`, `seams`, `analysis_figures`, `probe_amendment_rewrites`, `pilot`, `run_mac`, `run_ci`, `analysis_truth` and both reports.
- **Environment:** Rust with local `cargo` (stable; 1.88 for the MSRV check); Python through local `uv`. Leave `CARGO_TARGET_DIR` unset so each worktree builds into its own ignored `target/`, and delete it when the leaf merges; check `df -h /System/Volumes/Data` before a level starts. The release builds for the runs use one dedicated target dir per host (R01, Shared resources). Gate on exit codes, not terminal text. Search with colgrep scoped to the agent's own worktree path.
- **Hosts:** the coordinator installs rustup (stable and 1.88) on dlb2 and adds `.cargo\bin` to bic-msi's user PATH, as Eliott approved in Phase 0 (done 2026-12-04: stable 1.100.1 and 1.88 on dlb2). A non-interactive `ssh dlb2 '<cmd>'` does not read `~/.profile`, so every dlb2 command starts with `. ~/.cargo/env;`. bic-msi's ssh shell is PowerShell: `&` there starts a background job, so chain with `;`; nothing else on a host is installed or changed without asking. bic-msi has Defender real-time protection off, so Defender's effect is measured on CI only.
- **Git:** commits follow `writing-history`. The coordinator rebases each verified branch onto the tip of `feat/rdm-read-path`, re-verifies after any conflict, and merges with `--no-ff -F`. `Cargo.lock` conflicts resolve with `git checkout --ours Cargo.lock`, `cargo update -w --offline`, `cargo build --locked`; never `generate-lockfile`. No bare `git stash`. Nothing is pushed without Eliott's word; one PR to `main` when the redesign is done.
- **A flaky M1 invariant on GitHub's Windows runner (CI run 47299899532, 2026-12-04):** in the `--features profile` step, `crates/rdm-engine/tests/fs.rs`'s `reader_sees_old_or_new_never_partial` failed once, with 5 853 of 16 775 reads getting `NotFound` (os error 2) during a replace: for a moment the file was neither the old nor the new one. The rerun passed, the profile-off step of the same job passed, and the spans do not touch `src/fs.rs`. It is a timing-dependent race in the Windows replace path that predates this campaign, not a span defect, and it is outside every leaf's globs: it goes to Eliott as an engine finding. A red Windows engine step on this branch is checked against it before anything else is suspected.
- **Settled while authoring the leaves (coordinator, 2026-12-04), where R01 was silent or contradicted itself:** P5 moves to `integration/` because it needs a campaign the merged generator writes; `hygiene.py` exempts `__reports__/**` from the file-name rule and `probes/**` from the dependency check; the scaffold adds `ProfileBlock::mb_per_s` and pytest; `bench_cells` owns the planted-delay wrapper (`CountingFs::with_stat_delay`), the control cells and `matrix --skip`; `engine_spans` freezes the block names (`load_file.stat`, `run.plan`, ...) in `src/span_sites.rs`, and `fsync`, dir sync and list are timed by `CountingFs` at the `Fs` boundary, not by an engine span; `seams` runs on a small Mac matrix and the pilot reruns it on pilot data; the pilot tag is `rdm-bench-pilot`, cut with the proposed n, and Eliott's agreement on n is recorded after it in the manifest only; real-data figures go to `crates/rdm-bench/study/figures/real/`, owned by `findings_report`; planted values live in `study/planted.json`; one manifest per dataset instance, each declaring the same ids `runs`, `stages` and `throughput` (`manifest.json` holds the sample, the questions and the only evolution log; `manifest.sim_<scenario>.json`; `data/pilot/manifest.json`; `data/real/<host>/manifest.json`), all on the same dictionaries, so `compare` proves them swappable and `check` never passes on placeholder data; `csv.rs`'s header test ties the dictionaries to the harness, so a column change in a dictionary goes through the coordinator.
- **Budget:** about USD 455 for the measurement (R01, Budget), re-estimated from measured cost after level 1. Spend is reported per leaf at each level close; at USD 365 the coordinator stops and asks Eliott.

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
