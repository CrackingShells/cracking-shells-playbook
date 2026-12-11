# run_dlb2: the full matrix on dlb2

---
type: findings
topic: rdm_read_path_efficiency/leaves/run_dlb2
date: 2026-12-08
version: v0
key-metric: dlb2 matrix, 825 rows, 813 kept, 12 excluded as attrition; wall 1h13 against 38 min projected (plus a 16 s follow-up)
decision-required: none (the uring and mimalloc ceilings were measured in a follow-up, see Follow-up)
---

Data: `crates/rdm-bench/study/data/real/dlb2/{runs,stages,throughput}.csv` (origin `real`, `harness_sha` a719dac9a040 on every row), raw logs in `.../dlb2/logs/`, manifest `.../dlb2/manifest.json`.

## Build and binaries

- Tag `rdm-bench-pilot` = `a719dac9a040`; `git diff --quiet rdm-bench-pilot HEAD -- crates/rdm-bench/src crates/rdm-engine crates/stichotrope-rs Cargo.lock` passes.
- Binaries (built before this leaf, not rebuilt): `/home/user1/rdm-bench-a719dac9a040-on` (profile on) and `-off`; `version` prints `harness_sha=a719dac9a040`. Release target `~/rdm-bench-target` (165 MB), source `~/rdm-bench-src` (24 MB). `RDM_BENCH_RUSTC` = rustc 1.100.1 (20ddd0171 2026-11-25).
- Masters: all ten were already in `~/rdm-bench-home/masters` (shipped for the pilot, `.shipped` markers; `master_hash` of every row equals the master's `.hash`).
- Run: `~/rdm-run/run.sh` (copy in `logs/run.sh`), detached with `setsid nohup`, pid 262530. Per matrix: `matrix --host dlb2 --origin real --filesystem ext4 --av-state na --run-id {on,off} --out out_{on,off}`; no `--window-s`, no `--accept-projection`, default budget (1 h per matrix). The profile-on matrix (P1 to P3, P2 writes, controls, ceilings) ran first, then the profile-off matrix (battery, SQ, P4). The two outputs were concatenated by header (on then off) into the three CSVs; no row was edited. `out_on` and `out_off` were removed after the merge.

## Host

Ubuntu 24.04.2, kernel 7.0.0-42-generic, ext4 (`/dev/sda2`, 879 GB, 4% used), i9-10940X (28 logical CPUs), no antivirus (`av_state` na). Load at start 0.00; load at the end 12.7 (1 min) on the host's `uptime` right after the off matrix, which ends in the concurrency cells (30 reader threads); `load_avg_1m` of the 801 kept rows: min 0.08, median 2.39, max 25.8 (the high values are the concurrent cells' own readers). Load is a recorded covariate; nothing waited for it. Start 2026-12-08 14:38:39, end 15:51:28 (JST).

| matrix | cells / runs | projected | actual | ratio | failures |
|:--|:--|:--|:--|:--|:--|
| on | 81 / 256 | 7 min | 11 min 24 s | 1.61 | 0 |
| off | 47 / 557 | 31 min | 1 h 01 | 1.93 | 0 |

The off matrix by family (projected, actual): read 353 s, 362 s; write 289 s, 333 s; control 11.6 s, 13.0 s; **concurrency 1239 s, 2916 s (2.35x)**. The model is right for read, write and control and misses on the concurrency cells.

## Attrition

801 rows kept, 12 excluded. Attrition by reason:

| cell | build | n | reason | rows |
|:--|:--|:--|:--|:--|
| `ceiling_decode_value_mimalloc` (1600 and 16000 x 10) | on | 3 each | `allocator` | 6 |
| `ceiling_list_statx_uring` (1600 and 16000 x 10) | on | 3 each | `unsupported: ... io_uring: Linux, built with the uring feature` | 6 |

No row was excluded for signature mismatch, `copy_dirty` or the gate (the matrix has none). Nothing was rerun, because these four cells cannot run on the tagged `on` binary: the `uring` and `mimalloc` builds of the tag do not exist (the only ones on the host, `~/rdm-bench-d5ce18a82035-{uring,mimalloc}`, are of the old harness and are not used).

## Checks

| check | result |
|:--|:--|
| `check_coverage.py --host dlb2 --data .../real/dlb2` | **fails with 2 problems**: `ceiling_list_statx_uring` (1600 and 16000 x 10) "never measured", its rows excluded as unsupported. `--allow-unsupported ceiling_list_statx_uring` gives `problems=0 warnings=12` (the mimalloc cells pass with their `allocator` reason) |
| `study_contract.py check .../dlb2/manifest.json` | `RESULT=OK` (813 runs, 7 577 stages, 1 830 throughput rows) |
| every row's `harness_sha` and `master_hash` | one sha (a719dac9a040); ten `master_hash` values, those of the ten masters |
| P1 and P3 first | yes: the profile-on matrix ran before the off matrix |
| `hygiene.py run_dlb2` | **not run**: `run_mac/DONE` did not exist (the Mac matrix was running, and hygiene runs clippy) |

## Findings

1. **Coverage does not pass at the tag for two ceiling cells.** `ceiling_list_statx_uring` and `ceiling_decode_value_mimalloc` are rows of the dlb2 `on` grid, but they need a binary built with the `uring` feature and a mimalloc binary (`--bin-mimalloc`). Neither exists for `a719dac9a040`, and this leaf was told not to rebuild. Either the coordinator has the two builds made from the tag and the four cells rerun through the harness, or the grid skips them with a reason (`--skip`), or `check_coverage.py` is told the uring cell may be unsupported. The mimalloc cells pass the checker with their `allocator` reason, the uring cells do not.
2. **The concurrency family is priced at less than half its cost** on dlb2 (ratio 2.35, 21 minutes over). The off matrix took 1.93x its projection for that reason alone; `cost_table.csv` for `conc_*` rows needs a refit before bic-msi's and the next hosts' budgets are trusted (bic-msi's off matrix projects 11h46 and carries the same family).
3. **12 warnings "the writer wrote nothing"** in `conc_threads_t{1,4,16,30}_w1` runs (the `w1` shape has a writer; in these runs it did not write): `off-00142`, `off-00180`, `off-00246`, four runs each. The rows are kept (`excluded` 0); whoever uses the writer-present shape should look at them.
4. The load covariate is recorded on all 801 kept rows; the host's idle load is about 0 to 1, so the covariate is dominated by the cells' own threads.

## Left on the host

`~/rdm-run` (960 KB: logs, `run.sh`, outputs), masters `~/rdm-bench-home/masters` (1.4 GB), binaries `~/rdm-bench-a719dac9a040-{on,off}`, `~/rdm-bench-target` (165 MB), `~/rdm-bench-src` (24 MB): all to be removed when the findings report lands and when the campaign closes. Deleted: the matrix working copies in `~/rdm-bench-home/work` (1.4 GB) and its scratch. `~/gen16k*` and the old `d5ce18a82035` binaries are not ours or not this leaf's and were left.

## Follow-up: the uring and mimalloc ceilings (2026-12-08, after the main run)

The 12 rows excluded above stay in `runs.csv` as recorded attrition (`allocator`, 6; `unsupported`, 6). Their cells were then measured, from the same tag, and the new rows sit beside them (12 rows, `excluded` 0, `harness_sha` a719dac9a040; no harness change, so no new run version).

- Binaries, built in `~/rdm-bench-src` (verified identical to the tag's `crates`, `Cargo.toml` and `Cargo.lock` by checksum rsync) into `~/rdm-bench-target` with `RDM_BENCH_SHA=a719dac9a040` and the same `RDM_BENCH_RUSTC`: `--features profile,uring` copied to `~/rdm-bench-a719dac9a040-uring`, `--features profile,mimalloc` copied to `~/rdm-bench-a719dac9a040-mimalloc`; both print `harness_sha=a719dac9a040`.
- Two detached matrices (`~/rdm-run/ceil.sh`, pid 274193, `ceil.exit` 0, 15:56:35 to 15:56:51; logs in `logs/`): the uring binary with `--cell ceiling_list_statx_uring --run-id ceil_uring` (projected 14 s, actual 11 s), then the on binary with `--cell ceiling_decode_value_mimalloc --bin-mimalloc ~/rdm-bench-a719dac9a040-mimalloc --run-id ceil_alloc` (projected 4 s, actual 3 s). Same `--host dlb2 --origin real --filesystem ext4 --av-state na`. Appended by header; `load_avg_1m` 1.3 to 1.6.
- `check_coverage.py --host dlb2` now gives `problems=0 warnings=12` without `--allow-unsupported`; `study_contract.py check` prints `RESULT=OK` (825 runs, 7 589 stages, 1 830 throughput rows).

Medians of 3 runs, beside the pilot's (1600x10, pilot report "Wide ceilings", 5 runs):

| Cell | size | median | per unit | pilot (1600x10) |
|:--|:--|--:|--:|--:|
| `ceiling_list_statx_uring` | 1600x10 | 26.25 ms | 1 262 ns per file (20 800) | 1 235 |
| `ceiling_list_statx_uring` | 16000x10 | 254.1 ms | 1 222 ns per file (208 000) | not measured |
| `ceiling_decode_value_mimalloc` | 1600x10 | 16.05 ms per 1 000 records | | 16.22 |
| `ceiling_decode_value_mimalloc` | 16000x10 | 16.09 ms per 1 000 records | | not measured |

On the same host and run, the plain `ceiling_list_statx_loop` is 804 ns per file at 1600x10 and 1 081 ns at 16000x10 (the 16k median is 224.9 ms), and `ceiling_decode_value` is 19.68 ms per 1 000 records (pilot 19.46). So uring is 1.57x the plain `statx` loop at 1.6k (pilot 1.5x) and 1.13x at 16k, and mimalloc decodes 18% faster than the system allocator (16.05 against 19.68), the pilot's 17% (16.22 against 19.46). Both reproduce the pilot within 3%. The mimalloc cell is flat in size by construction (1 000 records), not a scale effect. Three runs per cell is the grid's n for these ceilings.

Left on dlb2 after this: the two new binaries (kept for the redesign's reruns), `~/rdm-run`; the matrices' out dirs and working copies were deleted once the data were on the Mac.
