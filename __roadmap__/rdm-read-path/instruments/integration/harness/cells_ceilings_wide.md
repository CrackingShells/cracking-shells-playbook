# Cells: the wide P3 ceilings

**Goal**: Six new P3 ceiling cells measure what each OS could gain from cheaper metadata, and what the allocator gains in decode, so that the architecture report weighs them as numbers: Windows metadata by path three ways (std stat, `GetFileInformationByName`, `DirEntry` metadata from the listing), macOS `getattrlistbulk`, Linux `statx` (a plain loop as control, io_uring batched as the variant), and decode under mimalloc against the system allocator. These are measurements for the architecture report, not engine changes. Eliott, 2026-12-07: no gain is dismissed as small.
**Pre-conditions**:
- [x] [M] `cells_ceilings` is merged (the two D ceilings exist)
- [x] [M] The coordinator has added to `crates/rdm-bench/Cargo.toml` an optional `mimalloc` dependency behind a feature `mimalloc`, an optional `io-uring` dependency (Linux only) behind a feature `uring`, and the `windows-sys` features the Windows cell needs, and `Cargo.lock` is regenerated once: `cargo tree -p rdm-bench --features mimalloc --locked` lists `mimalloc`. Cargo.toml belongs to no leaf. Coordinator, 2026-12-07: no `windows-sys` release binds `GetFileInformationByName` (0.61.2 and 0.101.0 searched), so the cell resolves it at run time with `GetModuleHandleW(kernel32)` + `GetProcAddress` (features `Win32_Foundation` and `Win32_System_LibraryLoader`, added) and declares `FILE_INFO_BY_NAME_CLASS` and `FILE_STAT_BASIC_INFORMATION` itself, from Microsoft's docs; a missing export is its `Unsupported`, and the build-number check stays
- [ ] [N] The Windows API was confirmed from the windows-sys docs before code (Step 1), not from memory
**Success Gates**:
- ⬜ [static] The Windows cell's exact call is written in the leaf report before the code, with the docs page it came from: the info class, the struct and the `windows-sys` feature of `GetFileInformationByName` (Windows 11 24H2 or later, build 26100 or later; bic-msi runs 26H2, build 26300). The cell answers `Unsupported` with a stated reason on an older build, and the check is of the build number, not of the OS name
- ⬜ [run] `cargo test -p rdm-bench --features profile --test ceilings_wide --locked` passes (a new test file, so that `tests/cells.rs` stays the sibling leaves' file). For each new cell: it runs on a small aged campaign and writes a kept row (or an `Unsupported` excluded row with its reason on a host that lacks the API); in `prepare` it checks its own output against the work it claims, as the D ceilings do: every file of the three record directories was visited, and the (size, mtime in ns) it read equals `Fs::stat`'s for the same file; the `mimalloc` cell's decoded records equal `ceiling_decode_value`'s
- ⬜ [run] Each test seen red against a plausible mutant, in `__reports__/rdm_read_path_efficiency/leaves/cells_ceilings_wide/01-report.md` (mutant, commit, failing test): a cell that lists names only and never reads the metadata; a cell that visits one directory of three; a by-name cell that returns a constant; the mimalloc cell built without the feature still reporting a row
- ⬜ [run] `cargo test -p rdm-bench --test cells --locked registry_names_equal_cells_expected` passes with the new rows in `crates/rdm-bench/study/cells_expected.csv`, and `uv run crates/rdm-bench/study/check_coverage.py` passes on a small matrix that includes the cells that exist on the host. *Coordinator, 2026-12-07:* the leaf also owns `tests/cells.rs` and `dictionary*.json` for this: the registry test's count literal (45 → 51), its `UNSUPPORTED` table for the cells a host cannot run (so `signature_of_every_cell_holds_on_a_small_campaign` passes), and the `path` and `ceiling_mode` enumerations of the dictionary; `cargo test -p rdm-bench --test cells --locked` passes whole, with and without `--features profile`
- ⬜ [run] `uv run --project crates/rdm-bench/analysis --with pytest pytest crates/rdm-bench/analysis/tests/test_figures.py` passes with `figures.TODAY` extended: the metadata ceilings are drawn against `warm_read_nochange`, the mimalloc ceiling against `ceiling_decode_value`
- ⬜ [static] The report gives, on the Mac at 1.6k aged (profile-on, release), ns per file of each Mac cell and of `ceiling_list_stat_nodes`, and µs per record of the decode pair, each gain with its size and none dropped as small; the Windows and Linux numbers come from the pilot's run of these cells on the hosts. The report does not claim whether the filter stack (CrowdStrike Falcon on bic-msi) sees `GetFileInformationByName`: the cell measures it and the number says
- ⬜ [run] `uv run crates/rdm-bench/study/hygiene.py cells_ceilings_wide` passes
- ⬜ [static] Its consumers (`bench_sessions`' ceiling group, `cost_model`, `pilot`, the runs, `architecture_report` weighing listing-based revalidation and single-node revalidation) can use the output as it is
**References**: [R02 Windows file cost findings](../../../../../__reports__/rdm_read_path_efficiency/02-findings_windows_file_cost_v0.md) — the probe: `stat_by_path` 235 µs against `list_with_meta` 1.2 µs per file on bic-msi, decode 40.7 against 22.0 µs under mimalloc, and Eliott's two decisions; [R01 Part 1, P3](../../../../../__reports__/rdm_read_path_efficiency/01-measurement_plan_v0.md) — the ceilings and `ceiling_mode`; `crates/rdm-bench/src/cells/ceilings.rs` — the sample, `black_box` and byte accounting to reuse

**The cells.** Names are rows of `cells_expected.csv`; each host gets the rows it can run.

| cell | what one iteration does | hosts |
|:--|:--|:--|
| `ceiling_list_with_meta` | `read_dir` of the three record directories plus `DirEntry::metadata()` of every entry (on Windows the enumeration already returns size and times, no extra syscall; on Unix one `lstat` each) | all |
| `ceiling_stat_by_name` | `GetFileInformationByName` for every file, by path, no handle opened | Windows, build 26100 or later |
| `ceiling_list_bulk_attr` | `getattrlistbulk` per directory: names, size, mtime in one call per buffer | macOS |
| `ceiling_list_statx_loop` | `statx` relative to the directory fd, one call per file (the control) | Linux |
| `ceiling_list_statx_uring` | the same `statx` calls batched through io_uring; `Unsupported` where the kernel refuses it | Linux, feature `uring` |
| `ceiling_decode_value_mimalloc` | the `Value` decode of `ceiling_decode_value` in a binary built with `--features mimalloc` | all |

On Windows the three-way comparison the study needs is `ceiling_list_stat_nodes` (today: std `metadata` by path, which opens a handle with `CreateFileW` and falls back to `FindFirstFileExW` only on a sharing or access error, as `sys/fs/windows.rs` does in Rust 1.99), `ceiling_stat_by_name`, and `ceiling_list_with_meta`. `ceiling_stat_by_name` matters for single-node revalidation, where listing a whole directory is wasteful.

**Hot loop at 16k × 10× (208 000 files).** One iteration visits every file once. Measured per file on the pilot's probe: bic-msi stat by path 235 µs (49 s at 208k, 36 s measured in a warm read), `DirEntry` metadata 1.2 µs (0.25 s); Mac and dlb2 about 1 µs each way (0.2 to 0.8 s). At the probe sizes of the role grid (1.6k and 16k aged, n = 3, profile-on) the cells add under a minute per run on the Mac and dlb2; on bic-msi the probes stop at 1.6k aged (20 800 files: 4.9 s by path, 25 ms from the listing). `cost_model` puts them in the table as A rows. Nothing here is superlinear.

**The allocator cell needs a second binary.** A global allocator is process-wide, so `ceiling_decode_value_mimalloc` cannot be timed beside the system-allocator cell in one build. The cell answers `Unsupported` unless the binary was built with the feature; `bench_sessions` runs it on the binary named by `matrix --bin-mimalloc`. The row stays `build_profile = on`; the allocator is in the cell's name, so no column is added.

## Step 1: Confirm the Windows API and write the cells with their tests
**Goal**: Every new cell measures its claimed work on a small campaign, held to its own output check.
**Implementation Logic**:
First read the `windows-sys` docs for `GetFileInformationByName` and write into the report's first section the info class, the struct it fills, and the Cargo feature; hand the feature to the coordinator if it is missing from `Cargo.toml` (a finding, not an edit). Then write `tests/ceilings_wide.rs` red, and the cells in `ceilings.rs`, reusing the sample, `black_box` and byte accounting of the D ceilings. Platform code sits behind `cfg(target_os)`; a cell that cannot exist on a host has no row for it in `cells_expected.csv`, so no host is asked for it. Each cell asserts in `prepare` that it visited every file and that its (size, mtime) agree with `Fs::stat`.
**Deliverables**: `crates/rdm-bench/src/cells/ceilings.rs`: fns `list_with_meta`, `stat_by_name` (cfg windows), `list_bulk_attr` (cfg macos), `statx_loop` and `statx_uring` (cfg linux), `decode_value_mimalloc`; `crates/rdm-bench/src/cells/mod.rs`: the `PATHS` rows and `Ceiling` variants of the six cells; `crates/rdm-bench/tests/ceilings_wide.rs`: tests `each_wide_ceiling_runs_and_checks_its_output`, `stat_by_name_agrees_with_fs_stat`, `listing_metadata_agrees_with_fs_stat`
**Consistency Checks**: `cargo test -p rdm-bench --features profile --test ceilings_wide --locked` (expected: PASS)
**Commit**: `feat(rdm-bench): measure listing, by-name, bulk and batched metadata and the allocator in decode`

## Step 2: Grid and figures
**Goal**: The cells are in the expected grid and drawn against today's path.
**Implementation Logic**:
Add the rows of the cells to `cells_expected.csv` for each host that can run them, at the P3 sizes (1.6k and 16k aged; `bench_sessions` later rewrites the grid from the role rule and keeps every `ceiling_` row). Extend `figures.TODAY` and its test.
**Deliverables**: `crates/rdm-bench/study/cells_expected.csv`: the new rows; `crates/rdm-bench/analysis/rdm_analysis/figures.py`: `TODAY` entries; `crates/rdm-bench/analysis/tests/test_figures.py`: test `wide_ceilings_have_a_today_path`
**Consistency Checks**: `cargo test -p rdm-bench --test cells --locked registry_names_equal_cells_expected && uv run --project crates/rdm-bench/analysis --with pytest pytest crates/rdm-bench/analysis/tests/test_figures.py` (expected: PASS)
**Commit**: `test(rdm-bench): put the wide ceilings in the grid and the figures`

## Step 3: Mutants and report
**Goal**: The evidence is on record.
**Implementation Logic**:
Apply each mutant of the third gate as a temporary patch, record the failing test, revert. Run the cells once on the Mac at 1.6k aged and write `01-report.md`: the Windows API confirmation, the mutant table, first numbers with gain sizes, what was reused.
**Deliverables**: `__reports__/rdm_read_path_efficiency/leaves/cells_ceilings_wide/01-report.md`: sections "Windows API", "Mutants", "First numbers (Mac)", "Reused", "Findings"
**Consistency Checks**: `test -s __reports__/rdm_read_path_efficiency/leaves/cells_ceilings_wide/01-report.md` (expected: PASS)
**Commit**: `docs(reports): record the wide ceilings' mutants and first numbers`
