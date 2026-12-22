# The incremental write path and the consumer handle: integration design (v0)

---
type: architecture
topic: rdm_write_path
date: 2026-12-17
version: v0
source: __reports__/m2-graph-engine/02-architecture_consumer_handle_v1.md (D1 to D5 approved 2026-12-17)
status: approved
decided: W1 to W6 and the three lines in section 9, approved as proposed by Eliott on 2026-12-17; amended by the concurrency model's decisions E1 to E5 (2026-12-20), see section 10 and the deviation log
---

## What this means for the next step

**This report is the single source the `rdm-write-path` campaign is cut from.** Every leaf builds only the rows of the symbol table (section 4) that name it, and its gate includes its deletion list (section 5). If a leaf finds it needs a symbol that is not in the table, it flags it to the coordinator, who records it in the deviation log (section 11). No leaf adds a helper quietly. Eliott approved this report as proposed on 2026-12-17; the roadmap is `__roadmap__/rdm-write-path/`.

**Writing the design against the code turned up four things that report 02 did not say. Each changes what gets built:**

1. **Read-set validation alone is not exact on macOS (W3).** A write also depends on files it never read. A sibling created by another agent, or a new root, is a *phantom*: it is invisible to a stat of the files the write knows. The textbook gap of optimistic concurrency is phantoms; Kung and Robinson validate read sets, not predicates. Today the macOS node check covers it by statting every file. Thirty agents writing on one Mac make this the common case, not a hand-edit corner.
   - **Fix:** a small **change journal** that every rdm writer appends to under the lock. It gives the next writer the exact set of files other writers changed. A stat of each record directory catches creations and deletions made outside rdm.
   - **Cost:** O(changes since this process last looked) plus three stats, on every OS. It needs one new leaf, `change_journal`.
2. **Paths, depth and the validated set are better computed than stored (W2).** Stored, a rename or move of a directory rewrites every path under it, which is O(subtree). That term would show up in the C1 move cell at 16k. Computed by an ancestor walk, each costs O(depth), the write path loses its subtree term, and report 02's DRed step is not needed.
3. **Phase B can only reuse phase A's algorithm if phase A is written against an interface (W4).** Phase A writes its maintenance and its checks against a read interface, `TreeRead`, not against `Campaign`'s maps. Phase B then implements `TreeRead` over the snapshot plus a write overlay. Otherwise phase B re-implements the algorithm, and the codebase ends up with two conventions for one concern.
4. **About 10 to 38 ms of each write is not work at all: it is freeing memory.** `write_through` moves the working campaign into the state and drops the old one, which frees 16k nodes. Applying the write in place (the undo log) removes the clone and this drop together.

**Two of report 02's fixes already exist in part.** The reverse and op indexes have delta primitives: `ReverseIndex::replace_record` and `OpIndex::replace_node`, which `write_through` already calls. What is missing is a delta caller on the read-after-change path, where `Entries::build` rebuilds everything. `derived_views` is therefore smaller than planned.

**Decided (2026-12-17):** Eliott approved W1 to W6 (section 10) and the three lines marked "agreed" in section 9 as proposed: C2 δ = 0.10, C5 32 MB per process, C6 ε = ±10 %.

## 1. Current state, as the code stands at `a77e29eb`

```mermaid
graph TD
  W[Store::run] --> L[lock] --> R[refresh_for_write]
  R -->|macOS| RN["revalidate_nodes: stat every node file  ~140 ms?"]
  R -->|Linux / Windows| RW[watch.poll + reread names]
  RN & RW --> RB{"entries stale?"} -->|yes| EB["Entries::build: Campaign::open + reverse + ops  O(n)"]
  RB --> RT[read_touched: force-reread touched, parents, subtree]
  RT --> TR1["tree_rev recompute O(n) if expected_tree_rev"]
  TR1 --> CL["Working: clone campaign + revs  O(n)"]
  CL --> AP["apply_op: Campaign::insert / remove_subtree, each derive()  O(n) per op"]
  AP --> CW["check_whole: two whole diagnostic sets  O(n)"]
  CW --> PL["plan: diff every node against state  O(n)"]
  PL --> AX[apply_plan: intent, effects]
  AX --> WT["write_through: move campaign in, drop the old one  O(n) free"]
  WT --> PS["publish_written: snapshot.tree_rev scans all records  O(n)"]
  PS --> TR3["tree_rev recompute O(n)"]
```

| Whole-campaign step | Where | Measured at 16k x 10 (Mac / dlb2) |
|:--|:--|:--|
| `derive()` per op, inside `insert` and `remove_subtree`; `rebalance` runs one per rewritten sibling | `campaign.rs:125`, `write.rs:1546` | `run.apply` 50 / 76 ms per op |
| clone of `Campaign` and `revs` | `write.rs:376-377` | `run.clone` 15 / 29 ms |
| drop of the replaced campaign, and per-node patching | `write.rs:959-1007` | `run.write_through` 10 / 38 ms |
| diff of every node to find the puts | `write.rs:823` | `run.plan` 5 / 13 ms |
| `tree_rev` over 16k sorted lines, up to four times per write | `store.rs:353`, `write.rs:363,422,457,598` | `run.tree_rev` 2 / 3 ms each |
| snapshot `tree_rev`, scanning every node record | `snapshot/publish.rs:352-361` | 74 to 89 % of a create's publish |
| macOS node check | `store.rs:258` → `cache.rs:474` → `fs.rs:78` (`list_then_stat`) | about 140 ms, inferred; the baseline profiles it |
| full rebuild after any outside change | `store.rs:276` → `cache.rs:688` | read after a change: 1.1 to 6.3 s |
| `Store::diagnostics()` runs a mark-diagnostic pass over every node on each call | `store.rs:301-319` | not profiled |

The write's own work (lock, touched reads, intent, effects) costs under 3 ms.

## 2. Proposed state

```mermaid
graph TD
  W[Store::run] --> L[lock] --> J["journal.catch_up: reread files other writers changed  O(changes)"]
  J --> DS["stat nodes/, _comments/, _amendments/ against the journal  3 stats"]
  DS -->|changed outside rdm| LS["list that directory, names only; apply new / gone"]
  DS --> RS["validate_reads: stat the read set, reread what moved  O(read set)"]
  LS --> RS
  RS --> ETR{"expected_tree_rev given?"} -->|"yes (opt-in)"| NC["node check  O(n)"]
  ETR -->|no| AP
  NC --> AP["apply_op in place: Campaign mutators return their inverse; undo log  O(touched + k + d + r)"]
  AP --> CS["check_scoped: only the diagnostic keys this batch added  O(delta)"]
  CS -->|refused or dry run| RB["rollback: replay inverses  O(touched)"]
  CS --> PL["plan from the undo log's touched set  O(touched)"]
  PL --> AX[apply_plan: intent, effects] --> JA["journal.append under the lock"]
  JA --> WT["commit: revs, revision accumulators, reverse, ops by delta  O(touched x d)"]
  WT --> PS["publish_written: tree_rev from the accumulator  O(1)"]
```

The structure of `Store::run` stays as it is. Every box keeps its name and its place, and only the costs change. A read after an outside change runs the same journal, directory-stat and reread steps. It then applies the changed records to the state through the same commit function, instead of `Entries::build`.

## 3. Contracts and invariants

### 3.1 Notation and cost model

| Symbol | Meaning |
|:--|:--|
| n | nodes in the campaign |
| k | children of a parent (siblings) |
| d | depth of a node |
| \|S\| | nodes in a deleted subtree |
| r | references a change adds or removes |
| c | files other processes changed since this process last looked |
| t | nodes an op touches (`touched()` today: the node, its parents, a delete's subtree) |

A write costs **O(t + k + d + r + c)** plus O(\|S\|) for a delete. No term in n. The one exception is a write that presents `expected_tree_rev` on macOS, which pays the node check by Eliott's choice (2026-12-17).

### 3.2 Invariants

| # | Invariant | Guarded by |
|:--|:--|:--|
| I1 | After any sequence of mutations, every maintained structure of `Campaign` equals what the reference derivation (today's `derive()`, kept as the test oracle) computes from the same nodes and duplicates | O1 |
| I2 | A refused batch and a dry run leave `State`, the files and the snapshot byte-equal to before | O2 |
| I3 | `check_scoped` refuses exactly what `check_whole` refuses | O3 |
| I4 | The revision accumulators equal a recomputation from `revs`: the tree's, and each directory's over its subtree | O1, revision row |
| I5 | Every file a write's checks read, and every file another rdm writer changed, is validated against the disk under the lock before the write commits | read-set guard |
| I6 | An op's work is independent of n, given the same neighbourhood | op-cost guard |
| I7 | `expected_rev` and `expected_subtree_rev` are checked against the state at the start of the batch, as today. The revision layer is not touched until commit | existing `stale_*` tests |

### 3.3 Error model

Nothing new reaches a consumer. Refusals keep today's `StoreError` variants and their order of checks.

- **A journal that cannot be read** (missing, torn, from another layout, or overrun) is not an error. The write releases the lock, catches up with the lock released (the node check on macOS, a full stat pass elsewhere, then the change set applied), and retakes the lock to apply the journal tail since the position it recorded before the pass (rule R2 of [02-architecture_concurrency_model_v0.md](02-architecture_concurrency_model_v0.md), amended 2026-12-20). It counts the fallback (`journal.fallbacks`). If the ring overran again during the pass, it repeats the pass once; a second overrun refuses the write with today's retryable `Locked`, counted (`journal.retries`). Nothing O(n) runs under the writer lock.
- **A failure to append to the journal** after the effects are written marks the journal stale: a sequence gap. Every other process then takes R2's off-lock catch-up once. A failure never loses a write and never acknowledges one wrongly.

## 4. Module map and symbol table

**Keys are the contract, not the container.** Each maintained relation is an ordered relation keyed by stored values (ids, names, order keys), never by positions. In memory it is a `BTreeMap` or `BTreeSet`; in the phase B snapshot it is a sorted array of fixed-width records with the same key, read by binary search as `NodeRec` is today. Same relation, same order, two containers (W1).

### 4.1 `rdm-schema`: the campaign (leaf `campaign_index`)

`campaign.rs` becomes `campaign/{mod.rs, index.rs, diagnostics.rs}` plus `scope.rs`. The public API keeps its names, and `children()` keeps returning a slice.

| Symbol | Kind | Layout or signature | Algorithm and cost | Reuses |
|:--|:--|:--|:--|:--|
| `Campaign` | struct, fields private | `slug`, `nodes: BTreeMap<NodeId,Node>`, `duplicates`, `children: BTreeMap<NodeId,Vec<NodeId>>` (keyed by `parent_id`, a missing parent included, each `Vec` sorted by `(order, id)`), `parentless: BTreeSet<NodeId>`, `named_roots: BTreeSet<NodeId>`, `names: BTreeMap<(NodeId,Name),Vec<NodeId>>`, `cycles: BTreeMap<NodeId,NodeId>` (member → smallest member), `refs: ReverseIndex` (node records only), `diags: BTreeMap<Diagnostic,u32>` | `PartialEq` stays derived. Every field is canonical, so equality is logical | today's fields `nodes`, `duplicates`, `children` |
| `trait TreeRead` | trait | `get`, `parent`, `children(&NodeId)->&[NodeId]`, `named(&NodeId,&Name)->&[NodeId]`, `parentless()`, `named_roots()`, `cycle_of`, `referrers`, `is_duplicate` | the only surface the maintenance functions and checks read (W4); phase B implements it over the snapshot plus an overlay | none |
| `Campaign::insert(&mut self, Node) -> Inverse` | mutator | `Inverse = Vec<(NodeId, Option<Node>)>` plus duplicate entries removed | removes the old node's keys, adds the new ones, then recomputes the dirty owners (4.2). O(log n + k + d + r) | — |
| `Campaign::remove(&mut self, &NodeId) -> Inverse` | mutator, **new** | one node; its children stay, waiting under its id in `children` | needed by the incremental refresh (an outside deletion of one file). O(log n + k + r) | — |
| `Campaign::remove_subtree(&mut self, &NodeId) -> (Vec<NodeId>, Inverse)` | mutator | deepest first, as today | `remove` per node. O(\|S\| (log n + r)) | `subtree()` |
| `Campaign::undo(&mut self, Inverse)` | mutator | replays the inverse through `insert` and `remove` | logical undo (ARIES): indexes need no undo of their own. O(t) | — |
| `Campaign::open` | constructor | unchanged signature | `insert` in id order, so open and write share one code path. O(n (log n + k)) | `check_node` |
| `is_validated`, `depth`, `path`, `resolve` | accessors | unchanged signatures | ancestor walk to the root, rejecting a hop that is a duplicate, a name collision, a non-directory parent or a cycle member. `resolve` walks names from the root through `names`. O(d log n) (W2) | `names`, `cycles` |
| `diagnostics(&self) -> impl Iterator<Item=&Diagnostic>` | accessor, **signature changes** from `&[Diagnostic]` | each key repeated `count` times, in `Diagnostic` order, equal to today's sorted `Vec` | the counting algorithm (Gupta, Mumick and Subrahmanian 1993) | — |
| `diag_delta(&self) -> &DiagDelta` | accessor, **new** | net counts added and removed since `mark()` | read by `check_scoped` | — |
| `scope::scope_of(Rule) -> Scope` | fn, **new**, beside `MOVES` and `LINKS` | `Scope = File, Node, Siblings, Parent, Children, Ancestors, Subtree, Referrers, RootFamily, OpIndex, Request` | exhaustive `match` over the 41 variants; a variant with no arm is a build error | `Rule` |
| `scope::is_structural(Rule) -> bool` | fn, **new** | the seven rules `write.rs::structural_rule` lists today | — | replaces `structural_rule` |
| `ReverseIndex`, `RecordRef`, `Referrer` | **moved** from `rdm-engine/src/links.rs` to `rdm-schema/src/links.rs`, beside `LINKS` | unchanged | `Campaign` keeps one instance for node records; the engine keeps a second for comments and amendments, and `Store::referrers` merges the two. One type, two instances | `replace_record` |

### 4.2 Dirty owners: how one mutation updates the diagnostics

Each structural diagnostic belongs to one **owner**, a small key whose neighbourhood decides it. A mutation of node v marks a bounded set of owners dirty. Each dirty owner's old diagnostics are subtracted from `diags` and its new ones added.

| Rule | Owner | Dirty when | Cost per owner |
|:--|:--|:--|:--|
| `DuplicateId` | the id | `open`, or `insert` or `remove` of that id | O(1) |
| `RootNameMismatch` | each parentless node | v enters or leaves `parentless`, or is renamed | O(1) |
| `RootCount` | the root family | `named_roots` changes (zero gives the file `nodes/`; two or more give one diagnostic on the smallest) | O(1) |
| `ParentMissing`, `ParentNotDirectory` | each node | v changes parent; v appears, disappears or changes kind (then its `children(v)` are dirty) | O(1); O(k) for the children |
| `Cycle` | the cycle, on its smallest id | v changes parent: walk up from the new parent; reaching v makes a cycle. Removing or moving a member breaks its cycle | O(d), or the cycle's length |
| `NameCollision` | `(parent, name)` group, on the smallest id | v enters or leaves the group | O(log n) |
| `DanglingReference` | each reference | v's references change; v appears or disappears (then `refs.referrers(v)` are dirty) | O(1); O(r) |
| `ReferencesEmpty` | the leaf | v's references change | O(1) |

Codec rules (`File` scope) stay in `State.file_diags`, as today. Per-node rules stay in `check_node`. Engine rules (`Request`, `OpIndex`, and the per-op checks in `write.rs`) stay where they are. Their scope rows exist so that a review can see each rule's read set in one table.

### 4.3 `rdm-engine`: revisions (leaf `revisions`)

| Symbol | Kind | Layout or signature | Algorithm and cost |
|:--|:--|:--|:--|
| `RevAcc` | type, **new** | fixed width; the representation is settled by the D3 probe (W5) | multiset hash: `add(&NodeId,&Rev)`, `sub(..)`, `finish() -> 16 hex`. Clarke et al. 2003 |
| `Revisions` | struct, **new**, in `State` | `revs: BTreeMap<NodeId,Rev>` (today's), `tree: RevAcc`, `subtree: BTreeMap<NodeId,RevAcc>` (directories only) | a rev change adds its delta to each ancestor, O(d). A move subtracts the moved node's accumulator along the old path and adds it along the new, O(d). A cycle component gets no accumulator, and its `subtree_rev` is walked on demand (damage only) |
| `rev::tree_rev`, `rev::subtree_rev` | fns, **bodies replaced** | `Revisions::tree()`, `Revisions::subtree(&NodeId)` | O(1). Values change once (D3) |
| `publish.rs` writer source | edit | `Source::Writer` takes `store.tree_rev()` | deletes the O(n) scan for writers. The reader source keeps it until phase B (named interim) |

### 4.4 `rdm-engine`: the change journal (leaf `change_journal`, new)

| Symbol | Kind | Layout or signature | Algorithm and cost |
|:--|:--|:--|:--|
| `.rdm/journal` | file, **new** | header: magic, layout, `seq: u64`, and the three record directories' stats after the last rdm write (3 x 48 B `FileStat`). Then a ring of `JOURNAL_CAP` records of 96 B, sized by R2's rule (capacity ≥ λ × records per write × the longest off-lock pass; 8192 records, 786 KB, unless `concurrency_probe` measures otherwise; amended 2026-12-20): `seq u64`, `kind u8`, name length u8, name (32 B, as `FileRec`), the file's `FileStat` after the write (48 B) | a write-ahead change log. Under the writer lock, append the files of one plan, then the directory stats. `pwrite` with no fsync (W3) |
| `Journal::since(seq) -> Since` | fn | `Since = Changes(Vec<(RecordKind,String)>) \| Gap` | O(c). `Gap` when the ring overran, the layout or magic differs, or the record is torn (each record carries its `seq`; a mismatch is torn) |
| `Journal::position() -> Position` | fn, **new** (2026-12-20) | `Position { seq, dir_stats }`, read without the lock before an off-lock catch-up | O(1). R2: the tail `since(position.seq)` is applied under the lock |
| `Journal::append(&Plan, dir_stats)` | fn | called by `Store::run` after `apply_plan`, and by `recover_locked` for redone intents | O(effects) |
| `layout::JOURNAL_FILE` | const | `journal` | `layout.rs` owns every `.rdm` name |

### 4.5 `rdm-engine`: the write (leaf `engine_write`)

| Symbol | Kind | What changes | Algorithm and cost |
|:--|:--|:--|:--|
| `Working` | struct, **reshaped** | drops `campaign` and `disk_revs`; gains `undo: Vec<Inverse>`, `touched: BTreeSet<NodeId>`, `mark` (diagnostic delta origin) | undo logging (ARIES). The batch mutates `self.state.campaign` in place; `revs` are read from `state.revisions`, untouched until commit (I7) |
| `Store::rollback(&mut self, Working)` | fn, **new** | replays the inverses newest first | O(t) |
| `Store::check_scoped(&self, &Working, &Header)` | fn, **replaces** `check_whole` | header rules unchanged. For each `(file, rule)` the batch netted in, with `is_structural(rule)`: refuse unless it was present before. "Present before" = `count_now − net_added + net_removed > 0`. Root-family skip as today | O(delta log n). Provably equal to `check_whole`, because after = before − removed + added (O3 guards the implementation) |
| `Store::read_set(&self, ops) -> BTreeSet<NodeId>` | fn, **replaces** `touched` | today's `touched()` plus, per op and from `scope_of`: siblings under the old and new parent, ancestors of the new parent, `named_roots`, targets of introduced references | O(t + k + d + r) |
| `Store::validate_reads(&mut self, &read_set)` | fn, **new** | 1. `journal.since(last_seq)` → `entries.reread`. 2. Three directory stats against the journal header; a difference lists that directory by name only and applies new and gone names. 3. Stat each read-set file against its entry; reread what moved (the racy window as today). 4. Git stamp as today. A `Gap` follows R2 (§3.3): the node check or stat pass runs with the lock released, then the tail is applied under it | O(c + read set), plus O(n) names only when someone outside rdm created or deleted a record file |
| `refresh_for_write` | fn, **edited** | macOS: watcher poll as on other OSes, then `validate_reads`. The node check (`revalidate_nodes`) runs under the lock only for a batch that presents `expected_tree_rev` (E5); on a journal gap it runs with the lock released (R2) | — |
| `plan()` | fn, **edited** | puts = `w.touched` whose node differs from the inverse's prior value, instead of a diff of every node | O(t) |
| `write_through` | fn, **becomes** `Store::commit` | no campaign move. Patches `revisions`, `reverse`, `ops`, `file_diags` per touched record, as today, plus `Revisions` accumulators | O(t x d) |
| `replay` | fn, **edited** | `tree_rev()` from the accumulator | O(1) |
| `rebalance` | fn, **unchanged logic** | each rewritten sibling is one `insert` | O(k (log n + k)), not k full derives |

### 4.6 `rdm-engine`: derived views on the read path (leaf `derived_views`)

| Symbol | Kind | What changes | Algorithm and cost |
|:--|:--|:--|:--|
| `Entries::changes(&mut self) -> Changes` | fn, **new** | the records whose `Loaded` was `New` or `Gone` since the last settle, collected by `walk`, `reread` and the journal catch-up | O(c) |
| `State::apply(&mut self, Changes)` | fn, **new** | the one function that applies record changes to `State`: `Campaign::insert` or `remove`, `Revisions`, `reverse.replace_record`, `ops.replace_node` or `add_*`, `file_diags`, mark diagnostics. `Store::commit` calls it too, so a read and a write patch the state through one path | inverted-index maintenance. O(c x (log n + k + d + r)) |
| `rebuild_if_stale` | fn, **edited** | calls `State::apply(entries.changes())`. `Entries::build` remains only for `Store::open` and when the change set is unknown (verification gap), counted | — |
| `State::marks` | field, **new** | `BTreeMap<NodeId,Vec<Diagnostic>>` plus `removed: BTreeSet<(String,String)>` from amendments, append-only, as the store never deletes amendments | replaces the per-call `Store::mark_diagnostics` pass. A node or an amendment naming it recomputes that node, O(1) |
| `Store::diagnostics()` | fn, **edited** | merges `file_diags`, `campaign.diagnostics()` and `marks`: three sorted sources | O(answer) |

### 4.7 Phase B (leaves `graph_view`, `snapshot_layout4`, `fair_lock`, `snapshot_backing`, `storefree_write`)

Phase B is fixed here at the level of relations and contracts. Byte offsets are the first deliverable of `snapshot_layout4`, checked by its verifier against this table and recorded in the deviation log.

| Symbol | Kind | Content |
|:--|:--|:--|
| `trait GraphView: TreeRead` | trait, **new**, `graph_view.rs` | adds record answers: `node`, `rev`, `subtree_rev`, `tree_rev`, `amendments_of`, `comments_of`, `diagnostics`, `ops(op_id)`, and outline columns (`title`, `status`, steps done and total, `goal`). Two backings: `Store` (cold build, `read_verified`, fallback, oracle) and `SnapshotReader` |
| `Overlay<B: TreeRead>` | struct, **new** | a write's pending node changes over a base view. `TreeRead` answers from the overlay first. `storefree_write` runs phase A's maintenance and `check_scoped` on it unchanged |
| LAYOUT 4 sections | format | one sorted fixed-width record array per relation of 4.1 to 4.6: nodes (today's `NodeRec` plus `name`, `kind`, `status`, steps, and string-area offsets for `order`, `name`, `title` and `goal`, which ends the 24-byte truncation of `order`, a latent defect today); children `(parent, order, id)`; names `(parent, name, id)`; parentless; cycles; reverse `(target, from, link, at)`; ops `(hash(op_id), ref)`, verified against the record; amendment log in ULID order (so an amendment naming only deleted nodes is readable, which it is not today); revision accumulators per directory, the tree's in meta; diagnostics `(file, rule, severity, pointer, detail, count)`. Strings sit in a string area, not padded fields |
| `fair_lock` | `lock.rs` | FIFO handoff for writers: the lock-queue recipe with sequential waiter files (`.rdm/queue/<seq>-<pid>`), each held with an advisory lock while its process lives; the head of the live queue takes `.rdm/lock`; dead waiters are skipped and removed (Hunt et al. 2010, ZooKeeper's lock recipe). `Patch` keeps its single try. Waits shown by `lock-trace` |
| finding 12 | `snapshot/txn.rs` | the page pool keyed per process means a new process, a rebuild or alternating writers can still grow the file under sub-grace writes. Persist the retired-page list with its retirement times in the snapshot, so reuse does not depend on which process retired a page |

## 5. Deletion lists

A verifier searches for every symbol listed and expects none on the named path. A line is checked with `colgrep` scoped to the worktree, not taken from the report.

| Leaf | Deleted | Kept, and where |
|:--|:--|:--|
| `campaign_index` | `Campaign::derive`; the fields `placed`, `by_path`, `diagnostics: Vec<Diagnostic>`; `engine/src/links.rs::ReverseIndex` (moved) | today's `derive()` body, copied by `oracles` into `rdm-engine/tests/common/reference.rs` as the O1 oracle, compiled only in tests |
| `revisions` | the sorted-lines bodies of `rev::tree_rev` and `rev::subtree_rev`; the writer-source scan at `publish.rs:352-361` | the reader-source scan, until `snapshot_layout4` |
| `change_journal` | none | — |
| `engine_write` | `Working.campaign` and `Working.disk_revs` and their clones (`write.rs:376-377`); `check_whole`; `structural_rule`; `plan()`'s diff of every node; the `revalidate_nodes` call in `refresh_for_write` outside the `expected_tree_rev` and gap paths; the campaign move and drop in `write_through`; the spans `run.clone`, `run.check_whole` | `revalidate_nodes` itself, for the two named paths |
| `derived_views` | `Entries::build` on the refresh path; `Store::mark_diagnostics` and its per-call pass; `ReverseIndex::build` outside `Store::open` | `Entries::build` for `Store::open` and a counted unknown-change fallback |
| `snapshot_layout4` | `store.reverse()` in `create_node`; `store.campaign().diagnostics()` in the publish; the reader-source `tree_rev` scan; `Live::children` and `Live::subtree_rev` scans of every record; the padded `order` field | — |
| `storefree_write` | the `Store` a consumer process opens to write | `Mode::Fallback`, counted |

**Spans,** frozen at the scaffold in `span_sites.rs::EXPECTED`:

- Added: `campaign.insert`, `campaign.remove` (rdm-schema, behind the new `rdm-schema/profile` feature); `run.validate_reads`, `journal.catch_up`, `journal.append`, `run.check_scoped`, `run.rollback`, `run.commit`, `rev.delta`, `refresh.apply`.
- Removed: `run.clone`, `run.check_whole`, `run.read_touched` (becomes `run.validate_reads`), `run.write_through` (becomes `run.commit`).
- The scaffold first fixes `source_of` to scan `snapshot/*.rs`, so the existing `snapshot.*` spans are registered and `seams.py` passes on a profile-on run.

## 6. Alternatives considered

| Decision | Options | Chosen, and why |
|:--|:--|:--|
| Container for the maintained relations (W1) | (a) ordered maps keyed by ids, persisted as sorted fixed-width arrays with the same keys; (b) dense `u32` slots with columns and a string area, as report 02 said | **(a).** Slots depend on history: the same nodes reached by two sequences get different slots, which breaks O1's equality, C7's byte equality of a store-free write with a store write, and every splice in the snapshot. A `NodeId` is a fixed 10 characters, so keying records by it costs 16 B per key against 4 B, about 0.7 MB more at 16k, and every record stays self-describing and binary-searchable. Making `NodeId` an inline `[u8; 10]` instead of a heap `String` would cut allocation on every path; it is noted as a follow-up, not part of this campaign |
| Paths, depth, validated set (W2) | (a) computed by ancestor walk; (b) stored, maintained by DRed over the moved subtree | **(a).** (b) makes every directory rename and move O(subtree): `by_path` holds full paths. (a) is O(d log n) per answer, d about 4 at 16k. A whole outline walks once top-down, O(n), so projections lose nothing |
| macOS exactness (W3) | (a) read-set validation only (report 02); (b) plus a change journal and directory stats; (c) the node check (today) | **(b).** (a) misses phantoms: a sibling, a root or a reference target another agent created after this process's last notification. (c) is the cost Eliott ruled too high. (b) is exact for every rdm write on every OS, and exact for outside creates, deletes and renames through three directory stats. An outside in-place edit of a file outside the read set is caught only by the opt-in node check; that is what `expected_tree_rev` buys (2026-12-17) |
| One algorithm for both phases (W4) | (a) maintenance written against `TreeRead`; (b) against `Campaign`'s maps, with phase B porting it | **(a).** (b) puts two implementations of every rule's maintenance in the codebase, and C7 would then be guarding a port |
| Children index | (a) a sorted `Vec` per parent, binary-search insert; (b) one `BTreeSet<(parent, order, id)>`, as report 02 said | **(a).** The same relation and order. It keeps `children() -> &[NodeId]` for every caller, and its O(k) shift is the sibling scope the name-collision check reads anyway |
| Orphans | a separate waiting table; or reuse `children` | **Reuse.** `children` is already keyed by `parent_id` even when the parent is missing, so the waiting list exists |
| Undo granularity | (a) logical: node-level inverses replayed through the mutators; (b) physical: every index keeps its own undo | **(a).** One undo path, and each index is tested by O1 instead of by its own undo test |
| `open` | a bulk builder; or the same `insert` path | **Same path.** O(n (log n + k)) where today is O(n log n). Cold open is dominated by reading files (25.4 s on the Mac), not by derivation |

## 7. Risks and mitigations

| Risk | Mitigation |
|:--|:--|
| A rule's dirty-owner row is wrong, so a diagnostic goes stale | O1 compares with the reference `derive()` after every op of random sequences, merge damage included. The mutation check deletes one row at a time and expects red |
| A directory's mtime does not move on some filesystem or OS for a create, rename or delete (NTFS directory timestamps, coarse granularity) | A probe in `change_journal` answers it on APFS, ext4 and NTFS before the design is built on it. If one fails, that OS keeps listing names on every write: O(n) names, no stats |
| The journal and the effects disagree after a crash | The journal is appended after `apply_plan`, and `recover_locked` appends the effects it redoes. A process that died between the two leaves a sequence gap, which every other process meets as `Gap` and answers with one node check, run with the lock released (R2) |
| Implementers add helpers instead of using the table | Symbol table, deletion lists, `hygiene.py`, and consolidation reviews `review_a` and `review_b` |
| The op-cost guard misses a scan that neither allocates nor touches the disk | Its limit is stated in 8.1. Consolidation reviews read every loop on the write path |
| Accumulators drift from `revs` | I4 is part of O1, checked after every op |

## 8. Software test plan (designing-tests, software)

### 8.1 Guards: written first, each seen red, kept

| Guard | Who relies on it | Scope | Red on |
|:--|:--|:--|:--|
| **Op cost does not grow with the campaign** (keystone, `rdm-engine/tests/op_cost.rs`) | every M2 to M6 tool; 30 agents | integration through `CachedCampaign`, two campaigns with the same neighbourhood around the target and different sizes (160 and 16k, the difference padded in a separate subtree). Measures three counts per op after a warm-up op: `Fs` calls by kind (the counting `Fs` passed in `Options.fs`), allocations (a counting global allocator in the test binary only), and visits (a counter behind `test-support`, at `Campaign`'s iteration accessors and the engine's loops over state maps). `Fs` calls and visits must be equal. Allocations may differ by at most a constant 64, fixed now, for B-tree node splits | today's code: the macOS node check, the clone, `derive()`, the diff in `plan()`, the `tree_rev` scans. Ops: replace, create, rename, move, comment, delete a leaf, batch of 10, refused create, dry run |
| **O1: maintained equals derived** | everything that reads `Campaign` | proptest at `Campaign`'s interface over the shared op generator (`tests/common/ops.rs`, from today's `reverse::apply`): inserts, renames, moves, deletes, kind changes, and merge damage (missing parents, cycles, duplicate ids, two roots). After every op, `Campaign`'s view and the `Revisions` accumulators equal the reference | a wrong dirty-owner row; a stale cycle; a missed orphan |
| **O2: a refusal changes nothing** | agents retrying a refused batch | integration: random batches made to fail at a random op, and dry runs; `State`, the files and the snapshot compared byte for byte | a missing inverse; an inverse replayed out of order |
| **O3: scoped equals whole** | "no write adds a defect" | integration: the same sequences, `check_whole` kept in the test as a reference | a rule missing from `is_structural`; the root-family skip |
| **Read-set validation is exact** | agents writing concurrently on one checkout | integration with notifications suppressed (`refuse_watch`, `test-support`), two handles: one changes a read-set file, creates a phantom sibling, or writes through rdm; the other's write must refuse or see it. Also a torn and an overrun journal | validating only touched files; a journal not appended by recovery |
| **C7: snapshot equals store; a store-free write equals a store write** | consumers of either backing | integration on random campaigns | a relation persisted wrong in LAYOUT 4 |
| **No O(n) work under the writer lock** (2026-12-20, the concurrency model, R1 and R2) | 30 agents writing at once | the op-cost guard's two campaigns, with visits and `Fs` calls counted only while `Writer` is held; rows: a write after another writer's one-record write, after a journal overrun, after an outside create | today's `Entries::build` on a foreign change; the node check or a full stat pass run under the lock on a gap |

### 8.2 Existing guards, strengthened rather than duplicated

| Guard | Change |
|:--|:--|
| `reverse_index_equals_brute_force_scan` (`tests/store.rs:1815`) | moves onto the shared op generator and becomes part of O1 |
| `cached_read_equals_cold_read` (`tests/cache.rs:312`) | unchanged; it now exercises `State::apply` |
| `a_steady_stream_of_writes_does_not_grow_the_snapshot_without_bound` | unchanged; finding 12's fix must keep it green, and it gains alternating writer processes |
| `a_mirrored_and_a_plain_campaign_are_the_same_bytes` | unchanged: master bytes stay identical, since nodes do not change |
| `structure_rows`, `failed_batch_writes_nothing`, `requests_breaking_a_rule_are_refused`, the `check_nodes.rs` and `notify.rs` files, `crash_prefix.rs`, `crash_kill.rs` | unchanged, and run unmodified by every phase A leaf. A leaf that needs to edit one flags it |

### 8.3 Probes: the answer recorded, the code deleted

| Probe | Question | Decision it feeds |
|:--|:--|:--|
| D3 hash (in `revisions`) | Cost per `add` and per `sub` at 16k, and accumulator size, for a 256-bit modular sum of SHA-256 line hashes and for LtHash (1024 x 16-bit lanes, 2 KiB) | W5. Decision rule fixed now: the modular sum, unless Eliott requires revisions to resist a chosen collision. Wagner's attack (2002) on modular sums matters only then. Both are truncated to 64 bits, as revisions are today |
| Directory stat (in `change_journal`) | Does the stat of `nodes/` change on every create, rename-over and unlink inside it, on APFS, ext4 and NTFS, including two changes within one timestamp tick? | whether W3's directory stats hold on each OS, or that OS lists names every write |
| FSEvents under load (in `engine_write`) | On the Mac under load, does any injected edit escape `validate_reads` with real notifications? | whether C4 holds outside the deterministic guard |
| Ancestor depth (in `campaign_index`) | Depth distribution of the repository's `__roadmap__` campaigns and of the generated masters | whether link-cut trees are needed (expected: no, d ≤ 6) |
| Baseline stages | see 9.1 | the order of the leaves, and n |

**Confirms** are not listed. Implementers write them while building, mark them `// confirm:`, and cull them before the leaf is done. A confirm is promoted only if it encodes a behavior worth guarding, rewritten to guard standards.

**Trust boundaries.** Real filesystems on three hosts. Notifications are suppressed only in the read-set guard. There are no mocks of the store.

**Not tested, and why:**

- per-structure unit tests of index internals: O1 covers them at the interface;
- timing in the test suite: it belongs to the study;
- `stichotrope-rs`: unchanged.

## 9. Measurement plan (designing-tests, science)

### 9.1 What each part answers

| Part | Role | Answers | Never does |
|:--|:--|:--|:--|
| **Instruments** (`bench_cells`, `oracles`) | software guards of the harness | nothing about the engine. Each cell's `CountingFs` signature matches its definition; `seams.py` (stage times add up to wall time) passes with its negative control; the battery is seen failing on simulated data | produce a finding |
| **Baseline** | probe: exploratory pilot, `data/write_path/baseline/<host>/` | (1) where a write's time goes per stage and host, including the Mac's unattributed ~140 ms and the first Windows write stages, which decides whether the leaf order of section 4 matches the costs; (2) the variance per cell, which sizes n for the battery | test a hypothesis; its slopes are descriptive "before" values |
| **Per-leaf Mac runs** | probe: exploratory | did this leaf's stage drop as section 4 says? A stage that did not drop is a finding for the coordinator | carry a claim |
| **Reruns A and B** | guard: the confirmatory battery, `after_a`, `after_b` | the questions in 9.2 against their lines, on three hosts | |

### 9.2 The battery

Each line is fixed before the data. Lines marked "agreed" were agreed by Eliott on 2026-12-17.

| Question | Hypotheses | Test | Line |
|:--|:--|:--|:--|
| **C1, write cost against size** | H0: slope ≥ 0.1. H1: slope < 0.1 | upper bound of the 95 % interval of the log-log slope over 160, 500, 1.6k, 5k and 16k nodes, history 1 and 10, per host and per write cell (the existing SQ2 estimator in `battery.py`) | 0.1 |
| **C2, batch cost against op count** | (a) H0: slope over k ∈ {1, 10, 100} > 1. (b) H0: a refusal or a dry run costs more than (1 + δ) x an accepted batch of the same ops | (a) upper bound of the slope ≤ 1; (b) one-sided non-inferiority on the log ratio (a dry run skips the I/O, so equivalence in both directions is the wrong question) | (a) 1; (b) **δ = 0.10, agreed** |
| **C3, C4** | — | guards O1, O3 and read-set validation, on three hosts | all pass |
| **C5, memory per process** | H0: peak RSS ≥ line | upper bound of peak RSS per process, 30 processes, 16k x 10 | **32 MB, agreed** (readers measured 7.6 to 10.1 MB) |
| **C6, projection cost** | (a) H0: median > D4; (b) H0: history 1 and history 10 differ by more than ε | (a) upper bound of the median; (b) TOST on the log ratio | (a) 5 ms on Linux and the Mac, 50 ms on Windows (D4); (b) **ε = ±10 %, agreed** |
| **C8, 30 agents with writers** | H0: reads/s < 300; any torn read | lower bound of reads/s; count of torn reads | 300/s (SQ3); 0 |
| **C9, lock hold against size** (2026-12-20) | H0: slope ≥ 0.1 | the C1 estimator on the per-write hold, 160 to 16k × 10, 4 writers | 0.1 |
| **C10, lock hold against writers** | H0: hold(4 writers) > (1 + δ) × hold(1 writer) | one-sided non-inferiority on the mean log ratio over runs, at 1.6k and 16k × 10 | δ by E3's rule from the phase A pilot, at most 0.25 |
| **C11, lock capacity** | H0: any refusal, or hold p99 > the line, at λ = 30 writes/s | count of refusals over all writes; upper bound of the hold p99 over writes without `expected_tree_rev`; those (1 in 10, a test setting) reported as their own class by p90 and maximum, with the share at which the lock saturates (E5) | 0; 17 ms on Linux and the Mac, 170 ms on Windows (E2) |
| **C12, readers under writers** | H0: reads/s(4 writers) < (1 − δ) × reads/s(1 writer) | one-sided non-inferiority on the mean log ratio over runs, at 1.6k and 16k × 10 | δ by E3's rule from the phase A pilot, at most 0.10 |

The battery spans 4 to 8 per host for each dataset. Multiplicity is handled per contract: each contract is judged by its own line, and the claim is "every contract holds on every host". This is an intersection-union test, which needs no correction (Berger 1982), and every outcome is shown.

### 9.3 Known truth, protocol, n and budget

- **Known truth.** Before any real run, `simulate.py` and `truth.py` plant a slope of 0.1 (H0) and 0 (the effect) for C1. They plant ratios of 1 + δ and 1 for C2(b), and ε and 0 for C6(b). `concurrency_probe` plants the same for C9 to C12. Each reports the false-pass rate and power with its Monte Carlo interval. Manifests pass `study_contract.py check` with `RESULT=OK` on the simulated datasets first, then on every real one.
- **Protocol** (from the read-path campaign):
  - sessions, randomized cell order, `budget_k`;
  - load recorded as a covariate, with no idle gate;
  - profile-off for lines, profile-on for stages, tied by `seams.py --negative-control`;
  - masters generated once and shipped.

  A fix after a tag starts a new dataset version on the touched platforms only.
- **n.** Sized at `findings_baseline` from the baseline's variance per cell, by simulation at the lines above. Eliott agrees n and its source before rerun A. For C10 and C12 the order runs the other way: n is chosen against the budget, and the margin follows from n and the phase A engine's noise (decision 10).
- **Budget.** `budget.py --emit` prices each version's grid per host. The matrix prints its projection and refuses above budget. A host whose projection exceeds its row goes to Eliott, priced, before it runs.
- **Figures,** pre-specified and first rendered on the simulations:
  - slope plots against the line, per host and cell;
  - stacked stages per host for baseline, after A and after B;
  - a per-leaf progress column at each merge;
  - every outcome shown, nulls included.

## 10. Eliott's decisions (approved as proposed 2026-12-17; amended 2026-12-20)

1. **W1, keyed relations, not slots.** Maintained relations are keyed by stored ids, names and order keys, in memory and in LAYOUT 4. This replaces report 02's "ids as dense indices". Cost: about 0.7 MB more at 16k. What it buys: equality and byte identity across histories.
2. **W2, paths computed, not stored.** Depth, path and the validated set come from an O(d) ancestor walk, so a directory move or rename has no subtree term. This replaces report 02's DRed row.
3. **W3, a change journal.** `.rdm/journal`, appended by every rdm writer under the lock, plus three directory stats. This makes a write exact against other agents' writes and against outside creations and deletions, on every OS, without the node check. It is a new persisted file and a new leaf, `change_journal`.
4. **W4, one algorithm, two backings.** Phase A is written against `TreeRead`, so phase B reuses it over the snapshot.
5. **W5, revision hash.** A 256-bit modular sum unless you require chosen-collision resistance. The D3 probe measures both.
6. **W6, merged leaf.** `campaign_index` owns the indexes and their diagnostics in one leaf, since every mutation updates both. This removes the planned `campaign_diagnostics` leaf and one level. The leaf count stays at ten, because `change_journal` is added.
7. **The three lines:** C2 δ = 0.10; C5 32 MB per process; C6 ε = ±10 %.

**Amended 2026-12-20, from [02-architecture_concurrency_model_v0.md](02-architecture_concurrency_model_v0.md) (E1 to E5):**

8. **E1, the concurrency model.** R1 to R5: a write holds the lock for O(its effects + the changes since it last looked), never O(n); whole-campaign catch-up runs with the lock released and only the journal tail is applied under it; waiters are served in order; a reader's answer never waits on a write; a writer holds no whole store.
9. **E2, the write rate.** λ = 30 writes/s at peak: hold p99 ≤ 17 ms at 16k × 10 on Linux and the Mac, 170 ms on Windows until the directory fan-out is decided (C11).
10. **E3, the margins of C10 and C12.** As strict as the noise allows. δ is on the ratio scale. n is chosen first, against the budget; δ is then the smallest margin at which the one-sided test (α = 0.05) on the mean log ratio over runs has 80 % power when the true ratio is 1, from both arms' run-to-run spreads. Those spreads come from a pilot on the phase A engine in each `after_a` leaf (5 runs per arm, never pooled with the confirmatory runs, recorded before them). Ceilings: 0.25 (C10) and 0.10 (C12); a host over a ceiling goes to Eliott, priced. `after_b` keeps these margins. The formula is in report 02 §10.
11. **E4, R2 in phase A.** `change_journal`, `engine_write` and `derived_views` are amended (deviation log); the instruments for C9 to C12 and probe P1 are a new leaf, `concurrency_probe`.
12. **E5, `expected_tree_rev` on macOS.** The ruling stands. In C11's cell 1 write in 10 presents it (an assumption, open to Eliott until `concurrency_probe`'s design note); those writes count toward refusals, stay out of the hold line and are reported as their own class.

## 11. Roadmap handoff and deviation log

**Tree,** authored with `dirtree-rdm` on 2026-12-17. It is the plan's tree with W6 applied and the two authoring entries of the deviation log below:

```
rdm-write-path/
  scaffold.md                                                     L0
  instruments/{bench_cells, oracles, analysis_truth}.md           L1
    baseline/{run_mac, run_dlb2, run_bicmsi, run_ci}.md           L2
      phase_a/{findings_baseline, concurrency_probe}.md           L3
        build/{campaign_index, revisions, change_journal}.md      L4
          engine/engine_write.md                                  L5
            views/derived_views.md                                L6
              rerun_a/{after_a_mac, after_a_dlb2, after_a_bicmsi, after_a_ci}.md   L7
                close_a/{findings_a, review_a}.md                 L8
                  phase_b/{graph_view, snapshot_layout4, fair_lock}.md             L9
                    backing/snapshot_backing.md                   L10
                      storefree/storefree_write.md                L11
                        rerun_b/{after_b_mac, after_b_dlb2, after_b_bicmsi, after_b_ci}.md  L12
                          final/{findings_report, review_b, knowledge_transfer}.md  L13
```

`phase_b/` sits one level below `close_a/`, so phase B starts only after `findings_a` and `review_a` are done and Eliott has read them.

**Deviation log.** Each entry: date, leaf, symbol, why the table was wrong, who agreed.

| Date | Leaf | Change | Why | Agreed |
|:--|:--|:--|:--|:--|
| 2026-12-17 | `derived_views` | one level below `engine_write` instead of its sibling | `State::apply` is extracted from `engine_write`'s `Store::commit` (4.6), so as siblings both would edit `store.rs` and `write.rs` and one would build on a function the other has not written | coordinator, at authoring |
| 2026-12-17 | `analysis_truth` (new instrument leaf) | owns the C2(b) non-inferiority test, the C6(b) TOST and their known truth in `battery.py`, `simulate.py`, `truth.py` | 9.3 requires known truth before any real run, and no instrument leaf owned the analysis | coordinator, at authoring |
| 2026-12-17 | `scaffold` | freezes `Inverse`, the mutators' signatures, `diagnostics()` as an iterator, `TreeRead`, `Scope`, the `ReverseIndex` move, `State.revisions` and the journal types | so the depth-4 leaves change disjoint files; bodies keep today's behaviour until their leaf | coordinator, at authoring |
| 2026-12-17 | `change_journal`, `engine_write` | the journal's call sites (`Store::run`, `recover_locked`) move from `change_journal` to `engine_write` | `write.rs` is `engine_write`'s file; `change_journal` builds and tests the module alone | coordinator, at authoring |
| 2026-12-18 | `scaffold` → `revisions` | `Revisions::subtree(&NodeId, &Campaign) -> Option<SubtreeRev>` takes the campaign | today's scan needs the tree; fixing the signature now keeps `store.rs`, which `revisions` does not own, unchanged. `revisions` may ignore the argument once `subtree_rev` is maintained | scaffold implementer, accepted by the coordinator |
| 2026-12-18 | `scaffold` | `TreeRead` returns borrows: `get → Option<&Node>`, `parent`/`cycle_of → Option<&NodeId>`, `children`/`named → &[NodeId]`, `parentless`/`named_roots → impl Iterator<Item=&NodeId>`, `referrers → &[Referrer]`, `is_duplicate → bool` | R01 fixed only `children` and `named`. `graph_view` revisits the borrows if the snapshot backing cannot lend them | scaffold implementer, accepted |
| 2026-12-18 | `scaffold` | `links.rs` deleted; `ReverseIndex` and the `Record` enum moved to `rdm_schema::links` (`RecordRef`, `Referrer` were there already); span tracks and `NoSpan` defined once in `rdm-schema/src/span.rs`; `journal` module public; `owned_paths.toml` gains a per-leaf `shared` key | one definition per concern; `span_sites.rs` is shared by `revisions`, `change_journal` and `engine_write` | scaffold implementer, accepted |
| 2026-12-18 | `campaign_index` (open) | `Inverse = Vec<(NodeId, Option<Node>)>` cannot restore `Campaign.duplicates` | `campaign_index` either carries the duplicate count in `Inverse` or refuses a write on a duplicated id before it mutates; O2 (refusal changes nothing) must cover a duplicated id | found by the scaffold implementer; decision left to `campaign_index`, reported in its deviation row |
| 2026-12-18 | `scaffold`, protocol | `seams.py --negative-control` gates the 3 % line on the profiled write cells (`--control-cells`, default `write_replace_process,write_batch_10_process`); the warm read becomes the span-cost calibration, reported and not gated, with measured and modelled overhead side by side | the old single-read control lasted one timer tick and hid that a span (about 39 ns) costs four times a warm read (8.7 ns). Profile-on is used here only to split writes into stages, so the line belongs on write cells. Read-path warm-read stage times were dominated by the span; their contracts came from profile-off builds and stand. The baseline reruns the control on every host, and bench_cells' cells join `--control-cells` there | coordinator, on the scaffold implementer's measurement |
| 2026-12-18 | new leaf `watch_removals` (instruments) | a long-lived macOS handle keeps listing nodes whose files were removed: FSEvents reports no removal for a name published by hard link, and `classify` drops the directory event it does deliver. The fix lands before the baseline | found by the bench_cells verifier behind a bench workaround; it predates this campaign and exposes every consumer, and the fix touches the publish step the baseline measures. The bench workaround is removed when bench_cells merges after it | coordinator, on the verifier's reproduction |
| 2026-12-18 | every phase A leaf (rule) | each leaf places a visit site (`visit` or `visit_n(kind, n)`, test-support only) on every loop, scan, clone or positional insert over the containers it owns; its verifier checks that no such walk is uncounted. `revisions` owns the sites in `rev.rs` | the oracles verifier showed that the keystone counts only what has a site: a non-allocating recount, a per-entry hash or a Vec memmove would pass Green. A container newtype was rejected as invasive across every leaf's files; the C1 slope is the second line | coordinator, on the oracles verifier's report |
| 2026-12-18 | `scaffold` | the new spans' `EXPECTED` rows are added by the leaf that adds each site, not frozen at the scaffold; the scaffold added only the four `snapshot.*` rows | `span_sites` requires a site for every row, so a row cannot precede its code | scaffold implementer, accepted |
| 2026-12-20 | new leaf `concurrency_probe` (L3, beside `findings_baseline`; roadmap amendment A1) | a per-write lock-hold and wait series from the writer processes; a cell offering 30 writes/s; C9 to C12 in the battery with their known truth; a first margin estimate per n for C10 and C12 (the binding margins come from each `after_a` pilot, E3); the "no O(n) work under the writer lock" guard's first row; probe P1 on three hosts | the concurrency model: no instrument measured hold, wait or refusals, and the baseline cannot say why the Mac fails at 1.6k or what Windows' 261 to 284 s overrun is. P1 runs on today's engine, so its answer reaches the level that builds the journal | Eliott (E3, E4) |
| 2026-12-20 | `change_journal` | `JOURNAL_CAP` sized by R2's rule (8192 unless P1 says otherwise); `Journal::position`; a guard that a position recorded before N < cap appends still yields the exact tail | the concurrency model, G3: at 2 or more records per write the 1024-record ring wraps in at most 17 s at 30 writes/s | Eliott (E4) |
| 2026-12-20 | `engine_write` | `validate_reads` no longer falls back under the lock: on `Gap` it releases, catches up off the lock (today's node check or stat pass, then `rebuild_if_stale`), queues, retakes and applies the tail; one repeat on a second overrun, then `Locked`, counted. Writes R1 to R5 into `lock.rs`'s module doc (doc only). Adds the guard's overrun and outside-create rows, green at its merge | the concurrency model, G2 and E1 | Eliott (E1, E4) |
| 2026-12-20 | `derived_views` | `State::apply` and the counted unknown-change fallback run with the writer lock released; `Entries::build` never runs under `Writer`. Flips the guard's "after another writer's write" row | the concurrency model, G1 | Eliott (E4) |
| 2026-12-20 | `after_a_*` | a first step runs a pilot (1-writer and 4-writer cells at 1.6k and 16k × 10, 5 runs each) and fixes the host's C10 and C12 margins by E3's rule before the confirmatory runs; `after_b_*` keep them | E3 asks for margins at the noise floor, and only the phase A engine's noise says where that is | Eliott (E3) |
| 2026-12-20 | `change_journal` | `append(&self, files: &[(&str, Option<FileStat>)], dir_stats: [Option<FileStat>; 3])` replaces `append(&Plan, dir_stats)`; `position()` returns `Option<Position>` (`None`: unreadable) | `Plan` is private to `write.rs` | coordinator |
| 2026-12-20 | `change_journal`, coordinator | `pub use layout::RecordKind` in `lib.rs` | `Since::Changes` carries `RecordKind`, which other crates could not name | coordinator, 98453228 |
| 2026-12-20 | `change_journal` → `snapshot_layout4` | the journal keeps its own copies of the 48 B stat codec, kind byte, checked cursor and `big` (about 50 lines) | their originals are private to `snapshot/format.rs` and `snapshot/mod.rs`; `snapshot_layout4` gives them one home and the journal's copy is deleted (gate) | coordinator |
| 2026-12-20 | `change_journal` → `engine_write` | journal append after the effects and before the intent record's removal; recovery re-appends; an append returning `JournalPoisoned` makes every held position a `Gap` | the header never moving is what keeps a crash from reading "nothing changed" | coordinator; gates on `engine_write` |
| 2026-12-20 | `change_journal` → `engine_write` (W3, §7 fallback replaced on Windows) | on Windows a write waits out NTFS's directory mtime tick (within 2 ms of now) before taking the stats it records | NTFS left the stat unchanged for 821 of 2000 tight creates (1 ms tick); listing names on every write would break R1 | coordinator (option B of `leaves/change_journal/probe_dir_stat.md`) |
| 2026-12-20 | `change_journal` | `journal::between_reads`, a test-support-only hook between `since`'s record reads and its header re-read | the re-read closes a torn read under R2's off-lock catch-up; the hook makes its guard deterministic | coordinator |
| 2026-12-20 | `revisions` (and `snapshot_layout4`) | `LAYOUT` 3 → 4 in `snapshot/mod.rs`; phase B's layout is numbered 5 | the revision form changed (modular sum of SHA-256 line hashes), so a snapshot left by an older build holds an old-form `tree_rev` that a client would send back as `expected_tree_rev` and be refused as stale until a node write rewrote it; a layout bump makes the old snapshot rebuild | coordinator (revisions verification D1) |
| 2026-12-20 | `revisions` | `Revisions::build(revs, &Campaign)`, one pass (ready stack, no depth lookups), with a `set`-loop fallback for a campaign with a cycle | `cache.rs` built `Revisions` as a literal and the accumulators need the campaign | coordinator |
| 2026-12-20 | `revisions` | `Revisions::restructure(before, after, deleted, candidates)` replaces `moved`/`set`/`remove` on the write path: moves first, then each deleted top taken once from its after-ancestors; per-node order only on damage | O(S+d) subtree delete and no m² move dedupe, which the verifier measured (22 ms at 4000 movers) | coordinator (revisions verification D4, D6) |
| 2026-12-20 | `revisions` | `tree_rev`/`SubtreeRev` are a modular sum of SHA-256 line hashes, no domain strings; `__design__/rdm/{store,contracts}.md` updated | the probe: 136 ns per update against LtHash's 8.7 us, the same 64-bit margin | coordinator |
| 2026-12-20 | `revisions` | `Snap::create` zeroes the root slots when it rewrites an old header | a writer otherwise patched a layout-3 file lightly and kept its old-form `tree_rev` | coordinator (re-verification D1) |
| 2026-12-20 | `revisions` → `derived_views` | `Revisions::build` stays about 1.8× the full fold at 16k (1.1 against 0.62 ms), from its leaf slot probes | accepted: it runs only on a rebuild; `derived_views` keeps it off the refresh path (gate) | coordinator |
| 2026-12-20 | `campaign_index` | `Inverse` is a struct carrying the cleared duplicate counts, with `entries()` and `is_empty()` | resolves the 2026-12-18 row: undo restores `Campaign.duplicates` exactly | coordinator |
| 2026-12-20 | `campaign_index` → `graph_view` | `dirty_owners` reads `children` (waiting entries), `nodes[c]`, `refs.referrers`, `cycles.get` and `slug` outside `TreeRead` | sound on `Campaign`; the snapshot backing needs them on `TreeRead` (gate on `graph_view`) | coordinator |
| 2026-12-20 | `campaign_index` | `Rule` has 42 variants, not 41; `scope_of` matches all of them with no wildcard | the table was one short | coordinator |
| 2026-12-20 | `campaign_index` | `Campaign::clone` is hand-written and counts n visits | so the op-cost guard sees the engine's clone until `engine_write` deletes it | coordinator |
| 2026-12-20 | `campaign_index` | `Campaign::open` builds in bulk (`Campaign::bulk`), and `ReverseIndex` keeps `(from, at)` runs per target: O(log R + r) per link | per-node insert made a cold open 5.7× slower and quadratic in one target's referrers | coordinator (verification D2, D3) |
| 2026-12-20 | `campaign_index` | spans `campaign.insert` and `campaign.remove` in rdm-schema, registered in `span_sites.rs` with a `seams.py` lookup under `crates/rdm-schema/src` | the first span sites outside the engine | coordinator (verification D1) |
| 2026-12-20 | `campaign_index` | the test-only `Model` deleted from `oracles.rs`; `tests/scope.rs` added | O1 runs on `Campaign` itself | coordinator |
| 2026-12-20 | `campaign_index` (§3 depth) | real campaigns reach depth 19 (p99 18, `rdm-read-path`), not ≤ 6; generated masters ≤ 4 | O(d) ancestor work stays microseconds; no link-cut trees | coordinator |
| 2026-12-20 | `engine_write` | `Campaign::diag_count(file, rule) -> u32`, a range over `diags` in `campaign/diagnostics.rs` | `check_scoped`'s "present before" test needs O(log D), not the O(D) `diagnostics()` walk | coordinator |
| 2026-12-20 | `engine_write` | `Event::{JournalFallback, JournalRetry}` and `Trace.journal_{fallbacks,retries}` in `lock/observe.rs` | the crate's existing counter mechanism carries R01 §3.3's `journal.fallbacks` and `journal.retries` | coordinator |
| 2026-12-20 | `engine_write` → `derived_views` | `validate_reads` rereads the read set by digest (`reread_nodes`) instead of stat-then-reread | `Entries` keeps no per-file stat; a digest is at least as exact; cost measured per OS (`run.validate_reads`) and tightened by `derived_views` if it shows | coordinator |
| 2026-12-20 | `engine_write` | a watcher `lost` event and a git move are `Gap`s and go through R2's off-lock catch-up and retake, not the node check under the lock | R1: nothing O(n) under the writer lock; the retake loop exists, so the two causes reuse it | coordinator |
| 2026-12-20 | `engine_write` (in `derived_views`' `cache.rs`) | `Entries::poll_gap(&mut self, root) -> bool`: the watcher poll and `GitStamp::moved()` without the node check; a git move sets `verify_pending`; `revalidate_notified` becomes `poll_gap` then the node check | the O(1) detection lives in private fields of `Entries`; one function lets the two causes go through R2 | coordinator |
| 2026-12-20 | `engine_write` → `derived_views` | `VisitKind::Shift` counts the cache tables' sorted-insert memmove; op-cost rows assert State and Campaign constant (`Green`, engine_write) and Shift constant (`Red` until `derived_views`) | the create row's 323 visits at 160 were `sync_kind`'s node loop (engine_write's) plus `Table::put`'s memmove (derived_views'); a row turned `Green` while still growing would hide the second | coordinator |
| 2026-12-20 | `engine_write` | a catch-up that must rebuild (`Entries::build`, `rebuild_if_stale`, the stale branch of `run`, `apply_plan`'s error-path `refresh`) runs off the lock through R2; `Entries::build` gets visit sites so `op_cost` sees it | verification: once the journal reread worked, a comment after another writer's create held the lock 351 ms at 16k | coordinator |
| 2026-12-20 | `engine_write` | a failed journal append marks the store poisoned; its next successful append forgets the journal first, so every other holder takes a `Gap` | verification: a healed append made the header match the disk and another holder created a duplicate name | coordinator |
| 2026-12-20 | `engine_write` | `lock/observe.rs` counters move to the handle | process-global counters made two `lock-trace` guards fail 6 runs in 10 | coordinator |
| 2026-12-20 | `engine_write` (open) | the read set rereads every sibling of a placed node, O(k) under the lock in directory width; kept exact as designed, priced per OS with the real fan-out distribution for Eliott | the wide-directory rows (k = n) reread 16k files per create; R01 §3.3's exactness against an in-place outside edit with no notification needs each sibling's content | coordinator → Eliott |
| 2026-12-20 | `engine_write` | the open sibling-reread row closes: the read set is validated by draining the handle's watcher under the lock and rereading only the files it names, O(changes) at any width; on macOS the marker barrier runs on that watcher before the lock, woken by a condition variable; `watch/` joins `engine_write`'s globs | the flat store bounds no parent's children, so any O(k) reread is unbounded under the lock; probe `05-findings_macos_delivery_barrier_v0.md`: marker 0 misses in 7 751, p50 11 to 13 ms, p99 12 to 18 ms, off the lock; FlushSync missed every trial | coordinator (E5's macOS node check stays until Eliott rules) |
| 2026-12-21 | `engine_write` | E5 amended: a macOS write with `expected_tree_rev` runs the barrier before the lock and drains under it, and its node check under the lock goes | the barrier is exact (0 misses in 7 751) and costs a fixed ~11 ms of latency off the lock, exponent 0 in n and k, against 9.1 µs per file × n of hold (146 ms at 16k) | Eliott |
| 2026-12-21 | `engine_write` → `derived_views` | `run.commit`'s O(n) is `Table::put`'s memmove of the sorted amendments; `derived_views` makes the insert independent of the row's position, and the bench mints ULIDs from a clock it sets (one tail cell, one mid-range skew cell) | dlb2 profile (report 06): 6.53 of 6.62 ms at 16k x 10, exponent 1.39; the masters' ULIDs run to 2027-02-02, so a write minted today lands at row 44 160 of 160 000 and the cost drifts with the date | coordinator |
| 2026-12-22 | `engine_write` | the write's drain runs under the lock and takes a `Delivered` proof from the barrier, so barrier-then-drain is a type, not a convention; the macOS marker lives in `.rdm/` | round 5 had moved the drain before the lock, widening the unseen window by the whole lock wait | coordinator |
| 2026-12-22 | `engine_write` | a retake applies the files other writers journaled (`apply_files`, sharing one helper with `commit`) in O(changes); after `MAX_CATCH_UPS` = 2 catch-ups off the lock the write finishes under the lock instead of refusing, so `Locked` comes only from the lock-wait timeout; the full rebuild under the lock fires only on outside events | round 7 under 14 burners: the base refused 0 writes, the head about 1.6 per writer, 3 of 8 runs left a writer with none; round 8: 0 of 247 refused | coordinator |
| 2026-12-22 | `engine_write` | a handle opened before the journal existed vouches its first write with its watcher and the journal applied from its first record, trusted only at generation 0; the journal header gains a generation (layout 2, 176 bytes), and `forget`/`poison` overwrite the magic in place so the generation survives; a layout-1 journal reads as `Gap` once per handle | round 9: three of four writers ran an O(n) node check (170 to 215 ms off the lock) on their first write; verifiers of rounds 9 to 11 found two lost-update interleavings, each closed with a guard seen red | coordinator |
| 2026-12-22 | `engine_write` | a write reads the store's clock once for all its lock takes | `sharded_master_opens_cold_with_no_diagnostics` flaked: a catch-up read the generator's clock once more and shifted every ULID by 1 000 ms | coordinator |
| 2026-12-22 | `engine_write` | `cache.rs` gains `reread_reported` returning its names and three entry accessors; the bench tests' stat counts follow `RECORD_DIRS`; a refused write holds the lock if and only if it took it; `run.apply_files` joins the span list | `apply_files` needs them and they go through `Table::get`, so `derived_views`' B-tree swap is unaffected; bench_features' probe showed the six bench tests failed only with this leaf's changes | coordinator |
| 2026-12-22 | `engine_write` (open) | a first write under 2.4 processes per core held the lock 232 to 253 ms with no catch-up and every stage of `run` under 34 ms; `after_a_mac` compares first and later writes under ordinary load, with load recorded, and a gap there is a defect | rounds 9 and 10 load runs, not reproduced in the following runs | coordinator |
| 2026-12-22 | `derived_views` | the one `Entries::build` left under the writer lock is the unknown-change-set fallback (`settle_views_locked`), kept so a write finishes instead of refusing; every build under the lock, recovery's and `publish_snapshot`'s included, is the lock-trace event `LockedBuild` | 0 in every 4-writer load run on the three hosts; refusing here would bring back round 7's refusals; R01's gate "never while `Writer` is held" holds for every known change set | coordinator |
| 2026-12-22 | `derived_views` | a snapshot reader keeps its store across rebuilds (856 MB at 16k, history 10, about 53 KB per node, freed on fallback) and catches up by the journal; on macOS its catch-up runs the marker barrier first (about 11 ms, under the builder lock) | a rebuild that reopened 16k files took 37 to 46 s on the Mac and 256 to 287 s on bic-msi; the barrier keeps R4 on macOS without the O(n) node check | coordinator |
| 2026-12-22 | `derived_views` → phase B | a reader's first open is unchanged: 276.9 s on bic-msi at 16k with 4 writers; starting it from the published snapshot plus the journal, and the kept store's memory, belong to `snapshot_backing` and `storefree_write` | the first open loads every file; the snapshot holds what it needs | coordinator |
| 2026-12-22 | `derived_views` | `validate_reads` keeps the reread; no stat-only check | a stat-only check saves at most about 1.0 % of a write on the Mac and 1.1 to 1.4 % on dlb2, and size plus mtime misses a same-size edit within a timestamp tick, which §3.3's exactness forbids | coordinator |
| 2026-12-22 | `derived_views` | `VisitKind::Shift` is deleted with the sorted table; the B-tree's own visits are counted by the op-cost rows that already exist | the counter had no producer left, so its rows were green by construction | coordinator |
| 2026-12-22 | `derived_views` | the leaf also owns the clock cells' CI grid rows, dictionaries, planted costs and budget tests, the snapshot reader, `Campaign::refs` and `lock/observe.rs`, and fixes duplicate marks in the writer's snapshot patch (a node and an amendment in one plan each added the node's marks) | rounds 1 and 2 stopped at these files; the duplicate marks predate the leaf and were found by its guard | coordinator |
| 2026-12-22 | `derived_views` → `snapshot_backing` | the reader's kept store is a fleet-scale leak (856 MB per reader that ever rebuilt, kept until exit, up to ≈25.7 GB over 30 agents, against R10 §5's first rule), and the reader's full rebuild after a change of shape costs 37 to 277 s; both stay in phase A's code and go in `snapshot_backing` Step 1b, which patches a change of shape by delta from layout 4's sections, deletes the kept store and rechecks a shape change under the patch lock | nobody runs the code before the roadmap ends and the one PR to main lands after phase B, so no leak reaches main; the after-A battery measures phase A as merged, and is fixed now only if a rebuild storm makes the battery unaffordable | Eliott, 2026-12-22 |
| 2026-12-22 | `after_a_*` | n is set per host as the smallest at which both C10 and C12 are under their ceilings in that host's pilot: Mac 13, dlb2 9, bic-msi 4 (the arms' minimum is 3). The Mac's cap is raised from 1 h to 2 h 30 for this run. The grid is as designed, and its projection is priced from the pilots' measured actuals, not from `budget.py`'s matrix model | the matrix model underprices the concurrency family (×1.64 on the Mac, ×3.60 on dlb2). Pricing a run per family costs more, because its write cells at 16 exceed 13 and 4; 15 s windows would save at most 17 min and need a new pilot. Projected: Mac 2 h 14, dlb2 56 min (94 % of its cap), bic-msi 5 h 29 (73 %); Mac at n = 5 would fit 1 h only with C10 δ 0.476 | Eliott, 2026-12-22 |
| 2026-12-23 | `after_a_*` | the profile-on stage grid is the baseline's (3 runs; 24 cells on the Mac and dlb2, 12 on bic-msi), since `write_path.csv` has no profile-on rows; `seams.py --negative-control` ran on each host with its default control cells, the form the baseline used, because that mode ignores `--data`/`--data-off`; a Sonnet subagent ran the Mac matrix | the grid file lacks the rows the leaf names; the gate as written cannot take data in that mode | coordinator |
| 2026-12-23 | `after_a_bicmsi` → `findings_a`, `storefree_write` | run `off-00087-01` of `conc_procs_c11_r30` at 16k lost a writer to Windows commit exhaustion (30 × ≈1 GB stores against ≈37 GB); it stays excluded with its reason, one rerun (`--run-id rerun`) completes coverage, and `findings_a` counts the lost run as a C11 failure | a crashed agent is a capacity result, not a flake; the fix is phase B's store-free writer (report 13) | coordinator |
| 2026-12-23 | `win_tests` → `after_a_ci` | CI dispatch 51105266690 benched nothing: no hosted macOS runner came within the build's 15 min, and every bench waited on every build (fixed: each bench needs only its own host's binary), and the runs dictionary lacked the 27 processes added to the concurrency one. Its Windows tests showed four harness/test defects from phase A (NTFS-tick stat races, the capacity cell's leaf bound skipped where memory is unknown, `writes.csv` not merged). `BENCH_HARNESS_SHA` moves from `1261f580134c` to `54fb2fb78894`. Every harness change is Windows-only in effect (the sleep is under `cfg!(windows)` and before the timer; the leaf bound already held where memory is known), and no bic-msi `conc_procs_c11_r30` row ran at a size the bound reaches, so the Mac, dlb2 and bic-msi after-A runs stand. Merge gates now include a CI run, since the Mac gates missed these. |

## Evidence

- Code maps, read at `a77e29eb` by three read-only agents on 2026-12-17: `rdm-schema` campaign and rules; `rdm-engine` write, cache and refresh; snapshot, publish and lock. The line numbers above are theirs, spot-checked by the coordinator: `touched()` (`write.rs:469`), `mark_diagnostics` (`store.rs:312`), the generator's `FANOUT = 20`, the move cell renaming a leaf (`cells/write.rs:349`), and `OrderKey` and `Name` having no length bound (`ids.rs`).
- Measurements: report 02 v1 §1, from `crates/rdm-bench/study/data/real/<host>/stages.csv` and `store_e_snapshot` §3.
- Algorithms cited:
  - Mohan et al. 1992 (ARIES);
  - Gupta, Mumick and Subrahmanian 1993 (counting, DRed);
  - Kung and Robinson 1981 (optimistic concurrency);
  - Clarke et al. 2003 (incremental multiset hash);
  - Bellare and Micciancio 1997 (LtHash);
  - Wagner 2002 (generalized birthday);
  - Sleator and Tarjan 1983 (link-cut trees);
  - Hunt et al. 2010 (ZooKeeper);
  - Berger 1982 (intersection-union tests).
