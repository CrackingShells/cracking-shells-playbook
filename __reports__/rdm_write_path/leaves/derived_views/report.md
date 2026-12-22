# derived_views: a read, and a write after another writer, apply what changed

**So what for the next steps.** All six items of round 2 are done except two honest gaps. (1) The rebuilding reader keeps its store and catches up by the journal: a later rebuild is no longer a full open (one open, then journal catch-ups; mutant F, a rebuild on every stale snapshot, is red). But the Builder's **longest call is unchanged**: it is the first open of a 16k store, 277 s on bic-msi (concurrency_probe saw 256 to 287 s), because the reader has nothing to start from. Removing it needs the first rebuild to start from the published snapshot plus the journal, which is `snapshot/` work outside this leaf: that is the next leaf for the reader. (2) Nothing builds under the writer lock in any engine-only path or in the 4-writer scale runs on three hosts (counted by the new `Event::LockedBuild`; a mutant that always builds is red). (3) The node references are indexed once (`Campaign::refs`), and the B-tree `Table` equals the sorted `Vec` at 16k cold open once its build is one pass (6.611 s against 6.618 s; put one by one it cost +2.5 %). (4) `run.commit` is flat in the campaign size now (Mac replace: 40.8 us at 1.6k, 44.0 us at 16k; it was 0.13 ms and 1.32 ms). (5) `validate_reads` was **not** switched to stats: the most a stat could save is 1 % of a write on the Mac (under the noise) and 1.1 to 1.4 % on dlb2 (over its noise), and it would give up the byte check; the coordinator decides (section 2.8). Not done: the bic-msi 4-writer matrix (stopped, see 7), the `gain_table --per-stage` (needs a manifest a probe does not make).

## 1. Design (written before the code)

**So what.** After this leaf the derived views (`State`) are patched by one function, `State::apply`, whoever learned of the change: a write's own commit, a retake that found other writers' files, and a read that found an outside edit. `Entries::build` stays for `Store::open` and for one counted case, a change set nobody recorded. Nothing O(n) is left under the writer lock except that case. The cache's sorted `Vec` tables become `BTreeMap`s, so no insert shifts a row.

### 1.1 What exists, and what it becomes

| Today | Becomes | Why |
|:--|:--|:--|
| `Entries::build` on every stale read, retake and catch-up | `Store::settle_views`: apply `Entries::changes()`, build only when the set is unknown | R1, R2; gate "never while `Writer` is held" |
| `write.rs::apply_files` (+ `put_node_views`, `delete_node_views`, `add_comment_views`, `add_amendment_views`, `restructure`) and `commit`'s per-record patching: two copies of the same patch | `State::apply(Changes, prior)` in `store.rs`; the helpers are its private parts; `commit`, the retake and `rebuild_if_stale` call it | ruling 1: one apply path |
| `apply_files` answers `false` for a comment or amendment rewritten or removed, a record that breaks a rule of its own | `apply` handles all: replace and remove for comments and amendments (reverse index, op index, file diagnostics, marks); `check_node` fails the apply as a build fails | ruling 2: any known change set is applied |
| `Table<T,A>{rows: Vec<(String, Entry)>}`, `partition_point`, `drain`, `insert(i)` | `Table<T,A>{rows: BTreeMap<String, Entry>}`; `sync_kind`'s merge-join is a `range` walk, gone names removed by key | report 06; `VisitKind::Shift` sites go with the memmoves |
| `State.reverse`: a second `ReverseIndex::build` of node refs on every open and rebuild | `State.history`: an index of comments and amendments only; node refs are `Campaign.refs` (built in bulk by `Campaign::open`); `Store::referrers` and `Store::reverse` merge the two | gate: no duplicated full build |
| `Store::mark_diagnostics`: a serde pass over every node per `diagnostics()` call; `diagnostics()` clones and sorts all | `State.marks` (per node, plus a counted set of removed items) kept by `apply`; `diagnostics()` merges three sorted sources | step 2 |
| a reader opens a whole store to rebuild the snapshot (`Supply::Open`) | the rebuilding reader keeps its store and brings it up with `Store::catch_up_from_journal` (journal `since`, directory stats, reread the named files, `apply`); a whole open only for a first open or a `Gap` | ruling 6 |

### 1.2 Types and algorithms

- **`Entries.changed: Option<BTreeSet<(RecordKind, String)>>`**: the names whose entry changed (`Loaded::New` or `Gone`, a name dropped by `sync_kind`, a `forget`) since the views last settled. `None` is "unknown": the write-through could not stat a file it wrote (`settle(false)`). A change by `walk`, `reread` or the journal catch-up is recorded where the table changes, so there is one recording site per table operation.
- **`Entries::changes(&self) -> Option<Changes>`** (a `&self` borrow, not `&mut`: a failed apply must leave the set in place) builds the after-images from the entries: `Changes { nodes: Vec<(NodeId, Option<NodeAfter>)>, comments, amendments }`, each with the warnings of its file. `Entries::applied()` clears the set and sets `built = generation`.
- **`State::apply(&mut self, Changes, prior: &BTreeMap<NodeId, Option<Node>>) -> Result<(), StoreError>`**: validates every node with `check_node` first, so an error leaves `State` untouched. `prior` holds the before-images of nodes the caller already put in the campaign (`commit`: the batch ran in place); a node not in `prior` is put in or taken out of the campaign here, its before-image read first. Then `restructure` (the one test of "a move"), per put `Revisions::set` + `reverse.replace_record` + `ops.replace_node` + file diagnostics + marks, per delete the same undone, per comment and amendment the same with replace and remove. Span `refresh.apply`. O(c × (log n + k + d + r)).
- **Marks**: `Marks { by_node: BTreeMap<NodeId, Vec<Diagnostic>>, removed: BTreeMap<(String,String), u32> }`. A node put or delete recomputes that node; an amendment added, replaced or removed adjusts the counts of the items it removes and recomputes the nodes it names. `mark_diagnostics_of` reads the typed `marks`, `preconditions` and `success_gates`, not a `serde_json::Value`, so building the marks at open costs nothing for a node with no marks.
- **`Store::diagnostics`**: `file_diags` (by file), `campaign.diagnostics()` and `marks.by_node` (by node id) are each sorted by `(file, rule, detail)`; a two-step merge, O(answer).
- **`Store::settle_views(under_lock)`**: `changes()` known: `apply`, `applied()`; unknown: `Entries::build`, and when `under_lock` count it (`Event::LockedBuild`). Callers under the writer lock (`catch_up_locked`, `read_reported(locked)`) pass `true`. `Validated::Stale` is returned off the lock only for an unknown change set, so R2's two off-lock catch-ups still come first.
- **`Table` as `BTreeMap<String, Entry>`**: lookup, insert and remove are O(log n); `sync_kind` walks the sorted listing against `table.range(..)`, removing names the listing no longer has. No `extract_if` (MSRV 1.88). `VisitKind::Shift` sites are deleted with the memmoves; the op-cost rows' Shift column is asserted constant and seen red on today's `Table` (commit before the swap). Measured against the sorted `Vec` under the read-path cells before it is adopted (section 5).
- **Reader catch-up**: `Store::catch_up_from_journal`: `journal.since(baseline.seq)`, three directory stats against the journal header, reread the named files, `settle_views`. `Gap` or no baseline: `revalidate_nodes`, as today. The snapshot reader keeps the store it rebuilt from (`Supply::Held`), so the next rebuild is this call and not a cold open.
- **The bench clock** (ruling 4): the write cells set `Options.clock`, so a minted ULID's row is a parameter: `tail` (past the newest master ULID), `skew` (mid-range, today's numbers).

### 1.3 Guards, each written first and seen red (mutant table in section 3)

1. `op_cost` rows: "read after an outside change" and the Shift column flip to `Green`; Shift red on today's `Table` before the swap.
2. `no O(n) under the lock`: "write after another writer's write" red against a mutant calling `Entries::build` in `rebuild_if_stale`.
3. `cached_read_equals_cold_read` unchanged; red against a mutant skipping the reverse-index delta in `apply`.
4. Apply of a rewritten and a removed comment and amendment equals a cold open (oracles), including marks.
5. A stale reader catches up by journal: the files loaded equal the files changed; red against a mutant that opens a whole store.

### 1.4 Flags raised to the coordinator (outside the owned globs)

- `crates/rdm-schema/src/campaign/mod.rs`: `Campaign::refs()` accessor (one line), so the engine reuses `Campaign.refs`.
- `crates/rdm-engine/src/lock/observe.rs`: `Event::LockedBuild`, the counter the report must give.
- `crates/rdm-engine/src/snapshot/reader.rs`, `snapshot/rebuild.rs`: the rebuilding reader keeps its store.


## 2. What was built

### 2.1 Commits
| Commit | What |
|:--|:--|
| `f6ef771b` (round 1) | design (section 1) |
| `fe8a130c` (round 1) | `Table` as `BTreeMap` plus the set of touched names; Shift rows Green |
| `c700ad3d`, `1d53b984` (round 1) | step 1 `State::apply`, `Entries::changes`, `Store::apply_pending`; step 2 `Marks` kept by `apply` |
| `3703eee0` | `Event::LockedBuild`: a build under the writer lock is a lock-trace event; `read_set` asserts 0 in five engine-only paths |
| `81d3ddf1` | the rebuilding reader keeps its store (`Supply::Keep`) and catches up by the journal (`Store::catch_up_from_journal`) |
| `55611956` | the node references come from `Campaign::refs()`; `State.reverse` holds comment and amendment references only |
| `4bf53c06` | the two clock cells (create at the tail, create in the middle of the id range) and their files |
| `da38a505`, `71f7ae84` | the ignored scale test of the rebuilding reader's longest call |
| `d105db39` | a table is built in one pass at open; `touched` is recorded only after the views first settle |

### 2.2 Deviations from the design
- `Entries::changes` is `&self`, not `&mut self`; it takes nothing, so a failed apply leaves the names (as the design says in words).
- Marks keep a counted `removed` map instead of an append-only set, so an amendment replaced or removed gives its item back.
- `Entries.changed: Option<BTreeSet>` became `Table.touched` (per table) plus `Entries.unknown: bool`.
- `commit` ignores the `Result` of `State::apply` (`let _ =`): the plan's records passed `check_node` when staged.
- The `diagnostics()` row of `op_cost` now expects the file warnings only: amendments are no longer walked (a gain).


### 2.3 The one build under the writer lock
`Store::settle_views_locked` builds (`Entries::build`) only for a change set nobody named (a watcher overflow, a gap, a write-through that failed to stat) that both catch-ups off the lock left. It finishes the write rather than refusing it. It is counted by `Event::LockedBuild` (`lock/observe.rs`, `Counts.locked_builds`, one `journal_counts()` per handle). `tests/read_set.rs` asserts the count is 0 in five engine-only paths (read after an outside change, write after another writer's write, retake, failed write, a ring that wraps during both catch-ups). Mutant G (`settle_views_locked` always builds and counts) turns `a_ring_that_wraps_during_both_catch_ups_...` red (left 1, right 0); the suite is 29 passed on the real code. **Count in the 4-writer runs:** the scale test runs four writer threads and one reader with lock-trace on three hosts: `locked_builds=0+0+0+0` in every run (Mac 2, dlb2 2, bic-msi 1). The 4-writer matrix cell itself is a release build without lock-trace and prints no counter.

### 2.4 Mutants seen red
| Mutant | Commit | Failing test |
|:--|:--|:--|
| A: `apply` skips the reverse-index delta for comments | `c700ad3d` | `cached_read_equals_cold_read` ("a store write from another process: reverse index") |
| B: `apply_pending` always false, so every stale read builds | `c700ad3d` | `op_cost_does_not_grow_with_the_campaign` ("read after an outside change: expected Green, grows") |
| C: `apply` skips `ops.remove_comment` | `c700ad3d` | `cached_read_equals_cold_read` ("a comment and an amendment removed: op index") |
| D: `apply` skips `marks.set_node` | `1d53b984` | `marks_that_name_a_missing_criterion_follow_the_files` |
| E: the old sorted-`Vec` `Table` | `fe8a130c` | `op_cost_does_not_grow_with_the_campaign` (Shift rows Green) |
| F: the reader drops its kept store before each rebuild (`kept.store = None`) | `81d3ddf1` | `a_reader_that_rebuilds_again_catches_up_through_the_journal_and_opens_the_campaign_once` (opens 3, journal 0) |
| G: `settle_views_locked` always builds | `3703eee0` | `a_ring_that_wraps_during_both_catch_ups_...` in `read_set` (lock-trace; left 1, right 0) |
| H: `State.reverse` also indexes the node references | `55611956` | `a_write_by_this_process_then_a_read_equals_a_cold_read`, `cached_read_equals_cold_read` and others in `cache` |
| I: `touched` never recorded (tracking never switched on) | `d105db39` | eight tests of `cache` and `op_cost`, among them `cached_read_equals_cold_read`, `marks_that_name_a_missing_criterion_follow_the_files` |

### 2.5 The bench clock cells (ruling 4)
`write_create_tail_process` (clock one day past the newest master ULID) and `write_create_skew_process` (clock at the middle of the history range) are in `PATHS` (62 to 64), `cells_expected.csv`, `write_leaf_probe.csv`, `planted.json` (regenerated by `rdm_analysis.simulate --write-planted`), `budget.py` (`CLOCK_CELLS`, in the probe and role grids, not in the battery), `matrix.rs` (Mac 159, dlb2 161, bic-msi 104 rows) and `dictionary.json`. `cargo test -p rdm-bench` is green (71 + 3 + 53 + 38), `test_budget.py` 16 passed, the analysis tests 206 passed. The patch file is deleted. **Result on the probe:** the clock cells cost what a create costs, so no O(n) cost hides behind the id order: Mac, 16k, per write, create / tail / skew: `refresh.apply` 13.7 / 16.4 / 15.7 us, `run.commit` 42.5 / 49.2 / 48.6 us; dlb2: `refresh.apply` 29.0 / 29.9 / 30.4 us, `run.commit` 83.8 / 84.6 / 83.9 us.

### 2.6 `Table` as B-tree against `Vec` (ruling 3)
Measured on the Mac (3 to 4 runs of `cell --warmup 1 --k 5` per binary, order vec, bt, bt, vec; Mac load 4 to 5; binaries built from `a3745dff^` (Vec) and `a3745dff` (B-tree)). Ratio B-tree over Vec of the cell median:

| Cell | 1.6k | 16k | spread of the runs |
|:--|--:|--:|:--|
| `cold_open` (build) | 1.005 | **1.026** | 10.2 % and 1.5 % at 1.6k; 0.3 % at 16k |
| `diagnostics` (iterate) | 1.009 | 1.004 | 1 to 2.6 % |
| `warm_read_after_change` (apply) | 1.012 | 1.006 | 0.8 to 5.9 % |
| `warm_read_nochange`, `single_node_read`, `tree_rev` (get) | at the 21 ns timer tick | at the tick | do not go through `Table` |

`project_outline` is `unsupported` in the cell output (needs GraphView). So get and iterate are within noise; **the build at 16k is not**: +2.6 % (172 ms of 6.65 s) against a spread of 0.3 %. Cause: the open's walk put 208k rows one by one and also recorded each name in `touched`, a second index that nothing applies. Remedy (`d105db39`): `put_sorted` builds an empty table from its sorted rows at once, and `touched` is recorded only once the views have settled. Re-measured with a binary built from the final source (the first re-measure used a stale shared build and was discarded): Vec 6.615, 6.645, 6.618 s; B-tree after the fix 6.616, 6.611, 6.607 s, so the B-tree is adopted and the fallback (sorted base plus sorted delta) is not needed. Mutant I above covers `touched`.

### 2.7 Reader journal catch-up, the longest call at scale (ruling 6)
`SnapshotReader` keeps a `Kept` store across rebuilds (`snapshot/rebuild.rs`, `Supply::Keep`). A first rebuild opens the campaign (counted `opens`); a later one calls `CachedCampaign::catch_up_from_journal` (counted `journal`) and falls back to the node check only on a refusal (`node_checks`); `publish_snapshot_to` skips `refresh_for_write` after a catch-up. `Store::catch_up_from_journal` takes the position and directory stats before the attempt and resets its baseline on a refusal, so the next one goes through the journal again. The unit test `a_reader_that_rebuilds_again_catches_up_through_the_journal_and_opens_the_campaign_once` shows opens 1, journal at least 2, node checks at most 1 and one more node check after a gap, and it is red against mutant F. Cost: the Builder now holds a store in memory.

The ignored test `the_rebuilding_readers_longest_call_at_scale` (one reader, four writers creating one node every 2 s on a copy of the 16k master, lock-trace on) gives the longest call of the reader:

| Host | Longest call | opens / journal / node checks | Locked builds | concurrency_probe's Builder call |
|:--|--:|:--|:--|--:|
| bic-msi (1 run) | **276.9 s** | 1 / 1 / 0 | 0+0+0+0 | 256 to 287 s |
| Mac (2 runs, load 5 to 6) | 7.57 s, 7.57 s | 1 / 1 / 0 | 0+0+0+0 | 37 to 46 s |
| dlb2 (2 runs, earlier version of the test) | 4.69 s, 4.76 s | 1 / 2 / 1 | 0+0+0+0 | 11.5 to 13.2 s |

Read it so: the longest call is the first open of the store, and it did not change on bic-msi. The Mac and dlb2 numbers are one reader on a quiet host against concurrency_probe's 30 readers in a loaded window, so they do not compare. What the kept store removes is every later full open: against mutant F the same test shows more than one open. The race of the test: on the Mac a rerun with the later fix of the test (waiting for the last create's events) often saw no rebuild at all (opens 0), so that measurement is one reader's view of one rebuild, not a distribution; a longer reading would need the cell to record the reader's longest call (`concurrency.rs`, not mine).

The 4-writer cell `conc_procs_p30_w4` at 16k through `matrix`: dlb2 1 run, exit 0 (projected 23 s, actual 50 s); Mac 1 run, exit 0 (projected 64.6 s, actual 81.6 s, Mac load 1.6 before and 13.8 after: other work ran in the window); **bic-msi: stopped by me at about 07:05 to free the host for the gates, not completed** (3 runs priced at 1 h 13; the processes of the tree were stopped by id). The cell records no reader longest call, so those runs carry the writers' numbers only.

### 2.8 `validate_reads`: stat or reread, per OS (ruling 7)
Probe (`write_leaf_probe`, n = 3, release, profile on). Per write, median of the runs; `stat` is `load_file.stat` (8 stats per write, all of the read set):

| Host | `run.validate_reads` | 8 stats | most a stat-only check could save | share of `store.run` | spread of `store.run` across runs |
|:--|--:|--:|--:|--:|--:|
| Mac (replace, 16k) | 144 us | 16 us (2.0 us each) | 128 us | 1.0 % of 12.5 ms | 2.7 % |
| dlb2 (replace, 1.6k / 16k) | 20 us / 21 us | 6.7 us / 8.4 us | 13 us | 1.4 % of 0.90 ms, 1.1 % of 1.23 ms | 0.5 %, 0.1 % |
| bic-msi | not probed (host busy with the gates) | | | engine_write's report: a stat is 3 times cheaper than a reread, about 2 % of a write | not measured |

The bound counts the whole stage (it also reads the three directory stats and the journal, which a stat-only check pays too), so the true saving is less. **Not switched**: on the Mac it is under the noise; on dlb2 it is over the noise by the rule of the brief (1.1 to 1.4 % against 0.1 to 0.5 %), but it would replace the byte check by size and mtime, which the I5 contract uses to find an outside edit that kept both, and the saving is about 13 us of a 1 ms write. Decision for the coordinator; the numbers are above. Note: on the Mac the first run of each write cell was 7 to 15 times slower (`store.run` 85 to 190 ms against 12.5 ms; `validate_reads` 3 to 5 times slower), so medians of 3 hide a cold first run.

## 3. Deletion list (checked)
Deleted from `write.rs`: `apply_files`, `put_node_views`, `delete_node_views`, `add_comment_views`, `add_amendment_views`, `restructure` (now `store.rs`'s private `restructure`, used by `apply` only). Deleted from `cache.rs`: `node_entry`, `comment_entry`, `amendment_entry`, the Vec `Table` and its shift test module. Deleted from `store.rs`: `Store::mark_diagnostics`. Checked for remaining callers with colgrep and by the clippy `-D warnings` run (no dead code).

## 4. Not done, and why
- **`gain_table --per-stage`**: it needs a manifest per dataset and a probe produces none (engine_write's report says the same). The per-write stage medians of the probe are used instead (2.5, 2.8); the baseline comparison of the stages this leaf owns is in the so-what (`run.commit` flat in n).
- **The 4-writer cell on bic-msi, three runs**: stopped at my choice to free the host, see 2.7. One bic-msi measurement of the Builder's longest call exists (the scale test, 1 run; the second was stopped).
- **The Builder's longest call itself**: unchanged by design; see so-what.
- **`validate_reads` to stats**: decision left to the coordinator (2.8). bic-msi stat cost not probed.

## 5. Gates
Final head `d105db39` (the report is the only later change). A failing or flaky test is a defect; none was left.

| Gate | Mac | dlb2 | bic-msi |
|:--|:--|:--|:--|
| `cargo test --workspace --locked --no-fail-fast` | pass (424 passed, 0 failed) | n/a | n/a |
| `--features rdm-engine/profile` | pass | n/a | n/a |
| `cargo test -p rdm-engine --features test-support --no-fail-fast` | in the workspace run | pass (189 passed, 0 failed) | pass (exit 0) |
| lock-trace `read_set` | pass | pass (27 passed) | pass (exit 0) |
| `cargo +1.88 check --workspace --locked` | pass | n/a | n/a |
| clippy `-D warnings`, workspace all targets, and `rdm-engine` for `x86_64-pc-windows-msvc` | pass | n/a | n/a |
| `cargo fmt --all --check` | pass | n/a | n/a |
| `check_default_build.py` | pass | n/a | n/a |
| `hygiene.py derived_views --base feat/rdm-write-path` | **fail, ownership only**: the four bench files of deviation 5 and `snapshot/publish.rs` (it calls `referrers`) are outside the globs; nothing else | n/a | n/a |

Also green: `cargo test -p rdm-bench --locked --no-fail-fast`, `test_budget.py` (16), the analysis tests (206). dlb2 and bic-msi ran the final head `d105db39` from a tarball (the first dlb2 run failed two tests because the tarball held macOS `._*` files; retarred without them, pass).

## 6. Lines
`crates/` against `feat/rdm-write-path`: 1404 added, 447 removed over 27 files (tests, bench, analysis and CSVs included).

## 7. Deviations for the coordinator to log
1. `settle_views_locked` still builds under the lock for an unknown change set; counted by `Event::LockedBuild`, 0 in every observed path.
2. `Entries::changes` is `&self`; marks use a counted `removed` map; `touched` is per `Table` (and recorded only after the views first settle); `commit` ignores the `Result` of `State::apply`; the `diagnostics()` row of `op_cost` expects the file warnings only.
3. The reader catch-up uses the watcher plus the journal and skips the node check on macOS; the Builder reader holds a store (memory cost); its first rebuild still opens the whole campaign.
4. `Store::reverse()` now returns an owned `ReverseIndex` built whole on demand, O(n), for comparison tests; the live path uses `Store::referrers` (node references from `Campaign::refs()`, then comment and amendment references from `State`).
5. Edits outside my globs, needed by the clock cells: `crates/rdm-bench/analysis/rdm_analysis/simulate.py` (the two kinds in `_WRITE_PATH_KINDS`, `_WRITE_BASE_TODAY`, `_WRITE_BASE_REDESIGN`, `_WRITE_KIND_SCALE`), `crates/rdm-bench/study/data/dictionary.concurrency.json` (the two names), `crates/rdm-bench/study/grids/write_path_ci.csv` (regenerated, 12 more rows: the CI grid includes the probe grid, the Windows CI job is about 4 h 12 of its 6 h), `crates/rdm-bench/study/test_budget.py` (`expected=147` to `151`, the battery test skips the clock cells), and `crates/rdm-engine/src/snapshot/publish.rs` (one call, `referrers`).
6. The bic-msi 4-writer matrix (3 runs) was stopped, not completed; the Builder's longest call was measured by the ignored scale test because the cell does not record it; that test can miss a rebuild on a busy Mac (opens 0).
7. `RebuildStats` is not re-exported from `snapshot/mod.rs`.
8. A workspace run that stops at the first failing binary hides later failures`: use `--no-fail-fast` (round 1). Windows: `op_cost` takes 456 s (116 s on dlb2).
9. A shared `CARGO_TARGET_DIR` between two source trees of the same workspace shares artifacts (the hash does not include the path), and an old tree with older file times looks fresh: a release build of a second tree must `touch` its sources first. I hit this once and discarded the measurement.

## 8. Made and removed
Scratch in the session scratchpad (builds of the Vec and B-tree commits, run copies, CSVs, scripts), `dvhome` (clones of two shipped masters, made writable and removed), release builds in the worktree `target/`. dlb2: `~/dv2`. bic-msi: `C:\Users\sshuser\dv2` (its `home\masters` junction removed first). Deletions verified; see the final message.

## 9. Round 3

Head before the report: `6538816b`. Commits: `ce80baf1` (items 3, 5, 8), `24d9e134` (items 1, 2), `72449ec7` (item 6), `a4546ade` (item 7), `6538816b` (item 4).

1. **macOS reader exactness.** The reader's catch-up (`drain_for_journal`) runs the marker barrier through the same `Delivered` token as a write (`barrier_for_write`, then `poll_delivered`) before it drains, and no node check came back. A barrier that gives up (`stall_delivery`) makes the drain a gap, so the catch-up is refused and the node check finds the edit. Guard: `a_reader_catch_up_whose_barrier_times_out_is_refused_so_the_node_check_finds_the_edit` (macOS), through the new `CachedCampaign::catch_up_for_test` seam (`test-support`).
2. **Kept store.** `give_up_snapshot` sets `kept.store = None` before the reader goes to `Mode::Fallback`. Resident cost of one store at 16000 nodes, history 10 (master `n16000-h10`), measured with a counting global allocator around `CachedCampaign::open` plus `read` (release, Mac): **856 MB live in 8.12 million allocations** (53 KB and 508 allocations per node). A kept store is that much resident memory per reader process, for as long as the reader does not fall back. The temporary measuring test was deleted. The 16k `cold_open` cell peaks at 1.44 to 1.48 GB RSS (open plus its transient build). The number is large: the decoded records of the three tables dominate, and it is the first thing to look at if reader memory matters.
3. **`commit`'s `State::apply`** is a `debug_assert!` that names why it cannot refuse (the records passed `check_node` when the ops were staged).
4. **`sync_kind` is a cursor merge-join.** One cursor over the sorted listing and one over the table's ordered iterator, advanced in lockstep: O(listed + held), no `get` and no `take_between` per name (`take_between` is deleted). The decisions (puts, restats, gone names) are collected and applied after the walk; on an error the walk's result up to it is applied first, as before. `Check::Name` keeps its early return, and the cold open keeps `put_sorted`.

   16k cold open (`cell --cell cold_open --warmup 1 --k 5`, one `cp -c` clone, binaries alternated, Mac, load average 4.6 to 5.5 from other work):

   | Run | Before (`a4546ade`) | After (`6538816b`) |
   |:--|--:|--:|
   | 1 | 6.810 s | 6.748 s |
   | 2 | 6.661 s | 6.670 s |
   | 3 | 6.677 s | 6.728 s |
   | mean | 6.716 s | 6.715 s |

   Unchanged within noise. The cold open takes the empty-table path, so it does not exercise the merge itself; the merge matters on a warm table, where the per-name `get` and range scan were the cost, and the `op_cost` rows (all pass, no visit count moved) show the visits did not grow.
5. **`VisitKind::Shift` deleted**, with `Visits.shift`, its `op_cost` rows and `EXPECTED_SHIFT`.
6. **Every build under the writer lock is counted.** `Store::refresh_locked` and `refresh_for_write(locked)` end in `settle_views_locked`, the one place that counts `Event::LockedBuild`, so `Store::recover` and `publish_snapshot` (through `publish_snapshot_to(.., locked = true)`) count. The snapshot rebuilder, which holds no lock, passes `locked = false`. The `read_set` guards keep asserting 0 on the write paths. New guard `a_recovery_that_redoes_a_write_applies_it_and_builds_nothing_under_the_lock`.
   `publish_snapshot` under the lock: it runs only when `CachedCampaign::publish_snapshot` is called (a full publish by hand, not after a write, and not by the rebuilder). Its cost in practice is the revalidation, O(n) stats (the node check on macOS, the directory listing elsewhere), not a build: the views are applied from the named changes, and a build happens only for a change set nobody named (an overflowed watcher, a gap), which is now counted.
7. **One marks implementation.** The writer's snapshot patch reads `State.marks` (`Marks::of`, `Store::node_marks`). The reader, which holds no state, still derives a node's marks from its bundle, by the same `marks_of_node` that `Marks` uses; `mark_diagnostics_of` and `removed_items` therefore keep one caller (the reader) and stay. Found by the guard: a node and an amendment of one plan each added the node's marks, so the diagnostic was published twice (before this change too); the edit's additions are now sorted and deduplicated. Guard: `a_writer_patching_the_snapshot_publishes_the_marks_its_state_holds`. Snapshot tests (9) and the `cache.rs` oracle, which compares the reader's bytes' answers with a cold open on every row, pass.
8. **Cleanups.** The doc at the old `cache.rs:617` names `Store::apply_pending`; `Store::reverse` is `test-support` only; the ignored scale test `the_rebuilding_readers_longest_call_at_scale` is deleted.

### 9.1 New mutants, each seen red

| Mutant | Failing test |
|:--|:--|
| J: reader catch-up drains with no barrier (bare `poll_gap`) | `a_reader_catch_up_whose_barrier_times_out_is_refused_so_the_node_check_finds_the_edit` |
| K: the writer's snapshot patch publishes no marks (`node_marks` returns empty) | `a_writer_patching_the_snapshot_publishes_the_marks_its_state_holds` |
| K2: no dedup of the edit's additions | same test (duplicate diagnostic) |
| L: the merge-join never drops the held rows after the last listed name | `cached_read_equals_cold_read`, `a_write_recovers_an_interrupted_operation_and_the_cache_follows` |
| M: the recovery's refresh always builds under the lock | `a_recovery_that_redoes_a_write_applies_it_and_builds_nothing_under_the_lock` |

### 9.2 Gates (head `6538816b`, report excluded)

| Gate | Mac | dlb2 |
|:--|:--|:--|
| `cargo test --workspace --locked --no-fail-fast` | pass (426 passed, 0 failed) | n/a |
| `--features rdm-engine/profile` | pass | n/a |
| engine tests `--features test-support` | in the workspace run | pass (190 passed, 0 failed) |
| lock-trace `read_set` | pass (31) | pass (28; the macOS-only guard is not built) |
| `cargo +1.88 check --workspace --locked` | pass | n/a |
| clippy `-D warnings`, workspace all targets, and `rdm-engine` for `x86_64-pc-windows-msvc` | pass | n/a |
| `cargo fmt --all --check` | pass | n/a |
| `check_default_build.py` | pass | n/a |
| `hygiene.py derived_views --base feat/rdm-write-path` | pass (clean) | n/a |

dlb2 ran the tarball made with `COPYFILE_DISABLE=1` on the tar side. bic-msi was not used this round.

### 9.3 Made and removed
Scratch in the session scratchpad (two release binaries, a clone of the 16k master, scripts, outputs) and the worktree's `target/release`; dlb2 `~/dv2`. Deleted and verified.

## 10. Round 4 (tests and comments only)

1. `a_reader_catch_up_whose_barrier_times_out_is_refused_so_the_node_check_finds_the_edit` now also asserts what follows the refusal: a `read_verified` (the read of the files, which the caller falls back to) sees the edit the stream did not deliver. Its comment on the first catch-up was wrong: that call is not refused, it vouches (nothing changed) and sets the position the second one starts from; it is asserted.
2. New `a_node_file_gone_from_the_middle_costs_no_read_of_the_names_after_it` (`cache.rs`; first written in `check_nodes.rs`, which is outside the leaf's globs, and moved). The values of a merge that stops advancing at a gone row come out the same (the trailing drain still drops it), so the guard counts reads: aged node files, one deleted, an A's check, no node file read. Red against mutant N (the `next_if(n < name)` drain skipped): 2 reads. It covers a gone row before names that stay; a deleted first-listed node (the root) was not tried, since the campaign would lose its root. A first attempt on `_comments` (equal values, and with a deaf watcher the delete is not seen at all) did not detect the mutant and was dropped.
3. New `a_writer_that_removes_a_criterion_in_the_plan_of_a_node_edit_publishes_what_a_cold_publish_would` (`cache.rs`): a mark names a held precondition, one replace removes it, so the plan holds a node edit and an amendment that removes the criterion; the snapshot the writer patched equals a cold open (reader oracle) and the files. Passes; it guards the K and K2 mutants' path, not a new one.
4. `op_cost.rs` comment no longer mentions `memmove`.

Results (Mac, own target dir, deleted after): cache 13, read_set 26, snapshot 9 pass with `test-support`; lock-trace `read_set` 31 pass; clippy, fmt, hygiene: see the reply.
