# analysis_battery: design note (Step 1)

Settles R01's question: **one bootstrap engine, `battery.cluster_bootstrap`, serves SQ1, SQ2, SQ3 and the stage shares; resamples are never looped in Python.** Consumers: `analysis_truth` (G7, 1 000 simulations, mutants), `analysis_figures`, `findings_report`'s regenerate script, and the redesign's rerun. numpy only in the engine (`scipy` is declared but not needed: the sizing quantile uses stdlib `statistics.NormalDist`).

## 1. What exists and is reused

| Found (colgrep, worktree-scoped) | Use |
|:--|:--|
| `rdm_analysis/{load,battery}.py` empty modules; no bootstrap, loader or statistic anywhere in `crates/rdm-bench` or the package | nothing to reuse: written once here; `sizing.py` is new, `simulate.py` stays disjoint (G7) |
| `study/dictionary*.json`, `manifest.json` (ids `runs`, `stages`, `throughput`), `study_contract.py check` = `RESULT=OK` on the sample | the schema the loader types columns from (units, `missing_codes`, `allowed_values`); the only validator, never reimplemented |
| `src/csv.rs` `RUNS_HEADER` (38), `STAGES_HEADER` (13), `THROUGHPUT_HEADER` (4), test `headers_equal_the_dictionaries` | the loader reads columns by dictionary name, never by position |
| `study/cells_expected.csv` (1 068 cells: host, nodes, history, path, build_profile) | the pre-specified cell list `run_battery` must cover (no silent drop) |
| `pyproject.toml`: `numpy, scipy, matplotlib`; `dev = [pytest]`; `uv.lock` pins pytest 9.2.0 | unchanged (not owned) |

## 2. Data layout (one loader)

`Dataset` (frozen dataclass): `runs: dict[str, ndarray]` kept rows only, keyed by dictionary name (numbers `float64` with NA to `nan`, strings `<U`); `stages`, `series` (same, or `None`); `cluster: int64[n]` dense id of `(cell, cluster_id)` per kept row; `attrition: dict[str, ndarray]` (one row per cell x reason: `host, path, nodes, history, build_profile, reason, n_excluded, n_kept`); `origin`, `dataset_id`. `from_columns` is the only constructor; `load_dataset` reads the CSVs into raw string columns and calls it, so the two are equal by construction. Grouping into cells is one `np.lexsort`, not a row loop. Rows leave the arrays when `excluded == 1`, or `excluded == 0` and `signature_ok == 0` (reason `signature`, R01: the signature gates the timings); both stay in `attrition`. A kept latency row with NA `median_ns`, or `reads_per_s` differing from `reads_completed / window_ns` by over 1e-6 relative, raises: never dropped silently.

## 3. Hot path and measured cost

`cluster_bootstrap` pads the cell's values to `P[K, m_max(, d)]` (NaN fill), draws **one** `B x K` matrix `idx = offset + floor(U * size)` (`U = rng.random((b,K))`; slot j draws from the clusters of its stratum, so "within each size" is the same code as a plain cell), gathers `P[idx]` and applies the statistic by array operations (median = row sort + take at `(cnt-1)//2`, `cnt//2` of the non-NaN count; slope = 5 stratum medians, then the closed form `(log m - mean) . xc / xc.xc`). Linear statistics (stage shares: ratio of sums) use `counts=True`: the engine turns `idx` into a `B x K` count matrix (one `bincount`) and hands the statistic `counts @ cluster_totals`, with no gather. Chunking on `b` (not on resamples) when the gather exceeds `max_bytes = 64 MB`; the loop is over chunks, each fully vectorised.

Measured on this Mac (numpy 2.4.2, one core, prototype in the scratchpad, B = 10 000), then extrapolated with the cell counts of `cells_expected.csv`:

| Call | Shape | Time | Matrix memory |
|:--|:--|--:|--:|
| `slope_ci`, host cell | 5 sizes x 10 clusters = 50 slots, m = 1 | 8.8 ms | idx 4.0 MB |
| `slope_ci`, CI cell | 5 x 3 dispatches, m = 3 | 7.1 ms | gather 3.6 MB |
| `median_ci` / `throughput_bound` | 10 clusters (3 x 3 on CI) | 1.2 ms | < 1 MB |
| `stage_shares`, `counts=True` | 10 runs x 41 columns (gather version: 10.6 ms, 33 MB) | 1.6 ms | counts 0.8 MB |
| Python overhead per call (pad, call) | | 22 us | |
| rng draw alone, `B x 50` (`random` 3.3 ms, `integers` 4.0 ms) | | 3.3 ms | |

Real cell counts: confirmatory slopes 36 (SQ1 `single_node_read`; SQ2 `warm_read_nochange`, `write_replace_process`; x 2 histories x 6 hosts, 7 groups with Windows' second `run_location`), each with 5 sizes (180 size-cells); 420 latency size-cells over the 7 latency paths (`build_profile = off`); 24 SQ3 cells (`conc_threads_t30`, `conc_procs_p30` x w0/w1, 16k x 10, x 6 hosts); 216 share cells at 16k. **One dataset, everything: about 1.4 s at B = 10 000** (36 x 8.8 + 444 x 1.2 + 216 x 1.6 ms, plus 24 exploratory slopes 0.2 s); 0.3 s at B = 2 000. The cell loop is at most about 700 engine calls, 15 ms of Python overhead; each call is vectorised over B. **G7, 1 000 simulations: about 23 min at B = 10 000 (one core), 5 min at B = 2 000.** An upper bound: a simulated dataset need not carry every host. CSV parse (measured): 0.56 s per 200k `stages.csv` rows (about 33k per host, 0.1 s); `from_columns` itself is measured in Step 2. The campaign's 16k x 10x size does not enter the cost: the engine sees per-run summaries (at most 10 rows per cell); that size costs the generator, not the analysis.

## 4. Frozen names and signatures

`Estimate(point, lo, hi, level, n_clusters, n_rows, labels, detail)` (frozen; `point/lo/hi` are `float` or `ndarray`). Enums `Outcome` = SUPPORT / EVIDENCE_AGAINST / INCONCLUSIVE; `Pattern` = SUPPORT / EVIDENCE_AGAINST / INCONCLUSIVE / FLEET_LIMITED_BY_HANDLE. `rng` is always an explicit `np.random.Generator`.

| Name | Signature -> return |
|:--|:--|
| `load.load_dataset` | `(manifest: str \| Path, dataset_id: str = "runs") -> Dataset` (loads the manifest's sibling `stages`, `throughput` too) |
| `load.from_columns` | `(tables: Mapping[str, Mapping[str, Sequence]], dictionaries: Mapping[str, Mapping]) -> Dataset` (keys `runs`, optional `stages`, `throughput`; what `simulate.py` emits) |
| `battery.cluster_bootstrap` | `(values: ndarray, cluster_index: ndarray[int], statistic: Callable, B: int, rng: Generator, *, stratum: ndarray[int] \| None = None, counts: bool = False, max_bytes: int = 64_000_000) -> ndarray` shape `(B, ...)` |
| `battery.median_ci` | `(values, cluster_index, *, level=0.95, B=10_000, rng) -> Estimate` (median of per-run medians, percentile) |
| `battery.slope_ci` | `(values, cluster_index, stratum, x, *, level=0.90, B=10_000, rng) -> Estimate` (`x` = log files per stratum; `detail["medians"]` per size) |
| `battery.throughput_bound` | `(values, cluster_index, *, alpha=0.05, B=10_000, rng) -> Estimate` (`lo` = lower and `hi` = upper one-sided 1-alpha bound; `level = 1 - 2*alpha`) |
| `battery.stage_shares` | `(excl: ndarray[n, S], wall: ndarray[n], cluster_index, labels, *, level=0.95, B=10_000, rng) -> Estimate` (arrays of S+1 incl. `unattributed`; `detail["closure_gap"]`) |
| `battery.classify` | `(est: Estimate, line: float, direction: "below" \| "above") -> Outcome`; `battery.pattern_of(rows) -> Pattern` (named here, the table's last step) |
| `battery.run_battery` | `(ds: Dataset, *, lines=LINES, B=10_000, seed=0, expected=None) -> BatteryResult` (`.rows`, `.pattern` per host and `"all"`, `.attrition`, `.to_columns() -> dict[str, ndarray]`) |
| `sizing.size_runs` | `(spread_ucl: float, expected: float, line: float, *, kind="slope", x=None, level=0.90, fraction=0.10) -> int` |
| `sizing.min_detectable_slope` | `(n: int, spread_ucl: float, *, x=None, line=0.1, level=0.90, power=0.80) -> float` |
| `sizing.sensitivity_curve` | `(spread_ucls: Sequence[float], ns: Sequence[int], *, x=None, line=0.1, level=0.90, power=0.80) -> dict[str, ndarray]` |

`run_battery` seeds each cell from `SeedSequence(seed).spawn` indexed by the cell's sorted key, so results do not depend on cell order. `expected=None` reads `cells_expected.csv`, keeps the hosts present in the dataset, and returns a row for every expected SQ cell; a cell with no kept run gets `n_clusters = 0` and `INCONCLUSIVE`, never a skip (G7's dropped-cell mutant). `one_engine` checks that `rng.random/integers/choice` appear only inside `cluster_bootstrap`.

## 5. What is not built

No Python loop over resamples; no per-cell loop beyond the engine call; no BCa (coverage of the median CI at K = 10 measured 0.944 normal, 0.939 t3 noise, so the 93% trigger is not met); no second loader; no new dependency; no pandas; no scratch CSV. The engine never touches the manifest or the contract: `check` stays the only validator.

## 6. Settled

1. **SQ3 evidence against.** Upper bound = the one-sided 95% **upper** bound (`q95`) of the same bootstrap distribution; support = lower bound `q05 >= 300`; against = `q95 < 300`. Together `[q05, q95]` is the 90% interval, the same object SQ1/SQ2 read, so one `level = 0.90`, one set of draws, and support and against cannot both hold. A 97.5% two-sided bound would hold one side to a stricter level than the other.
2. **pytest.** Stale premise: the scaffold added `[dependency-groups] dev = ["pytest"]` and locks it, and `uv run --project` installs the dev group, so `--with pytest` is redundant. The gate commands keep it (harmless). No `pyproject.toml` edit.
3. **Cluster unit.** The resampled unit is `cluster_id` within one cell (an independent stratum per size, as R01 says). On a host `cluster_id == run_id` (each run its own cluster); on CI it is the dispatch, shared by that dispatch's runs in the cell. The global index is dense over `(cell, cluster_id)`. Independent strata ignore a dispatch effect shared across sizes, which makes slope intervals wider, not narrower.
4. **`classify`.** Per cell, from the interval: SQ1/SQ2 (`below`, line 0.1): SUPPORT if `hi < 0.1`, EVIDENCE_AGAINST if `lo > 0.1`, else INCONCLUSIVE. SQ3 (`above`, line 300): SUPPORT if `lo >= 300`, AGAINST if `hi < 300` (the boundary follows H1 as written). `pattern_of`, per host and overall: all cells SUPPORT gives SUPPORT; SQ1 and SQ2 all SUPPORT with an SQ3 cell AGAINST gives FLEET_LIMITED_BY_HANDLE; any other AGAINST gives EVIDENCE_AGAINST; otherwise INCONCLUSIVE (never a pass).
5. **Rows kept out.** `excluded == 1` and signature failures are removed in `from_columns` (the one place; G7's "excluded left in" mutant lives there) and counted in `attrition`. SQ selection is by an explicit path whitelist, `build_profile == "off"`, and `ceiling_mode == "none"`; shares use `build_profile == "on"`. **`warmup` is not a row marker**: it is a per-run count of discarded iterations, already out of `median_ns`; the loader checks `k > 0` and no filter is built for it.
6. **Contract edits** (none touches a column name or the evolution log's claims): **none made, two proposed** to the coordinator (`csv.rs`'s header test is coupled): E1 `dictionary.json` `cluster_id` description: "on a host equal to `run_id`; on CI the dispatch id, shared by its runs within a cell", because the battery asserts it. E2 `dictionary.stages.json`: say which column carries the `unattributed` time (the loader reads `inclusive_ns`, `exclusive_ns` being NA for non-spans; confirm with `bench_cells`). If accepted, each is a manifest evolution-log entry (stage "before any data").

## Findings (spec and contract defects; reported, not built around)

- **CI's 3 dispatches give K = 3 clusters and the cluster bootstrap undercovers (measured).** Median CI at nominal 95%, 1 000 simulations, between-dispatch sd 0.10, within-run sd 0.15: K = 3 x 3 covers **0.735** (normal) and **0.759** (t3); K = 10 x 1 covers 0.944 and 0.939. BCa does not fix three clusters. Decision for the coordinator before the CI runs: more dispatches of fewer runs each (about 9 x 1, same 9 runs), or CI cells read as exploratory; G7 gets a CI-shaped (K = 3, m = 3) scenario either way.
- The spec calls `ceiling_mode`/`warmup` "rows"; `warmup` is a count (point 5).
- `cells_expected.csv`'s key has no `run_location`/`av_state`: Windows CI's two Defender passes collapse into one expected cell (a `bench_cells` / `check_coverage.py` matter; the battery groups by `run_location`).
- The manifest's `unit` is `run_id` on every dataset (needed for `compare` to call them swappable), which overstates independence on CI; the battery reads `cluster_id`, not `unit`.
- SQ3's confirmatory cells are unnamed in R01 (`t30` one handle, `p30` own handles, `w0`/`w1`): default here is all four per host, the strictest reading; the coordinator may narrow it. `power = 0.80` in `min_detectable_slope` is an assumption to be agreed with Eliott (R01 fixes the half-width target only).
