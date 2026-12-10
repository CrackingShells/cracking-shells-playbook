# In-place snapshot publish

**Goal**: A create, delete, move or rename made by the writer patches the shared snapshot in place instead of rebuilding it, so a structural write costs close to a content edit (amendment A7)
**Pre-conditions**:
- [ ] `store_e_snapshot` is merged into `feat/rdm-read-path`
**Success Gates**:
- ⬜ [static] Design note `__reports__/rdm_read_path_efficiency/leaves/store_e_incremental_publish/00-design.md` (what is reused from the light republish and the writer's incremental store, with colgrep hits; the node-array slack and shift; the gone mark on file records; the stamp and generation story; the per-write cost it aims at; what is not built) has the coordinator's go before any code
- ⬜ [run] The cached-equals-cold oracle passes for the snapshot setting on its create, delete, move and rename rows, extended by parameter; no new test suite, confirms deleted before commit
- ⬜ [run] The write cells `create` and `delete_subtree_10` under the snapshot setting at 16 000 x 10x, 3 runs per host on Mac, dlb2 and bic-msi, against notify; the Windows structural publish cost (+3.2 s today) is the figure to bring down, and every host's number is reported as measured
- ⬜ [run] In the same host window, the node read cells with 1 and 30 readers are rerun on Mac and bic-msi (the reruns E's fix rounds left: the Mac 30-reader scaling and the Windows runs excluded before the racy-signature fix)
- ⬜ [run] `cargo test --workspace --locked` passes; CI is green on the three OS
- ⬜ [run] `uv run crates/rdm-bench/study/hygiene.py store_e_incremental_publish` passes
- ⬜ [static] The coordinator's read of the diff at merge: no second copy of an existing helper, no leftovers, the snapshot module's seams kept
**References**: [Effort estimate](../../../../../../../../../../../../../../../__reports__/rdm_read_path_efficiency/leaves/store_e_snapshot/02-incremental_publish_estimate.md) — layout, missing pieces, recommended design; [E step 3 report](../../../../../../../../../../../../../../../__reports__/rdm_read_path_efficiency/leaves/store_e_snapshot/01-report.md) — section 3, writer cost; [E design note](../../../../../../../../../../../../../../../__reports__/rdm_read_path_efficiency/leaves/store_e_snapshot/00-design.md) — freshness tiers, sections 13 to 15; [Campaign README, Gotchas](../../../../../../../../../../../../../../../__roadmap__/rdm-read-path/README.md) — the shared preamble (no leaf is alone)

## Step 1: Design note
**Goal**: The in-place publish is designed on the existing seams before any code.
**Implementation Logic**:
Write the design note (gates) from the effort estimate. The writer path only: a reader that finds a shape change made by another process keeps the one-builder full publish, since it has no store to derive diagnostics from.
**Deliverables**: `__reports__/rdm_read_path_efficiency/leaves/store_e_incremental_publish/00-design.md`
**Consistency Checks**: `test -s __reports__/rdm_read_path_efficiency/leaves/store_e_incremental_publish/00-design.md` (expected: PASS)
**Commit**: `docs(reports): design the in-place snapshot publish`

## Step 2: Patch the snapshot on a structural write
**Goal**: The writer's create, delete, move and rename publish what changed and nothing more.
**Implementation Logic**:
Fill the `NeedFull` branches of the writer's publish with create, delete and patch paths that reuse the light republish's transaction and the writer store's incremental operations.
**Deliverables**: `crates/rdm-engine/src/snapshot/` (publish, txn, format), `crates/rdm-engine/tests/cache.rs`
**Consistency Checks**: `cargo test --workspace --locked` (expected: PASS)
**Commit**: `perf(rdm-engine): publish a structural write in place`

## Step 3: Measure on three hosts
**Goal**: The structural write cost is known on every OS, with the reruns E left.
**Implementation Logic**:
Run the write cells and the node read cells named in the gates, as a new run version; write the report.
**Deliverables**: `__reports__/rdm_read_path_efficiency/leaves/store_e_incremental_publish/01-report.md` and its `data/`
**Consistency Checks**: `uv run crates/rdm-bench/study/study_contract.py check` (expected: PASS)
**Commit**: `docs(reports): measure the in-place snapshot publish`
