# rdm read path efficiency

How fast rdm reads, revalidates and processes a campaign, and the redesign that makes a call cost what it touches.
Opened when the M1 soak could not finish on Windows within 45 minutes (2026-11-26).

## Documents

### Round 00 (2026-11-26)

- [00-findings_read_path_v0.md](00-findings_read_path_v0.md) (latest): what the soak, the profile and the M1
  cache probe show, read as throughput.
- [00-open_question_read_path_v0.md](00-open_question_read_path_v0.md) (latest): the question, the constraints, four
  options and the measurement that must come first.

### Round 01 (2026-12-04)

- [01-measurement_plan_v0.md](01-measurement_plan_v0.md) (latest): the approved measurement plan: the study
  (questions, lines, protocol, known-truth run), the instruments (`stichotrope-rs`, engine spans, `rdm-bench`,
  guards G1 to G7) and the roadmap `__roadmap__/rdm-read-path/`.

### Rounds 02 to 05 (2026-12-05 to 2026-12-08)

- [02-findings_windows_file_cost_v0.md](02-findings_windows_file_cost_v0.md) (latest): where a file costs time on
  Windows (bic-msi).
- [03-design_harness_budget_v0.md](03-design_harness_budget_v0.md) (latest): rebuilding the harness to fit a budget.
- [04-gap_cost_table_grid_v0.md](04-gap_cost_table_grid_v0.md) (latest): the cost model's two missing costs and the
  CI rows `--emit-grid` dropped (amendment A3).
- [05-gap_pilot_harness_defects_v0.md](05-gap_pilot_harness_defects_v0.md) (latest): two harness defects the pilot
  found (amendment A4).

### Round 06 (2026-12-09)

- [06-findings_baseline_v0.md](06-findings_baseline_v0.md) (latest): the baseline against the study's lines. 0 of 33
  cells support, 32 evidence against, 1 inconclusive; P1 to P7 exploratory, with stable row ids the architecture
  report cites. Every number regenerates with `crates/rdm-bench/study/regenerate_findings.py --check`.

### Round 09 (2026-12-11)

- [09-notice_tree_rev_per_write_v0.md](09-notice_tree_rev_per_write_v0.md) (latest, deferred): recompute only the
  revisions a write touches; 3 to 10% of a write today, linear in nodes.
- [09-notice_derived_views_after_change_v0.md](09-notice_derived_views_after_change_v0.md) (latest, deferred):
  update the derived views after a change instead of rebuilding them; about 1 s per read after a change today.

- [09-findings_redesign_v0.md](09-findings_redesign_v0.md) (latest): what each candidate read path costs on the
  three hosts, read against the baseline.

### Rounds 10 and 11 (2026-12-11)

- [10-architecture_read_path_v1.md](10-architecture_read_path_v1.md) (latest, approved): the chosen mix, OS
  notifications with a per-node check as the fallback and a snapshot published by every store.
- [10-architecture_concurrency_model_v0.md](10-architecture_concurrency_model_v0.md) (latest, fixed): why writes
  failed under concurrent readers (a reader rebuilt the snapshot under the writer's lock).
- [11-design_offlock_rebuild_v0.md](11-design_offlock_rebuild_v0.md) (latest, built): the snapshot rebuild leaves
  the writer's lock.
- [leaves/](leaves/): one report per roadmap leaf, last `leaves/prune_to_chosen_mix/01-report.md`.

## Rulings (Eliott, 2026-12-04)

- **Option C is dropped:** history is not stored as fewer, larger files, and nothing in the study measures it.
- **Load model:** up to 30 agents on one campaign, about 1 call/s each; campaigns up to 16 000 nodes with 10×
  history. The study's lower history level is 1×, not 0×, because every `create` writes an amendment.
- **Lines the redesign must clear:** the slope of log latency against log files is below 0.1 (SQ1, SQ2), and one
  campaign sustains at least 300 reads/s with 30 readers at 16k nodes and 10× history (SQ3).
- **Instruments:** the in-engine spans sit behind a `profile` feature, off by default, and stay in the tree. The
  profiler is `stichotrope-rs`, a port of the CppProfiler / Stichotrope design.
- **Hosts:** this Mac, `dlb2` (Linux) and `bic-msi` (Windows), plus the GitHub runners.

## Rulings (Eliott, 2026-12-09)

- **The redesign is a mix:** the architecture report weighs combinations of options, not one option alone.
- **The same range of gain on every OS:** the redesign is also read by its gain per OS (baseline time over
  redesigned time, per path and size). The gain reached on one OS sets the range to reach on the others. This is
  read beside the lines above and does not replace them (coordinator's reading, open to correction).
- **The profiler's ~5% overhead is accepted:** the stage shares and option ceilings are used uncorrected, with
  the overhead stated. The planned span correction is not built.
- **CI keeps one workflow:** the Rust jobs are not split from the analysis job by path.
- **A fourth option to weigh, a shared snapshot:** one read-only memory-mapped snapshot per campaign, shared by
  every process, updated page by page rather than swapped whole (pages a multiple of the host's page size), with
  readers that take no lock. Its costs (a versioned binary layout, publishing new versions, Windows mapping rules)
  are accepted as the engineering work. The baseline measured only its premise: about 1 GB peak per handle at
  16k x 10x on the Mac.

- **The redesign runs as gated experiments (amendment A6):** report 07 is the direction, not a commitment. Each
  option is built behind a store read setting with today's path as default, kept or blocked by its gate, and the
  battery rerun on the kept mixes decides architecture v1; then only the chosen mix stays
  (`08-design_redesign_experiments_v0.md`).

## Rulings (Eliott, 2026-12-10)

- **The store's promise is narrowed for history files (steering question 1 of report 07):** option A may trust
  history files by name and verify them in full at the next git operation or diagnostics call. Eliott's reason:
  "`rdm` and the MCP server will be the main point of entry", agents already respect the instruction never to edit
  the leaves by hand, and "if it ever happens, it will be small enough to not matter". The promise for history
  files becomes every change a real actor makes, seen at the next git operation or diagnostics call; node files
  keep the full promise.

## Rulings (Eliott, 2026-12-11)

- **Readers run as one long-lived process per agent:** a new reader pays one unlocked sweep on its first tree call
  (about 0.6 s on the Mac at 16 000 x 10x), so the price is paid once per agent, not per command.
- **A structural write under E is patched in place (amendment A7):** a create or delete rebuilds the snapshot today,
  +3.2 s per write on Windows and +0.45 to 0.5 s on Mac and Linux; leaf `store_e_incremental_publish`
  (`leaves/store_e_snapshot/02-incremental_publish_estimate.md`).
- **Windows ships option A when its gain is in the Mac and Linux range (steering question 6 of report 07):** the
  findings report the flat-cost line as unmet on Windows until option B lands there.
- **16 000 x 10x is the reference size on Windows too (steering question 7):** the probes run at 16 000 nodes on
  bic-msi, so "the numbers keep striving toward it, and eventually past it".
- **Hosted CI gives per-OS numbers, not gates:** no cross-OS claim from it; an unavailable hosted runner is not a CI failure,
  and the local Mac run stands in for macOS.

## Status

Closed on the branch (2026-12-12), awaiting the one PR to `main`. Architecture v1 is approved and built: the store
reads through OS notifications with a per-node check as the fallback, every store publishes its snapshot, and the
full walk is for verification only; the branch holds only that mix (`leaves/prune_to_chosen_mix/01-report.md`).
CI is green on Linux, macOS and Windows at f58249d3 (run 48842627227). Every roadmap node is done.

Open cost: bulk creation through the store is about 30 % slower on the Mac, from the snapshot publish on every write;
it goes to the regression record, not this campaign.

Measurement cleanup (2026-12-12): deleted the bench homes with their masters (Mac 2.8 GB, dlb2 2.8 GB, bic-msi
0.3 GB), the bench sources, targets, binaries and rerun scratch on dlb2 and bic-msi (about 1.5 GB), seven merged
campaign worktrees on the Mac with their branches (about 2.6 GB) and the local run scratch. Kept: the run log and
briefs under `~/.local/share/rdm-read-path/`, and the local `rdm-redesign-*` tags. dlb2's `~/gen16k*` is not ours
and was left.
