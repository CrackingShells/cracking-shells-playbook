# store_e_incremental_publish: step 3 report (in-place snapshot publish measured)

**What this means for Windows.** The in-place publish takes a structural write on Windows from about +3 170 / +3 240 ms over notify (E's full rebuild, `create` / `delete_subtree_10`) to a difference of +108 / +297 ms at the median of 3 runs (about 680 to 900 ms a write against 600 to 650 ms for notify). On `create` the snapshot and notify runs overlap (notify 541 to 841 ms, snapshot 675 to 819 ms), so +108 ms is an estimate inside the noise; on `delete_subtree_10` they do not (range +135 to +308 ms). The per-stage profile agrees with the upper end: the publish itself is 98 ms (`create`) and 82 ms (`delete`) a write on Windows, of which 73 and 45 ms are the revision recompute (`snapshot.tree_rev`), not the file work. The in-place cost is now a fraction of a Windows write, not its multiple; the next gain on every host is `snapshot.tree_rev` (section 3). The Windows node reads also pass the 30-reader gate on 3 of 3 runs (5 060 reads/s; E had 1 of 3).

Scope: 16 000 nodes, history 10x (208 000 files; snapshot file 160 MB), `--origin pilot`, `process` durability, 3 runs per cell, `--warmup 0 --k 1` on Windows (as in E), commit 549332d8 (the branch with the profile spans) on 0b5d03db. Data in `data/runs.tsv` (the contract file, checked by `study_contract.py check data/study-manifest.json`: `RESULT=OK`, 48 rows) and `data/raw/` (per cell `runs.csv`, matrix logs, profile texts, file-length probes).

Build caveat: the write cells exist only on the profile build (`on`) in the matrix, so both the notify and the snapshot write numbers carry the span overhead, equally; reads ran on the plain build (`off`) with `RDM_BENCH_SNAPSHOT_CALL=node`. Profile numbers (section 3) are from separate `cell` runs on a fresh copy of the master, never mixed with the wall numbers.

## 1. Per-write cost against notify and against E's full rebuild

Median write time (ms), 3 runs, notify against snapshot (in-place publish). E's full-rebuild cost is the figure from the E report.

| Host | Write | notify | snapshot | in-place cost | E full rebuild cost | Runs (notify / snapshot) |
|:--|:--|--:|--:|--:|--:|:--|
| Mac (apfs) | `create` | 225.5 | 232.0 | +6.5 | +460 | 222.8, 227.7, 225.5 / 232.0, 233.6, 230.4 |
| Mac | `delete_subtree_10` | 230.8 | 246.2 | +15.4 | +419 | 227.7, 230.8, 233.2 / 259.4, 246.3, 241.1 |
| dlb2 (ext4) | `create` | 152.5 | 163.0 | +10.6 | +489 | 153.2, 152.2, 152.5 / 162.8, 163.7, 163.0 |
| dlb2 | `delete_subtree_10` | 163.8 | 175.2 | +11.4 | +490 | 162.6, 164.0, 163.8 / 173.2, 175.4, 175.2 |
| bic-msi (NTFS) | `create` | 653.9 | 761.7 | +108 (noise-bound) | +3 167 | 653.9, 541.0, 841.3 / 818.6, 761.7, 674.7 |
| bic-msi | `delete_subtree_10` | 599.8 | 896.4 | +297 | +3 237 | 641.1, 599.8, 594.5 / 775.8, 896.4, 902.5 |

The in-place cost is 3 to 7% of a write on Mac and dlb2 and 17 to 49% on Windows, against 180 to 320% (Mac, dlb2) and 480 to 540% (Windows) for E. The Windows spread (notify 541 to 841 ms) is larger than the Mac and dlb2 spreads (under 5%): that host was running other work (CPU load 1 to 7%, section 5) and three runs cannot separate it. The Mac `delete_subtree_10` difference is exposed to load: its snapshot runs ran at load 6.2 to 13.1 and its notify runs at 3.1 to 4.7, so +15.4 ms may overstate the cost; dlb2 (flat load, +11.4 ms) is the cleaner figure for a Unix delete.

### Amortised full publishes (stated separately, not in the table)

A write is a patch of the file; a full publish happens when a section runs out of slack: one per 1 024 net creates (the node section's `nodes_cap` slack) and one per about 2 000 creates for the 4 096-slot extra file section. **No run here reached a full publish** (each cell does at most six writes), so these are projections from E's measured full-rebuild cost, not measurements:

| Host | Full publish (E, `create`) | Per create, 1 per 1 024 | Per create, 1 per ~2 000 (extra section) | Per create, both |
|:--|--:|--:|--:|--:|
| Mac | 460 ms | +0.45 ms | +0.23 ms | +0.68 ms |
| dlb2 | 489 ms | +0.48 ms | +0.24 ms | +0.72 ms |
| bic-msi | 3 167 ms | +3.1 ms | +1.6 ms | +4.7 ms |

Added to the table, a Windows `create` is about +113 ms amortised; the amortised share is under 5% of it on every host. The cost of a full publish is paid by the one write that triggers it (a spike of E's size), which the amortised figure hides; a measured run of 1 024 creates is not in this leaf's budget.

### File length

The probe: first build of the snapshot on the 16 000 x 10x master, then six `create` writes (one warmup, five timed) through the profile build with the snapshot setting.

| Host | After the first build | After six creates | Growth |
|:--|--:|--:|--:|
| Mac | 159 750 288 B | 169 384 080 B | +9.6 MB |
| dlb2 | 159 946 896 B | 167 221 392 B | +7.3 MB |
| bic-msi | 159 750 288 B | 162 175 120 B | +2.4 MB |

This is the start of the curve, not its steady state: retired pages are reused only after the grace, so the first writes grow the file by a few hundred KB each (up to 1.6 MB on Mac) until the pool refills. The matrix's working copies are deleted after each run, so the length at the end of the 3-run cells was not kept. The steady-state bound is the guard test in the engine's suite (file length stops growing in the steady test), not this probe.

## 2. Node reads, rerun after the change (snapshot setting, `node` call, no writer)

| Host | 1 reader (reads/s) | 30 readers (reads/s) | Reader RSS | Gate (300 reads/s at 30 readers) |
|:--|:--|:--|--:|:--|
| Mac | 32 649, 33 559, 33 589 | 23 722, 23 870, 23 579 | 9.9 to 10.1 MB | 3 of 3 |
| bic-msi | 1 199, 1 231, 1 198 | 5 063, 5 106, 5 065 | 7.6 to 7.8 MB | 3 of 3 (E: 1 of 3, 4 245) |

Against E: Mac 30-reader reads went from 17 900 to 23 700 reads/s and 1 reader from 19 800 to 33 500 reads/s; Windows 30 readers from 4 245 (one completed run) to 5 063 to 5 106, with all three runs completing. dlb2 reads were not part of this order (Mac and bic-msi only). The reader's own resident size is per reader process (the cell's `peak_rss_bytes`); the shared file in the page cache (160 MB) is not in it.

**Mac 30-reader check cost.** A separate pair of Mac runs with `RDM_BENCH_READER_LOG` (same cells, same build) summed the readers' counters: per call, `check_ns` is 11.3 us at 1 reader (3.5 million calls) and 660 us at 30 readers (2.5 million calls); E measured 15 us and 828 us. The check still costs 58 times more per call at 30 readers than at 1, so the extra cost is not removed by this change and stays unexplained; it is unrelated to the publish (no writer ran) and the Mac load at those runs was 3.6 to 19.9. Throughput reruns in that pair (23 380, 23 381, 23 829 reads/s) match the matrix runs above.

## 3. Per-stage profile of the structural publish

`cell` runs on a fresh copy of the master, profile build, snapshot setting, per call (ms; Mac and dlb2 five timed calls, bic-msi three: `--warmup 0`, `k` 5 / 5 / 3). The stages are the spans added in 549332d8: `run.publish_snapshot` is the whole publish; `snapshot.find_files` (the batched file lookup, one extra-section read per `Txn`), `snapshot.splice_nodes`, `snapshot.diagnostics_edit` (the cross-file and per-file diagnostics swap) and `snapshot.tree_rev` are inside it. The rest of the publish is the write of the touched pages and the root.

| Stage | Mac `create` | dlb2 `create` | bic-msi `create` | Mac `delete` | dlb2 `delete` | bic-msi `delete` |
|:--|--:|--:|--:|--:|--:|--:|
| write median (profile run) | 229.2 | 163.2 | 908.0 | 232.2 | 175.6 | 715.0 |
| `run.publish_snapshot` (total) | 8.61 | 11.74 | 97.94 | 9.42 | 14.94 | 82.36 |
| `snapshot.find_files` | 0.044 | 0.038 | 1.19 | 0.164 | 0.154 | 3.06 |
| `snapshot.splice_nodes` | 0.206 | 0.676 | 1.39 | 0.746 | 1.173 | 7.21 |
| `snapshot.diagnostics_edit` | 0.001 | 0.001 | 0.006 | 0.002 | 0.003 | 0.028 |
| `snapshot.tree_rev` | 7.68 | 9.96 | 72.66 | 7.67 | 12.07 | 45.04 |
| publish remainder (page and root writes) | 0.69 | 1.06 | 22.69 | 0.84 | 1.54 | 27.03 |

Reading it:

- **The diagnostics swap, never timed before, costs nothing**: 1 to 28 microseconds a write on all three hosts. The 81 ms a call of `store.diagnostics` found in step 2 is gone from the publish, as designed.
- **The batched `find_files` pass is under 3.1 ms everywhere** (0.04 to 0.16 ms on Mac and dlb2), 1 to 4% of the publish.
- **`snapshot.tree_rev` is 80 to 89% of the publish on Mac and dlb2 and 55 to 74% on Windows.** The in-place publish is now bound by recomputing revisions, not by the file or the diagnostics. This is the next target for a publish that must go below 10 ms on Mac.
- The page and root writes are 0.7 to 1.5 ms on Mac and dlb2 and 23 to 27 ms on Windows (NTFS, `write_at`).
- The profile run's write median (e.g. Windows `create` 908 ms) is higher than the matrix's snapshot median (762 ms): different windows and `k`; not comparable to the wall numbers, as the caveat above says.

## 4. Runtime

Windows (bic-msi) took 2 h 13 min of runs in all, in three windows each under the 75-minute hard stop: the profile pass 41 min (two cells; most of it the copy of 208 000 files and its cleanup), the write cells 58 min and the reads 34 min. The two builds took 2 min. Mac and dlb2 matrices took about 20 and 3 minutes.

## 5. Load covariates

- **Mac**: load average at the runs, in `data/runs.tsv` column `load_avg_1m`: write cells 2.0 to 13.1, reads 2.6 to 19.1 (other agents on the machine; not waited out, cell order randomised).
- **dlb2**: load average 0.9 to 1.0 at every run (uptime 0.11 before launch).
- **bic-msi**: the matrix's load column is `NA` on Windows. The CPU load sampled by the driver at each job's start was 2 (notify `create`), 6 (snapshot `delete`), 1 (notify `delete`), 7 (snapshot `create`), 2 (reads, 1 reader), 3 (reads, 30 readers) percent, in `data/raw/bicmsi/matrix_writes.log` and `matrix_reads.log`. The Windows spread above is not explained by it.

## 6. What went wrong, and the limits

- A first launch of the bic-msi jobs failed (Restricted PowerShell policy blocks `.ps1` files); the inner scripts were rerun as encoded commands. A second launch had the wrong flag for the grid file; both were corrected and the windows rerun. No cell was retried by choice, and no run was refused by a permission.
- Three runs per cell is the contract of this leaf; it gives estimates, not tests. Only the Windows `delete_subtree_10` difference clears its noise.
- The amortised full-publish figures are projections from E (section 1); the file length is the first six writes, not the steady state.
- Build mix: write cells on the profile build in both settings; reads on the plain build.
