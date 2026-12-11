# architecture_report: leaf report

Deliverable: `__reports__/rdm_read_path_efficiency/07-architecture_read_path_v0.md` (draft, approval pending Eliott; the Step 3 gate is not touched).

## Commits
- 10b98543 `docs(reports): choose the read path redesign from the baseline`
- 0eddc470 `docs(reports): tie each recommendation to a findings row`

## Recommendation in five lines
1. A (stat of node files + listing of three directories, history by name with a guard; listing metadata on Windows) is the floor: derived 5.4x to 14.5x, not flat.
2. B on top of A, conditional: its P3 cell times a map lookup, not a read, so it has no ceiling; shares bound it at 17x to 33x.
3. E bounded by a probe first; it moves the check to one publisher and does not remove it.
4. D does not clear 2x on any path (1.3x at most, Linux cold open); held until a P1 rerun after A and B.
5. Reverse index after a change (35 to 39%) and plan application in batches (36 to 49%) are uncovered by every option.

## Findings
- `ceilings.rs` `no_revalidate` reports time per lookup after an ordinary read: confirms F6/O07 as a cell defect (source read, no run).
- `ceilings.rs` `list_stat_nodes` lists only the node directory, so it cannot alone be option A's ceiling (it would miss new amendments); the report uses list_only + list_stat_nodes (conservative sum).
- The new `late_reads` column changes the dictionary: risk to dataset swappability, handled by an empty baseline value through the coordinator.
- The battery has no ratio estimator, so the gain-per-OS lens needs one (leaf `analysis_gain_lens`).
- Not established: the size and build time of a snapshot; Windows shares at 16 000 nodes; B's measured ceiling; the Linux fix for notifications.
- No spec defect found.

## Numbers not from findings rows
~1 GB per handle (run_mac report, K3); 42.9 s Windows warm read (run_bicmsi finding 3); all sums, ratios, 173 us per stat, x10 extrapolations and Amdahl bounds are derived with formulas shown in the report.

## Gates (evidence)
- [run] citations: Step 2 check exits 0 (69 distinct ids, none missing).
- [static] recommendations cite P1/P3 rows; D marked below 2x; no stage under 10% named as a target.
- [static] E: bounded/unbounded tables and probe `snapshot_probe` (section 3, 8).
- [static] plain-language section 1 with every id and letter named in words.
- [static] two lenses (sections 6, 8); architecture-type sections, diagrams, contracts, risk register, no code.
- [static] closing evidence and leaves listed (section 8).
- [behavioral] Eliott's approval: NOT ticked; header reads "approval: pending".
- [run] hygiene: see below.
