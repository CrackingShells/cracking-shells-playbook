# snapshot_probe: design note (step 1, no code yet)

**What this means for the next step.** The probe can be built as designed with no new dependency in the product and nothing in the root lock. Two things in it decide how much its answer is worth: (1) the 300 reads/s line is easy for a lookup design (30 readers need 10 reads/s each), so the probe also reports the saturated rate and a read that decodes a node, otherwise a pass says little; (2) the shipped E needs the read call to return something other than `&Store`, which is probably a second fork point in the seam (section 2). The Mac master must be re-shipped from dlb2 (section 7); dlb2 and bic-msi masters are present with matching hashes.

## 1. What is reused (colgrep hits, scoped to this worktree)

| Need | Reused as is | Where |
|:--|:--|:--|
| Read the master into model objects | `CachedCampaign::open` then `read()`, accessors `campaign()`, `amendments()`, `comments()`, `rev()`, `reverse()` | `rdm-engine/src/cache.rs:649,667`, `store.rs` |
| What a read returns today | `read(&mut self) -> &Store`: one revalidation, then accessors. Baseline reader child: open, say `ready`, loop `handle.read()` | `cells/concurrency.rs:504-529` |
| 30 reader processes, `ready` handshake, per-second counts, memory refusal | the reader-pool pattern of `procs_window` and `reader_main` (copied in shape into the probe's own binary; the bench binary is not linked) | `cells/concurrency.rs:275-312,416-481` |
| Master, hash, shipping | `hash_directory` (FNV-1a over path, length, bytes), `pack` and `unpack` (SHA-256 manifest, file count, `master_hash`) | `matrix.rs:1321,1387,1443`; `generator.rs` `hash_tree`, `Fnv1a` |
| Peak RSS, page faults per OS | `host::max_rss_bytes`, `page_faults` (getrusage; `GetProcessMemoryInfo`) | `matrix.rs:690-740` |
| Results structure and spans | `ProfilerResults` for the rows; the probe's table is the report's, not a new format | profiler crate |

Not found, so new: a mapped file, page layout, torn-read oracle, per-OS memory summing (the bench measures one process's RSS only).

## 2. The slot E fills

`store_read_setting`'s note is not written yet; I assume the contract from R08 section 2: a setting chosen at open, today's path default, E over B (the snapshot's one writer runs the A or B check; readers map the pages). Two flags for the seam designer, not decided here:

1. **Return type.** `read(&mut self) -> &Store` serializes readers on one handle and hands out a heap `Store`. A snapshot reader is `read(&self)` and returns a view over mapped pages. If the setting is a variant behind one fork inside `read`, E cannot fit; this is a second fork point (the type of the handle's read), to be raised with `store_read_setting`.
2. **Writers.** Agents' writes today go through `CachedCampaign` into files. Under E either every writer process also publishes into the snapshot, or one process re-reads and publishes (the check). The probe assumes the second (one writer, as the spec says); who that process is in a 30-agent fleet is not answered by the probe.

## 3. Snapshot layout

One file, page unit `P = 64 KiB` on every OS (a multiple of 4 KiB x86 Linux, 16 KiB Apple Silicon, and the Windows allocation granularity, so one layout, and mappings start at multiples of `P`). Pre-sized with headroom (a file cannot be truncated or reused while mapped on Windows).

- **Page 0, header:** magic, layout version, `P`, page count, file generation, and **two root slots** (double-buffered root, LMDB style), each `{generation: u64, index_page, tree_rev}`; the live root is the slot with the larger generation, and the generation is written last with release ordering.
- **Index pages:** sorted fixed-size entries `{node_id (26 B ULID), page, offset, len, page_stamp: u64}`, 16 000 entries, binary search (a hash index is the fallback if the search shows in the profile). Fixed-size records for the index, an offset table into the heap for the data.
- **Heap pages:** variable-length bundles, one per node: the node's JSON bytes as the store decodes them, its `rev`, its ten amendments' and two comments' bytes, with a FNV-1a checksum of the bundle in its trailer (the torn-read oracle). A bundle larger than a page spans consecutive pages. Each page header holds `stamp` (the writer's generation that wrote it).
- **Why bytes, not a typed layout:** the product's decode (`rdm-schema`) must still run on a read that wants a `Node`. The probe measures both depths: **lookup** (stamp-checked bytes plus header) and **decode** (the same decode the store runs on the bytes). Anything quicker than decode is not the read an agent gets.

## 4. Publication and tearing

- **Writer (one process).** Never overwrites a page a reader may hold. To update a node it writes the new bundle into free pages (stamp = new generation), writes a new index page with the changed entry, then publishes the root in the idle slot (generation last). Old pages go to a free list and are **reused only after a grace period** `G` (shipped value, e.g. 2 s; no reader table, so a dead reader pins nothing, which is the known LMDB hazard of a lock file with reader slots).
- **Reader.** Load live root (acquire), find entry, read `page_stamp` from the entry and the page header, copy or decode the bundle, **re-read the page header stamp**; if it differs from the entry's expected stamp, or the checksum fails, retry from a fresh root (counted as a retry, bounded, then an error). A reader stalled for longer than `G` (suspended process, page fault under memory pressure) is the only way to need the check; the check is what makes that safe.
- **The probe's mutant (the planted torn write):** the reader's stamp check skipped **and** `G = 0`, so the writer reuses pages at once. Every read, mutant or not, verifies the bundle checksum as an oracle independent of the stamp. Gate run: shipped `G`, 10^6 or more reads under continuous writes, zero torn reads delivered; stress run: `G = 0` with the check, zero torn delivered with the retries counted; mutant run: `G = 0` without the check must show torn reads (checksum failures) in the same run. A mutant that is not detected means the oracle or the stress is too weak, and is reported as such.

## 5. Hot path and cost at 16 000 x 10x

Per read: one acquire load, a binary search over 16 000 entries (14 probes, 768 KB of index, hot in cache after the first touches), two stamp loads, a copy of about the bundle's bytes (13 records), the checksum. Estimated tens of microseconds for lookup and, for decode, the typed-decode figures of the baseline apply (3.3 to 5x cheaper than the generic decode; `P3-*-decode_typed-16000x10`, 3.8 ms on Mac per fixed sample, whose size I will state from the cell). That estimate is a plan, not a result; the probe measures it. Cold costs: first touch of a page per process is a minor fault (16 KiB or 4 KiB granules by OS, mapped from the page cache); with 30 processes the file's resident pages are shared once.

- **Memory:** per process private pages are the stack, the counters and decoded results, not the snapshot. Measured per OS, summed with shared pages counted once: Linux, `Private_*` per process from `smaps_rollup` plus the mapping's resident size once (cross-check: sum of `Pss`); macOS, `footprint -p` per process (private) plus resident pages of the mapping once via `mincore`; Windows, `PrivateUsage` per process plus the shared view's working set once via `QueryWorkingSetEx` (`Shared` flag). On all three the system's available memory before and after starting readers is the cross-check, so a per-OS method that miscounts is seen. Compared against the baseline's 29 787 MB for 30 handles (`run_mac` finding 1) and the 30 GB line.
- **Build time:** stages timed separately: open the master through the store (cold open at 16 000 x 10x; the baseline's own cold open per host), encode to bundles, write and `msync`. The Windows build is dominated by reading 208 000 files (about 660 us a file on bic-msi, pilot probe), so minutes, reported as such. Not a read cost.
- **Writer cost per update:** latency of one node update (write bundle, write index page, publish root) at percentiles, and the sustained rate unthrottled and at a fixed 100 updates/s; this excludes the A or B check, which `store_a_check` and `store_b_notifications` measure. The writer's updates come from an in-memory change stream (re-encoded nodes), not from files.
- **Reads/s:** 30 reader processes, windows of 30 s, 5 runs per host (at least 3 as gated), interval from the runs; per-reader counters in padded cache lines (Fleury's reference: arrange mutation so lanes do not share written lines), summed after the window. Reported: total at lookup depth, at decode depth, and the line (300). Load recorded as a covariate; order of cases randomized; one heavy job per host.
- **Growth:** the pre-sized file hides what happens when the campaign outgrows it. One run per host creates generation n+1 and has readers remap on the header change; its pause is reported. Not part of the gates; included because shipping E needs it. (Needs the coordinator's go.)

## 6. Designs read, crate, MSRV

- **LMDB** (shadow paging, copy-on-write B+tree, two meta pages as double-buffered root, one writer, readers lock-free through a reader table): taken as the model for the root and CoW; its reader table is not taken (section 4).
- **Fleury, "Multi-Core By Default" (dgtlgrove, Oct 2025), read:** in-process thread lanes and partitioned data; useful for keeping reader state unshared, not directly usable (threads in one address space, no files, no torn-page problem).
- **Crate:** `memmap2 0.9` (0.9.10 checked on crates.io: MSRV 1.63, MIT or Apache-2.0) for the mapping, with `libc` and `windows-sys` for the per-OS memory calls. **New to the campaign**; it lives only in `probes/snapshot/` with its own `[workspace]` and lock; `rdm-engine` and `rdm-schema` are path dependencies at the 1.88 MSRV. The mapped-file stamps need `unsafe`; each block gets its `SAFETY` note under `rust-conventions`. If `memmap2` is judged an unwanted dependency, raw `mmap` and `MapViewOfFile` in about 60 lines is the alternative. It is a decision for the coordinator if E ships, not for the probe.

## 7. Masters (hashes checked read-only)

All three hosts need `n16000-h10-s20261204-gc6c094b823ae1805`, `master_hash=bb0d5d525f93a003`, 16 000 nodes, 160 000 amendments, 32 000 comments (208 000 files). The baseline manifests keep no master hash; the hash is in each run's `runs.csv` (`master_hash`) and in the master's `.hash` sidecar. Mac, dlb2 and bic-msi rows all read `bb0d5d525f93a003` for 16 000 x 10x.

| Host | Master | Hash |
|:--|:--|:--|
| dlb2 | `~/rdm-bench-home/masters/<key>`, 16 000 nodes counted, 824 MB on disk | sidecar `bb0d5d525f93a003`: matches |
| bic-msi | `%USERPROFILE%\rdm-bench-home\masters\<key>`, 16 000 nodes counted | sidecar `bb0d5d525f93a003`: matches |
| Mac | **absent** (`~/rdm-bench-home/masters` holds only 160 and 1 600 nodes of an older generator key `g5916612953db8d36`) | none |

Sidecars were read, the tree was not rehashed (nothing heavy on the shared hosts). **Mac:** ship rather than regenerate: `rdm-bench pack` on dlb2 (38 MB), copy, `rdm-bench unpack` on the Mac, which checks SHA-256, file count and `master_hash` from the bytes (the baseline's own path). Regenerating from the baseline's commit `a719dac9a040` (build the bench, `generate_master`, seed 20261204, 286 s at the pilot) gives the same key and hash if the generator is unchanged, and is the fallback; either way the check is `master_hash == bb0d5d525f93a003` and the key suffix `gc6c094b823ae1805`. Packing needs a short job on dlb2 (about 2 min, scratch under `~/rdm-redesign/snapshot_probe/`) which I will run only after the go.

## 8. Not built

The A or B check; a store handle, setting or `Options` change; any change in `rdm-engine`; a typed zero-copy layout (rkyv or similar); a reader table; a cross-process writer lock beyond a lock file; Windows file replacement while mapped; live fleet writes through the store; any measurement of the check. The probe's code is deleted at step 3 except its README.
