# Snapshot probe

**Goal**: Bound option E (the shared snapshot) before any store code: a read-only memory-mapped snapshot of a 16 000 x 10x campaign, pages a multiple of the OS page size (the 64 KiB allocation granularity on Windows), 30 reader processes with no lock, and one writer that updates it page by page, on the Mac, dlb2 and bic-msi
**Pre-conditions**:
- [ ] Amendment A6 approved (2026-12-09)
- [ ] The baseline's 16 000 x 10x aged master is on each host (shipped for the baseline runs; its hash matches)
**Success Gates**:
- ⬜ [static] Design note `__reports__/rdm_read_path_efficiency/leaves/snapshot_probe/00-design.md` (what is reused, with its colgrep hits; the data layout; the hot path and its cost at 16 000 x 10x; the slot it fills in the read seam of `store_read_setting`; what is not built) has the coordinator's go before any code
- ⬜ [static] The design note names the snapshot's layout (page-aligned; fixed-size records or an offset table), how the writer publishes a page (copy-on-write page with a version stamp the reader checks before and after, or a double-buffered root), how a reader detects and retries a torn page, and the designs read for it (LMDB; Eliott's reference https://www.dgtlgrove.com/p/multi-core-by-default, related but not directly usable)
- ⬜ [run] Reads/s with 30 reader processes under continuous page writes, against the 300 reads/s line, with an interval over at least 3 runs, per host
- ⬜ [run] Total memory of the 30 readers (private pages summed, shared pages once) against the baseline's about 1 GB per handle (P4 rows), per host
- ⬜ [run] Zero torn reads over at least 10^6 reads under continuous writes per host; a planted torn write (the stamp check skipped) is detected in the same run
- ⬜ [run] The snapshot's build time from a campaign and the writer's cost per page update at 16 000 x 10x, per host
- ⬜ [static] The verdict against R08 section 3: option E is kept for `store_e_snapshot` or blocked (Eliott 2026-12-09: stop at the probe if it fails); the answer is recorded in the leaf report and the probe's code is deleted
- ⬜ [run] `uv run crates/rdm-bench/study/hygiene.py snapshot_probe` passes
- ⬜ [static] Its consumers (`store_e_snapshot`, `architecture_v1`) can use the output as it is (the coordinator's sanity read of the diff at merge: an existing equivalent of each new helper, leftovers, the hot path's cost)
**References**: [R08 Redesign as gated experiments](../../../../../../../../../../../__reports__/rdm_read_path_efficiency/08-design_redesign_experiments_v0.md) — R07 sections 3 and 9 (R5, R6); R08 section 3; [R07 Architecture report v0](../../../../../../../../../../../__reports__/rdm_read_path_efficiency/07-architecture_read_path_v0.md) — the direction; [Campaign README, Gotchas](../../../../../../../../../../../__roadmap__/rdm-read-path/README.md) — the shared preamble (no leaf is alone), quoted in every brief; [Redesign README, Gotchas](README.md) — the product-code charter

## Step 1: Design the probe
**Goal**: The probe tests the design E would ship, not an easier one.
**Implementation Logic**:
Write the design note named in the gates. The probe lives in `probes/snapshot/` with its own `[workspace]` and lock, and reads the master through `rdm-engine` as a path dependency, so nothing enters the root `Cargo.lock`.
**Deliverables**: `__reports__/rdm_read_path_efficiency/leaves/snapshot_probe/00-design.md`
**Consistency Checks**: `test -s __reports__/rdm_read_path_efficiency/leaves/snapshot_probe/00-design.md` (expected: PASS)
**Commit**: `docs(reports): design the snapshot probe`

## Step 2: Measure on three hosts
**Goal**: Throughput, memory and tearing are measured, not argued.
**Implementation Logic**:
Build in release per host, one host at a time with nothing else heavy on it. Record reads/s, memory and torn reads as a table per host, with the planted torn write as the probe's mutant. On Windows, map at the allocation granularity.
**Deliverables**: `__reports__/rdm_read_path_efficiency/leaves/snapshot_probe/01-report.md`: the table per host and the verdict
**Consistency Checks**: `test -s __reports__/rdm_read_path_efficiency/leaves/snapshot_probe/01-report.md` (expected: PASS)
**Commit**: `docs(reports): bound the shared snapshot on three hosts`

## Step 3: Delete the probe's code
**Goal**: A probe's answer stays; its code does not.
**Implementation Logic**:
Delete `probes/snapshot/` except a README that points to the report, and the target dirs it made on each host.
**Deliverables**: `probes/snapshot/README.md`
**Consistency Checks**: `test ! -e probes/snapshot/Cargo.toml` (expected: PASS)
**Commit**: `chore(probes): delete the snapshot probe's code`
