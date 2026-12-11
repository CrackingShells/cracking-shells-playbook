<!-- Source of amendment A7. Approved by Eliott on 2026-12-11: "at least for Windows, we probably need it"; the full rebuild of today is too expensive. Estimate by code reading only (a read-only Sonnet analyst, 2026-12-10); line numbers refer to snapshot.rs before the module split of the cleanup round. -->

# Estimate: incremental publish for creates and deletes under option E (code analysis only)

Paths are relative to `crates/rdm-engine/src/` unless noted. "Read" = I read it in the code; "Inferred" = my reasoning, not run.

## The answer

**About 7 agent-hours for a Sonnet implementer (range 6 to 9), including verification and the 3-host measurement. One leaf, not a trivial change and not a hard one.** The layout does not fight it: nothing is stored per ancestor, bundles are addressed by absolute offset, and the file is copy-on-write with the root written last, so a shape change needs no new reader protocol. What exists covers about half the work: the light republish already handles content edits, new comments and new amendments (`snapshot.rs:1507-1624`), and the writer's in-memory store already applies create, delete and put incrementally (`write.rs:966-1019`). What is missing is three bounded pieces: room to grow the sorted node array, a "gone" mark on file records, and the writer-side branches that today return `NeedFull`. The remaining cost is tests and the Windows run (about 25 min of wall clock for the write cells, `01-report.md:73`).

Inferred per-write cost: +25 to 50 ms on Mac and Linux and +50 to 100 ms on Windows, instead of +450 to 490 ms and +3 200 ms (`01-report.md:38-50`). That is a 10 to 30 times cut on create and delete, and the writer's lock hold shrinks by the same amount.

## 1. The layout and what each change must touch (read)

One file, 64 KiB pages, a logical byte space the page table maps to physical pages (`snapshot.rs:9-23`). Two root slots with a check word, written last (`snapshot.rs:1302-1306`). Sections in logical order, as `write_full` lays them (`snapshot.rs:1381-1475`):

| Section | Addressing | Create | Delete (one node) | Move / rename / reorder |
|:--|:--|:--|:--|:--|
| Meta, 256 B at address 0 (`Meta`, `snapshot.rs:227-245`) | fixed | `nodes_n`, `heap_end`, `extra_n`, `tree_rev`, `published_ms` change | same, plus `garbage` | `tree_rev` (rename changes the node text, so its `rev`) |
| Heap: one bundle per node (`Bundle`, `snapshot.rs:432-437`), appended (`snapshot.rs:1326-1333`) | absolute offset in the node record, never an index | append one bundle at `heap_end` (a new tail page) | none to write; its `cap` goes to `garbage` | rewrite in place or append (`place`, `snapshot.rs:1316-1323`), already works |
| Files section: 96 B per record file, sorted by `(kind, name)`, binary search (`snapshot.rs:837-851`) | index | none: new files go to the **extra** section, 4 096 slots, searched linearly (`snapshot.rs:852-865`, `1586-1592`) | **no way to remove a record** without breaking the binary search | none |
| Nodes section: 96 B per node, **sorted by id, contiguous**, binary search (`NodeRec` `snapshot.rs:310-319`, `find_node` `789-801`) | index | **shifts every record after the insert point** (mean 0.77 MB, max 1.5 MB at 16 000 nodes: 12 to 24 pages) | same, shifting down | in place: parent, order, `is_dir`, `rev` are fields of the record, the sort key (id) does not move |
| Diagnostics: a JSON blob, rewritten by append (`snapshot.rs:1346-1353`) | `diag_off` | cross-file rules may change | may change | may change (orphan, cycle, name collision) |
| Subtree hashes | **not stored**: `subtree_rev` and `children` are computed from the node records' `parent` and `order` (`snapshot.rs:1007-1058`) | nothing to propagate to ancestors | nothing | nothing |
| Links / referrers | **not in this snapshot** (no section, no reader call; the read API is `snapshot.rs:1985-2115`) | none | none | none |
| `tree_rev` | meta field, recomputed from a full scan of the node records (`snapshot.rs:1605-1613`) | already done on every content edit | same | same |

So the change is bounded except for one thing: **the node array's tail shifts**, and the array has no room after it, because `write_full` puts `heap_end` right behind it (`snapshot.rs:1461-1465`), so the next appended bundle sits there. The file records need only a "gone" flag. Everything else (bundles by offset, no ancestor hashes, no link index) is already shift-free.

Two things the design note had and the code does not (read): no separate skeleton section and no referrer section (`00-design.md:59-60` against `snapshot.rs:9-23`). The nodes section is the skeleton.

## 2. What the light republish does, and how readers detect a change (read)

- It never writes the file in place and never replaces it. `Txn::write` stages pages (`snapshot.rs:1248-1277`), `put_page` writes each to a free or new physical page, stamp first then bytes (`1210-1218`), `commit` writes the new table pages and then the root slot (`1280-1313`). No `rename`, no truncate except the first-time `set_len` (`snapshot.rs:642-644`).
- A reader holds the table and the meta of one generation together (`Live::follow_root`, `913-925`), reads each page and re-reads its stamp (`read_logical`, `693-722`); a mismatch is `Torn`, retried from the root up to 64 times (`929-942`). Bundles carry a checksum (`473-483`). A reader mid-call therefore sees a consistent older generation or retries; it cannot see half of a shift.
- Freshness is per file signature plus watcher plus git stamp (`2174-2276`). It is the same for a full publish and a light one: both run under the lock after `write_through` (`write.rs:454-461`).
- Inferred: a shape change needs no new protocol. It is more logical pages replaced in one generation. On Windows the file-sharing profile does not change (positional reads and writes on one open file, no replace, no delete); the cost changes, not the safety.

## 3. The writer's in-memory store (read)

`write_through` already does the incremental form for creates, puts and deletes: `revs` insert and remove, `reverse.replace_record(..., Some | None)`, `ops.replace_node`, `file_diags`, `entries.wrote_node` and `entries.deleted_node` (`write.rs:975-1001`); comments and the amendment likewise (`1002-1017`). Children are derived from `parent_id` (`snapshot.rs:1007-1023`), not stored. **Missing:** nothing for the heap store. The campaign value is replaced whole each write (`write.rs:975`, `383`), which is part of the 150 to 220 ms the write already costs; the snapshot's incremental publish does not depend on it. Cross-file diagnostics live in `Campaign::diagnostics()` (`rdm-schema/src/campaign.rs:343`, rules at `142-329`) and `Store::diagnostics` (`store.rs:371-378`).

## 4. Candidate designs

**A. Slack and shift in the node array; writer path only (recommended).**
- Reuse: the whole light path (`refresh_files`, `Txn`, `find_node`, `place`, `append`, the tree_rev scan, the `garbage` compaction rule at `1620`), the extra-files section for the new file record, the writer's store for diagnostics.
- New: a `nodes_cap` field in `Meta` (room: the encoded meta is about 210 of 256 bytes) and slack of say 1 024 records after the array in `write_full`; `Txn::insert_node` and `remove_node` (read the tail with `Txn::read`, write it back one slot over; at most 24 pages, under `FLUSH_PAGES` = 128, `snapshot.rs:78`); a `gone` bit in `FileRec` (byte 1 holds `racy` today, `snapshot.rs:401`), honoured by `find_file`, `sweep` (`1745-1789`) and the extra scan; in `refresh_files` the three `NeedFull` branches for node files (`1530-1532` removed node, `1554-1555` new node, `1661-1663` shape change) become create, delete and in-place patch of `parent/order/is_dir`, **when called from the writer**; diagnostics from `store.diagnostics()`; `LAYOUT` 1 to 2 (`snapshot.rs:64`, checked at `670`, so an old reader falls back).
- Reader side: **no change** (`find_node`, `scan_nodes`, `children`, `subtree_rev` read `nodes_n` from the meta of their generation).
- Freshness risk: low. Same generation protocol; the stat-signature check is untouched. A slack that runs out returns `NeedFull`, which is today's behaviour.
- Per-write cost (inferred): the light replace is +12 to 15 ms (Mac, Linux) and +24 ms (Windows). A create adds the tail shift (about 12 pages read and written, a few ms with no fsync, there is none in `snapshot.rs`), one appended bundle and one extra-file record; a delete of 10 nodes adds one shift of at most 24 pages (do all removals in one pass) and 10 gone marks. Expect +25 to 50 ms, Windows about 2 to 3 times that. Slack exhaustion costs one full publish per 1 024 net creates, about 0.5 ms amortised.

**B. Overflow node section plus periodic compaction.** New nodes go to a small sorted side array (like the extra files); deletes tombstone in place. No big shift, so it saves about 3 to 5 ms (inferred). But `find_node` and `scan_nodes` must read two arrays and handle a node that is deleted and re-created, which puts the change on the reader, where a mistake means an old answer marked fresh. Not worth the saved shift.

**C. Per-bundle files or per-subtree sections.** Gives up the single copy-on-write file and its stamp protocol, adds many files on Windows (the Windows write cost is already six times the Mac's), and rewrites the reader. Rejected.

Writer-only is deliberate. A **reader** that republishes (an external hand edit, `git checkout`) has no store and cannot derive the cross-file diagnostics (`00-design.md:98`), so it keeps today's `NeedFull` on a shape change. That path is rare and stays 0.5 s (3 s on Windows) per event.

## 5. The work, tests and effort for A

| Piece | Agent-hours |
|:--|--:|
| `Meta.nodes_cap`, slack in `write_full`, `LAYOUT` 2, decode of the old layout rejected | 0.5 |
| `Txn::insert_node` / `remove_node` with the page-budget check | 1.5 |
| `gone` flag in `FileRec`, `find_file`, `sweep`, extra scan | 1.0 |
| Writer branches in `refresh_files` (create, delete incl. subtree, move, rename, reorder), `garbage` accounting, diagnostics from the store, parameter on `publish_written` to tell the writer path from a reader's | 1.5 |
| Tests (below) | 1.5 |
| 3-host measurement with `rdm-bench matrix` write cells `create` and `delete_subtree_10`, 3 runs, 16 000 x 10x; most of it is waiting for Windows | 1.0 |
| Verifier pass and fixes | 0.5 to 1.0 |
| **Total** | **7 (6 to 9)** |

**Tests, by extending what exists:**
- The oracle already runs every `ReadPath::ALL` row of `tests/cache.rs` (loops at `cache.rs:297`, `511`, `569`, `741`, ...) and, for `Snapshot`, compares the reader with a cold open call by call: `tree_rev`, diagnostics, `node`, `rev`, `children`, `subtree_rev`, `amendments_of`, `comments_of` (`cache.rs:158-236`, called from `read_same`, `238-249`). Its structural rows (create, delete, move, rename) therefore already exercise the new code with **no new suite**; they must stay green.
- Add one thing the oracle cannot see: a test-support counter on `Pool` (`snapshot.rs:1068`) for full against light publishes, and one assertion per structural row that it was light. That is the gate "no full publish on a structural write".
- Parameters, not suites: a slack size option (like `snapshot_grace`, `store.rs:102`) set to 2 so the compaction row hits `NeedFull` in a small tree; a row that deletes the last node of the sorted order and one that creates before the first (shift extremes); delete then re-create of the same id (the gone flag).
- `tests/snapshot.rs` (planted torn page, `26-52`) stays as the torn-read guard; add a variant that plants it on a page the shift rewrote. `crash_kill.rs` already kills a writer; point one case at a create with the snapshot setting to check the `dirty` flag path (`mark_dirty`, `snapshot.rs:1200-1207`).

## 6. What makes it hard, and what I would watch

1. **The shift itself (moderate).** Off-by-one at the slack edge and the sorted invariant are the likely bugs; the oracle's every-node loop catches them. Not hard.
2. **Subtree hash propagation: not an issue** (not stored). Stamp protocol: not an issue (unchanged). Windows file sharing: not an issue for safety; cost is the unknown, so the Windows write cells decide whether +50 to 100 ms holds.
3. **File growth under a steady write stream (existing, worse with this change; inferred, not measured).** `Txn::new` hands out reusable pages only if `published_ago >= grace` (2 s default, `store.rs:114`) (`snapshot.rs:1137-1145`), and every publish sets `published_ms` (`1615`). A writer that publishes more often than every 2 s therefore never reuses a page and the file only grows, by about 0.3 MB per light write today and about 1 to 2 MB per create with the shift. The bench's few-writes cells would not show it. The implementer should measure file size after a burst of 1 000 creates before and after, and relax the gate to the process's own `retired` list (`1136`) if it grows.
4. **Diagnostics from the store (cheap to write, cost unknown).** `Store::diagnostics` iterates every node and every amendment for the mark diagnostics (`store.rs:382-389`); I did not time it at 208 000 records. A full publish calls it too (`snapshot.rs:1467`), so its cost is inside the 450 ms, not separable. If it is more than a few ms the implementer keeps the old list and swaps only the cross-file rules (the `DiagEdit` pattern, `1501-1505`).
5. **Side finding (read, not run).** `differs` returns true whenever the snapshot holds no record for a file, even if the file is also absent (`snapshot.rs:2259-2261`); the republish that follows finds nothing to do (`1526-1535`) but still commits a new generation (`2310-2311`). A read of a node id that does not exist would take the lock and publish on every call. Check this before the leaf relies on deletes being cheap for readers; the gone flag in A fixes it if `differs` treats a gone record as "held, absent".
6. The extra-files section (4 096 slots, `snapshot.rs:76`) fills with every new file, including the amendment each write creates, so a full publish returns about every 4 000 writes whichever design is chosen. At 0.45 s that is about 0.1 ms a write. Raising the cap is a one-line option if it matters.

## 7. Not established

No code was run and nothing was built. All per-write costs are scaled from the light-republish measurements in `01-report.md:38-50`; the real numbers come from the leaf's own 3-host run. I did not read the rdm-bench harness beyond the oracle's call sites.
