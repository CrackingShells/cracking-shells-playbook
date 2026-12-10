# Design note: patch the shared snapshot in place on a structural write

**What this means for the next step.** A create, delete, move or rename made by the writer can be published as a patch of the
snapshot file, for about 25 to 50 ms on Mac and Linux and 50 to 100 ms on Windows, instead of the full rebuild (+460 to +490 ms,
+3 170 ms on Windows). Almost everything it needs exists: the light republish (`Txn`, `refresh_files`) and the writer's
incremental store. What is new is bounded: room after the sorted node array, a "gone" mark on file records, the writer's
branches where `refresh_files` answers `NeedFull` today, and one change to the page pool that keeps the file from growing
without bound. Reader-side behaviour does not change. This note waits for the coordinator's go; no engine code is written.

Paths are in `crates/rdm-engine/src/` (the snapshot is now `snapshot/`). Inputs: `02-incremental_publish_estimate.md` (its
line numbers predate the split; every one was re-located below), E's `00-design.md` sections 12 to 15, `01-report.md`
sections 3, 7, 8.

## 1. Writer path only

The writer is `Store::publish_written` (`write.rs:170`, called at `write.rs:466` after `write_through`), which calls
`snapshot::publish_written` (`publish.rs:448`). Only that call may take the new branches. A reader that finds a shape change made
by another process (a hand edit, `git checkout`) reaches `SnapshotReader::republish` (`reader.rs:633`), still gets
`Outcome::NeedFull` and still takes the one-builder full publish (`publish_in_full`, `reader.rs:670`).

**Why.** A reader holds no store. The patch needs the cross-file diagnostics (duplicate id, parent missing, cycle, name
collision, dangling reference, root rules: `rdm-schema/src/campaign.rs:142-329`), and those need every node. The writer has
them already: `Store::diagnostics()` (`store.rs:371`) over the campaign it just rebuilt. Deriving them from the node records
is the "diagnostics from the skeleton" refactor E decided not to build (`00-design.md` section 12); it is still not built.

**What it costs a reader, and the estimate got this wrong.** The estimate says that path "stays 0.5 s (3 s on Windows) per
event". That is the writer's full publish, which starts from a store already in memory. A reader's full publish opens a store
under the lock first (`publish_in_full`: `CachedCampaign::open`, then `publish_snapshot_held`), so it costs the cold open:
about 4 s on dlb2, 34 s on Mac (`01-report.md` section 7: first build 33.8 s), 200 to 440 s on Windows, with the lock held
and writers failing `Locked` after 5 s meanwhile (`00-design.md` section 13, row 3). It is rare and unchanged; this leaf does
not make it better or worse. It does mean that "writer only" is the cheap half, and an outside structural edit is the
expensive half. Both are stated in the report.

## 2. What is reused, and where the new code sits

| Reused | Where (colgrep hit) | Used for |
|:--|:--|:--|
| `Txn` (open, `write`, `commit`, `put_node`, `place`, `append`, `put_diagnostics`) | `snapshot/txn.rs:28-327` | the one transaction: stage pages, write new pages, root last. New: `splice_nodes` here. |
| `Pool` and the quiet rule | `txn.rs:13`, rule at `txn.rs:90-98` | page reuse (section 5, risk 1). One change, in place. |
| `refresh_files`, `commit_outcome`, `DiagEdit`, `Outcome` | `snapshot/publish.rs:170`, `157`, `150`, `132` | the three `NeedFull` branches (node file gone, new node file, node shape change) get a writer arm. One code path with the reader; the reader's arm stays `NeedFull`. |
| `refresh_node`, `refresh_comment`, `refresh_amendment`, `marks_of` | `publish.rs:293`, `343`, `366`, `330` | bundle building for a patched or new node, unchanged |
| `publish_written`, `publish_full` | `publish.rs:448`, `10` | the writer's entry and its fallback |
| `find_node`, `find_file`, `scan_nodes`, `read_bundle` | `snapshot/format.rs:781`, `831`, `796`, `814` | `find_node` is extended to return the insertion point when the id is absent (like `slice::binary_search`), not copied into a second search |
| `node_rec`, `shape`, `FileRec`, `Meta` | `format.rs:458`, `380`, `236`, `91` | new `NodeRec` from a node; the flag byte of `FileRec` gets a bit; `Meta` gets one field |
| writer's incremental store | `write.rs:973` `write_through`; `store.rs:371` `diagnostics`; `links.rs:133` `ReverseIndex::referrers` | diagnostics; and the comments and amendments that already name a node id being created (see 3) |
| `RecordKind::is_record_file` | `layout.rs:157` | the filter at the head of `refresh_files`, already there; the gone-aware sweep uses it too |
| `layout::check_stem` | `layout.rs:103` | the file-name against id check in `refresh_node`, already there; a created node goes through it |
| `clock::unix_ms` | `clock.rs:5` | `published_ms`, `at_ms`, already there |
| `Options.snapshot_grace` | `store.rs:102` | the model for one new option, `snapshot_slack` (section 3) |

New code and where it sits: `Txn::splice_nodes` (txn.rs); `gone` in `FileRec` and `nodes_cap` in `Meta` (format.rs); the writer
arm and the `Source` parameter in `refresh_files` (publish.rs); two light/full counters on `Pool` (txn.rs, section 6). Nothing in
`reader.rs` or `live.rs` except the two gone checks in `differs` and `sweep`. No second encoder, no second search.

`refresh_files` gets one new parameter, `Source<'a> { Reader, Writer(&'a Store) }`. `commit_outcome` passes it through;
`publish_written` passes `Writer(&*store)` (the pool is taken out of the store first, as it is today).

## 3. Layout and the writer's operations

**The node array.** Today `write_full` puts `heap_end` straight behind the 96-byte records (`publish.rs:118`), and every later
bundle is appended there, so a record inserted in sorted order has nowhere to go. Change: `Meta.nodes_cap` (the encoded meta is
210 of 256 bytes; one `u64` makes 218) and `write_full` sets `heap_end = nodes_off + (nodes_n + slack) * 96`. The slack is not
written, so it costs no file space until a splice reaches it. Default slack 1 024 records (96 KB), as `EXTRA_CAP` is 4 096.

**When the slack runs out.** The count is known before any page is written (the new nodes of the plan are decoded first,
then `nodes_n + adds - removes` is compared with `nodes_cap`). If it does not fit, `refresh_files` returns `NeedFull`, the
writer publishes in full (which re-opens 1 024 more), and the full publish is counted on the pool (section 6). Cost: one
full publish per 1 024 net creates (0.45 ms a create on Mac; 3.2 ms on Windows). The decision is taken before the splice writes its pages (the
bundles appended earlier are only staged in memory), so a fall-back leaves nothing committed.

**Create.** A node file that is new to the snapshot: decode it, `check_stem`, build its bundle (the node, plus the comments and
amendments that already name that id, from `store.reverse().referrers(id)` and the store's maps: empty for a fresh id, needed
for a re-created id), `append` it to the heap, queue its `NodeRec`, add its file record to the extra section (the existing
path, `publish.rs:249-254`). All node files of one plan are queued, then `splice_nodes` runs **once** (phase 1); comments and
amendments follow (phase 2), because an amendment names the node it created and `refresh_amendment` looks the node up.
`BTreeSet` order already puts node files before comments and amendments (`kind_byte`), so phase 1 is a split of the existing
loop, not a re-sort.

**`Txn::splice_nodes(add, remove)`.** One lower-bound search for the lowest affected index; one `Txn::read` of the tail from
there; a merge in memory (sorted adds in, removed ids out); one `Txn::write` of the result at `nodes_off + i * 96`; `nodes_n`
updated. The pages written are the tail's: mean 12 pages (0.77 MB), at most 24 (1.5 MB) at 16 000 nodes, under
`FLUSH_PAGES = 128` (`snapshot/mod.rs:96`), so no flush half-way through. Each is a new physical page (copy on write).

**Delete.** A node file that is gone and held: its `NodeRec` is queued for removal, its bundle `cap` goes to `meta.garbage`
(`place` already accounts it the same way), its file record is marked `gone`. A subtree of 10 nodes is one splice. The
existing 25 % garbage rule (`publish.rs:286`) still triggers a full publish when too much heap is dead.

**The gone mark.** Byte 1 of a file record holds `racy` as 0 or 1 (`format.rs:263-266`). It becomes flags: bit 0 racy, bit 1
gone. A record cannot be removed from the sorted section without breaking the binary search, so a deleted file keeps its
record, marked. Three consumers read it, and only three read file records: `refresh_files` (a gone record is "not held" but its
slot is reused if the file comes back, so a delete then a re-create of the same id writes the same slot and does not fill the
extra section), `differs` (`reader.rs:604`: stat missing and record gone is no change; stat present and record gone is a
change) and `sweep` (`publish.rs:395`: a gone record that is not listed is no change). A gone record is dropped by the next
full publish. `LAYOUT` goes 1 to 2 (`mod.rs:80`): an older reader or snapshot is rebuilt once, as the foreign-layout path
already does (one full build per repository at upgrade, 34 s Mac, minutes on Windows).

**Move, rename, reorder: a patch, not delete plus create.** The id does not change, and the id is the sort key, so nothing
shifts. A move changes `parent_id`, `name` and `order` of one node file; a rename changes `name`; a reorder changes `order`
and can rewrite siblings (the rebalance row of `tests/cache.rs:1061`), each one more node file. All are the same operation:
rewrite the `NodeRec` (`parent`, `order`, `is_dir`, `rev`; from `node_rec`) and the bundle in place (`put_node`: in place when
it fits the bundle's room, else appended, as today). Today `refresh_node` returns `None` when `shape(old) != shape(new)`
(`publish.rs:314`); with `Source::Writer` it patches instead. Compared with delete plus create: no splice at all (so no 12
pages), no new bundle, no gone mark, no extra-section slot, no garbage. It is the cheaper by the whole splice, and it is the
simpler one because there is a single transition per node.

**Nothing to propagate.** Subtree hashes and `children` are computed from the records' `parent` and `order`
(`live.rs:194` `children`), and there is no referrer section. A moved subtree changes one record.

**Diagnostics.** The writer's arm sets the list to `store.diagnostics()` (the function the full publish calls: one definition,
no drift), written with `put_diagnostics` only if it differs from the list in the snapshot, as the light path does today
(`publish.rs:267`). Its cost at 208 000 records is not measured (risk 2).

## 4. Consistency: stamps and generations

One write is one `Txn` and one root. All of a structural write's changes (the shifted array, the new bundle, file records and
gone marks, diagnostics, `nodes_n`, `tree_rev`, `published_ms`) are staged and become visible together when `commit` writes the
root slot, last. No intermediate root exists, so a reader cannot see half of a create or delete, marked fresh or otherwise.

- **Pages.** Every changed page is a new physical page with a new stamp written first, then its bytes (`put_page`,
  `txn.rs:172`). The pages of the generation a reader holds are not overwritten while a live root names them
  (`taken` in `Txn::new`) and not rewritten for the grace period. A reader mid-call finishes on the old generation or finds a
  stamp mismatch and starts again from the root (`Torn`, up to 64 retries): the existing protocol, unchanged. The array shift
  adds pages to that protocol, not a case to it.
- **Crash.** `mark_dirty` is set at the first page write and cleared after the root. A writer killed in between leaves dirty set;
  the next `Txn::open` refuses it (`txn.rs:122`) and the writer publishes in full. `crash_kill.rs` already kills a writer under
  the snapshot setting; the leaf points one existing case at a create (no new file).
- **Freshness.** Unchanged: per-file signature, watcher, git stamp. The writer's arm leaves `swept_ms` and `git` alone as the
  light path does (`swept: None`). The writer's own change is visible to a concurrent reader as "file differs from the record"
  until the commit, so the reader waits on the lock and then finds the files equal and writes nothing (`Outcome::Nothing`),
  as for a content edit today. For a deleted file the reader finds a gone record and no file: no change.
- **Failure inside the writer arm.** Anything that returns `NeedFull` or an error before commit drops the `Txn`; its written
  pages are unreferenced and are reused later. The writer then publishes in full from its store. Never a half publish.
- **Guards.** The oracle compares every call with a cold open after each row (section 6); that is where a wrong shift or a lost
  gone mark is seen. The planted-torn-page guard (`tests/snapshot.rs`, `a_torn_page_is_stopped_by_its_stamp`) is page-generic
  (stamp against table), so a page of the shifted array is covered by it; no variant is added for it (it would pass or fail
  for exactly the reasons the existing one does).

## 5. Cost per write at 16 000 x 10x, and two risks

Baseline measured (`01-report.md` section 3, 3 runs, `process` durability): a content edit costs +15 (Mac), +12 (dlb2), +24
(bic-msi, Windows) ms over `notify`; a structural write costs today +460/+419, +489/+490, +3 167/+3 237 (create/delete).
The targets below are inferred from the light path, not measured (the estimate's figures, checked against the code); the
measurement is step 3, and a figure that misses is reported as measured.

| Per write, over `notify` | Today (full) | Target (patch) | Cut |
|:--|--:|--:|--:|
| Mac, create / delete_subtree_10 | +460 / +419 ms | +25 to 50 ms | 9x or more |
| dlb2 (Linux), same | +489 / +490 ms | +25 to 50 ms | 10x |
| bic-msi (Windows), same | +3 167 / +3 237 ms | +50 to 100 ms | 30x or more |

What dominates, in order, for a create at 16 000 nodes: (a) the fixed part of every light republish: opening the table,
reading the 16 000 node records to recompute `tree_rev` (1.5 MB), writing the table and root: 12 to 24 ms, measured; (b) the
splice: about 12 pages read and written (0.77 MB mean) over the 5 or so a content edit writes; (c) `Store::diagnostics()`
(unmeasured); (d) one `find_file` per file in the plan, each of which reads the whole extra section when the file is not in the
sorted one (up to 393 KB): 2 lookups for a create, 11 for `delete_subtree_10`, so up to 4 MB read and decoded for a delete.
(d) is the one to watch on Windows; the coordinator's ruling (section 10) is that it is built now: the extra section is read at most once per transaction.

**Amortised spikes the median hides.** The cells time one write per run, so they will not show the full publish that comes
every 1 024 net creates (node slack) or about 2 000 creates (a create adds two file records to the 4 096-slot extra section). The
report states them separately: 0.45 s (Unix) or 3.2 s (Windows) once per that many writes.

**Risk 1: the file only grows under steady writes.** Read in the code, not measured. `Txn::new` offers unreferenced pages
only when the pool is `quiet`, more than the grace (2 s) since `meta.published_ms` (`txn.rs:90-98`), and every publish sets
`published_ms` (`publish.rs:281`). Writes closer than 2 s therefore never reuse a page. Today that is about 0.3 MB a light
write; with the splice it is 0.8 to 1.6 MB a create, so a burst of 1 000 creates would add about 1 GB. Change, in `Pool`/`Txn`
only: pages this process retired more than the grace ago are offered for reuse whether or not the pool is quiet (today
`retain` drops them from `retired` and they wait for a quiet gap). This is the same safety argument as the quiet rule, no
weaker: a page this process retired is not named by any live root; a reader that is slower than the grace is caught by the
stamp (a reused page gets a new stamp, so the old promise mismatches and the reader retries). The quiet path stays for a
process new to the file. Bound after the change: the file holds the live pages plus the pages retired in the last grace
window, about (writes per 2 s) x (pages per write): at 5 writes a second and about 17 pages a write, about 11 MB, constant,
against unbounded. A probe at the start of step 2 (burst of 1 000 creates, file size before and after, on the Mac, with
today's code and with the change) records the answer; the guard is in section 6.

**Risk 2: `Store::diagnostics()` is untimed at 208 000 records.** It copies the per-file diagnostics, clones the campaign's
(already computed in the write), runs `mark_diagnostics` over every node, and sorts (`store.rs:371-389`). It already runs
inside the full publish (`publish.rs:120`), so it is inside the 450 ms, not separable. Probe at the start of step 2, with the
existing span `store.diagnostics` (`span!` at `store.rs:372`) on one create at 16 000 x 10x on the Mac, answer recorded. Rule: up
to about 5 ms the writer arm keeps `store.diagnostics()` (one definition, no drift). Above that the arm keeps the snapshot's
list and replaces only the cross-file rules with `campaign.diagnostics()` plus the `DiagEdit` the light path already builds for
the files of the plan (`publish.rs:149`), at the price of a list of the campaign rules that must stay in step with
`campaign.rs`; the oracle's diagnostics comparison would catch a drift. The side finding of the estimate (`differs` takes the
lock for an absent id) is already fixed: `(None, None) => false` (`reader.rs:613`, E's finding 11); the gone mark extends that
case, it does not introduce it.

## 6. Tests (designing-tests, software)

Who relies on what, and the guard that sees it:

- **A reader's answer equals a cold open's after any structural write** (every agent that reads through the snapshot). Guard:
  the existing oracle, by parameter, not a new suite. Rows exist for a node created with a link, moved, deleted, a node with a
  history `op_id` deleted (`tests/cache.rs:646-770`), each run under `ReadPath::Snapshot` with a fresh reader and a kept one.
  Rows added by parameter: a rename alone, a reorder alone (with a sibling rebalance), a delete of a subtree of several nodes
  then a create of the same id (the gone slot and the recovered history), a create that sorts before the first id and one after
  the last (the shift extremes), and a create that exhausts the slack. The last needs `Options.snapshot_slack` (default 1 024),
  set to 2 in that row, as `snapshot_grace` is set small in others: one more option, chosen over 1 025 writes in a debug build.
- **A structural write is published in place** (the purpose of the leaf). The oracle cannot see this: a fall-back to the full
  publish is always correct, only slow. This is the one new guard: `Pool` keeps two counters, light and full publishes, read
  through a test-support accessor (as `plant_torn_page` is); each structural row asserts full stays 0 (1 on the slack row,
  where it is the counted fall-back). Mutation: make the writer arm return `NeedFull` for a delete: the row goes red on the
  counter and stays green on the oracle. Seen red before green.
- **The file does not grow without bound under steady writes** (the risk 1 change). One guard: with a small grace (a few
  hundred ms) and writes spaced shorter than it, the snapshot length after a burst is within a stated number of pages of its
  length after the first third of the burst. Mutation: restore the quiet-only rule; the length grows with the burst. Justified
  because nothing else sees growth, and the change touches page reuse, where a wrong reuse is a wrong answer.
- **Unchanged and kept:** the planted torn page, the one-builder rows, the watcher and lock-timeout rows. `crash_kill.rs`: one
  existing case points at a create.
- **Mutation checks to run, results in the report:** no shift (append unsorted) goes red in the every-node loop; gone mark
  ignored goes red on delete-then-create; `nodes_cap` not honoured goes red on the slack row; a node patched without its
  `rev` goes red on `tree_rev`.
- **Confirms:** any red/green written to prove a fix is run red then green, recorded in the report, and deleted before the
  commit. **Probes** (answered, not kept): diagnostics time; file growth before and after.
- **Not tested, on purpose:** the per-OS write cost (step 3 measures it); a concurrent reader against the splice (single
  generation by construction; the stamp protocol is the guard and is unchanged).

## 7. Not built

- A reader-side structural patch, or diagnostics from the node records (section 1).
- Option B (overflow node section with tombstones) and option C (a file per bundle or subtree): in the estimate, rejected.
- Chunked slack that grows in place, or a larger or hashed extra-file index; `EXTRA_CAP` stays 4 096 (a full publish every
  ~2 000 creates).
- A free list on disk, a shrinking or truncating of the snapshot, a page cache in the reader, a mapped read.
- Avoiding the second page read in a page-aligned `Txn::write` of the splice; a splice of only the changed run instead of the
  whole tail (the tail is the sorted array, so it is the run).
- A change to the oracle's structure, a new suite, or a new bench cell.

## 8. Measurement plan for step 3 (nothing is run now)

Cells and hosts, from the brief: the write cells `create` and `delete_subtree_10` under `snapshot` against `notify`, 3 runs per
host, on the Mac, dlb2 and bic-msi, at 16 000 x 10x, `process` durability; in the same host window the node read cells with 1
and 30 readers on the Mac and bic-msi (the reruns E's fix rounds left: Mac 30-reader scaling, Windows runs excluded before the
racy-signature fix). `notify` is rerun in the window as the baseline, not taken from E's data. It is a **new run version**: the
snapshot code changed on every row; the `notify` rows share the harness and are re-measured, so no E run is invalidated.
Order randomised and load recorded, as the campaign rules say; one heavy job per host. The amortised full publish is reported
beside the median (section 5).

Wall clock, estimated from E's logs (`data/step3/*/matrix_*.log`, `01-report.md` section 3):

| Host | Cells | Estimate | Basis |
|:--|:--|--:|:--|
| Mac | 2 write cells x {snapshot, notify} (about 78 to 95 s a cell of 3 runs) | about 6 min | E's Mac write log |
| Mac | node read, 1 and 30 readers (about 181 s a cell) | about 6 min | E's Mac reader log |
| dlb2 | 2 write cells x {snapshot, notify} (about 19 to 41 s a cell) | about 2 min | E's dlb2 write log |
| bic-msi | 4 write cells (copying the working copy dominates: notify took 14 min for 3 cells, so about 5 min a cell) | about 20 min | `01-report.md` section 3 and the Windows note |
| bic-msi | node read, 1 and 30 readers (the p30 call took about 17 min) | about 35 min | same |

Mac about 15 min with set-up; dlb2 about 4 min; bic-msi about 55 to 60 min, inside the 75-minute cap of the last Windows plan.
The three hosts run in parallel (one job each). On Windows the snapshot cells are now cheaper than the notify ones to run,
since a write no longer waits 3 s.

## 9. Steps and what each leaves

Step 2 (`perf(rdm-engine): publish a structural write in place`): the probes first (diagnostics time; file growth), then
`Meta.nodes_cap` and `LAYOUT` 2, `splice_nodes`, the gone flag and its three consumers, the writer arm, the `Pool` reuse change,
the counters, the oracle rows and the two guards; mutations run and recorded; confirms deleted; hygiene run. Step 3: section 8.
No new dependency; `Cargo.toml` and `Cargo.lock` are not touched; no benchmark and no host is used before the go.

## 10. Rulings of the coordinator, and what was built (step 2)

1. **One read of the extra section per transaction.** `find_file` is now `find_files(img, &[(kind, name)])`
   (`format.rs`): a binary search of the sorted section for each file asked for, then one read of the extra section shared by
   every file that search did not find. `find_file` is the one-file call of it (used by `differs`); `refresh_files` asks for
   every record file of its plan once, up front. The record decoding is the one `FileRec::decode`; nothing is copied. A delete
   of 10 nodes reads the extra section once (at most 393 KB), not eleven times. Step 3 times it as its own stage.
2. **Counters.** The light and full publish counters on `Pool` are asserted inside the existing oracle rows
   (`tests/cache.rs`, `in_place`), not in a test of their own. The oracle gained the rows listed in section 6 (created before and
   after every id, renamed, reordered, a three-node subtree deleted, a deleted id created again, the room running out through
   `Options.snapshot_slack`). The one new test function is the file-length bound (`tests/snapshot.rs`); its runtime is in the
   report.
3. **Stamps never repeat, and why a slow reader cannot accept a reused page.** The line that guarantees that a stamp is never
   written twice is the one counter of the file: `put_page` takes `self.stamps += 1` (`txn.rs:192`), the counter is written
   into the root of every generation (`encode_slot(..., self.stamps, ...)`, `txn.rs:286`) and read back from the live root by
   the next transaction of any process (`txn.rs:121-123`, `base.stamps`). Two writers cannot hold it at once (the writer lock),
   a rebuild over a readable root continues it, and a rebuild over an unreadable root seeds it with the clock in ms (the same
   lines, `map_or_else(.. unix_ms ..)`, the A3 fix of the cleanup round), above any value a counter from 0 could have reached.
   So a reused page always gets a stamp no reader was ever promised. A reader slower than the grace copies the bytes of a page
   first and re-reads its stamp afterwards (`check_stamp`, `format.rs:686`, deferred to the end of the query in `Live::run`),
   while the writer writes the stamp before the bytes (`put_page`): a rewrite that overlapped the copy has already changed the
   stamp, the promise in the reader's table no longer matches, and the read starts again from the root (`Fault::Torn`).
4. **Diagnostics: the probe said no to `store.diagnostics()`.** Timed with the existing span on the Mac, release build, one
   create at 16 000 x 10x (3 creates after 1 warm-up, `write_create_process`, snapshot setting): `store.diagnostics` took 243 ms
   for 3 calls, **81 ms a call**, and `run.publish_snapshot` 88 ms a write, so the diagnostics were nine tenths of the publish
   (probe numbers in the report). That is over the 5 ms rule of section 5, so the fallback it names is built: the writer keeps the
   snapshot's list; on a change of shape it replaces the cross-file diagnostics by those of its campaign
   (`store.campaign().diagnostics()`, already computed by the write), and the files of the plan replace their own `unknown_key` and
   `mark_target` entries through the `DiagEdit` the light path already has (a created, patched or deleted node file all go through
   `file_diagnostics`). The only warnings a decode makes are `unknown_key` (`codec.rs:505`) and the only per-node cross-record ones are
   `mark_target`; every other rule is cross-file by default, so a rule added later is replaced, never kept stale. The oracle's
   diagnostics comparison is the guard against drift (rows: a node that points at another deleted; a node with an unknown key
   deleted).
5. **As built differs from the text above in one place:** the retired-page reuse keeps the pages in a list of their own
   (`Pool.reusable`), handed back to it at commit when a transaction did not need them; `taken` still filters out any page a
   root names.

## 11. Step 2 evidence

**Diagnostics probe (Mac, release, 16 000 x 10x, `write_create_process`, snapshot setting, before the diagnostics change).**
`store.diagnostics` 243.4 ms over 3 calls (81 ms a call); `run.publish_snapshot` 270.3 ms over 3 writes (88 ms a write); write
median 302.6 ms. The probe was run once, on the code of section 10 point 4 before the swap; the cost after the swap was not
re-measured here (the second run was refused by the permission system); step 3 times it.

**Mutations, each run red and then green on the existing rows, then reverted.**

| # | Mutation | Result | Seen by |
|:--|:--|:--|:--|
| 1 | splice puts the new records after the tail, unsorted | red | oracle, "a node created before every id": a fresh reader finds no node |
| 2 | gone mark ignored when looking a file up | red | counters, "a deleted id created again": a full publish where a patch was due |
| 3 | `nodes_cap` not honoured | survives | the overflowing transaction fails to decode and the writer's fallback publishes in full: the same observable result, no committed damage; the check only saves the work |
| 4 | patched record keeps its old `rev` | red | oracle, `tree_rev` of a fresh reader |
| 5 | writer arm falls back to full on a delete | red | counters, "a node deleted"; the oracle stays green |
| 6 | retired pages reused only on a quiet gap (the old rule) | red | the file-length guard: 4 194 464 to 8 126 624 bytes over 15 writes |
| 7 | extra section not searched | red | counters, "a third, past the room" |
| 8 | cross-file diagnostics not taken from the campaign | red | oracle, "the node a link points at deleted" |
| 9 | a deleted node keeps its file diagnostics | red | oracle, "a node with an unknown key deleted" |

Mutation 3 is a survivor of class "early exit that saves a doomed transaction", not a row.

**The file-length guard** (`a_steady_stream_of_writes_does_not_grow_the_snapshot_without_bound`): 0.50 to 0.67 s on this Mac, debug
build, three runs. The oracle test (`a_write_by_this_process_then_a_read_equals_a_cold_read`) took about 13 s before the rows and
about 15 s after.

**Cargo check for Windows** (`--target x86_64-pc-windows-msvc`) fails on the base without feat's `write_at` visibility fix and
passes with it (applied temporarily, reverted, as the coordinator said not to fix it here).
