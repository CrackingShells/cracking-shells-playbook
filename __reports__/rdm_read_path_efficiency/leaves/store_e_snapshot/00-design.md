# store_e_snapshot: design note (option E, the shared snapshot reader)

**What this means for the next step.** E can be built with no daemon, no new dependency and no `unsafe`, if the readers use positional reads (`read_at`, `seek_read`) instead of a mapping. The comparison probe of section 7 shows the positional reader holding the 300 reads/s line on all three hosts with at least 88 times the line of margin (bic-msi: 26 326 saturated reads/s against 300), and using the same memory as the mapped one once the page cache is counted. E buys memory, not speed: a read from the snapshot is slower than B's no-change read (1.3 us on dlb2, 1.7 us on the Mac, measured in the B leaf; a positional snapshot lookup is 33 us on dlb2 and about 260 us on the loaded Mac). Three things need a ruling before code, in this order of weight:

1. **What E promises about freshness (section 5): the one open ruling, for Eliott.** With no daemon, the snapshot is refreshed only by a process that holds the write lock, so a change made by a program that is not a store writer (a hand edit, `git checkout`, a synchroniser) is not in it until someone publishes. A reader that notices (it arms B's watcher and stats the git stamp, no heap store) has three ways out, costed in section 5: (a) build a full heap store and answer from B's path, exact, about 1 GB and a cold open per dirty reader; (b) answer from the old snapshot with a `stale` flag, no memory, not exact; (c) **light republish**: take the write lock, update the snapshot from the snapshot plus the changed files, with no heap store, exact, tens of MB for a few seconds, but a larger build and a change to "readers take no lock".
2. **A writer still holds the whole store (section 8).** Decided by the coordinator: accepted for this leaf. The process that publishes holds a full `CachedCampaign` (about 1 GB at 16 000 x 10x); E removes the heap store only from processes that read and never write.
3. **The read API is not `&Store` (section 3, the second fork).** Decided by the coordinator: yes, per node, owned values, no whole-campaign views. Also decided: positional reads, the macOS 12 ms reader lag accepted and stated, and the step 2 scope of section 11.

## 1. Eliott's decisions, as given (2026-12-10)

1. E is built, because it cuts memory: 30 agent processes share one copy of the store instead of each holding their own.
2. The one writer is whichever process already holds the store's write lock. It publishes the changed pages after its own write. No daemon or background service on any host. Section 6 says what happens when that writer dies mid-publish and how a reader that finds no valid snapshot falls back (to B's path).
3. Unsafe code: whether E can avoid it is decided by measurement of two read mechanisms (mapped with atomic copies, and positional); section 7. If the positional read holds the line on every host it is the default choice.
4. Several writers are not built (section 9 lists what is global in today's write path).

## 2. What exists and is reused (colgrep hits, scoped to this worktree)

| Need | Existing thing | Use |
|:--|:--|:--|
| The writer lock | `WriterLock::acquire` (`lock.rs:67-127`), `Store::lock` (`write.rs:133`); one advisory lock on `.rdm/lock`, released by the kernel when the process dies | the publisher is whoever holds it, so the lock is the single-writer rule of the snapshot too; nothing new |
| Where a write ends | `run` in `write.rs`: lock (306), recovery, `refresh_for_write` (316), apply, `write_through`, then the guard drops | the publish step goes after `write_through`, before the guard drops |
| What changed | B's reported set and A's check (`Entries::revalidate_notified`, `cache.rs:513`; `Entries::reread`, `cache.rs:593`); the plan's `effects` for the writer's own files | the changed-name set the publisher turns into changed bundles; no new change detection |
| The watcher | `watch/` (`mod.rs`, `linux.rs`, `macos.rs`, `windows.rs`): the root plus the three record directories, drained into a `Reported` | the reader's dirty signal (section 5); reused as it is |
| Cold full read for the build | `Store::open`, `CachedCampaign::read` | the first publish, and a republish after a dead publisher, build from the publisher's own heap store |
| The fork | `ReadPath`, `ReadPath::ALL`, `Store::refresh` | one new value for the publisher side (section 3) |
| Snapshot layout, writer, reader, memory counter | the probe's code (`7194d0f7`, deleted in `6aa078ff`): `layout.rs`, `build.rs`, `writer.rs`, `reader.rs`, `mem.rs` | the comparison probe under `probes/snapshot_read/` is that code with one mechanism switch; the product's snapshot module is written from it |
| Torn-read oracle | the probe's checksum trailer per bundle, and its mutant (stamp check off, grace 0) | the leaf's torn-read guard (a planted torn write, seen red with the stamp check removed) |
| `unsafe` precedent | `watch/windows.rs` (each block with its `SAFETY` note) | only if the mapped mechanism is chosen |

Not found, so new: a snapshot file, its page layout, its reader type, a publish step in the write path.

## 3. The slot E fills: the read seam's second fork

`store_read_setting` fixed one fork, `Store::refresh`, for options that decide which files `load_file` is asked about, and left E out because E changes what a read returns. Its open point is that E's reader needs a read that does not go through `Store::refresh` at all (no heap `Store`). That is the second fork, and this leaf claims exactly one:

- **Publisher side, inside the first fork.** `ReadPath::Snapshot` is B's arm (`revalidate_notified`) and then, in `run`, one call `publish(&changed)` under the lock. A handle opened with it is a full handle; its reads are B's reads.
- **Reader side, a new type.** `SnapshotReader` (new module `snapshot.rs`): `open(root) -> SnapshotReader`, all calls `&self`, no `&mut`, no mutex, `Send + Sync`. It never builds a `Store`. The calls are per node or per query and return owned values: `node(id)`, `rev(id)`, `children(id)`, `amendments_of(id)`, `comments_of(id)`, `subtree_rev(id)`, `tree_rev()`, `diagnostics()`. The whole-campaign views (`campaign()`, `ops()`, `reverse()` as maps) are not offered: a call that materialises a full `Campaign` brings back the 1 GB E exists to remove.
- **Fallback inside the reader.** When no valid snapshot is available the reader opens a `CachedCampaign` with `ReadPath::Notify` and answers the same calls from it (section 6.4). The fork is therefore one `match` in `SnapshotReader`, on "snapshot valid and clean" or "fallback", not a new option in the first fork.

`ReadPath::Snapshot` is deleted with the rest of the setting in the prune leaf; `SnapshotReader` stays if E is kept.

```mermaid
graph LR
    W[write under the lock] --> C[B's check: what changed]
    C --> P[publish changed pages, root last]
    P --> F[(snapshot file)]
    R[SnapshotReader: read at, or mapped] --> F
    R -->|dirty, invalid, stale| B[fallback: CachedCampaign, ReadPath::Notify]
```

## 4. Data layout and the hot path

The layout of the probe, with the changes the product needs marked.

- **One file** `.rdm/snapshot` next to `.rdm/lock`, page unit 64 KiB on every OS. Page 0 is the header: magic, layout version (the version chain of responsibility: a reader that does not know the version falls back), page count, two root slots. A root slot is `{generation, table page, table stamp, check}`; the check word is new (a hash of the first three), so a slot torn by a partial 8 to 24 byte write is rejected and the older slot is used. Live root = the valid slot with the larger generation, written last.
- **Index pages** (sorted 48-byte entries: 32-byte id, logical page, offset, length), static in the probe, **copy-on-write in the product** (a node created or deleted rewrites index pages; about one more 64 KiB page per 1 000 entries, measured nowhere yet).
- **Page table** (logical page -> physical page and stamp), copied on every update.
- **Heap pages** with the 13 records of a node bundled: node bytes, `rev`, its amendments, its comments. A write rewrites the pages of the records it changed (the probe's update copies two pages).
- **Skeleton section** (new in the product, corrected from the first draft of this note): one fixed record per node, `{id, parent_id, order key, rev}` (about 100 bytes, 1.6 MB at 16 000), contiguous. `children(id)` and `subtree_rev(id)` are answered from it, not stored per bundle: the store defines a `SubtreeRev` as the hash of the sorted `<id> <rev>` lines of the node **and every descendant** (`rev.rs`), so it cannot be derived from the children's subtree revs, and storing it per node would rewrite every ancestor's bundle on every write. From the skeleton a reader computes it in time proportional to the subtree (the root's is the `tree_rev`, 16 000 lines, 0.7 MB hashed, about 1 to 2 ms). `tree_rev` is also a header field, written by the publisher.
- **Referrers** (the store's `ReverseIndex`, `links.rs`, is a **link** index: for each node, the records that link to it. It is not the child list; `Campaign::children` is derived from `parent_id` and is the skeleton's job). Under E, `referrers(id)` is stored per target in the target's bundle or a section of its own and updated with the store's own `replace_record` logic (section 5.1, last paragraph). Size unmeasured.
- **Header fields** `tree_rev`, `published_at` (when the publisher's check began), `source_stamp` (the git stamp it saw), `state` (clean, or the generation being published).
- **Diagnostics** as a blob on its own pages, republished when the publisher's diagnostics change.
- **Not in the snapshot:** the op index (only writers use it, and they hold a heap store), the history guard state.
- **Bundles are bytes**, as in the probe: a reader that wants a `Node` runs the store's own decode on the copy (33 / 66 / 131 us p50 on Mac / dlb2 / Windows in the probe, against 2 to 5 us for the bytes).

**Hot path of one read, 16 000 nodes x 10x history (measured, section 7).** One root read, a binary search over the index (14 probes, 48 bytes each), the table entry with its stamp before and after, the bundle copy with its stamp before and after, the checksum. Mapped: 14 atomic word loads for the search and about 800 relaxed word loads for the 6.4 KB copy; no system call. Positional: about 24 small `read_at` calls (one for the root, 14 for the search, the rest for table, stamps and bundle). No mutex in either: every shared word is read atomically or copied into the reader's own buffer. A reader that wants the cost of the 14 search calls gone can keep the static index in its own memory (768 KB, 23 MB for 30 readers) keyed by the index stamp; that is a lever, **not measured**.

## 5. Freshness: who tells the snapshot something changed

The publisher learns what changed from B's check, which it runs anyway under the lock (`refresh_for_write`, A first on macOS). So after every store write the snapshot equals the files, including external changes made before it. What the publisher cannot see is a change made while no one holds the lock.

- **The reader's check.** It stats the two git-stamp files (as B does) and compares with `source_stamp`, and it drains its own light watcher (the existing `watch` module, four watches, no records held). A moved stamp, any event, or any gap (overflow, error, directory event, not armed) marks the reader **dirty**.
- **A dirty reader answers from the fallback** (a `CachedCampaign` with B) until the snapshot's `published_at` is later than the instant the dirty mark was set. The next writer to hold the lock publishes, so in a fleet where agents write, the dirty windows are short.
- **What a dirty reader does is the open ruling.** Three options, costed at 16 000 x 10x. Memory and time are per dirty event; "the 30 readers" means a fleet that all see the same event.

| | memory | time to an exact answer | exact? | what it costs to build |
|:--|:--|:--|:--|:--|
| (a) fallback heap store (B's path in the reader) | about 1 GB in **each** dirty reader, up to 30 GB at once, since each builds its own | one cold open per reader: 4 s dlb2, 32 s Mac, 199 to 440 s Windows | yes | nothing new |
| (b) flagged stale answer | none | none; the answer says it is behind | no: "as of the last publish", flagged | a `stale` field in the replies |
| (c) light republish (5.1) | one process, tens of MB, transient; the other readers wait for it | named files: about 10 to 100 ms on Unix (k = 1 to 500) and about 15 ms to 1.1 s on Windows; a gap or a git-stamp move adds a sweep: 0.15 s Mac and 0.12 s dlb2 for the node files, 0.6 to 1 s for all files on Unix; on Windows the all-files sweep is derived at about 6 s and measured nowhere | yes | a stat section, a skeleton, a check that runs against them, readers that take the lock |

- On macOS the watcher lags about 12 ms (accepted and stated by the coordinator, as for B's reads). Under (c) the republisher can run the stat sweep instead of trusting the watcher, as B's writer check does on macOS (A first, 154 ms), so the lag matters only to the dirty signal.

### 5.1 Option (c): light republish, designed and costed (no code, no host run)

**What it does.** A dirty reader takes `.rdm/lock` with `WriterLock::acquire` (no recovery step; readers do not run recovery today either), and, under it, brings the snapshot up to the files from the snapshot itself plus the files that changed, with no heap `Store`:

1. **Which files changed.** A watcher report names them. After a gap (overflow, burst, error, directory event) or a git-stamp move there are no names, so it runs A's check against the snapshot: list the three directories, stat the files, compare with the stats the snapshot keeps. This needs a **stat section**: per file `{size, mtime, identity (inode, or file id on Windows), ctime (Unix), read_at}` (40 bytes) and, for the history files, their names (26 bytes): 208 000 x 40 + 192 000 x 26 = 13.3 MB, about 13% on top of the 105 MB of bundles, kept in its own contiguous pages, sorted by name, so the merge of listing and section is one pass (below 10 ms in memory; reading 13 MB positionally a few ms on Unix, about three times that on Windows, estimated). The sweep's own time is then A's, which is measured: nodes by name 154 ms Mac, 119 ms dlb2, 488 ms Windows; every file verified (what a git-stamp move costs) about 1 s Mac and 0.6 s Linux, and on Windows 42.9 s with one stat per file (`leaves/store_a_check/01-report.md`). A Windows pass that uses the directory listing's own metadata instead (as `ceiling_list_with_meta` does for the node directory, 456 ms) would be about 12 times that for the 192 000 history names, about 6 s: **derived, not measured**, and the 1 600-node Windows listing cost 6 times more per history name than that scaling assumes (A's report, gate table).
2. **Each changed file.** `load_file` (stat, read, decode, digest), `rev`, encode, rewrite the bundle: from the cold open's all-in per-file cost, 20 us dlb2, 154 us Mac, 2.1 ms Windows (4.09 s, 32.1 s and 439.6 s over 208 000 files), an upper bound because it includes the reverse-index build. So k = 1: below 3 ms everywhere; k = 500 (a `git checkout`): 10 ms dlb2, 77 ms Mac, about 1.1 s Windows. Publishing the bundles is the probe's update, 5 to 440 us a page pair, batched into one table copy per publish.
3. **Ancestors.** Not stored per bundle (section 4), so nothing to rewrite. The header's `tree_rev` is recomputed from the skeleton: 1.6 MB read, 0.7 MB hashed, about 2 to 3 ms. A reader's `subtree_rev(id)` is computed on demand from the skeleton.
4. **Parents' child lists on create, move and delete.** The skeleton record of the node is added, changed or removed (a copy-on-write skeleton page and the index page, as for any bundle); `children(id)` follows from `parent_id`.
5. **The links index.** For each changed record the old targets come from the old record read from the snapshot, the new ones from the new record: the same `LINKS` walk `ReverseIndex::replace_record` does, applied to the lists in the snapshot.

**Memory per event.** One process: the skeleton as a transient vector (1.6 MB), the stat section (13.3 MB, or streamed), the changed files and their bundles, a 64 KiB page buffer. About 20 MB, released when it finishes. Against (a), about 1 GB per reader and a cold open each.

**What it cannot do without a heap store, and whether a full publish is enough.**
- *A file that does not decode* (unparsable, `file_id_mismatch`, newer format). The store refuses the read naming the file; the republisher returns that error to the reader that asked and leaves the snapshot dirty; the next dirty reader gets the same error from (a). The contract is unchanged, so no fallback is needed.
- *Diagnostics across files* (orphan, cycle, root, name collision, duplicate id). They depend only on `id`, `parent_id`, name and order key, which the skeleton holds, but the store derives them from a decoded `Campaign` (`Entries::build`, `cache.rs`). Running that over the skeleton is a refactor of that derivation. Without it, any change that touches those fields (create, delete, move, rename) falls back to a **full publish**: a process builds a heap store, publishes, and drops it. That is enough for correctness, and the 1 GB is a peak of one process for one cold open, not a residence. A content-only change (a body or status field) stays light. Per-file warnings (`unknown_key`) are recomputed from the decode of each changed file and stored with the diagnostics.
- *Order-key rebalances* belong to writes under the lock, which have a heap store; an external edit is only data, held by the skeleton. Not a gap.
- *The op index* is not in the snapshot and the republisher does not replay.
- *Windows, the all-files sweep under the lock.* A sweep of about 6 s (derived) or 43 s (measured, per-file stat) exceeds the writers' lock timeout (5 s), so writers would fail with `Locked` while a reader sweeps. On Windows (c) is limited to watcher-named files; a git-stamp move or a gap there falls to (b) or (a). This is the weakest point of (c).

**Contract changes.** `store.md` says readers take no lock (I11) and "readers never touch" `.rdm/lock`; (c) makes a dirty reader take it, and write `.rdm/snapshot`, which needs write access to the campaign's `.rdm/` (if it has none, the reader uses (b) or (a)). Many dirty readers contend: the first republishes, the others find on acquiring the lock (or by reading the header) that `published_at` is later than their dirty mark and skip; a reader waits at most the lock timeout, then answers flagged. A writer waits for a republish as for another writer: 5 ms to a second on Unix.

**Reuse and refactors it needs.** `WriterLock::acquire`, `load_file`, the `watch` module, `ReverseIndex::replace_record` (reused); A's `Entries::walk` and `Check`, written over `Entries` (decoded records and signatures) would run over the stat section instead, which means a stat-only form of the entry or a trait over "known signatures"; the diagnostics derivation over the skeleton (above); `replace_record` split into a pure `targets_of(record)` plus the map update, so the snapshot lists and the heap map share the walk.

**How it relates to an in-place reverse-index update.** The P1 rerun puts the reverse-index rebuild at 55 to 69% of a read after one change (the coordinator's figure; the first P1 had 35% Mac and 39% Linux, report 07; I have not read the rerun). That rebuild is `ReverseIndex::build`, O(records x links) over 208 000 records. `ReverseIndex::replace_record` already updates one record in place and is the incremental form. The bundle's child list is **not** that structure: it is the skeleton's `parent_id` order, a different thing (an earlier draft of this note said otherwise). The two share their core operation: change a record, fix the target lists of its old and new targets. If the leaf for the uncovered stages lands an in-place update first, (c) reuses it; if (c) is built first, its `targets_of` serves the heap index too.

**My reading, not a ruling.** (c) is the only option that is exact and low in memory, and it is the largest build; a first slice (named files only, no stat section; gaps and stamp moves answered by (b)) is small and already exact for the common case of one external edit with a working watcher, and leaves the sweep and the diagnostics refactor for later. The ruling is Eliott's, because (b) weakens I10 and (a) costs the memory E exists to save.

## 6. The writer, its death, and the readers with no valid snapshot

**6.1 Who.** Whichever process holds `.rdm/lock` in `run`. It publishes after `write_through` and before the guard releases the lock: it takes the changed names (B's set, plus the plan's own effects), builds the changed bundles from its heap store, writes them into free pages, writes the new page table and index pages, and writes the root last (probe protocol; the probe's update copies two pages, 5 to 440 us). A write is acknowledged after the publish (S14 is not weakened: a cold reader sees the files either way).

**6.2 Protocol that makes the death safe.** Copy-on-write: no page a live root names is overwritten. A new page gets its stamp first and then its bytes; the root is written last, so the old root stays valid up to that write. Freed pages are reused only after the grace period (2 s in the probe; no reader table, so a dead reader pins nothing).

**6.3 The writer dies mid-publish.**
- *Before the root write.* The old root is still the live one. The new pages are unreferenced. Nothing a reader can reach has changed.
- *During the root write.* The slot carries a check word, so a partial slot is rejected and the previous slot is used. The generation is written last.
- *After the files were written and before the publish finished.* The files are on disk, the snapshot lacks them. The kernel releases the lock (`lock_survives_holder_kill`). The header's `state` was set to "publishing generation g" before the first page was written; the next process that takes the lock sees `state != clean`, does not trust a delta, and republishes in full from its own heap store (encode 0.2 to 1.5 s, write 0.1 to 0.5 s at 16 000 x 10x in the probe, across the three hosts; the cold open is already paid by a full handle). Readers meanwhile read the old root (consistent, behind the files), and are dirty by the section 5 rule, since the dead writer's files raised events.
- *Free pages after a death.* The next writer recomputes the free list from the live root (a scan of the page headers, milliseconds) and takes the largest stamp it finds as its counter.

**6.4 A reader that finds no valid snapshot.** No file, wrong magic or layout version, both root slots invalid, a table or heap page whose stamp never matches after the bounded retries (1 000 in the probe), a checksum that fails after the retries, `state` unclean for longer than a grace period with no root progress, or dirty (section 5). It falls back to `CachedCampaign` with `ReadPath::Notify`, B's path, which is exact on its own. The counters of the fallback (how often, how long) are kept for the report. The first process that ever writes creates the file.

## 7. The comparison: mapped copy or positional read

Same snapshot file (built once on the Mac, shipped to the other hosts, 16 000 nodes, 208 000 records of the 16 000 x 10x master, 173 MB with 1 024 spare pages), same 30 reader processes, same writer at 100 updates/s, one process per reader, 20 s a run, runs shuffled, no idle-machine gate (the `load1` column records what else was running; on the Mac and dlb2 it includes the 30 readers themselves).

- **Mapped** (`memmap2`, a new dependency): every shared word and every copied byte is an atomic load or store (relaxed for content, acquire and release for stamps and the root), so the copy of a page a writer may be rewriting is defined behaviour, not a plain `&[u8]` over memory another process writes. One `unsafe` block remains, the cast of the mapping's address to `&AtomicU64`, with its `SAFETY` note. A stalled reader that meets a reused page is caught by the stamp read after the copy.
- **Positional** (`FileExt::read_at` on Unix, `seek_read` on Windows): one small read per word or per bundle into the reader's own buffer, stamps read before and after, same protocol. No `unsafe`, no dependency. The page cache holds one copy for all readers. **A finding on the brief's wording:** "stamps at both ends of the page" is not by itself enough. A single read of a page copies in address order, so a head stamp and a tail stamp can both be old while the middle is new if the writer overwrites in the same order. What carries the proof is the order: the writer stamps a page before it writes its bytes, and the reader reads the stamp again after its read (a separate call), so any overlap with the rewrite is seen. The probe uses that order and its planted mutant (stamp check off, grace 0) confirms the check is what detects it.

Cases per mechanism: saturated lookup, saturated lookup with the node decoded, readers paced to exactly 300 reads/s in all (10 each), the stress run (grace 0, readers suspended 100 ms mid-read, stamp check on) and the planted torn write (the same without the check). Memory counted four ways: private bytes summed over the 30 readers, resident set summed over the 30 readers (a mapped page counts once per process, so this over-counts the mapping by design), the file's pages in the page cache (Linux and macOS: `mincore`; Windows: the file's size, an upper bound), and the total with shared pages once (Linux: `Pss` summed, plus the cache for the positional readers; macOS: private plus the cache; Windows: private plus the shared working set of the most-sharing reader for the mapping, private plus the file size for the positional). Mapped and positional totals are therefore comparable on Linux and macOS and only bounded on Windows.


#### Mac (M3 Pro, 12 cores, 16 KiB pages, APFS)

| case | mechanism | runs | reads/s (mean; range) | retries | torn | failed | read p50 / p99 us | private MB | RSS sum MB | page cache MB | total once MB | load1 |
|:--|:--|--:|:--|--:|--:|--:|:--|--:|--:|--:|--:|--:|
| lookup_gate | map | 3 | 3533069 (3004104 to 3886489) | 1 | 0 | 0 | 4.1 / 8.2 | 49 | 4839 | 173 | 221 | 3.6 to 34.7 |
| lookup_gate | pos | 3 | 50789 (47385 to 56683) | 0 | 0 | 0 | 262.1 / 4194.3 | 46 | 191 | 173 | 218 | 13.7 to 50.6 |
| decode_gate | map | 1 | 350785 (350785) | 1 | 0 | 0 | 32.8 / 262.1 | 60 | 4787 | 173 | 233 | 29.6 to 29.6 |
| decode_gate | pos | 1 | 52575 (52575) | 0 | 0 | 0 | 262.1 / 4194.3 | 57 | 216 | 173 | 230 | 33.7 to 33.7 |
| lookup_paced300 | map | 1 | 300 (300) | 0 | 0 | 0 | 32.8 / 131.1 | 48 | 348 | 173 | 221 | 34.3 to 34.3 |
| lookup_paced300 | pos | 1 | 300 (300) | 0 | 0 | 0 | 65.5 / 262.1 | 46 | 192 | 173 | 219 | 36.6 to 36.6 |
| stress_g0_check | map | 1 | 3413230 (3413230) | 302 | 0 | 0 | 4.1 / 8.2 | 49 | 4871 | 173 | 221 | 25.8 to 25.8 |
| stress_g0_check | pos | 1 | 46339 (46339) | 35 | 0 | 0 | 262.1 / 4194.3 | 46 | 191 | 173 | 218 | 23.7 to 23.7 |
| mutant_g0_nocheck | map | 1 | 3404054 (3404054) | 0 | 262 | 0 | 4.1 / 8.2 | 49 | 4871 | 173 | 221 | 33.5 to 33.5 |
| mutant_g0_nocheck | pos | 1 | 67546 (67546) | 0 | 28 | 0 | 131.1 / 4194.3 | 46 | 192 | 173 | 219 | 38.0 to 38.0 |

#### dlb2 (Linux, 28 cores, 4 KiB pages, ext4)

| case | mechanism | runs | reads/s (mean; range) | retries | torn | failed | read p50 / p99 us | private MB | RSS sum MB | page cache MB | total once MB | load1 |
|:--|:--|--:|:--|--:|--:|--:|:--|--:|--:|--:|--:|--:|
| lookup_gate | map | 3 | 8460831 (8447681 to 8483779) | 0 | 0 | 0 | 4.1 / 8.2 | 5 | 5246 | 173 | 174 | 1.8 to 24.5 |
| lookup_gate | pos | 3 | 1314892 (1312784 to 1318026) | 0 | 0 | 0 | 32.8 / 65.5 | 5 | 84 | 173 | 180 | 12.9 to 26.2 |
| decode_gate | map | 1 | 463573 (463573) | 0 | 0 | 0 | 65.5 / 131.1 | 7 | 5278 | 173 | 177 | 20.3 to 20.3 |
| decode_gate | pos | 1 | 379492 (379492) | 0 | 0 | 0 | 131.1 / 131.1 | 7 | 105 | 173 | 183 | 19.8 to 19.8 |
| lookup_paced300 | map | 1 | 300 (300) | 0 | 0 | 0 | 65.5 / 262.1 | 5 | 555 | 173 | 86 | 24.8 to 24.8 |
| lookup_paced300 | pos | 1 | 300 (300) | 0 | 0 | 0 | 65.5 / 262.1 | 5 | 84 | 173 | 180 | 9.8 to 9.8 |
| stress_g0_check | map | 1 | 7588492 (7588492) | 447 | 0 | 0 | 4.1 / 8.2 | 5 | 5249 | 173 | 174 | 7.0 to 7.0 |
| stress_g0_check | pos | 1 | 1142482 (1142482) | 1654 | 0 | 0 | 16.4 / 32.8 | 5 | 85 | 173 | 180 | 17.8 to 17.8 |
| mutant_g0_nocheck | map | 1 | 7909448 (7909448) | 0 | 360 | 0 | 4.1 / 8.2 | 5 | 5248 | 173 | 175 | 17.7 to 17.7 |
| mutant_g0_nocheck | pos | 1 | 1211991 (1211991) | 0 | 1730 | 0 | 16.4 / 32.8 | 5 | 85 | 173 | 180 | 23.1 to 23.1 |

#### bic-msi (Windows 11, 20 logical cores, NTFS, CrowdStrike on)

| case | mechanism | runs | reads/s (mean; range) | retries | torn | failed | read p50 / p99 us | private MB | RSS sum MB | page cache MB | total once MB | load1 |
|:--|:--|--:|:--|--:|--:|--:|:--|--:|--:|--:|--:|--:|
| lookup_gate | map | 3 | 1862258 (1829384 to 1890880) | 1 | 0 | 0 | 4.1 / 16.4 | 38 | 4742 | 173 | 191 | nan to nan |
| lookup_gate | pos | 3 | 26326 (25260 to 27164) | 0 | 0 | 0 | 1048.6 / 8388.6 | 28 | 135 | 173 | 201 | nan to nan |
| decode_gate | map | 1 | 95726 (95726) | 0 | 0 | 0 | 131.1 / 8388.6 | 42 | 4164 | 173 | 185 | nan to nan |
| decode_gate | pos | 1 | 23827 (23827) | 0 | 0 | 0 | 1048.6 / 8388.6 | 31 | 148 | 173 | 204 | nan to nan |
| lookup_paced300 | map | 1 | 300 (300) | 0 | 0 | 0 | 131.1 / 1048.6 | 38 | 206 | 173 | 40 | nan to nan |
| lookup_paced300 | pos | 1 | 300 (300) | 0 | 0 | 0 | 4194.3 / 8388.6 | 28 | 135 | 173 | 201 | nan to nan |
| stress_g0_check | map | 1 | 1724848 (1724848) | 141 | 0 | 0 | 4.1 / 16.4 | 38 | 4753 | 173 | 192 | nan to nan |
| stress_g0_check | pos | 1 | 25032 (25032) | 0 | 0 | 0 | 1048.6 / 8388.6 | 28 | 135 | 173 | 201 | nan to nan |
| mutant_g0_nocheck | map | 1 | 1640278 (1640278) | 0 | 81 | 0 | 8.2 / 16.4 | 38 | 4753 | 173 | 192 | nan to nan |
| mutant_g0_nocheck | pos | 1 | 30503 (30503) | 0 | 0 | 0 | 1048.6 / 8388.6 | 28 | 135 | 173 | 201 | nan to nan |

Rows: `data/mac.tsv`, `data/dlb2.tsv`, `data/bicmsi.tsv` (reads/s are totals over the 30 readers; percentiles are the upper edge of a log2 bucket; the lookup_gate rows are 3 runs, the others 1, as the brief asks for one run per mechanism per host; a `nan` load is Windows, which has no load average).

#### The planted torn write and the stress run, rerun with a 1.5 s reader stall

The first matrix stalled a reader 100 ms mid-read. On bic-msi the positional writer only reached about 800 updates/s, so it never reused the page a stalled reader held and the planted torn write (stamp check off, grace 0) went **undetected** (0 torn): a weak stress, not a safe reader. The stress and mutant cases were rerun on all three hosts with a 1.5 s stall (`SNAP_STALL_MS=1500`, a probe-only knob); rows in `data/*_stall.tsv`.

| host | mechanism | stamp check on (grace 0): torn / retries | stamp check off (planted torn write): torn | writer updates/s (check off) |
|:--|:--|:--|--:|--:|
| Mac | map | 0 / 253 | 255 | 53137 |
| Mac | pos | 0 / 140 | 100 | 10537 |
| dlb2 | map | 0 / 272 | 293 | 22587 |
| dlb2 | pos | 0 / 363 | 363 | 26790 |
| bic-msi | map | 0 / 184 | 103 | 6818 |
| bic-msi | pos | 0 / 14 | 31 | 1167 |


### Findings of the comparison

- **Both mechanisms are safe under the protocol, and the check is what protects them.** With the stamp check on, no torn read was delivered in either mechanism on any host (stress, grace 0); with it off, both delivered torn reads on every host after the stall was lengthened. The bundle checksum, independent of the stamps, is the oracle.
- **Both ends of a page are not enough (the brief's wording).** See section 7: the proof is "stamp before the bytes, stamp read again after the read", not two stamps in one read.
- **The per-process resident set over-counts a mapping.** 4.7 to 5.2 GB summed over 30 mapped readers is the same 173 MB counted 30 times; it is shown so that nobody reads it as the cost. The honest totals are the last column. Mapped and positional are within 4 to 10 MB of each other on Linux and macOS (positional: private pages plus the page cache). The Windows positional total is private plus the whole file, an upper bound, and the Windows mapped total is a lower bound, so the 10 MB gap there means nothing.
- **Cost per read.** Per read the mapped lookup is 4 us at p50 on all three hosts and the positional one 33 us on dlb2 (about 24 calls), 262 us on the loaded Mac and about 1 ms on Windows with 30 readers saturating (about 4 ms for a reader that wakes from a 100 ms sleep, the paced case). At the 300 reads/s line the gap is irrelevant (30 readers need 10 reads/s each). A read that decodes the node costs about the same in both mechanisms on dlb2 (379 k against 464 k reads/s) and 4 to 7 times more positional on the Mac and Windows.
- **Not measured here:** the page cache of the Windows positional readers (file size is an upper bound), more than one run of the non-gate cases per host, growth, and a positional reader that keeps the static index in its own memory.
- **Deviations from the probe of `snapshot_probe`.** Its code (`7194d0f7`) with: a `Mode` switch behind one `Snap` type; the mapped copies through atomic word loads and stores instead of `copy_nonoverlapping` (the writer too); the page copy in the writer through a buffer; the growth and several no-gate cases removed; the memory sample extended with the resident set and the page cache. The snapshot file was built once on the Mac (29 s through the store) and shipped by `scp` to dlb2 and bic-msi, so all three hosts read the same bytes. The probe was never committed and is deleted.


## 8. Memory, honestly

- A **reader** on the snapshot holds a buffer and counters: 5 to 49 MB across 30 processes (private, section 7), against 29.8 GB for 30 handles in the baseline (about 1 GB each). The file's pages sit once in the page cache, 173 MB here (it grows with the campaign, about 105 MB of bundles at 16 000 x 10x).
- A **writer** is a full handle: about 1 GB. So is a **fallback reader** while it lasts. E's saving is the processes that read and never write, and the stretches in which nothing external changed.
- The snapshot file on disk is about 105 MB of bundles, a 0.8 MB index and spare pages for the grace period: a page freed by an update cannot be reused for the grace (2 s), so the spare pool must cover 2 pages x rate x grace, about 77 MiB at 300 updates/s (probe report, section 3).

## 9. Not built

- A daemon, a background service, a reader table, a lock held by readers.
- Several writers (section 9).
- `Campaign` materialised in a reader, the op index in the snapshot, a typed zero-copy layout (rkyv or similar).
- Replacing or deleting the snapshot file while readers hold it on Windows (the probe only grew it, and only mapped), and growing it under positional readers (a growth costs nothing for them, since nothing is mapped; the mapped growth cost 27 ms a remap on Windows in the probe).
- Any change to the files of the campaign: the snapshot is derived data and can be deleted at any time; a reader then falls back.

### Several writers (not built; feeds `architecture_v1`)

Eliott asked whether writers could lock per unit (page) and write in parallel. Today's write path has these global things, each of which would have to be split first: **the write lock** is one advisory lock per campaign (`.rdm/lock`), and the write algorithm's steps 3 to 6 (read from disk, check, apply, update the cache) run inside it; **`tree_rev`** is one value over every node's rev, so any two writes conflict on it, and `expected_tree_rev` is judged under the lock; **the reverse index** (parent to children) and the **order keys** of siblings are shared by writes under the same parent, and an order-key rebalance rewrites siblings; **the op-id replay** reads the op index under the lock, and the index maps an op id to records anywhere in the campaign; **history** (amendments, comments, the git stamp's relation to them) is appended per node but ordered and verified campaign-wide. A per-page lock needs, at least: a lock per node or subtree in place of the campaign lock, a commutative or per-subtree `tree_rev`, a reverse index and order keys with per-parent ownership, an op index that is itself concurrent or partitioned, and a rule for the history's order. The snapshot would also need a free-page list and a stamp counter inside the file, since the probe's writer rebuilds both from the live root when it starts.

## 10. Cost of E's own build and the gates this note answers

- Build of the first snapshot: encode 0.2 to 1.5 s and write 0.1 to 0.5 s from a handle that is already open (probe, three hosts). Cold open is not E's cost.
- Gates of the leaf (spec): the I10 oracle for the E variant on three OS (depends on the ruling of section 5), the torn-read guard seen red, reads/s with 30 readers on the real store per host, the hot path without a mutex (section 4), the verdict against R08 section 3.

## 11. What is decided, and what is open

**Decided by the coordinator (2026-12-10).**
1. **Positional reads** (`read_at`, `seek_read`): no `unsafe`, no new dependency, `Cargo.toml` untouched. The mapped read stays a recorded lever (6 to 70 times faster per lookup; price: `memmap2`, one `unsafe` block with its `SAFETY` note, 27 ms per remap on Windows when the file grows). The numbers behind it: the positional read holds the 300 reads/s line with at least 88 times margin (bic-msi, 26 326 saturated reads/s), memory equals the mapped one once the page cache is counted (about 180 to 220 MB for 30 readers against 29.8 GB for 30 handles), and a planted torn write is detected on every host.
2. The read API of section 3: per node, owned values, no whole-campaign views.
3. A writer holds about 1 GB (section 8): accepted for this leaf, and stated plainly in its report.
4. The macOS 12 ms reader lag: accepted and stated, as for B's reads.
5. Step 2 scope: `snapshot.rs`, the publish call in `write.rs`, `ReadPath::Snapshot`.

**Open, for Eliott: the freshness rule (section 5).** Memory is a first-class cost and he has ruled correctness over latency on writes; (c) is the option that is both exact and low in memory, at the price of a larger build and of readers taking the lock. No engine code is written before his ruling.

## 12. What the build changed (step 2, 2026-12-10)

The brief of the build wins over this note where they differ; the code is `snapshot.rs`, the contract is `store.md` section
Snapshot. Each change, with its reason.

- **The freshness ruling is built as four tiers** (named files; the per-read signature check; a sweep after a gap or a moved
  git stamp; a full publish for a structural change), as the brief states them. The bound of tier 3 is the handle's
  `lock_timeout` (5 s, the wait of a writer): a reader that cannot take the lock inside it answers from the snapshot as it
  was, with `stale: true`. It should be reached only on Windows, where the sweep takes 6 to 43 s.
- **`SnapshotReader` takes `&mut self`**, not `&self` (section 3). The watcher drain needs `&mut`, and a reader is one per
  thread or process; a shared one sits behind its caller's mutex. The hot path itself takes no mutex.
- **Replies are `Answer { value, stale }`**, and a call about one node returns `None` for a node that is not there.
  `amendments_of(id)` is the amendments with a change naming `id`, `comments_of(id)` the comments with `node_id == id`, both
  by id. `referrers` is not offered: nothing needs it yet, and it is the one call that would make `targets_of` necessary, so
  `replace_record` is not split.
- **Layout, simpler than section 4.** One logical byte space over a table of pages (no separate index pages): the node
  records (sorted by id, 96 bytes: parent, order key, `rev`, where the bundle is) are the skeleton and the index in one;
  the file records (96 bytes: signature, racy flag, digest) are the stat section, sorted, with room for 4 096 files added
  since the last full publish; the bundles are in a heap with a quarter of slack each. A bundle that outgrows its room is
  appended and the old room counts as garbage; a heap a quarter of which is garbage asks for a full publish. Diagnostics are
  one list. The table's pages are listed in the root slot (up to 1 021 table pages, 1 TB).
- **The writer's step is the light republish itself.** After `write_through` it runs the same function a reader runs on named
  files, on the files the plan wrote, instead of encoding the changed bundles from its heap store. One code path, no second
  encoder. A change of shape goes to the full publish from its own store. The writer does not carry B's view of external
  changes into the snapshot (section 5, first sentence): the readers' tiers 1 to 3 do.
- **Light republish is exact for diagnostics by a stated rule.** A node file whose id, parent, name, order, references and
  kind are unchanged cannot change the cross-file diagnostics; it replaces the file's `unknown_key` warnings and its
  `mark_target` diagnostics, computed from the node and the amendments in its bundle (`mark_diagnostics_of`, `removed_items`:
  the store's own function, split in two). Anything else is a full publish. The note's "diagnostics from the skeleton"
  refactor is not built.
- **Free pages.** No free list on disk. A process keeps the pages it replaced for the grace period (`Options.snapshot_grace`,
  2 s); a process new to the file leaves unreferenced pages alone until the snapshot is older than the grace.
- **The first snapshot.** A reader that finds none builds a store, publishes, and drops the store; a handle under `snapshot`
  publishes on its first write, or on `publish_snapshot`.
- **Checksum.** The bundle checksum and the file digest are the cache's `digest` (SipHash with fixed keys), reused. It is
  stable within one toolchain; two builds that disagree republish each other's records and never answer wrongly.
- **Not built:** a reader that notices the file was deleted and recreated (it keeps its open file until reopened), the
  referrers, the mapped read.
- **Files touched outside `snapshot.rs` and `write.rs`:** `cache.rs` (`kept`, the one signature comparison, now used by
  `load_file`, the listing check and the snapshot; `listed_files`; `each_file`; `git_seen`), `store.rs` (`ReadPath::Snapshot`,
  `notifies`, `Options.snapshot_grace`), `gitstamp.rs`, `layout.rs`. In `crates/rdm-bench`, which this leaf does not own and
  which a new `ReadPath` breaks: `cells/read.rs` (three matches name the new variant beside `notify`) and
  `study/dictionary.json` (the allowed values of `read_setting`, held equal to `ReadPath::ALL` by a test).
- **A history call looks into gaps (fix after step 2).** `amendments_of` and `comments_of` cannot see a new file by the
  signature of a file they know. Like a call about the tree they now take the lock and sweep after a gap, an unarmed
  watcher or a moved git stamp, and answer `stale: true` only past the lock wait. A directory signature was considered and
  not built; it was not checked on the three file systems. What stays trusted is a healthy watcher that drops an event
  without raising a gap, as for `notify`.


## 13. Fix round 1: the plan (2026-12-10, before code)

The verifier found that the freshness contract of section 5 and 12 is broken in places. Each fix below has one red row, then
green, in the existing oracle (`tests/cache.rs`) or `tests/snapshot.rs`, by parameter; no new suite. All of it is in
`snapshot.rs` unless named.

**What this means for the next step.** Fixes 1, 2, 4 and 11 are small and local to `SnapshotReader`; 3 changes who holds
the lock across a full build (one process builds, the others wait and answer `stale`); 6 changes the digest of every file
record, so the layout number goes to 2 (an old snapshot is then rebuilt, not trusted). Two points need the coordinator's
eye: the digest swap in `cache::digest` (hot on cold open; measured, section below) and the heavier first Tree call of a
reader (fix 2).

| # | Fix | Red row | Mechanism (reuse named) |
|:--|:--|:--|:--|
| 1 | Drained names survive a failed republish | `tests/snapshot.rs`: an editor's change, the reader's lock wait is 50 ms and a test holds the lock: the call is `stale`; lock released; the next `tree_rev` must be exact and not stale. Red today: it answers the old snapshot, `stale: false`. | When a republish returns `false` or errs, the reader marks itself unknown (`unknown_since.get_or_insert(now)`, the field the gap already uses), so the next Tree or History call sweeps; a node call stays exact by its own file signature. No second set of names. |
| 2 | A reader opened after unwatched changes | `tests/snapshot.rs`: edit a file after the snapshot is published, then open a reader, then `tree_rev`: exact. Red today: old answer, not stale. | `open` takes the time before `Watch::arm` and sets `unknown_since = Some(that)`. A first Tree/History call sweeps once unless the snapshot was swept after the arm; Files calls never sweep. Cost: one sweep per reader that makes a tree call and opened after the last sweep (0.15 to 1 s Unix, 6 to 43 s Windows). The comparison becomes strict (`swept_ms > since`), so a same-millisecond sweep is not trusted. |
| 3 | One process builds | oracle row, N=4 reader threads whose `Fs` sleeps at the first node read of a build, after an outside `create`: the sum of `full_publishes` is 1, every answer exact. Red today: more than one build. | `republish` passes its held `WriterLock` to `publish_in_full`, which opens the store **under it** and calls a new `Store::publish_snapshot_held` (the body of `publish_snapshot` without `self.lock()`; `publish_snapshot` becomes lock + that, reused, not copied). A waiter that takes the lock afterwards sees the new generation: `refresh_files` finds equal digests and returns `Done`; the sweep is skipped when `meta.swept_ms > since`. A waiter past `lock_timeout` answers `stale: true`. Memory: one store, never 30. Price: the full build holds the lock for the cold-open time (4 s dlb2, 32 s Mac, 200 to 440 s Windows at 16 000 x 10x), so writers fail `Locked` after 5 s meanwhile; state it in the report. |
| 4 | Heal a racy or moved signature with an equal digest | oracle row: files younger than the racy window at publish, aged, a reader: the first call may read the file, the second must not (`Hooked` counts reads). Red today: every call reads. | `differs` returns "differs" also when the digest is equal but `!kept` and the new stat is no longer racy (`is_racy(mtime, now)`); `refresh_files` already rewrites the record in that case (the cache's refresh-on-equal-digest). While the file is still racy it is read per call, as the cache does, with no lock. **Windows exclusion** ("first read of a fresh run copy read 1 files again"): the copy gives files a fresh mtime, the snapshot records them racy, and nothing ever healed the record, so the first measured read re-read 1 file: this is finding 4 on the code path. It is not measured on Windows; the CI oracle and the coordinator's rerun confirm it. |
| 5 | `swept_ms` before the listing | `swept_ms_of(root)` (test-support, like `plant_torn_page`) against the time an observing `Fs` saw the first listing. Red today: later than it. | `Swept` carries `at_ms`, taken right after the lock; `refresh_files` writes it. `write_full` takes the time at its start. |
| 6 | Stable checksums | a golden value for `digest(b"...")`, in `cache.rs`'s test module. Red today: SipHash value. | `cache::digest` becomes the first 8 bytes of `Sha256` (`sha2` is already a dependency, `rev.rs`); one definition for the cache and the snapshot, so a record's digest still equals the cache's. `LAYOUT = 2`. `digest_for_bench` already times it: MB/s before and after on this Mac is reported before it is merged. |
| 7 | `shape()` cannot go stale silently | oracle row: every top-level key of a full leaf and a full directory is changed one at a time; the reader's diagnostics must equal a cold open's. | Invert the list: `shape` is the whole node minus a `CONTENT_ONLY` list of keys; a field added later is in the shape by default (a full publish, never a wrong answer). The existing light-republish row (`republishes == 1`, `full_publishes == 0`) catches a content key that was forgotten. |
| 8 | Per-call waste | `test-support` counter of `pread`s on the thread; a row asserts a warm `rev` makes at most a stated number (today about 2 x log2 nodes + 2 x log2 files + the 36 KB root read). | (a) `follow_root` peeks the 8-byte generation of each slot and reads the full root only when it moved (the dirty flag is only a writer's concern); (b) `node_at`/`file_at` read into a stack buffer, no `Vec` per probe; (c) a query records the pages (phys, stamp) it touched and checks each stamp once at its end instead of once per copy: a stamp that still equals the promise proves no rewrite began before that read, so every copy was whole. Not built: a page cache in the reader (memory per reader; recorded as the next lever if p30 still scales badly). |
| 9 | Bench ceiling | `rdm-bench` test: a write cell whose `stat` count is above the full path's fails. | `hold_to_signature`: for non-full paths each of `stat`, `list_dir`, `read` is `min(got, expected)`; more than the full path's count is a diff. |
| 10 | `calls`/`check_ns` | none | Kept: two clock reads per call (about 50 ns, against a call of 15 us or more), documented as instrumentation in `ReaderStats`; the bench reads them. If the coordinator prefers, they move to a `profile` span. |
| 11 | Absent node id | `tests/snapshot.rs`: `node(absent)` twice: `republishes == 0`. Red today: one republish a call. | `differs` stats first: a file with no record in the snapshot and none on disk is no change. |
| 12 | Growth under a steady write stream | none (read, not fix) | `Txn::new` offers free pages only when the pool is `quiet`: more than the grace (2 s) since the last publish. Under writes spaced closer than 2 s there is none, every publish allocates fresh pages (the root's pages, the page of each touched record, the meta page), so **the file grows without bound for as long as no 2 s gap occurs**, by a few 64 KiB pages a publish (roughly 0.3 MB at five pages; unmeasured). One gap of 2 s makes every unreferenced page reusable again; nothing ever shrinks the file. Not fixed here; to be ruled. |

**Reuse.** `take_lock`/`WriterLock`, `cache::kept`, `is_racy`, `digest`, `refresh_files` (heals), `rev::*`, `Watch` and
`unknown_since`, `Hooked`/`observing`, `age`. Nothing is copied.

**Report changes** (`01-report.md`), as the brief lists them: the host sentence for the Mac is removed; the torn-read row
says the windows had no concurrent writer and the guard is the planted page; the Windows sweep holds the lock 6 to 43 s and
writers fail `Locked` meanwhile; `children`/`subtree_rev` are O(all nodes) per call, unmeasured, and the extra-file area was
never measured filled; whether the oracle ran on three OS (it ran here only; CI runs it on merge).

**Footprint.** Cargo in the background on the shared target dir, by recorded PID; no benchmark; no scratch kept.

## 14. Fix round 1: what the coordinator changed and what the build did differently

- **Finding 2, no lock in the clean case (coordinator's change).** A sweep (after a gap, a moved git stamp, a failed
  republish, or the opening of a reader) compares the directories with the snapshot **without the lock**: listing, stat,
  `kept`, and bytes only for a moved signature. Nothing different: the reader records the sweep's start and the git stamp it
  saw in its own memory (`SnapshotReader.swept`), publishes nothing and answers exact. Something different: it takes the
  lock, looks at those files again under it, and republishes them as before. *Race, in two lines:* a writer part-way through
  a change shows up as a difference (the file is already replaced and the snapshot not yet brought up to it), and a
  difference is always looked at again under the lock, where no writer runs; a change that lands after the sweep began is a
  new event for the watcher, and the sweep only ever claims "equal as of when it began".
- **Finding 3.** The republish keeps its lock through the full build, so one process builds. A waiter that gets the lock
  next finds the files equal (`Outcome::Nothing`: nothing written, no commit, no new generation).
- **Finding 7.** Not a list of keys but a pattern naming every field of `Leaf`, `Directory` and `Step` with no `..`: a new
  field does not compile until it is placed in the shape or marked `_` with its reason. No test row: the compiler is the
  guard.
- **Finding 8.** `Image::read_into` into a stack buffer; `Live::run` defers the stamp check of a query to its end and
  re-checks each page once; `follow_root` reads two generations of 8 bytes. A call in `differs` and in the unlocked sweep
  runs against the generation held (`attempt_here`) and reads the root only if a page disagrees. A warm `rev` at 2 000
  nodes: 41 positional reads before, 26 after. Not built: a page cache in the reader (memory per reader).
- **Finding 6 (ruled).** `cache::digest` stays `DefaultHasher`. The header holds a fingerprint of it; a mismatch is read as another layout and the snapshot is rebuilt. Figures and reasons are in `01-report.md`, section 7.
- **Finding 10.** Kept, documented as instrumentation.
- **The open path is one builder too.** An opener that finds the snapshot missing, foreign or of another layout takes the
  lock, looks again, and builds and publishes only if it is still unusable; the others hold no store and re-read the snapshot
  when the lock frees (no tier 1 to 4 rule changes: this is before a reader has a snapshot).
- **How long an opener waits.** The lock has no staleness rule (the kernel releases it when its holder dies, so a held lock is
  a live process): it waits in slices of `lock_timeout` up to 120 slices (ten minutes at the default), past the longest full
  build measured (440 s on Windows).
- **If it gets no usable snapshot at all** (the wait runs out, the lock cannot be taken, the snapshot cannot be written) it
  answers from a store of its own, exact and a gigabyte at 16 000 x 10x, as before. A reader that gives the snapshot up
  mid-life (`give_up_snapshot`, a persistently torn page) is unchanged and still builds its own.

## 15. Cleanup round (2026-12-11)

- **A3, stamps over an unreadable root.** `Txn::rebuild` over a root that cannot be read started its stamps at 0 and found every page
  free, so a page could be rewritten with the very stamp an old reader was promised (the transient row saw page 2 keep stamp 2 with
  other bytes). Fix: with no base root `Txn::new` seeds the stamps with the clock (ms), above any stamp a counter from 0 can have
  reached; the pool's quiet rule is unchanged.
- **A1, A2.** A check that errors after the watcher was drained marks the reader unknown (`mark_unknown`, one method for the five
  places that did it by hand). A reader on a store of its own after it failed to get back to the snapshot is parked with the git
  stamp, and tries the snapshot again only when the watcher reports, a gap is raised (an unarmed watcher is one) or the stamp moves.
