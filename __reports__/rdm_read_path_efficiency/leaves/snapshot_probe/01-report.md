# snapshot_probe: can 30 processes share one mapped snapshot? (report)

**What this means for the next step.** On all three hosts, 30 reader processes on one memory-mapped snapshot of the 16 000 x 10x campaign, with a writer publishing pages the whole time, read 300 reads/s with room to spare, used a few hundred MB in all against the baseline's about 30 GB, and returned no torn read in 5 x 10^8 to 3 x 10^9 reads per host. The planted torn write (stamp check skipped) was caught in every run on every host. By the gate as R08 section 3 wrote it, **option E passes the probe and is kept for `store_e_snapshot`**; whether to build it is Eliott's call on this report. Two things the probe does not bound decide how large `store_e_snapshot` is: a reader gets copy-out views of one node, not `&Store`, and the campaign-level views (reverse index, op index, diagnostics, `tree_rev`) are not in the snapshot yet (sections 5 and 6).

## 1. What was run

- Code: `probes/snapshot/` (own `[workspace]` and lock; `memmap2 0.9.12`, MSRV 1.63; `rdm-engine` and `rdm-schema` as path dependencies, so nothing entered the root lock). It was built in release on each host with `--locked`, one host at a time, and is deleted at the end of the branch (step 3); its design is in `00-design.md`. Per-run rows of every table below: `data/mac.tsv`, `data/dlb2.tsv`, `data/bicmsi.tsv`.
- Master: `n16000-h10-s20261204-gc6c094b823ae1805`, `master_hash=bb0d5d525f93a003`, 208 000 files, on each host. It was opened read-only through the store (`CachedCampaign::open`). Nothing was written to it: on all three hosts no file is newer than its sidecar and there is no `.rdm`.
- Per host: 36 runs in a shuffled order (seed from the pid, recorded by the row order), 20 s each, 30 reader processes, one writer thread in the orchestrator. A read is a binary search of the 16 000-entry index, the page table, the stamp checks, a copy of the node's bundle (node file, rev, its 10 amendments and 2 comments, about 6.4 KB) and its checksum ("lookup"); "decode" adds the store's own decode (`codec::decode::<Node>`) of the node.
- Cases: `lookup_gate` and `decode_gate` (saturated readers, writer at 100 updates/s, grace 2 s), `lookup_paced300` and `decode_paced300` (each reader held to 10 reads/s, so exactly the 300 reads/s line, writer at 100/s), `lookup_no_writer`, `lookup_writer_max` (writer unthrottled, grace 2 s), `lookup_gate_stalled` (as the gate, with readers suspended 100 ms mid-read every 200 000 reads), `stress_g0_check` (grace 0, stamp check on, stalled readers, writer unthrottled), `mutant_g0_nocheck` (the same without the stamp check: the planted torn write), and `growth` (one run, file extended 309 to 313 times under the readers). Five runs for the gate and paced cases, three for the others, one for growth.
- The host load was not controlled (no idle-machine gate). `load1` is a column of the rows; the Mac's ranged from 15 to 68 because other sessions share it.

## 2. Gate results

| Gate (R08 section 3) | Mac | dlb2 | bic-msi |
|:--|:--|:--|:--|
| 30 readers reach 300 reads/s, writer running | 300 reads/s held in all 10 paced runs; saturated, lookup 4.57 M reads/s [4.03 M, 5.11 M], decode 340 k [208 k, 472 k] | 300 held in all 10; lookup 9.88 M [9.87 M, 9.88 M], decode 471 k [467 k, 476 k] | 300 held in all 10; lookup 1.94 M [1.91 M, 1.98 M], decode 96.5 k [95.3 k, 97.6 k] |
| Memory of 30 readers, private summed and shared once, against the baseline's about 29.8 GB (30 handles, Mac) | 37 MB private, 384 MB in all at the gate (upper bound: includes every resident page of the file) | 5 MB private, 212 MB in all (Pss of the readers) | 44 MB private, 237 MB in all at the gate; 47 MB in all when paced to 300 reads/s |
| Torn reads over 10^6 reads or more, shipped grace | 0 in 1.17 x 10^9 reads; failed 0 | 0 in 2.78 x 10^9; failed 0 | 0 in 5.59 x 10^8; failed 0 |
| The planted torn write is detected in the same run | torn 383, 89, 532 in its three runs | 709, 503, 597 | 54, 37, 57 |
| Same stress with the stamp check on | 0 torn, 456, 485 and 31 retries | 0 torn, 613, 592, 512 retries | 0 torn, 88, 60, 58 retries |

The intervals are 95% Student-t intervals over the five runs (three for the others). Saturated reads/s is 6 500 to 33 000 times the line for lookup and 320 to 1 570 times for decode. The baseline could not run 30 processes at all on the Mac (`SQ3-mac-procs_p30_w0`) and, on Windows, `conc_procs_p30_w0` at 16 000 x 10x failed to start a reader; here all 30 run on every host.

The line itself is easy for a snapshot: 300 reads/s is 10 per reader. What the probe discriminates is the rest: memory, tearing, and what the writer costs.

## 3. Writer: page publication and the build

| | Mac | dlb2 | bic-msi |
|:--|:--|:--|:--|
| Update at 100/s with 30 readers spinning: p50 / p99 us | 77 / 744 | 103 / 148 | 158 / 221 |
| Update at 100/s with the readers paced at 300/s: p50 / p99 us | 54 / 2 061 | 163 / 204 | 437 / 957 |
| Update unthrottled (grace 0): p50 / p99 us, updates/s | 5 / 37, 39 600 | 21 / 61, 42 000 | 34 / 4 005, 10 200 |
| Sustained rate at grace 2 s with 4 096 spare pages (writer waits for pages to mature) | 1 026/s | 1 024/s | 1 026/s |
| Build: open the master through the store / encode / write | 39.4 s (first run 82.9 s) / 0.35 s / 0.11 s | 4.79 s / 0.29 s / 0.24 s | 439.6 s / 1.51 s / 0.45 s |
| Baseline cold open, same master, median of 3 | 32.1 s | 4.09 s | not measured at 16 000 (warm read 42.9 s) |

- **An update copies two pages** (the 64 KiB heap page holding the bundle, and the 64 KiB page table), changes the node's rev, recomputes its checksum, writes the root last. It takes 5 to 440 us at p50 (Windows is the slowest); the tails and the per-run maxima in the rows (up to 0.2 s on the Mac) are the scheduler on a machine with 30 busy readers and other sessions, not the copy.
- **The sustained publish rate is set by memory, not by CPU.** With a grace of G seconds the writer cannot reuse a freed page for G seconds, so spare pages must cover `2 pages x rate x G`: 4 096 pages (256 MiB) give 1 024 updates/s at G = 2 s on all three hosts (stall 18 to 19 s of each 20 s run). For 300 writes/s that is about 77 MiB.
- **Build time is one cold open of the store plus under 2 s.** The snapshot is 374 MB on disk: 101.7 MB of bundles on 1 600 logical pages, a 0.77 MB index, and the 256 MiB spare pages. The Windows build is 7.3 minutes, all of it reading 208 000 files.
- **Growth** (file extended by 16 pages 309 to 313 times under 30 readers; readers remap on a header counter): the writer pays 0.24 to 1.6 ms per extension. Each reader's remap costs 4.8 ms (Mac), 2.4 ms (dlb2) and **27 ms (Windows)**, so on Windows the readers spent about a third of the run remapping and fell from 1.94 M to 0.63 M reads/s; no read was torn or failed. Extending by geometric steps instead of 1 MiB would make remaps rare; this run is the worst case, not a gate.

## 4. Memory, and how it was counted

Private pages summed over the 30 readers: 37 MB (Mac), 5 MB (dlb2), 44 MB (Windows), against about 1 GB per baseline handle. The shared snapshot counts once: Linux `Pss` summed over the readers (212 MB at the gate, 146 to 166 MB when the readers read less; Linux maps 64 KiB around a fault, so it can exceed the 105 MB of live pages); macOS `footprint` per process plus the file's resident pages once from `mincore` (an upper bound: it includes spare pages that earlier writes touched, 374 MB in all); Windows `PrivateUsage` per process plus the shared working-set pages of the most-sharing reader (`QueryWorkingSetEx`, a lower bound of the union). The machine's available memory before and during the window is a column of the rows, noisy on busy hosts, and is not used for the gate. Total across the three methods: 0.05 to 0.41 GB, 0.2 to 1.4% of 30 GB.

## 5. What `store_e_snapshot` has to accept (the read API this implies)

A caller holding today's `&Store` (from `CachedCampaign::read(&mut self) -> Result<&Store>`) would have to accept:

1. **`read(&self)` on a cloneable snapshot handle**, no `&mut`, no mutex, no revalidation per read (the writer's check moved elsewhere). It opens by mapping, not by decoding: first-read latency is a page fault, not the cold open (32 s on the Mac).
2. **Copy-out per call, no borrow across calls.** A page can be reused after the grace G, so nothing may hold a reference into it past the call. `store.campaign().get(id)` would become `snapshot.node(id) -> Result<Node>` (owned, decoded on each call: 33 / 66 / 131 us p50 on Mac / dlb2 / Windows, against 2 to 5 us for the bytes) or a bytes view valid for one call. A caller that wants to keep a node copies it.
3. **A read can return an error or retry** (a root moving under it, or a stall past G: a handful of retries per run at G = 2 s, none failed).
4. **No whole-campaign view for free.** `campaign()`, `nodes()`, `reverse()`, `ops()`, `diagnostics()`, `tree_rev()` and `subtree_rev()` each need their own pages in the snapshot (the probe stored only the per-node bundle). Any call that materialises a full `Campaign` in the reader brings back the 1 GB per handle that E exists to remove; the API must be per node, per page or per query.

## 6. What the probe does not bound, and what is open

- **Who is the one writer in a 30-agent fleet** (open for `store_e_snapshot`). The probe ran one writer. What its numbers say about each answer: a publish costs about 0.1 ms and the sustained limit is 1 024 updates/s per 256 MiB of spare pages at G = 2 s, so if every writing process publishes under the lock the store already takes for writes, 30 agents at 10 writes/s each (300/s) fit with about 77 MiB of spare pages; if one dedicated process publishes, its limit is the same and its cost is the A or B check, which this probe did not run. Multiple writers need the free-page list and the stamp counter in the file (the probe's writer rebuilds the free list from the live root at start, a scan of the page headers: milliseconds).
- **Node creation and deletion**: the index is static (sorted, immutable); adding or removing a node needs a copy-on-write index, costing about one more 64 KiB page copy per 1 000 entries.
- **Replacing or deleting the file while mapped on Windows** was not tried; only extending was (it worked with 30 readers mapped).
- **A reader stalled for longer than G** is covered by the stamp check, and the mutant proves the check is what protects it; the grace value and the spare-page budget are design choices of `store_e_snapshot`.
- **The reader's data race.** The copy of a page that a stale reader makes can overlap a write; the stamp read after the copy and the checksum detect it, and nothing reads the bytes before then. It is the standard seqlock pattern and is not strictly defined by Rust's memory model; `store_e_snapshot` should use a tested crate for the stamp protocol or accept the `unsafe` block with its `SAFETY` note.
- **Dependency:** `memmap2` is new to the campaign (a decision for the coordinator: raw `mmap` and `MapViewOfFile` is about 60 lines instead).

## 7. Deviations from the design note and defects found

- The first complete runs on the Mac and dlb2 showed torn reads at the gate on a fresh snapshot. The cause was the probe's builder (the checksum covered the unpadded length), found by the torn-read oracle itself; it was fixed, and every number above is from fresh snapshots and runs after the fix (the earlier rows were discarded).
- Added to the design: readers suspended mid-read (`stall`) for the stress and mutant cases, because without a reader that outlives the reuse horizon the mutant is rarely hit (an earlier version showed 0 torn in two of three runs); paced runs at exactly 300 reads/s; growth on a copy of the file so it does not change the snapshot's size for later runs.
- Spec: R08's 300 reads/s line is not discriminating for a snapshot reader; the memory, tearing and writer rows carry the verdict.
- The Mac's master was shipped from dlb2 (`rdm-bench pack`, then `unpack`, which checked SHA-256, 208 000 files and `bb0d5d525f93a003`) and **is kept** at `~/rdm-bench-home/masters/n16000-h10-s20261204-gc6c094b823ae1805` for the level 14 reruns. The `unpack` working copy was deleted.

## 8. Verdict against R08 section 3

Option E: **kept for `store_e_snapshot`**. All three gate conditions hold on every host: 300 reads/s reached with 30 readers (10 paced runs per host, writer running; at least 6 500 times the line saturated), total memory 0.05 to 0.41 GB against 30 GB, zero torn reads over 5.6 x 10^8 to 2.8 x 10^9 reads. The probe's code is deleted in step 3; this report and `data/` are its answer.

## 9. Tables per host (generated from `data/`)


#### Mac (M3 Pro, 12 cores, 16 KiB pages, APFS)

| case | runs | reads/s mean [95% interval] | retries | torn | failed | read p50 / p99 us | writer updates/s | update p50 / p99 us | private MB (30 readers) | total once MB |
|:--|--:|:--|--:|--:|--:|:--|--:|:--|--:|--:|
| lookup_gate | 5 | 4.57 M [4.03 M, 5.11 M] | 6 | 0 | 0 | 2.0 / 4.1 | 100 | 77 / 744 | 37 | 384 |
| decode_gate | 5 | 339.7 k [207.6 k, 471.9 k] | 0 | 0 | 0 | 32.8 / 1769.5 | 100 | 47 / 887 | 50 | 406 |
| lookup_paced300 | 5 | 300 [300, 300] | 0 | 0 | 0 | 21.3 / 327.7 | 100 | 54 / 2061 | 37 | 400 |
| decode_paced300 | 5 | 300 [300, 300] | 0 | 0 | 0 | 91.7 / 550.5 | 100 | 99 / 2913 | 50 | 385 |
| lookup_no_writer | 3 | 3.31 M [1.82 M, 4.81 M] | 0 | 0 | 0 | 2.0 / 4.1 | 0 | 0 / 0 | 36 | 268 |
| lookup_writer_max | 3 | 4.23 M [3.24 M, 5.22 M] | 0 | 0 | 0 | 2.0 / 4.1 | 1026 | 9 / 1645 | 37 | 411 |
| lookup_gate_stalled | 3 | 3.75 M [2.26 M, 5.25 M] | 1 | 0 | 0 | 2.0 / 4.1 | 100 | 216 / 4040 | 37 | 357 |
| stress_g0_check | 3 | 3.17 M [-331235, 6.66 M] | 972 | 0 | 0 | 2.7 / 5.5 | 36917 | 6 / 53 | 37 | 411 |
| mutant_g0_nocheck | 3 | 3.43 M [872.0 k, 5.98 M] | 0 | 1004 | 0 | 2.7 / 5.5 | 39564 | 5 / 37 | 37 | 411 |
| growth | 1 | 2.69 M | 1 | 0 | 0 | 4.1 / 16.4 | 99 | 395 / 14973 | 39 | 213 |

Reads at the shipped grace (all rows with G = 2 s): 1.17e+09, torn 0, failed 0.
Mutant torn per run: [383, 89, 532] ; stress torn per run: [0, 0, 0] retries: [456, 485, 31]
Growth: 309 extensions, writer extend total 354 ms (1.15 ms each); 9270 reader remaps, 44459 ms total (4.80 ms each); reads/s 2.69 M, retries 1, torn 0.
Writer max (G=2s, headroom 4096 pages): updates/s [1027, 1027, 1025] stall ms [19172, 19332, 19061]
load1 at start (min/max): 15.51 67.62

#### dlb2 (Linux, 28 cores, 4 KiB pages, ext4)

| case | runs | reads/s mean [95% interval] | retries | torn | failed | read p50 / p99 us | writer updates/s | update p50 / p99 us | private MB (30 readers) | total once MB |
|:--|--:|:--|--:|--:|--:|:--|--:|:--|--:|--:|
| lookup_gate | 5 | 9.88 M [9.87 M, 9.88 M] | 0 | 0 | 0 | 4.1 / 8.2 | 100 | 103 / 148 | 5 | 212 |
| decode_gate | 5 | 471.2 k [466.6 k, 475.7 k] | 0 | 0 | 0 | 65.5 / 131.1 | 100 | 79 / 111 | 7 | 214 |
| lookup_paced300 | 5 | 300 [300, 300] | 0 | 0 | 0 | 45.9 / 131.1 | 100 | 163 / 204 | 5 | 146 |
| decode_paced300 | 5 | 300 [300, 300] | 0 | 0 | 0 | 262.1 / 524.3 | 100 | 164 / 224 | 6 | 147 |
| lookup_no_writer | 3 | 9.91 M [9.78 M, 10.04 M] | 0 | 0 | 0 | 4.1 / 8.2 | 0 | 0 / 0 | 5 | 166 |
| lookup_writer_max | 3 | 9.85 M [9.82 M, 9.87 M] | 4 | 0 | 0 | 4.1 / 8.2 | 1024 | 30 / 2650 | 5 | 369 |
| lookup_gate_stalled | 3 | 9.28 M [9.24 M, 9.32 M] | 0 | 0 | 0 | 4.1 / 4.1 | 100 | 99 / 149 | 5 | 212 |
| stress_g0_check | 3 | 8.44 M [8.36 M, 8.52 M] | 1717 | 0 | 0 | 4.1 / 8.2 | 40915 | 21 / 72 | 5 | 369 |
| mutant_g0_nocheck | 3 | 8.56 M [8.32 M, 8.81 M] | 0 | 1809 | 0 | 4.1 / 8.2 | 41981 | 21 / 61 | 5 | 369 |
| growth | 1 | 8.70 M | 0 | 0 | 0 | 4.1 / 8.2 | 100 | 129 / 433 | 5 | 133 |

Reads at the shipped grace (all rows with G = 2 s): 2.78e+09, torn 0, failed 0.
Mutant torn per run: [709, 503, 597] ; stress torn per run: [0, 0, 0] retries: [613, 592, 512]
Growth: 312 extensions, writer extend total 76 ms (0.24 ms each); 9360 reader remaps, 22550 ms total (2.41 ms each); reads/s 8.70 M, retries 0, torn 0.
Writer max (G=2s, headroom 4096 pages): updates/s [1024, 1025, 1024] stall ms [18821, 19379, 19213]
load1 at start (min/max): 1.34 27.44

#### bic-msi (Windows 11, 20 logical cores, NTFS, Defender real-time off, CrowdStrike on)

| case | runs | reads/s mean [95% interval] | retries | torn | failed | read p50 / p99 us | writer updates/s | update p50 / p99 us | private MB (30 readers) | total once MB |
|:--|--:|:--|--:|--:|--:|:--|--:|:--|--:|--:|
| lookup_gate | 5 | 1.94 M [1.91 M, 1.98 M] | 4 | 0 | 0 | 4.1 / 16.4 | 100 | 158 / 221 | 44 | 237 |
| decode_gate | 5 | 96.5 k [95.3 k, 97.6 k] | 0 | 0 | 0 | 131.1 / 8388.6 | 100 | 148 / 200 | 48 | 209 |
| lookup_paced300 | 5 | 300 [300, 300] | 0 | 0 | 0 | 91.7 / 471.9 | 100 | 437 / 957 | 44 | 47 |
| decode_paced300 | 5 | 300 [300, 300] | 0 | 0 | 0 | 943.7 / 2097.2 | 100 | 454 / 1109 | 46 | 48 |
| lookup_no_writer | 3 | 2.00 M [1.97 M, 2.03 M] | 0 | 0 | 0 | 5.5 / 8.2 | 0 | 0 / 0 | 44 | 150 |
| lookup_writer_max | 3 | 1.98 M [1.84 M, 2.12 M] | 14 | 0 | 0 | 5.5 / 16.4 | 1026 | 35 / 8483 | 44 | 341 |
| lookup_gate_stalled | 3 | 1.93 M [1.88 M, 1.97 M] | 0 | 0 | 0 | 5.5 / 16.4 | 100 | 155 / 208 | 44 | 236 |
| stress_g0_check | 3 | 1.74 M [1.70 M, 1.78 M] | 206 | 0 | 0 | 8.2 / 13.7 | 9880 | 34 / 4997 | 44 | 343 |
| mutant_g0_nocheck | 3 | 1.75 M [1.73 M, 1.78 M] | 0 | 148 | 0 | 8.2 / 13.7 | 10243 | 34 / 4005 | 44 | 343 |
| growth | 1 | 626.2 k | 0 | 0 | 0 | 8.2 / 65.5 | 100 | 461 / 22648 | 59 | 65 |

Reads at the shipped grace (all rows with G = 2 s): 5.59e+08, torn 0, failed 0.
Mutant torn per run: [54, 37, 57] ; stress torn per run: [0, 0, 0] retries: [88, 60, 58]
Growth: 313 extensions, writer extend total 505 ms (1.61 ms each); 9365 reader remaps, 254070 ms total (27.13 ms each); reads/s 626.2 k, retries 0, torn 0.
Writer max (G=2s, headroom 4096 pages): updates/s [1024, 1031, 1024] stall ms [18210, 18059, 18302]
load1 at start (min/max): nan nan
