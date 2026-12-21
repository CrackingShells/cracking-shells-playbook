# derived_views: a read, and a write after another writer, apply what changed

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
