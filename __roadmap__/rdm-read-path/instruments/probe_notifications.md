# Probe P6: change notifications

**Goal**: Answer P6, "do FSEvents, inotify and ReadDirectoryChangesW report every change?", with a table of host against case against expected and seen, so the architecture report knows whether option B can replace the stat walk and what its fallback must cover. The probe's code is deleted once answered.
**Pre-conditions**:
- [ ] `scaffold` is merged into `feat/rdm-read-path`, so `probes/notifications/` has its own `Cargo.toml` with `[workspace]` and its own lock
- [ ] Eliott has answered the Phase 0 asks for the hosts: rustup on dlb2 (stable and 1.88), `.cargo\bin` on bic-msi's ssh PATH. Nothing is installed or changed on a host without that answer; the Mac case can run first
**Success Gates**:
- ⬜ [run] The results table in `__reports__/rdm_read_path_efficiency/leaves/probe_notifications/01-report.md` has one row per host and case with its expected and its seen columns and no empty cell: `python3 -c` over the table exits 0 (the command of Step 2)
- ⬜ [static] The cases are `git checkout` bursts of 10, 1 000 and 16 000 files, rename-over, in-place edits, and same-tick edits, each run on the Mac (FSEvents), dlb2 (inotify) and bic-msi (ReadDirectoryChangesW)
- ⬜ [static] The "expected" column is written from the platform's documentation before the run, and the "seen" column from the run, so a surprise is visible as a difference
- ⬜ [static] `notify` lives only in the probe's own lock: `cargo metadata --no-deps --format-version 1` from the repository root lists no package under `probes/`, and the root `Cargo.lock` is unchanged
- ⬜ [static] The report states what option B's fallback must cover (for example an overflow or a coalesced burst) in one paragraph, and the probe's code is deleted in the last step with each host's scratch directory removed
- ⬜ [run] `uv run crates/rdm-bench/study/hygiene.py probe_notifications` passes
- ⬜ [static] Its consumers (`architecture_report`) can use the output as it is
**References**: [R01 Part 1, P6](../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — the question and what it decides; [R01 Part 2, "Probes"](../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — scratch code outside the workspace, own lock; `probes/notifications/README.md` — the scaffold's statement of the question

## Step 1: The probe program
**Goal**: A small program reports, per case, every event the OS notified against the changes made.
**Implementation Logic**:
Write `probes/notifications/src/main.rs`: it watches a directory with the `notify` crate (already declared by the scaffold in the probe's own manifest; an added dependency is a finding for the coordinator), applies one case with the real actor (a `git checkout` in a temporary repository for the bursts, `std::fs::rename` over an existing file, an in-place write of the same length, two edits inside one timestamp tick), waits a bounded settle time, and prints one Markdown row: host, case, files changed, paths reported, missed paths, whether a rescan or overflow event arrived. Each host builds in its own scratch target directory under the probe, removed afterwards.
**Deliverables**: `probes/notifications/src/main.rs`: fns `main`, `run_case`, `watch_until_settled`, enum `Case`
**Consistency Checks**: `cargo run --manifest-path probes/notifications/Cargo.toml --locked -- --case rename_over` (expected: PASS)
**Commit**: `chore(probes): watch the changes the store depends on`

## Step 2: Run on the three hosts and record
**Goal**: The table is filled for all three hosts, expectations first.
**Implementation Logic**:
Write the expected column from the platform documentation, then run the probe on the Mac, and over `ssh dlb2` and `ssh bic-msi` (copy the probe's sources with `scp`, build there in a scratch target, run, copy the output back, remove the scratch). The `rdm-probes` session supervises the remote runs. Record the table, the machine and filesystem of each host, and the paragraph on what option B's fallback must cover (writing-reports observation type).
**Deliverables**: `__reports__/rdm_read_path_efficiency/leaves/probe_notifications/01-report.md`: sections "Answer", "Results", "Fallback"
**Consistency Checks**: `python3 -c "import sys; rows=[l for l in open('__reports__/rdm_read_path_efficiency/leaves/probe_notifications/01-report.md') if l.startswith('|')]; sys.exit(1 if (len(rows)<3 or any(not c.strip() for r in rows for c in r.strip().strip('|').split('|'))) else 0)"` (expected: PASS)
**Commit**: `docs(reports): record the P6 change notification answer`

## Step 3: Delete the probe
**Goal**: Nothing of the probe stays but its answer.
**Implementation Logic**:
Delete `probes/notifications/src/`, its `Cargo.toml` and its lock (the hygiene dependency check covers only the root workspace, so `probes/**` may drop its own manifest); keep the README the scaffold wrote, with one line pointing at the report. Confirm on each host that its scratch directory is gone.
**Deliverables**: `probes/notifications/README.md`: the pointer to the report; `probes/notifications/src/main.rs`, `probes/notifications/Cargo.toml`, `probes/notifications/Cargo.lock`: deleted
**Consistency Checks**: `test ! -e probes/notifications/src/main.rs && test ! -e probes/notifications/Cargo.toml && grep -q 'probe_notifications' probes/notifications/README.md` (expected: PASS)
**Commit**: `chore(probes): delete the answered P6 probe`
