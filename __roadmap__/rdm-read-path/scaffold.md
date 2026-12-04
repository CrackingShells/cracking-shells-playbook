# Scaffold: freeze the shared interfaces

**Goal**: Every file two level-1 leaves would both touch exists in its final shape, so the eight instrument leaves after it change disjoint files and never conflict.
**Pre-conditions**:
- [ ] `feat/rdm-read-path` is at 8a0abbd plus the roadmap commit, and `cargo test --workspace --locked` passes on it
**Success Gates**:
- ⬜ [run] `cargo test --workspace --locked` and `cargo test -p rdm-engine --features profile --locked` pass
- ⬜ [run] `cargo +1.88 check --workspace --locked` passes
- ⬜ [run] `cargo clippy --workspace --all-targets --locked -- -D warnings` passes, and again with `--features rdm-bench/profile`
- ⬜ [run] `uv run crates/rdm-bench/study/check_default_build.py` passes (G1), and was seen red against a mutant in which `rdm-bench` depends on `rdm-engine` with `features = ["profile"]`
- ⬜ [run] `uv run <designing-tests>/scripts/study_contract.py check crates/rdm-bench/study/manifest.json` prints `RESULT=OK` on the sample dataset (`<designing-tests>` is the designing-tests skill's base directory)
- ⬜ [run] `uv run crates/rdm-bench/study/test_hygiene.py` passes: a clean diff passes `hygiene.py`, and each of its four mutants (an unused function, a file outside the leaf's globs, an added dependency, a stray `scratch.py`) turns it red
- ⬜ [run] `uv run crates/rdm-bench/study/hygiene.py --check-ownership` passes: the globs of `owned_paths.toml` are pairwise disjoint within each level, and every leaf of `__roadmap__/rdm-read-path/` has an entry
- ⬜ [static] The coordinator has reviewed the frozen interfaces below as an integration duty before level 1 is dispatched
**References**: [R01 Part 3, "Interfaces frozen by scaffold" and "Sane work"](../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — the list this leaf implements; [R01 Part 2, feature map](../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — the profiler's public names; `crates/rdm-engine/src/fs.rs` — the `Fs` trait and the `RecordingFs<F>` wrapper shape

## Step 1: Profiler stub and the engine's profile feature
**Goal**: The profiler's public surface and the engine's span wrapper exist, so `profiler_crate`, `engine_spans` and `bench_cells` can each build against them in parallel.
**Implementation Logic**:
1. Add `crates/stichotrope-rs` (package `stichotrope-rs`, lib `stichotrope`, `publish = false`, workspace edition, MSRV and license, no dependencies), with the full public surface of R01's feature map and no-op bodies: macros `block!(track, "name")`, `block!(track, "name", bytes = expr)` and `function!(track)` that bind a `Guard` to a hidden named variable; `Guard::add_bytes`; `take() -> ProfilerResults`, `reset()`, `set_name`, `set_track_name`, `set_track_enabled`; `const TRACKS: usize = 8`, `const BLOCKS: usize = 1024` with compile-time asserts that they fit `u8` and `u16`; `ProfilerResults { name, wall_ns, tracks, blocks }`, `ProfileTrack`, `ProfileBlock { track, name, file, line, hits, inclusive_ns, exclusive_ns, min_ns, max_ns, bytes }` with `ProfileBlock::mb_per_s` (bytes over inclusive seconds, the one place MB/s is computed); `write_csv` with Stichotrope's nine columns first, then `Exclusive Time (ns), Bytes, File, Line`. Field names and units (ns) are frozen here; bodies are `profiler_crate`'s. The README credits CppProfiler (MIT) and Stichotrope (AGPL-3.0).
2. In `rdm-engine`, add `profile = ["dep:stichotrope-rs"]` and the optional dependency. Add `src/span.rs` with a crate-internal `span!` macro and track constants `CALL = 0`, `IO = 1`, `COMPUTE = 2`: with `profile` on it expands to `stichotrope::block!`; with it off it yields a zero-sized `NoSpan` whose `add_bytes` is empty, so call sites compile unchanged. Place no span site: that is `engine_spans`.
3. Write `crates/rdm-bench/study/check_default_build.py` (G1, a PEP 723 script with no dependencies): `cargo tree -p rdm-engine -e normal` lists no `stichotrope-rs`, and lists it with `--features profile`; `cargo tree -p stichotrope-rs -e normal` lists no dependency; exit code only. See it red against the mutant in the gate, then remove the mutant.
**Deliverables**: `crates/stichotrope-rs/Cargo.toml`; `crates/stichotrope-rs/src/lib.rs`: macros `block`, `function`, type `Guard`, fns `take`, `reset`, `set_name`, `set_track_name`, `set_track_enabled`, `write_csv`, consts `TRACKS`, `BLOCKS`, types `ProfilerResults`, `ProfileTrack`, `ProfileBlock`, method `ProfileBlock::mb_per_s`; `crates/stichotrope-rs/README.md`; `crates/rdm-engine/Cargo.toml`: feature `profile`; `crates/rdm-engine/src/span.rs`: macro `span`, type `NoSpan`, consts `CALL`, `IO`, `COMPUTE`; `crates/rdm-bench/study/check_default_build.py`
**Consistency Checks**: `cargo test -p rdm-engine --features profile --locked` (expected: PASS)
**Commit**: `build(workspace): add the stichotrope-rs stub and the engine's profile feature`

## Step 2: The bench crate's layout
**Goal**: `rdm-bench` has its final dependencies and one file per later leaf, each already called from `main.rs`.
**Implementation Logic**:
1. Add `crates/rdm-bench` (`publish = false`, a binary) depending on `rdm-engine` (no features), `rdm-schema`, and the platform crates for per-run page faults and the load gate: `libc` on Unix (`getrusage`, `getloadavg`) and `windows-sys` on Windows (features `Win32_System_ProcessStatus` and `Win32_System_Threading`, for `GetProcessMemoryInfo` and `GetSystemTimes`), both at versions that build on 1.88. The bench is the only thing the hosts run, so it needs nothing else installed there. Its own feature `profile = ["rdm-engine/profile", "dep:stichotrope-rs"]`, off by default.
2. Lay out the modules, each with its signatures and a body that returns an error naming the owning leaf: `generator.rs` (`Spec { nodes, history, seed }`, `Meta`, `generate(&Spec, dest: &Path) -> io::Result<Meta>`, `master_path(&Spec) -> PathBuf`; owner `bench_generator`); `countingfs.rs` (`CountingFs<F: Fs = RealFs>` wrapping an inner `Fs` the way `RecordingFs<F>` does, counting and timing every method, with `snapshot() -> SyscallCounts`; owner `bench_cells`); `cells/mod.rs` (trait `Cell` with `name`, `prepare`, `iterate` and `signature() -> SyscallCounts`, and `registry() -> Vec<Box<dyn Cell>>`; owner `bench_cells`); `csv.rs` (writers for `runs.csv`, `stages.csv` and `throughput.csv` with the frozen headers of step 3; owner `bench_cells`); `matrix.rs` (`run_matrix`: randomized cell order, the load gate, the run copy that keeps mtimes; owner `bench_cells`); `main.rs` (subcommands `generate`, `cell` and `matrix`, with host, cell filter, run id and output dir).
3. Regenerate `Cargo.lock` once and commit it. After this step no leaf adds a dependency without the coordinator.
**Deliverables**: `crates/rdm-bench/Cargo.toml`: feature `profile`; `crates/rdm-bench/src/main.rs`: fn `main`; `crates/rdm-bench/src/generator.rs`: types `Spec`, `Meta`, fns `generate`, `master_path`; `crates/rdm-bench/src/countingfs.rs`: types `CountingFs`, `SyscallCounts`, fn `snapshot`; `crates/rdm-bench/src/cells/mod.rs`: trait `Cell`, fn `registry`; `crates/rdm-bench/src/csv.rs`: fns `write_runs`, `write_stages`, `write_throughput`; `crates/rdm-bench/src/matrix.rs`: fn `run_matrix`; `Cargo.lock`
**Consistency Checks**: `cargo build -p rdm-bench --locked && cargo build -p rdm-bench --features profile --locked` (expected: PASS)
**Commit**: `build(rdm-bench): lay out the bench crate`

## Step 3: The study contract and the analysis project
**Goal**: The data contract and the analysis project's shape are fixed, so the harness and the analysis can be written in parallel against them.
**Implementation Logic**:
1. Write the manifest and data dictionary under `crates/rdm-bench/study/` against `<designing-tests>/assets/study-contract.schema.json`: datasets `runs`, `stages`, `throughput` (unit `run_id`, cluster `cluster_id`), every column of R01 Part 1 and Part 2 ("Columns of runs.csv") with its unit and missing codes, `origin` in `simulated-null`, `simulated-effect`, `pilot`, `real`; the simulated datasets pre-declared by id and path so `analysis_simulator` never edits the manifest; and the evolution log with its first entry (the C ruling, 0× becoming 1×). Add one tiny conforming `sample` dataset and run `check` until `RESULT=OK`.
2. Write `cells_expected.csv` (host or OS × size × history × path × build profile, from R01 Part 1's cells) and a stub `check_coverage.py` that exits non-zero with "not implemented: bench_cells".
3. Add the analysis project `crates/rdm-bench/analysis/` (`pyproject.toml` with numpy, scipy and matplotlib, and pytest in its dev group; `uv.lock`) and the package `rdm_analysis/` with empty modules `load.py` (owner `analysis_battery`), `battery.py` (`analysis_battery`), `simulate.py` (`analysis_simulator`) and `figures.py` (`analysis_figures`).
**Deliverables**: `crates/rdm-bench/study/manifest.json`; `crates/rdm-bench/study/dictionary.json`; `crates/rdm-bench/study/data/sample/` (one row per dataset); `crates/rdm-bench/study/cells_expected.csv`; `crates/rdm-bench/study/check_coverage.py`; `crates/rdm-bench/analysis/pyproject.toml`; `crates/rdm-bench/analysis/uv.lock`; `crates/rdm-bench/analysis/rdm_analysis/__init__.py`, `load.py`, `battery.py`, `simulate.py`, `figures.py`
**Consistency Checks**: `uv run <designing-tests>/scripts/study_contract.py check crates/rdm-bench/study/manifest.json` (expected: PASS)
**Commit**: `test(rdm-bench): freeze the study contract`

## Step 4: The hygiene gate and leaf ownership
**Goal**: Every later leaf can prove mechanically that its diff stays in its own files, adds no dependency and leaves nothing behind.
**Implementation Logic**:
1. Write `owned_paths.toml`: for each leaf of `__roadmap__/rdm-read-path/`, its level and the globs of the files it may change, read from that leaf's Deliverables; every leaf also owns `__reports__/rdm_read_path_efficiency/leaves/<leaf>/**`, and each session group its `sessions/<group>.md`. Write the test first: `hygiene.py --check-ownership` fails on two overlapping globs in one level and on a leaf missing an entry.
2. Write `hygiene.py <leaf>` (PEP 723, standard library only) with the checks of R01 "Sane work": changed paths against `feat/rdm-read-path` within the leaf's globs; the root workspace's `Cargo.lock` and every `Cargo.toml` under it unchanged (`probes/**` has its own workspaces and is exempt); `cargo clippy --workspace --all-targets --locked -- -D warnings` with and without `--features rdm-bench/profile`; no added `#[allow(dead_code)]`, `#[allow(unused`, `todo!(`, `unimplemented!(`, `dbg!(`, `TODO`, `FIXME` in added lines (the scaffold's own stubs predate every leaf, so only added lines count); `uvx ruff check --select F` on changed `.py` files; no added file matching `*_old*`, `*_v[0-9]*`, `*backup*`, `scratch*`, `tmp*`, `*.orig` outside `__reports__/**` (whose round-versioned names end in `_vN`). Exit code only, each failure naming its check.
3. Write `test_hygiene.py`, which builds a throwaway git repository per case and asserts that the clean case passes and each mutant fails on the check it targets.
**Deliverables**: `crates/rdm-bench/study/owned_paths.toml`; `crates/rdm-bench/study/hygiene.py`: fns `check_ownership`, `check_leaf`; `crates/rdm-bench/study/test_hygiene.py`
**Consistency Checks**: `uv run crates/rdm-bench/study/test_hygiene.py` (expected: PASS)
**Commit**: `chore(rdm-bench): add the hygiene gate and leaf ownership`

## Step 5: Housekeeping and CI
**Goal**: Scratch never reaches git, the probes cannot touch the root lock, and CI already runs G1, G2 and the bench dispatch input.
**Implementation Logic**:
1. `.gitignore`: bench scratch, masters, run copies and `crates/rdm-bench/study/data/simulated/`.
2. `probes/amendment_rewrites/` (scripts only) and `probes/notifications/` (its own `Cargo.toml` with `[workspace]`, so `notify` lives in its own lock), each with a README stating its question and that its code is deleted once answered.
3. `rust.yml`: a `bench` boolean dispatch input and a skeleton `bench` job that runs only on that input (its body is `run_ci`'s); in the `test` matrix, a step running `cargo test -p rdm-engine --features profile --locked` (G2 on three OS, green now because no span site exists yet); in `lint`, `uv run crates/rdm-bench/study/check_default_build.py` (G1) and clippy with `--features rdm-bench/profile`.
**Deliverables**: `.gitignore`; `probes/amendment_rewrites/README.md`; `probes/notifications/Cargo.toml`, `probes/notifications/README.md`; `.github/workflows/rust.yml`: input `bench`, job `bench`, steps G1 and G2
**Consistency Checks**: `cargo metadata --no-deps --format-version 1 | python3 -c "import json,sys; m=json.load(sys.stdin); sys.exit(any('probes' in p['manifest_path'] for p in m['packages']))"` (expected: PASS)
**Commit**: `ci(rust): run G1 and G2 and add the bench dispatch input`
