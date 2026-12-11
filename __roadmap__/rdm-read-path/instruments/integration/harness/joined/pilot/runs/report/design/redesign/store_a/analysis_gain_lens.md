# Gain per OS estimator

**Goal**: A ratio estimator for the gain per OS (baseline over redesign, per path and size), with its coverage measured on known truth, and a generated gain table
**Pre-conditions**:
- [ ] `store_read_setting` is merged
**Success Gates**:
- ⬜ [static] Design note `__reports__/rdm_read_path_efficiency/leaves/analysis_gain_lens/00-design.md` (what is reused, with its colgrep hits; the data layout; the hot path and its cost at 16 000 x 10x; the slot it fills in the read seam of `store_read_setting`; what is not built) has the coordinator's go before any code
- ⬜ [run] Known-truth run: planted ratios of 1x, 2x, 6x and 15x on simulated baseline and redesign datasets in the contract's shape, at the pilot's spread; the 95% interval covers each with its Monte Carlo error at 93% or more; the simulator shares no code with the estimator
- ⬜ [run] Mutants turn it red: resampling iterations instead of runs; pairing baseline and redesign runs by index, when they are independent; a dropped cell
- ⬜ [run] `gain_table` takes a named pair of manifests and writes one row per OS, path and size with the ratio and its interval, and the readout of the same-range lens (each OS's ratio against the best OS's interval)
- ⬜ [static] It reuses the one dataset loader (`load.py`) and the one bootstrap engine (`battery.py`), not copies
- ⬜ [run] `uv run crates/rdm-bench/study/hygiene.py analysis_gain_lens` passes
- ⬜ [static] Its consumers (`findings_redesign`, `architecture_v1`) can use the output as it is (attacked by a fresh verifier, who also does the sanity read: an existing equivalent of each new helper, leftovers in the diff, the hot path's measured cost at the largest cell)
**References**: [R08 Redesign as gated experiments](../../../../../../../../../../../../__reports__/rdm_read_path_efficiency/08-design_redesign_experiments_v0.md) — R07 section 8 (two lenses); Eliott's ruling of 2026-12-09; [R07 Architecture report v0](../../../../../../../../../../../../__reports__/rdm_read_path_efficiency/07-architecture_read_path_v0.md) — the direction; [Campaign README, Gotchas](../../../../../../../../../../../../__roadmap__/rdm-read-path/README.md) — the shared preamble (no leaf is alone), quoted in every brief; [Redesign README, Gotchas](../README.md) — the product-code charter

## Step 1: The estimator and its known truth
**Goal**: The second lens can fail.
**Implementation Logic**:
Add the ratio estimator to the analysis on the existing bootstrap engine, and a simulated pair for each planted ratio. Run the known-truth run and its mutants.
**Deliverables**: `crates/rdm-bench/analysis/rdm_analysis/`: the gain estimator and `gain_table`; `crates/rdm-bench/study/manifest.sim_gain_*.json`
**Consistency Checks**: `cd crates/rdm-bench/analysis && uv run pytest -q` (expected: PASS)
**Commit**: `feat(rdm-analysis): estimate the gain per OS`
