# derived_views: a read, and a write after another writer, apply what changed

**So what for the next steps.** Steps 1 (apply outside changes) and 2 (keep the mark diagnostics) are done and green on the Mac, dlb2 and bic-msi. A read after an outside change, a write after another writer's write and a retake now patch the derived views with one function, `State::apply`, instead of rebuilding them; `Table` is a B-tree and the shift rows of `op_cost` are constant from 160 to 16k. Four things are **not** done and need the coordinator: (1) the reader journal catch-up (ruling 6) and the bic-msi Builder-reader comparison need edits in `snapshot/reader.rs` and `snapshot/rebuild.rs`, outside my globs, so the 256 to 287 s Builder call is unchanged and was not re-measured; (2) the reverse index reusing `Campaign.refs` needs a one-line `Campaign::refs()` in `rdm-schema`, so the 16k cold-open measurement was not made; (3) the two bench clock cells (tail, skew) are written and pass their own tests, but four files outside my globs must change with them, so I reverted them and kept the patch (`bench_clock_cells.patch`); (4) the step-3 Mac probe and the per-stage gain table were not made (no masters on the Mac; the 16k master takes hours to generate, or a pack shipped from dlb2; out of the time budget). The one `Entries::build` left under the writer lock is the unknown-change fallback (section 2.3).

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
| `f6ef771b` | design (section 1) |
| `fe8a130c` | `Table` as `BTreeMap` plus the set of touched names; Shift rows Green |
| `c700ad3d` | step 1: `State::apply`, `Entries::changes`, `Store::apply_pending`; `refresh.apply` span |
| `1d53b984` | step 2: `Marks` kept by `apply`; `Store::diagnostics` merges instead of recomputing |
| `513f5972`, `db848fe3` | the clock cells, and their revert (see 2.5) |
| `7581b196` | `op_cost` counted the diagnostics walk with amendments; now without (found on dlb2, where the Mac workspace run had stopped before it) |

### 2.2 Deviations from the design
- `Entries::changes` is `&self`, not `&mut self`; it takes nothing, so a failed apply leaves the names (as the design says in words).
- Marks keep a counted `removed` map instead of an append-only set, so an amendment replaced or removed gives its item back.
- `Entries.changed: Option<BTreeSet>` became `Table.touched` (per table) plus `Entries.unknown: bool`.
- `commit` ignores the `Result` of `State::apply` (`let _ =`): the plan's records passed `check_node` when staged.
- The `diagnostics()` row of `op_cost` now expects the file warnings only: amendments are no longer walked (a gain).

### 2.3 The one build under the writer lock
`Store::settle_views_locked` builds (`Entries::build`) only for a change set nobody named (a watcher overflow, a gap, a write-through that failed to stat) that both catch-ups off the lock left. It finishes the write rather than refusing it (section 15). It is counted by `store::locked_builds()` and prints a line under `lock-trace`. **Count in my load runs: not measured** (no 4-writer load run, section 4). In every test run (Mac, dlb2, bic-msi) the lock-trace `read_set` suite passed. This is a deviation for the coordinator's log. I could not make a guard for "zero builds under the lock" that a mutant turns red: a test with two handles writing alternately stayed green against a mutant that makes `settle_views_locked` always build and against one that makes the locked `read_reported` always give up, because that scenario never reaches those branches (the journal and the watcher name every change). That test was removed rather than shipped. The guard that exists is `op_cost`'s "write after another writer's write" row, counted under the lock and seen red against mutant B below.

### 2.4 Mutants seen red
| Mutant | Commit | Failing test |
|:--|:--|:--|
| A: `apply` skips the reverse-index delta for comments | `c700ad3d` | `cached_read_equals_cold_read` ("a store write from another process: reverse index") |
| B: `apply_pending` always false, so every stale read builds | `c700ad3d` | `op_cost_does_not_grow_with_the_campaign` ("read after an outside change: expected Green, grows") |
| C: `apply` skips `ops.remove_comment` | `c700ad3d` | `cached_read_equals_cold_read` ("a comment and an amendment removed: op index") |
| D: `apply` skips `marks.set_node` | `1d53b984` | `marks_that_name_a_missing_criterion_follow_the_files` |
| E: the old sorted-`Vec` `Table` | `fe8a130c` | `op_cost_does_not_grow_with_the_campaign` (Shift rows Green) |
| F: reader rebuilds on every stale snapshot | not made | needs the reader change (not mine) |
| G: always build under the lock | no test turns red | see 2.3 |

### 2.5 The bench clock cells (ruling 4)
`write_create_tail_process` (clock one day past the newest master ULID) and `write_create_skew_process` (clock at the middle of the history range) set `Options.clock` and advance it with `Instant`; the other write cells keep the real clock. They pass `registry_names_equal_cells_expected`, `pure_cells_leave_the_copy_alone` and the signature tests (52 of 53 of `--test cells`). The failing one, `the_dictionary_enumerates_every_path_and_ceiling_mode`, wants the two names in `study/dictionary.json` (never mine to touch); `matrix::tests::the_grid_has_its_cells_per_host_and_build` wants new row counts (159 against 153 on the Mac) in `src/matrix.rs`; the analysis tests want `planted.json` entries (`test_every_path_of_the_grid_has_a_planted_entry`); `budget.py` has a cost row per path. I committed them, saw these fail, and reverted (`db848fe3`) so the branch stays green. To land them the coordinator applies `bench_clock_cells.patch` and the four edits.

### 2.6 `Table` as B-tree against `Vec` (ruling 3)
Not measured under the read-path cells (no Mac masters, section 4). What is shown: the shift rows are constant from 160 to 16k with the B-tree and red on the sorted `Vec` (mutant E); get, insert and remove are O(log n). The get/iterate/build comparison at 1.6k and 16k x 10 stays to do, and the fallback (sorted base plus sorted delta) was not needed by anything seen.

## 3. Deletion list (checked)
Deleted from `write.rs`: `apply_files`, `put_node_views`, `delete_node_views`, `add_comment_views`, `add_amendment_views`, `restructure` (now `store.rs`'s private `restructure`, used by `apply` only). Deleted from `cache.rs`: `node_entry`, `comment_entry`, `amendment_entry`, the Vec `Table` and its shift test module. Deleted from `store.rs`: `Store::mark_diagnostics`. Checked for remaining callers with colgrep and by the clippy `-D warnings` run (no dead code).

## 4. Not done, and why
- **Step-3 probe and gain table**: no masters on the Mac (`RDM_BENCH_HOME` empty); no per-stage numbers are claimed.
- **Reader journal catch-up, Builder comparison (ruling 6), 4-writer cell x3 on bic-msi, x1 on Mac and dlb2**: the reader path is in `snapshot/`; `Store::refresh` and `rebuild_if_stale` apply instead of rebuilding, but the Builder reader still opens a whole store (`Supply::Open`, `reader.rs:841`). A run now would re-measure the unchanged 256 to 287 s, so none was made.
- **`validate_reads` stat-or-reread per OS**: not answered; this leaf did not touch `validate_reads`.
- **Reverse index from `Campaign.refs`**, cold open at 16k: needs `Campaign::refs()` (outside globs).
- **Lock-trace `Event::LockedBuild`**: needs `lock/observe.rs`; a static counter stands in.

## 5. Gates
| Gate | Mac | dlb2 | bic-msi |
|:--|:--|:--|:--|
| `cargo test --workspace --locked` (no-fail-fast) | pass | n/a | n/a |
| `--features rdm-engine/profile` | pass | n/a | n/a |
| `cargo test -p rdm-engine --features test-support` | pass | pass (op_cost row fixed, rerun pass) | pass (op_cost row fixed, rerun pass) |
| lock-trace `read_set` | 29 passed | 6 groups pass | 26 passed |
| `cargo +1.88 check --workspace --locked` | pass | n/a | n/a |
| clippy `-D warnings`, workspace and Windows target of `rdm-engine` | pass | n/a | n/a |
| `cargo fmt --all --check` | pass | n/a | n/a |
| `hygiene.py derived_views` | ok | n/a | n/a |
| `check_default_build.py` | G1 ok | n/a | n/a |

## 6. Lines
`crates/` against `feat/rdm-write-path`: 679 added, 400 removed (cache.rs +144 -127, store.rs +390 -36, write.rs +39 -220, tests +105 -17, span_sites.rs +1 -1).

## 7. Findings for the coordinator
1. Edits outside my globs, needed: `Campaign::refs()`; `lock/observe.rs` (`LockedBuild`); `snapshot/reader.rs` and `snapshot/rebuild.rs` (hold a store across rebuilds); the four bench-cell files of 2.5.
2. A workspace run that stops at the first failing binary hides later failures: the Mac run stopped before `op_cost`, and dlb2 and bic-msi found its failing row. Use `--no-fail-fast`.
3. Windows: `op_cost` takes 456 s there (116 s on dlb2).

## 8. Made and removed
Scratch files in the session scratchpad (source tarball, scripts, logs): removed at the end. dlb2: `~/dv`, `~/dv-src.tgz`, scripts and logs. bic-msi: `dv`, `dv-src.tgz`, the `.cmd`, `.ps1` and log files. Deletions verified (no `dv*` entry left on either host, no cargo or rustc process of mine on bic-msi).
