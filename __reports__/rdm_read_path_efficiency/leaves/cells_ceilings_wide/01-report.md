# Leaf report: `cells_ceilings_wide`

Branch `task/rdm-read-path-cells_ceilings_wide`, built from `feat/rdm-read-path` at 0d2b524 and rebased onto its tip e7b80a1 (the seams, cost-model and session_pos merges) at the end. Step 1 is 00c7597, Step 2 is 2efe260. The mutants and the numbers ran before the rebase, on the same `ceilings.rs` and `mod.rs` (then aa22610, tree-identical in the source files; a clippy fix of one test assertion was squashed into Step 1 afterwards).

## Windows API

Written before the code, from Microsoft's pages (fetched 2026-12-07), not from memory.

| item | value | page |
|:--|:--|:--|
| function | `BOOL GetFileInformationByName(PCWSTR FileName, FILE_INFO_BY_NAME_CLASS FileInformationClass, PVOID FileInfoBuffer, ULONG FileInfoBufferSize)`, kernel32, "without opening and returning a handle" | https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-getfileinformationbyname |
| info class | `FileStatBasicByNameInfo`. `FILE_INFO_BY_NAME_CLASS` lists `FileStatByNameInfo, FileStatLxByNameInfo, FileCaseSensitiveByNameInfo, FileStatBasicByNameInfo, MaximumFileInfoByNameClass` with no explicit values, so the value is the position: **3** | https://learn.microsoft.com/en-us/windows/win32/api/minwinbase/ne-minwinbase-file_info_by_name_class |
| buffer | `FILE_STAT_BASIC_INFORMATION`, 104 bytes, 8-aligned: `FileId, CreationTime, LastAccessTime, LastWriteTime, ChangeTime, AllocationSize, EndOfFile` (7 x `LARGE_INTEGER`), `FileAttributes, ReparseTag, NumberOfLinks, DeviceType, DeviceCharacteristics, Reserved` (6 x `ULONG`), `VolumeSerialNumber` (`LARGE_INTEGER`), `FileId128` (`FILE_ID_128`, 16 bytes). Times are 100 ns intervals since 1601. A compile-time assert holds the size to 104 | https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntifs/ns-ntifs-file_stat_basic_information |
| minimum | Windows 11 24H2, build 26100 | same page |
| Cargo features | none beyond the coordinator's `Win32_Foundation` and `Win32_System_LibraryLoader` (`GetModuleHandleW`, `GetProcAddress`); nothing to add to `Cargo.toml` | |

The cell resolves the function once (`OnceLock`) from kernel32. The build check reads the build number from `RtlGetVersion` in ntdll, resolved the same way, because `GetVersionEx` reports a manifest-dependent version. Below 26100 the cell answers `Unsupported: GetFileInformationByName needs Windows 11 24H2 (build 26100) or later; this host is build N`; a missing export answers `Unsupported: kernel32 on build N does not export GetFileInformationByName`. A failed call on a file is an error, not a skip. `size` is `EndOfFile`, `mtime` is `LastWriteTime`, as `Fs::stat` reads them.

## What was built

Six cells in `ceilings.rs`, rows in `PATHS`. All six are in the registry on every host (the registry names equal the distinct paths of `cells_expected.csv`); a cell that cannot run on a host answers `Unsupported` with its reason, and `cells_expected.csv` asks each host only for the cells it can run.

- A metadata cell is one `walk_*` generic over a `Visit` callback. The timed iteration uses `Sink` (`black_box` of every file's directory, name, size, mtime). `prepare` runs the same walk into `Collect` and holds it to: every file of the three record directories visited once (set equality against `read_dir`, and the count of the campaign's shape), and (size, mtime in ns) equal to `Fs::stat` for each file. The timed and the checked code are one function.
- `ceiling_list_with_meta`: `read_dir` + `DirEntry::metadata()` of each entry. `ceiling_list_bulk_attr` (macOS): `getattrlistbulk`, one call per 128 KiB buffer, name + type + mtime + data length. `ceiling_list_statx_loop` (Linux): `statx` relative to the directory fd, one call per file. `ceiling_list_statx_uring` (Linux, feature `uring`): the same calls, 128 per submission; the ring is built in `prepare`, a kernel that refuses io_uring or lacks the statx opcode answers `Unsupported`. `ceiling_stat_by_name` (Windows): as above, names from `read_dir`, then one call per path.
- `ceiling_decode_value_mimalloc`: runs `decode_value` itself; `prepare` holds its records to `typed_node`'s. `#[global_allocator]` is declared in `ceilings.rs` under `feature = "mimalloc"`, so the second binary needs no change to `main.rs`. Without the feature the cell is `Unsupported`.
- The cells call the OS below `CountingFs`, as the compute ceilings do: their signature is zero counted calls (`no_calls`).

## Mutants

Each mutant is a temporary patch of `ceilings.rs` on top of the committed cells (aa22610 before the rebase; tree clean before and after), run against `cargo test -p rdm-bench --features profile --test ceilings_wide --locked`; every one fails, and `prepare` names the cause.

| mutant | commit | failing tests | `prepare`'s message |
|:--|:--|:--|:--|
| `list_with_meta` lists names only (size 0, mtime 0) | aa22610 | `listing_metadata_agrees_with_fs_stat`, `each_wide_ceiling_runs_and_checks_its_output` | `reads size 0, mtime 0 ns; Fs::stat says size 138, mtime 1700000411123457748 ns` |
| `list_bulk_attr` reports size 0, mtime 0 | aa22610 | same two | same shape |
| `list_with_meta` visits one directory of three | aa22610 | same two | `visited 2500 of the 2507 files` (odd campaign); `160 of the 2080` (generated) |
| `list_bulk_attr` visits one directory of three | aa22610 | same two | `visited 2500 of the 2507 files`; `160 of the 2080` |
| a constant (size 4096, a fixed mtime) in `list_bulk_attr`, standing in for the by-name constant | aa22610 | same two | `reads size 4096, mtime 1700000000000000000 ns; Fs::stat says size 138 ...` |
| `ceiling_decode_value_mimalloc` without the feature still reports (its `Unsupported` replaced by `prepare_bytes`) | aa22610 | `each_wide_ceiling_runs_and_checks_its_output` ("must be unsupported here", with a kept row's fields) | |

Not run: the by-name constant on the real `ceiling_stat_by_name`, and every Windows and Linux cell. They exist here only as code that compiles for their targets (below). The constant mutant above has the same fault in a cell that runs on this host. The pilot should run `listing_metadata_agrees_with_fs_stat` and `stat_by_name_agrees_with_fs_stat` on bic-msi and on dlb2 and mutate `walk_stat_by_name` to a constant once.

### Mutants of the registry, table and dictionary guards (coordinator's follow-up)

Applied as temporary patches on top of the follow-up commit's tree, then reverted. Tests are in `tests/cells.rs`; `the_dictionary_enumerates_every_path_and_ceiling_mode` is new.

| mutant | failing test |
|:--|:--|
| dictionary without any of the six new `path` values (the tree as it stood, before the edit) | `the_dictionary_enumerates_every_path_and_ceiling_mode` |
| dictionary `path` without `ceiling_stat_by_name` | same |
| dictionary `ceiling_mode` without `decode_value_mimalloc` | same |
| count literal left at 45 | `registry_names_equal_cells_expected` (left 51, right 45) |
| `UNSUPPORTED` table without `ceiling_stat_by_name` | `signature_of_every_cell_holds_on_a_small_campaign` (`ceiling_stat_by_name: signature differs`) |

The table is now `unsupported_here()`, built from `cfg!` (OS and the `profile`, `uring`, `mimalloc` features); each needle is what the cell's `Unsupported` reason says (`Windows only`, `macOS only`, `Linux only`, `io_uring`, `mimalloc`, `profile`). On a Linux host with `uring` whose kernel refuses io_uring the cell is `Unsupported` but not in the table, and the test would flag it; that is a real fault for the signature test, since `check_coverage.py` also counts it as one.
`study_contract.py check crates/rdm-bench/study/manifest.json` prints `RESULT=OK`. The manifest's evolution log (`manifest.json`) has no entry for the dictionary edit; that file is not in this leaf's globs.

## First numbers (Mac)

Host: this Mac (Apple Silicon, macOS 26.x, APFS), release build with `--features profile` (and `profile,mimalloc` for the allocator binary), campaign 1.6k aged (1 600 nodes, 3 200 comments, 16 000 amendments: 20 800 files, `generate --nodes 1600 --history 10`), `cell --campaign` on the master, k = 10, warm-up 2, n = 3 per cell, run order shuffled. **Load average (1 min) was 9.7 to 10.6 during these runs**: other sessions were building and generating on the host (the ruling: load is a covariate, not a gate). The first value of each row is the median of three medians.

| cell | files per iteration | median of 3 (ms) | runs (ms) | ns per file |
|:--|--:|--:|:--|--:|
| `ceiling_list_only` | 20 800 (3 dirs) | 12.51 | 12.36, 12.51, 12.53 | 602 |
| `ceiling_list_stat_nodes` | 1 600 (nodes only) | 2.553 | 2.529, 2.553, 2.666 | 1 595 |
| `ceiling_list_with_meta` | 20 800 | 84.8 | 82.6, 84.8, 111.7 | 4 077 |
| `ceiling_list_bulk_attr` | 20 800 | 25.6 | 24.4, 25.6, 30.0 | 1 232 |

| decode of 1 000 node files | median of 3 (ms) | runs (ms) | µs per record |
|:--|--:|:--|--:|
| `ceiling_decode_value`, system allocator | 17.79 | 17.72, 17.79, 17.95 | 17.8 |
| `ceiling_decode_value_mimalloc` | 11.03 | 11.02, 11.03, 11.14 | 11.0 |
| `ceiling_decode_value` in the mimalloc binary (control) | 11.03 | 10.94, 11.03, 11.07 | 11.0 |

Gains, none dropped:
- mimalloc in decode: 6.8 µs per record saved, 38 percent, a factor of 1.61. The control shows the whole gain is the allocator, since the same cell in the same binary falls to the same time.
- `getattrlistbulk` against `DirEntry::metadata()`: 2 845 ns per file saved, 70 percent (3.3x). At 208 000 files that is 0.59 s of 0.85 s.
- `getattrlistbulk` against stat by path as `ceiling_list_stat_nodes` makes it (different file set, nodes only): 363 ns per file, 23 percent less (1 232 against 1 595). Listing alone, `ceiling_list_only`, costs 602 ns per file, so bulk metadata adds 630 ns per file to a listing; `DirEntry::metadata()` adds 3 475.
- Open point, not diagnosed: `ceiling_list_with_meta` (4 077 ns per file) is slower per file than `ceiling_list_stat_nodes` (1 595), although both end in one path-based syscall per file on this host. Candidates: the amendments directory (16 000 of the 20 800 files) against nodes alone, and the per-entry path build and `file_name` allocation. At load 10 this is one measurement; the cells are in the grid at 1.6k and 16k so the pilot's run settles it.

Hot loop at 16k x 10x (208 000 files): linear in files. From the Mac numbers: `list_with_meta` about 0.85 s, `bulk_attr` about 0.26 s per iteration; nothing superlinear in any cell (`statx_uring` sorts nothing and holds one directory's names, 128 slots of `statx`). The Windows and Linux numbers come from the pilot's run of these cells; this report does not claim whether the filter stack on bic-msi sees `GetFileInformationByName`: the cell measures it and the number says.

## Reused

`CountingFs`, `Fs::stat`, `read::shape_of`, `read::RECORD_DIRS`, `prepare_lists`, `prepare_bytes`, `decode_value`, `typed_node`, `black_box`, `wrong_state`, `no_step`, `no_calls`, `ceiling_row` and the `Action` table of the D ceilings. The harness helpers of `tests/cells.rs` (`Home`, `bench`, `key_values`, the CSV reader) are copied into `tests/ceilings_wide.rs` because a test crate cannot include another's helpers; `cells.rs` is not mine to edit.

## Cross-compilation

`cargo clippy -p rdm-bench --bins --locked -- -D warnings` is clean on aarch64-apple-darwin (default features, `profile`, `profile,mimalloc`), `x86_64-unknown-linux-gnu` (default, and `uring,profile`) and `x86_64-pc-windows-msvc` (default and `profile`); the target std is installed. `--features mimalloc` cannot be built for Linux from this Mac (`libmimalloc-sys` needs `x86_64-linux-gnu-gcc`); that code path is the same on every OS. Nothing ran on Windows or Linux.

## Findings

1. **(Fixed in the follow-up, see Mutants.) `tests/cells.rs` broke on the new rows.** `registry_names_equal_cells_expected` fails only at its hard-coded `assert_eq!(distinct.len(), 45)` (line 427; the set equality of names holds; the count is now 51). `signature_of_every_cell_holds_on_a_small_campaign` fails for `ceiling_stat_by_name`, `ceiling_list_statx_loop`, `ceiling_list_statx_uring` and `ceiling_decode_value_mimalloc`: its `UNSUPPORTED` table knows only `ceiling_digest`, and these cells are `Unsupported` on this host by design. `bench_sessions` (which owns `cells.rs`) should change the 45 to 51 and make the table platform- and feature-aware. The leaf's gate `registry_names_equal_cells_expected` cannot pass until then.
2. **The planted values lack the new paths (not my files).** `simulate.py` raises `KeyError: planted values have no slope for ['ceiling_decode_value_mimalloc', ...]` for every dataset built from `cells_expected.csv`; `planted.json` and `_CEILINGS` in `simulate.py` (`analysis_load_sensitivity`) need the six paths (and `test_simulate.py`, `test_battery.py` fail at collection until then: 48 passed, 1 error in the analysis suite). `test_figures.py` builds its simulated dataset from the grid without the six wide paths, so the figures mark them `no data`; that is its truthful state until the simulator plants them.
3. **(Fixed in the follow-up.) `dictionary.json` had no value for the new rows.** `path` and `ceiling_mode` are enumerated; the six paths and modes (`list_with_meta`, `stat_by_name`, `list_bulk_attr`, `list_statx_loop`, `list_statx_uring`, `decode_value_mimalloc`) must be added by whoever owns `dictionary*.json` (`bench_sessions`) before a dataset with these rows is validated.
4. **Grid.** The rows I added are at 1.6k and 16k aged (history 10) for each host, plus `ceiling_list_stat_nodes` and `ceiling_decode_value` at 1.6k aged for every host so the wide cells have a baseline at the size where bic-msi stops. `check_coverage.py` counts an `Unsupported` row as a fault: `dlb2` and `ubuntu` need a binary with `--features uring` for `ceiling_list_statx_uring`, and every host needs the mimalloc binary for `ceiling_decode_value_mimalloc`; a kernel that refuses io_uring makes the cell fail the coverage check unless `--allow-unsupported` names it.
5. **Figures.** `plot_option_ceilings` titled every panel "16k nodes" and drew one panel per history; with 1.6k rows it would have mixed sizes in one panel. It now draws one panel per (size, history) (`test_ceiling_panels_hold_one_size_each`).
6. `ceiling_stat_by_name` lists names with `read_dir` inside the iteration (as `ceiling_list_stat_nodes` does) and stats three directories, not the nodes alone; compare per file, not per iteration.
