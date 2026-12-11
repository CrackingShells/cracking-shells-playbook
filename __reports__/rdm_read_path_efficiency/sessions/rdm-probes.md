# Session rdm-probes: hand-off

Group `rdm-probes` ran one leaf here, `probe_notifications` (P6). The other leaf of the group in R01's table,
`probe_amendment_rewrites` (P5), is level 2 and stays with the coordinator.

## probe_notifications

| item | value |
|:--|:--|
| branch | `task/rdm-read-path-probe_notifications` |
| head SHA | `405a3a8e7352a768933bb3fbfa041c1f1a634b95` (the leaf's own head, below this hand-off commit) |
| commits | `0cbd104` probe, `e6e86e6` report, `405a3a8` probe deleted; each with the Co-Authored-By trailer |
| report | `__reports__/rdm_read_path_efficiency/leaves/probe_notifications/01-report.md` |
| verifier | none (the roadmap marks no verifier); sanity read of the diff by this session |

Gates, all at `405a3a8`:

| gate | exit |
|:--|:--|
| Step 1: `cargo run --manifest-path probes/notifications/Cargo.toml --locked -- --case rename_over` | 0 |
| probe clippy `-D warnings` (at `0cbd104`) | 0 |
| Step 2 python table check, verbatim | 0 |
| Step 3 deletion check, verbatim | 0 |
| `cargo metadata --no-deps` lists no package under `probes/` | 0 |
| root `Cargo.lock` unchanged against `feat/rdm-read-path` | empty diff |
| `uv run crates/rdm-bench/study/hygiene.py probe_notifications` (run by the implementer and rerun by this session, both at `405a3a8`, before this hand-off commit, because this file is outside the leaf's globs) | 0, "hygiene ok" |

The leaf's own diff against the merge base holds only the report, the README pointer and the deleted probe files.
Scratch was removed on all three hosts and verified (`~/rdm-probe-p6` on dlb2, `%USERPROFILE%\rdm-probe-p6` on bic-msi,
the probe's own trees on the Mac); `probes/notifications/target/` is gone. The leaf worktree's root `target/`
(from hygiene) is left for the coordinator to remove at merge.

### The answer in three lines
- Mac (FSEvents): no loss in 18 repeats, including 16 000 files.
- dlb2 (inotify through `notify` 8.2.2): silent loss of files `git checkout` writes into directories it has just created
  (worst repeat 31 of 250 at 1 000, 158 of 4 000 at 16 000, 0 of 3 at 10), with no overflow flag. Option B needs a
  walk of every newly reported directory there.
- bic-msi (ReadDirectoryChangesW): nothing lost in 18 repeats, but `notify` 8.2.2 cannot report an overflow at all, and
  none was provoked, so this is untested rather than proven.

Four of the 18 expectations did not hold; the expected column was written first and left unchanged, and the report's
Answer says which.

## Findings for the coordinator
1. **Spec defect, Step 1:** the scaffold committed no `probes/notifications/Cargo.lock` yet the Step 1 check uses
   `--locked`. The implementer generated the probe's own lock in Step 1 (deleted again in Step 3). Fix the spec text or
   have the scaffold commit the lock.
2. **Spec defect, Step 2:** the python check rejects an empty cell in any `|` line, so every table in the report must
   have no empty cell. Handled; worth a note in the leaf spec.
3. **Toolchain:** the probe's lock (`notify-types` 2.3.1) needs rustc 1.91 or newer, so the 1.88 toolchain on dlb2 cannot
   build it. This matters for option B itself: adopting `notify` 8 in the engine would break the 1.88 MSRV that
   the campaign checks (`cargo +1.88 check`). `architecture_report` should know; an older `notify` or another crate may be needed.
4. **Windows overflow is untested.** `git checkout` of 16 000 files took minutes on bic-msi, slower than the backend
   drains, so no overflow occurred. A faster writer (for example a directory copy or many threads writing) was not
   tried; it is out of the leaf's scope. If `architecture_report` wants Windows decided rather than "untested and silent
   by construction", that is a small follow-up probe, not a rerun of this one.
5. **The store's real rename pattern** stages the temp file in `.rdm/tmp/`, a directory different from the target
   (`atomic_replace`, `crates/rdm-engine/src/fs.rs`). The brief said "same directory"; both variants were run and are labelled.
6. **Report details:** bic-msi `rename_over` showed 1 to 2 spurious paths per repeat whose paths were not recorded
   (probably directory events of `.rdm`); and the same-tick phase B cannot exclude a trailing event of edit 1 masking a
   lost edit 2 (stated in the report's caveats).
7. **The Windows host's CPU** was 19% at the start and 13% at the first gate check, then 2% to 3% at the build and run;
   the runs waited for it as the gate says.

## Spend (estimate)
- Implementer (Sonnet, one agent, two turns): about 216k subagent tokens, roughly 115 tool calls; the three hosts were
  driven by it over ssh.
- This session (coordinator, Sonnet): reading, one brief, the expected-column review, the diff read and the hygiene rerun;
  roughly 60k tokens.
- Together about USD 7, under R01's 12 for P6 on three hosts. No measured token cost is available to this session; this is
  an estimate from tokens.
