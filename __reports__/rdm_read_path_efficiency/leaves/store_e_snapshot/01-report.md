# store_e_snapshot: step 3 report (option E built and measured)

**What this means for the next step.** The shared snapshot reader passes the three conditions R08 section 3 gives for keeping E, on the two hosts where all three runs completed (Mac, dlb2) and on the single Windows run that completed: it serves far more than 300 reads/s from 30 reader processes, 30 readers together cost about 0.3 to 0.5 GB instead of the 30 GB of 30 heap stores, and no reader saw a torn page, a bad checksum, a fallback or a stale answer in any window that had counters (Mac and dlb2; Windows had none). **E is kept.** What the measurement adds is a price that the probe could not show: the writer's publish. A content edit republishes lightly and costs about 12 to 15 ms on Mac and dlb2 over notify (B). A create or a delete is a structural change and takes a full publish, which costs about 0.45 to 0.5 s more per write on Mac and dlb2 at 16 000 x 10x, and about 3.2 s on Windows. Eliott's decision to take is whether that structural price is accepted for this campaign size, or whether the next E leaf makes create and delete publish incrementally too (writing only the changed bundles and records; this is a design to be made, not a measured option).

Scope: 16 000 nodes, history 10x (208 000 files; the snapshot file is 160 MB), `--origin pilot`, 3 runs per cell. Data under `data/step3/` (per host and call: `runs.csv`, reader counters `readers.log`, `mem.log`, the matrix logs). The harness is the existing `rdm-bench matrix`; commits are listed in the hand-back.

## 1. The gate (R08 section 3, row E)

| Condition | Mac | dlb2 (Linux, ext4) | bic-msi (Windows, NTFS) |
|:--|:--|:--|:--|
| 300 reads/s with 30 readers (30 processes, node read, no writer) | 17 900 reads/s (3 of 3 runs; 17 837, 17 941, 17 997) | 220 000 reads/s (3 of 3; 220 315, 219 848, 219 999) | 4 245 reads/s (1 of 3 runs; the other runs of this call were excluded, section 6) |
| Total memory clearly below 30 GB | 304 MB readers (RSS sum, 30 processes) + 160 MB snapshot in the page cache = about 0.46 GB | 161 MB readers (RSS sum; 29 MB proportional share) + 160 MB page cache = 0.32 GB (0.19 GB with the proportional share) | not sampled (see section 6) |
| No torn read seen | 0 stamp retries, 0 checksum failures, 0 fallbacks, 0 stale answers over 90 reader processes and 1.9 million calls (no concurrent writer in these windows) | the same over 90 reader processes and 23.1 million calls | not counted on Windows (the counter file was added after that call); the guard against a torn read is the planted-page test in `tests/snapshot.rs`, not these windows |

The probe's numbers for the same kind of read (a record lookup alone, positional, 30 readers saturating) were 50 800 reads/s on Mac, 1 315 000 on dlb2 and 26 300 on Windows. The built read is a node read (a lookup, the bundle's text and the stat check of its file), so it is lower: 35% of the probe on Mac, 17% on dlb2, 16% on Windows. All are far above the line.

Memory is counted as the probe counted it: what the readers hold privately plus the shared file once. The writer is not a reader: the process that writes holds a full store (peak RSS 0.96 GB in these runs), as the design note section 8 accepted.

Two cautions on the Mac figure. The Mac was loaded by other agents during the window (load average 5 to 33), and 30 readers there delivered no more than one reader alone (19 800 reads/s, section 2). The three runs show no sensitivity to that load and p30 is below p1, so the load does not explain it: the per-call check cost summed from `readers.log` is 828 us at p30 against 15 us at p1, and the reader's own per-call work is the suspect, not the host (fix round 1, finding 8, cut the positional reads of a warm call from 41 to 26; a Mac p1/p30 rerun is for the coordinator to decide). The Windows figure is one run and has no counters.

## 2. Per-read stat-check cost, per call kind

Round 0 of each call: the reader looks into the watcher and the git stamp where the scope needs it, then compares the signature of the file(s) the answer came from (`cache::kept`). Time is the reader's own counter (`check_ns` / `calls`), summed over the processes of the cell. One reader at 16 000 x 10x, 3 runs each (`data/step3/<host>/r_*_p1`).

| Call | Mac: check us per call | Mac: reads/s | dlb2: check us per call | dlb2: reads/s | Share of a call on dlb2 |
|:--|--:|--:|--:|--:|:--|
| `rev` | 14.4 | 36 500 | 11.0 | 47 000 | 52% (21 us a call) |
| `node` | 15.2 | 19 800 | 11.7 | 19 300 | 23% (52 us a call) |
| `amendments_of` (about 10 amendments) | 171.5 | 4 150 | 122.8 | 4 930 | 61% (203 us a call) |
| `tree_rev` | 0.04 | 524 000 | 0.22 | 495 000 | 11% (2 us a call) |

The check is the dominant cost of the cheap calls (`rev`, `amendments_of`) and a quarter of a `node` read. It is a fixed cost per file touched, not per size: a single stat is below 1 us, so most of it is the binary search of the file records and the loop that keeps the signatures. Windows: **the per-call costs for `rev`, `amendments_of` and `tree_rev` were not run on Windows** (the reduced plan the coordinator set). The Windows read cost of `node` is only the one p30 run above.

## 3. Writer cost: full publish and light republish, on the existing write cells

Median write time (ms) of the existing write cells at 16 000 x 10x, `process` durability, 3 runs, with the read setting `snapshot` (the writer publishes after its write) against `notify` (B, no publish). Publish cost is the difference.

| Write | What publishes | Mac: notify | Mac: snapshot | Mac: publish cost | dlb2: notify | dlb2: snapshot | dlb2: publish cost |
|:--|:--|--:|--:|--:|--:|--:|--:|
| `replace` (content edit) | light republish of the plan's files | 221.3 | 236.4 | +15 | 150.8 | 162.6 | +12 |
| `create` (new leaf) | full publish | 221.8 | 681.7 | +460 | 152.2 | 640.9 | +489 |
| `delete_subtree_10` | full publish | 225.5 | 644.4 | +419 | 162.9 | 653.3 | +490 |

Windows (bic-msi, NTFS), same cells, 3 runs each (`data/step3/bicmsi/w_*/runs.csv`):

| Write | What publishes | notify (ms) | snapshot (ms) | publish cost (ms) |
|:--|:--|--:|--:|--:|
| `replace` | light republish | 652 | 676 | +24 |
| `create` | full publish | 601 | 3 768 | +3 167 |
| `delete_subtree_10` | full publish | 639 | 3 876 | +3 237 |

On Windows the full publish is about 3.2 s per structural write, six times the cost of the write itself.

The shape is the one the design predicted: a content edit rewrites the changed bundles and records; a structural change rebuilds the node table and the whole file, because a new or removed node moves every record behind it. Per write, the full publish is the bigger part of a create or delete at this size, and it grows with the campaign. It is paid by the writer under the lock it already holds, so it also lengthens the lock hold by the same amount.

## 4. Fallbacks and stale answers

Counters of all reader processes of the five Mac and dlb2 calls (`data/step3/<host>/r_*/readers.log`, the last line of each process):

- fallbacks: 0 in every process on both hosts; the fallback reason is `None` everywhere.
- stale answers: 0.
- stamp retries and checksum failures: 0. The torn-read path is exercised by the planted-torn-page guard in `crates/rdm-engine/tests/snapshot.rs` (red without the stamp check: one checksum failure instead of a retry), not by these windows, where the readers ran without a concurrent writer.
- republishes and full publishes by a reader: 0 (the parent had published the snapshot before the readers opened).

What this does not show: reader behaviour while a writer publishes (the `w1` cells), and the first-open cost of a reader that finds no snapshot (about 1.1 s at 2 000 nodes in the scratch loop of step 2; not re-measured here).

## 5. Verdict against R08 section 3

E keeps: the snapshot reaches the 300 reads/s line with 30 readers by a factor of 14 (Windows, one run) to 730 (dlb2); total memory is 0.2 to 0.5 GB against 30 GB; no torn read was seen. The open point is the writer's price on structural writes (section 3), not the read side. Per OS, the gain against the baseline is the memory (the readers no longer hold a store each) and the read rate; the baseline reads are in `06-findings_baseline_v0.md`.

## 6. What was not measured, and why

- **Windows, reduced plan.** One call (`node`), cells `conc_procs_p30_w0` under snapshot, and the three write cells under snapshot and under notify. `conc_procs_p1_w0` and the per-call costs of `rev`, `amendments_of` and `tree_rev` were not run on Windows. Only 1 of the 3 `conc_procs_p30_w0` runs was kept: runs 2 and 3 of that call, and every run of `conc_procs_p1_w0`, were excluded by the harness ("the first read of a fresh run copy read 1 files again: the copy does not keep the master's mtimes"). Diagnosed in fix round 1 (section 7, finding 4) from the code, not measured on Windows: the copy gives the files fresh modification times, the snapshot records them as racy, and a record with a moved or racy signature and equal bytes was never refreshed on the single-node path, so the first measured read read the file again. It was a reader fault, now fixed. Reader counters and memory were not captured on Windows for that run (the counter file option was added afterwards). The write calls took 25 min (snapshot) and 14 min (notify) of wall clock; the p30 call about 17 min for its one kept run; the whole Windows plan stayed inside the 75 min cap only because the `w1` and per-call cells were left out.
- **Read-with-writer (`w1`) cells** were not part of the plan.
- **Mac p30**: load from other agents is recorded in the rows, but it does not account for p30 being below p1 (the three runs show no sensitivity to it); see section 1.
- **Harness corrections made on the way** (each its own commit): the working copy is left as it was after a snapshot window (the first runs were excluded as `copy_dirty`); the write cells' system-call signature is held only for the effect calls when the read path is not the full one (the first write runs were excluded for `signature_mismatch`: the signature counts the full path's stats); the reader writes its counters to a file the parent can read. The signature change is in `crates/rdm-bench/src/cells/mod.rs`, which is outside this leaf's granted paths: the coordinator should rule on it.

## 7. Fix round 1 (the verifier's findings)

**What this means for the next step.** The freshness contract holds again in the cases the verifier found (rows red before, green after, in `tests/snapshot.rs`). Two decisions are open: the stable digest (finding 6, held for a ruling) and how readers are run, because a new reader process pays one sweep on its first tree call (below).

| # | Finding | Outcome |
|:--|:--|:--|
| 1 | silent old answer after a lock timeout | fixed: a failed republish marks the reader unknown, the next tree call sweeps |
| 2 | reader opened after unwatched changes | fixed: a new reader sweeps once on its first tree or history call, **without the lock**; only differences take it (price below) |
| 3 | tier 4 not one process | fixed: the republish holds the lock through the full build; 4 racing readers, one build |
| 4 | racy or moved signature, equal digest, never healed | fixed; the Windows exclusion ("read 1 files again") is this finding on the code path (fresh copy mtimes, records racy, never refreshed); not measured on Windows |
| 5 | `swept_ms` after the sweep | fixed (red seen by mutation: 148 ms late with a slowed listing) |
| 6 | `DefaultHasher` checksums | ruled: keep the hash, detect a change of it (below); row `a_snapshot_built_with_another_hash_is_rebuilt_once` red, then green |
| 7 | `shape()` hand-listed | fixed by an exhaustive pattern over `Leaf`, `Directory`, `Step`: a new field does not compile until placed; no test row, the compiler is the guard |
| 8 | per-call waste | a warm `rev` at 2 000 nodes makes 26 positional reads, 41 before; the 36 KB root read is gone. Not re-measured on the host; a page cache in the reader remains the next lever |
| 9 | bench ceiling | fixed: `ceiling_for_reads`, unit row red under mutation |
| 10 | `calls`/`check_ns` | kept, documented as instrumentation (two clock reads a call) |
| 11 | absent node id republishes | fixed |
| 12 | growth under a steady write stream | read, not fixed: free pages are offered only after a 2 s gap since the last publish, so the file grows without bound while writes arrive closer than 2 s apart (a few 64 KiB pages a publish, unmeasured); one 2 s gap makes every unreferenced page reusable; nothing shrinks the file |

**Price of a fresh reader, Mac (this host, loaded, one probe outside the repo, 16 000 x 10x, release build).** A new reader process pays one unlocked sweep on its first tree call: **0.56 to 0.59 s** (three fresh processes: 556, 589, 592 ms; later tree calls 2 us; open 1.4 to 2.3 ms). It took no lock and published nothing (republishes 0). **This price is paid by every new reader process**, so a one-call CLI process pays it on every tree call; node calls pay none. The first-ever open that has to build the snapshot took 33.8 s. On Windows the sweep (derived 6 s, measured per-file stat 43 s) no longer holds the lock, so writers are not locked out by it; the earlier measured runs predate the change and had the sweep under the lock for 6 to 43 s, during which writers failed `Locked`. A full build still holds the lock for the cold-open time (4 s dlb2, 32 s Mac, 200 to 440 s Windows).

**Finding 6, ruled: the hash is kept and a change of it is detected.** Digest throughput on this Mac, the cache's `DefaultHasher` against SHA-256 (the same call `digest_for_bench` times): 600 B files 3 410 against 2 654 MB/s (176 against 226 ns a file); 2 kB 4 228 against 2 677 (473 against 747 ns); 8 kB 4 208 against 2 685; 1 MB 4 220 against 2 697. The coordinator ruled against the swap: the hot path of a cold open should pay nothing; a hash that changes between Rust releases risks only a rebuild, never a wrong answer; and SHA-256 was measured only on this Mac's hardware-accelerated SHA, where dlb2 or bic-msi could be much slower. So the header now holds a fingerprint (the digest of a fixed probe string, at byte 24), written with every commit. A reader whose own fingerprint differs treats the snapshot as of another layout: it does not read it, a store is built and the snapshot published afresh under the lock, and it never fails a checksum. A light republish on such a file also goes the full way. Option A's cache keeps its digests in memory only (no file of `.rdm/` holds them), so it needs no fingerprint. A reader that opens onto a foreign snapshot builds a store of its own before publishing, as it does for a layout mismatch; the finding 3 single-builder rule covers the republish path, not that one.

**Not measured or known limits.** `children` and `subtree_rev` are O(all nodes) per call and unmeasured; the extra-file area of the snapshot was never measured filled; the Mac p1/p30 rerun after finding 8 is the coordinator's. The oracle (`tests/cache.rs`, reader rows included) ran on this Mac only; CI runs it on three OS at merge.

## 8. Cleanup round before the merge (2026-12-11)

**What this means for the next step.** The branch is smaller and its seams are clear: the snapshot is now a `snapshot/` module (format, live queries, writer transaction, publishing, reader, test support), so the in-place create/delete work that comes next lands in `txn.rs` and `publish.rs` and touches the reader only through `republish`. Three behaviours were corrected (below), each seen red and then green with a transient row that was deleted before the commit; the kept tests are the guards listed here, and nothing in the engine's behaviour changed beyond those three.

**Behaviour fixes (transient red/green, rows deleted; the transient file is not kept).**

| # | Case | Red before | Green after |
|:--|:--|:--|:--|
| A1 | a node call whose own check errors (an injected `stat` failure on a file the call was made from) after the watcher was drained of an edit to another node, then the next `tree_rev` | answered the old snapshot, `stale: false` (`fc89...` against the cold `d3e3...`) | exact: the failed call marks the reader unknown, the next tree call sweeps |
| A2 | a snapshot that cannot be written (mode 0444): five node calls after the first fallback answer | the file of node 3 was read 13 times against 3: a store of its own was built on every call | no read after the first fallback answer; a change on disk retries and the answer is exact |
| A3 | a snapshot whose root slots are unreadable, rebuilt with a zero grace | page 2 kept stamp 2 with other bytes (old stamps 1,2,3; new 3,2,1): an old reader would accept rewritten bytes | stamps are seeded with the clock (about 1.8e12) so none repeats; the pool's quiet rule is unchanged (design section 15) |

The A1 and A3 rows go red on the code at `2e481551`; A2 likewise. The reason of each red was read from the assertion text, not only from the exit status.

**Kept guards, each with the keystone it guards and its runtime on this Mac (debug build, loaded host).**

| Guard | Keystone | Runtime |
|:--|:--|:--|
| `a_torn_page_is_stopped_by_its_stamp` | the torn-read contract: a page whose stamp is not the one the table promised is never trusted | 0.42 s |
| `cached_read_equals_cold_read` and the other oracle tests in `tests/cache.rs`, with the snapshot's reader run per row twice (a fresh reader opened after the change, then the reader kept open) and with a query for an absent node id | the reader's answers equal a cold open's, never stale, for every kind of change; a reader opened after an unwatched change does not trust an older snapshot; an absent id gives no answer and no republish | 15.9 s (the whole oracle file 23 s) |
| `an_edit_and_a_comment_the_watcher_did_not_report_are_seen` | with no report from the OS, an edit is seen by a node call from its file's signature (one light republish) and a new comment by a history call | 0.28 s |
| `a_change_seen_before_a_lock_timeout_is_not_lost` | the only stale-then-exact row: stale while another process holds the lock, exact once it is free | 0.64 s |
| `one_process_builds_after_an_outside_create_or_a_foreign_snapshot` | one process builds, the others hold no store; it covers the foreign-hash snapshot by parameter | 2.9 s |

Mutation checks of the extended oracle: opening a reader with `unknown_since = None` turns it red at "a store write from another process: fresh reader: tree_rev". The fresh reader runs before the kept one on purpose: the first reader to look brings the snapshot up to the files, so the other finds it so, and only the first of the two sees the stale snapshot; the kept reader's own detection is then held by the two rows of `tests/snapshot.rs` (watcher refused, lock timeout). The new assertion that an absent id takes no republish did not turn red under the mutation I tried (an absent id treated as a change): that path ends in `Outcome::Nothing`, which is not counted as a republish, so the assertion catches only a regression that publishes.

**What was deleted.** Confirms whose red/green stays in section 7: absent node (`a_node_that_does_not_exist_is_no_change`), healed signature (`a_signature_that_moved_with_the_same_bytes_is_healed`), sweep time (`a_sweep_is_recorded_as_of_its_beginning`), warm positional reads (`a_warm_call_makes_few_positional_reads`), another hash (`a_snapshot_built_with_another_hash_is_rebuilt_once`), and the bench row `a_write_off_the_full_path_may_read_less_but_not_more`; the two unwatched-change rows merged into one; `a_reader_opened_after_an_unwatched_change...` absorbed by the oracle. Test-support API no kept row uses: `preads_on_this_thread` and its thread-local counter (and the wrapper around `read_at`), `swept_ms_of`. `crates/rdm-engine/tests/snapshot.rs.bak` removed. Duplicates collapsed: one `unix_ms` (`clock.rs`), one id syntax per record kind (`RecordKind::is_record_file`, which also removed the `keep` field of the cache's directory table), one stem refusal (`layout::check_stem`).

**Size.** `git diff --stat feat/rdm-read-path..HEAD -- crates`: 3 938 insertions and 83 deletions before this round (head `2e481551`), 3 565 and 110 after. Tests: `tests/snapshot.rs` 376 lines and its `.bak` 325 lines before, 211 after; the engine's source gained about 76 lines of module headers and visibility from the split.
