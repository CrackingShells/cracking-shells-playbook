# Probe P5: amendment rewrites

**Goal**: Answer P5, "does any real actor rewrite an existing amendment or comment file under the same name?", with a table of actor against the SHA-256 of every such file before and after, so the architecture report knows whether I10 may narrow to checking append-only records by name (option A). The probe's code is deleted once the answer is recorded. **[verifier]** A fresh verifier attacks the actor list (R01 verifier table, plus the sanity line).
**Pre-conditions**:
- [ ] `scaffold` is merged into `feat/rdm-read-path`, so `probes/amendment_rewrites/` and its README exist
- [ ] `bench_generator` is merged (this leaf sits at level 2 for that reason), so `rdm-bench generate` writes the campaign the actors run on
**Success Gates**:
- ✅ [run] The results table in `__reports__/rdm_read_path_efficiency/leaves/probe_amendment_rewrites/01-report.md` has one row per actor with the SHA-256 of every amendment and comment file before and after, and no empty cell: `python3 -c` over the table exits 0 (the command of Step 2)
- ✅ [static] The actors tried are git merge, rebase, cherry-pick, checkout, stash (push and pop), conflict resolution and a hand edit, each run by the real tool on a temporary repository holding a store-written campaign, never on the worktree
- ✅ [static] The report states the answer in one line (a real actor rewrites an existing record under its name, or none does, and under which condition), and what it decides for I10 and option A
- ✅ [static] The probe's code is deleted in the last step: `probes/amendment_rewrites/` holds only its README, and the scratchpad holds no leftover repository
- ✅ [static] A verifier attacks the actors P5 missed: `core.autocrlf`, revert, `reset --hard`, restore, rerere, `merge -X`, `.gitattributes` filters, formatters; each one it names is added as a row and rerun before the verdict (R01 verifier table, plus the sanity line) (28 rows added and rerun, every count matched; formatters are covered by the indent and value-changing filter rows, prettier itself not run because it is not installed and was not downloaded, and Dropbox, iCloud, submodule and subtree are marked not run with their reasons)
- ✅ [run] `uv run crates/rdm-bench/study/hygiene.py probe_amendment_rewrites` passes
- ✅ [static] Its consumers (`architecture_report`, the findings report) can use the output as it is
**References**: [R01 Part 1, P5](../../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — the question and what it decides; `probes/amendment_rewrites/README.md` — the scaffold's statement of the question and the deletion rule; [R03 Store design](../../../../__design__/rdm/store.md) — the invariants I4 and I10 the answer bears on

## Step 1: The probe script and its run
**Goal**: Every actor is run on a store-written campaign and every record's hash is taken before and after.
**Implementation Logic**:
Write `probes/amendment_rewrites/probe.py` (PEP 723, standard library plus `git` through `subprocess`): in the scratchpad, build a campaign through the store (`rdm-bench generate`, aged), commit it to a temporary repository, and for each actor create the situation that actor acts on (two branches that both append amendments and comments to the same nodes for merge, rebase and cherry-pick; a branch switch for checkout; stash push and pop over a dirty tree; a conflicting edit resolved the way a person resolves it; a hand edit of one record), then record the SHA-256 of every file under `amendments/` and `comments/` before and after, per actor. The probe prints the table as Markdown. It is a probe: it carries no assertions and is not part of any suite.
**Deliverables**: `probes/amendment_rewrites/probe.py`: fns `build_campaign`, `run_actor`, `hash_records`, `main`
**Consistency Checks**: `uv run probes/amendment_rewrites/probe.py --help` (expected: PASS)
**Commit**: `chore(probes): run the amendment rewrite actors`

## Step 2: Record the answer
**Goal**: The table and the one-line answer are on record where the architecture report finds them.
**Implementation Logic**:
Run the probe and paste its table into `01-report.md` (writing-reports observation type), with the machine, git version and the one-line answer. Rerun for each actor the verifier adds and extend the table until it returns its verdict.
**Deliverables**: `__reports__/rdm_read_path_efficiency/leaves/probe_amendment_rewrites/01-report.md`: sections "Answer", "Results", "Actors added by the verifier"
**Consistency Checks**: `python3 -c "import sys; rows=[l for l in open('__reports__/rdm_read_path_efficiency/leaves/probe_amendment_rewrites/01-report.md') if l.startswith('|')]; sys.exit(1 if (len(rows)<3 or any(not c.strip() for r in rows for c in r.strip().strip('|').split('|'))) else 0)"` (expected: PASS)
**Commit**: `docs(reports): record the P5 amendment rewrite answer`

## Step 3: Delete the probe
**Goal**: Nothing of the probe stays but its answer.
**Implementation Logic**:
Delete `probe.py`. Leave the README the scaffold wrote, which already says the code is deleted once answered, and add one line pointing at the report.
**Deliverables**: `probes/amendment_rewrites/README.md`: the pointer to the report; `probes/amendment_rewrites/probe.py`: deleted
**Consistency Checks**: `test ! -e probes/amendment_rewrites/probe.py && grep -q 'probe_amendment_rewrites' probes/amendment_rewrites/README.md` (expected: PASS)
**Commit**: `chore(probes): delete the answered P5 probe`
