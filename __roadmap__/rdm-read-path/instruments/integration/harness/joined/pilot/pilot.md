# Pilot (P7)

**Goal**: Answer P7 (the spread between runs, the timer resolution per host, the time to generate 16k nodes × 10× history) and run the three controls on all three hosts, tag the release build that freezes the harness, and propose the run count n, which Eliott agrees. **[gate: n]**
**Pre-conditions**:
- [ ] `seams` is merged and its verifier's verdict is in `__reports__/rdm_read_path_efficiency/leaves/seams/`
- [ ] Eliott has answered the Phase 0 asks: rustup on dlb2 (stable and 1.88) and `.cargo\bin` on bic-msi's ssh PATH; nothing is installed or changed on a host without that answer
- [ ] The harness level is merged (`harness/` and `harness/joined/`, amendment A2): the sessions matrix, the sharded generator, the cost model and the wide ceilings. The pilot's tag freezes that harness, not the one the pilot started on
- [ ] Nothing of ours builds or generates on a host while its controls run. The host's load is recorded, not waited for (Eliott, 2026-12-07)
**Success Gates**:
- ⬜ [run] The controls pass on each of the Mac, dlb2 and bic-msi: the planted 50 µs per `stat` is recovered as +50 µs × files in the stat stage within 5%; the profile-off build against the profile-on build on the same cell differs by 3% or less in wall time; exclusive times sum to the wall time within 5%. Checked by `uv run crates/rdm-bench/study/seams.py --data crates/rdm-bench/study/data/pilot/<host>` with the data copied back from the host
- ⬜ [run] `uv run crates/rdm-bench/study/seams.py --data crates/rdm-bench/study/data/pilot/<host>` passes for each host (the seams re-run on pilot data, which `seams` could not do), and `uv run <designing-tests>/scripts/study_contract.py check crates/rdm-bench/study/data/pilot/manifest.json` (written by this leaf, declaring its datasets with the shared dictionaries) prints `RESULT=OK`
- ⬜ [run] `git tag --list rdm-bench-pilot` lists the tag, and on each host the release binary built from the tag sits at a path named by its SHA (`<release dir>/../rdm-bench-<sha>-<profile>`), verified by `ls` over ssh; the SHA is the one `runs.csv` records
- ⬜ [static] The run-to-run spread (with its upper confidence limit), the timer resolution per host, the open + close cost per host in ns (the Mac's from `seams`, the two remote hosts' measured here), the time to generate 16k × 10× on the Mac and to ship and unpack it on each host, and the sampling-profiler cross-check (`sample`, `perf`, WPR) are in `__reports__/rdm_read_path_efficiency/leaves/pilot/01-report.md`, with the CI decision on the 16k × 10× cell
- ⬜ [static] `crates/rdm-bench/study/manifest.json` records the spread, the proposed n and the minimum detectable effect (from `sizing.size_runs` and `sizing.min_detectable_slope`, on the spread's upper limit, never the observed effect), and Eliott's agreement with his name and the date, as evolution-log entries
- ⬜ [run] `uv run crates/rdm-bench/study/hygiene.py pilot` passes
- ⬜ [static] Its consumers (every run) can use the output as it is
**References**: [R01 Part 1, P7 and "Sample size and budget"](../../../../../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — what the pilot answers and how n is sized; [R01 Part 1, Controls](../../../../../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — the three controls; [R01 Part 3, Bottlenecks](../../../../../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — the tag freezes the code, runs start at n = 10 without waiting for the answer on n

## Step 1: Build on each host and run the controls
**Goal**: The harness builds and its controls pass on all three hosts.
**Implementation Logic**:
On the Mac build the release binary (both profiles) into a dedicated target directory in the scratchpad. On dlb2 and bic-msi, send the sources with `git archive` over ssh, build both profiles into `~/rdm-bench-target` and `%USERPROFILE%\rdm-bench-target`, and copy each binary to a path named by its SHA. Run the control cells (load and CPU share recorded on every row, order randomized, no gate), copy the output back into `crates/rdm-bench/study/data/pilot/<host>/`, and check them. A control that fails is a finding about the harness, reported to the coordinator; nothing in `crates/` is patched here.
**Deliverables**: `crates/rdm-bench/study/data/pilot/mac/`, `dlb2/`, `bicmsi/`: `runs.csv`, `stages.csv`, `throughput.csv` of the control cells
**Consistency Checks**: `uv run crates/rdm-bench/study/seams.py --data crates/rdm-bench/study/data/pilot/mac` (expected: PASS)
**Commit**: `chore(rdm-bench): record the pilot controls on the three hosts`

## Step 2: Spread, timer resolution, generation time
**Goal**: P7's three measurements exist on every host.
**Implementation Logic**:
On each host, run one warm-read cell at 1.6k and 16k aged, 10 runs each, to get the run-to-run spread of the per-run medians (and its upper confidence limit); measure the timer's smallest step; generate the ten masters once on the Mac with `rdm-bench generate` (sharded) and record the wall time, CPU time and size of the 16k × 10× master; `pack` them, and on dlb2 and bic-msi `unpack`, verify and make the working copy, recording the real time of each against the runtime table's assumed 4 min 9 s (dlb2) and 26 min 26 s (bic-msi) for the 16k aged master; run `host_probe.py` on both hosts and hand its µs per file to `cost_model`; run the wide ceilings at 1.6k aged once on each host and compare them with the Windows probe (`02-findings_windows_file_cost_v0.md`): a disagreement beyond 2× is a finding. Measure open + close on the two remote hosts. Record bic-msi's antivirus state as CrowdStrike Falcon active with Defender real-time protection off. Cross-check one cell with the platform's sampling profiler. Write the numbers in the leaf report (writing-reports findings type, P7 labelled exploratory).
**Deliverables**: `crates/rdm-bench/study/data/pilot/<host>/`: the spread cells' `runs.csv` rows; `__reports__/rdm_read_path_efficiency/leaves/pilot/01-report.md`: sections "Spread", "Timer resolution", "Generation time", "Open and close cost", "Sampling cross-check"
**Consistency Checks**: `uv run <designing-tests>/scripts/study_contract.py check crates/rdm-bench/study/manifest.json` (expected: PASS)
**Commit**: `docs(reports): record the pilot spread, timers and generation time`

## Step 3: Propose n, record, tag
**Goal**: The code is frozen under a tag and the proposed n is recorded, so the runs can start at n = 10.
**Implementation Logic**:
Compute n and the minimum detectable slope with `sizing.size_runs` and `sizing.min_detectable_slope` from the spread's upper confidence limit, with the sensitivity curve. Record spread, proposed n, minimum detectable effect and the CI decision on 16k × 10× as evolution-log entries in the manifest (the pilot's spread is what `analysis_truth` needs). After the commit, tag it: `git tag rdm-bench-pilot`. The tag is local; pushing it needs Eliott's word, and `run_ci` needs it pushed.
**Deliverables**: `crates/rdm-bench/study/manifest.json`: evolution-log entries `pilot_spread`, `proposed_n`, `minimum_detectable_effect`, `ci_16k_cell`; git tag `rdm-bench-pilot`
**Consistency Checks**: `uv run <designing-tests>/scripts/study_contract.py check crates/rdm-bench/study/manifest.json && git rev-parse --verify rdm-bench-pilot` (expected: PASS)
**Commit**: `chore(rdm-bench): propose the run count and freeze the harness`

## Step 4: Eliott's agreement
**Goal**: The gate on n is closed with a name.
**Implementation Logic**:
Show Eliott the spread, n, the minimum detectable slope and the sensitivity curve. Record his answer, with his name and the date, as an evolution-log entry. If he changes n, the runs already collected at n = 10 stay and the further runs are added; the tag is not moved, because the manifest's log is not harness code.
**Deliverables**: `crates/rdm-bench/study/manifest.json`: evolution-log entry `n_agreed`
**Consistency Checks**: `uv run <designing-tests>/scripts/study_contract.py check crates/rdm-bench/study/manifest.json && git diff --quiet rdm-bench-pilot HEAD -- crates/rdm-bench/src crates/rdm-engine crates/stichotrope-rs Cargo.lock` (expected: PASS)
**Commit**: `chore(rdm-bench): record the agreed run count`
