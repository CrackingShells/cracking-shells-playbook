# Scaffold leaf report

What it means for the next step: level 1 can be dispatched. The shared interfaces of R01 4 now exist with
today's behaviour, every existing test passes unmodified, and each later leaf changes files of its own
(`hygiene.py --check-ownership` proves it; `span_sites.rs` is the one shared file). Three choices of the
scaffold are not in R01 and are listed under "Proposed deviations" for the coordinator to log.

## What was frozen

| Step | Frozen |
|:--|:--|
| 1 | `owned_paths.toml` header `[campaign] base, roadmap, shared`; every leaf of this campaign with its level and globs; the read-path entries under `[history.*]`, unread |
| 2 | `rdm-schema/profile`, `rdm-schema/src/span.rs`; the four `snapshot.*` spans registered; `source_of` reads a `SOURCES` table of every file of `snapshot/` |
| 3 | `rdm-schema/test-support`, `visits.rs` (`visit`, `take`, `Visits`, `VisitKind::{Campaign, State}`), no call site |
| 4 | `campaign/mod.rs`; `Inverse`; `insert` and `remove_subtree` return it; `diagnostics()` is an iterator; `trait TreeRead`; `scope::Scope` (eleven variants); `ReverseIndex` and `Record` in `rdm-schema/src/links.rs` |
| 5 | `State.revisions: Revisions` (`tree()`, `subtree(&NodeId, &Campaign)`); `journal.rs` (`Journal::open`, `Journal::since` -> `Since::Gap`, `Since`); `layout::JOURNAL_FILE`, `layout::journal_path` |

## The new guard seen red (G1, `check_default_build.py`)

Each mutant is one edit of a `Cargo.toml`, run through `uv run crates/rdm-bench/study/check_default_build.py`,
and reverted.

| Mutant | Check that failed | Seen |
|:--|:--|:--|
| `rdm-engine`'s normal dependency on `rdm-schema` gains `features = ["profile"]` | `engine-default`, `workspace-leak`, `engine-links-schema-profile` | red |
| `rdm-engine`'s normal dependency on `rdm-schema` gains `features = ["test-support"]` | `engine-links-schema-test-support` | red |
| `rdm-engine/profile` stops forwarding `rdm-schema/profile` | `engine-forwards-profile` | red |
| `rdm-engine/test-support` stops forwarding `rdm-schema/test-support` | `engine-forwards-test-support` | red |

`test_hygiene.py` holds the guards of the hygiene changes: the base and the roadmap read from the header, each
overridden by its flag, and a `shared` file the header does not list refused.

## Reused

`hygiene.py` (`check_ownership`, `check_leaf`, the glob matcher, the markers), `test_hygiene.py`'s throwaway
repository harness, `span_sites.rs`'s `calls_in` and its two tests, `span.rs`'s macro (moved to `rdm-schema`
and re-exported by the engine, not copied), `check_default_build.py`'s `tree` and `engine_features` (now
`features_of`), `ReverseIndex` and `Record` (moved, not rewritten), `layout.rs`'s `rdm_dir` for the journal path.

## Proposed deviations (for R01's deviation log)

1. `Revisions::subtree` takes the campaign: `subtree(&self, &NodeId, &Campaign) -> Option<SubtreeRev>`, not
   `subtree(&NodeId)`. Today's scan needs the descendants, and the accumulators of R01 4.3 still need the
   structure to walk a cycle component. Fixing the final signature now keeps `Store::subtree_rev` (a file of
   `engine_write`, a later level) from changing when `revisions` lands.
2. `crates/rdm-engine/src/links.rs` is deleted whole, with `pub mod links`: `RecordRef` and `Referrer` were in
   `rdm-schema` already, `ReverseIndex` needed its `Record` (the borrowed record it indexes), and nothing else
   was in the file. `Record` is therefore a new public item of `rdm_schema::links`.
3. `pub mod journal` (not `mod journal`) and `layout::RecordKind` is nominally `pub` (the module stays
   `pub(crate)`): `Since::Changes` names `RecordKind`, a private item in a public type fails clippy
   `-D warnings`, and the leaf's integration test `tests/journal.rs` needs the module public.
4. `rdm-schema/src/span.rs` owns the three track constants and `NoSpan`; `rdm-engine/src/span.rs` re-exports them.
   R01 says "the same shape"; one definition cannot drift. `seams.py` reads the tracks from the schema file.
5. A listed span file under `snapshot/` is named with its directory in `EXPECTED` (`snapshot/publish.rs`),
   because `publish.rs` is also a file of `src/`. `seams.py` matches a path by its tail.
6. Journal stub: `Journal::open(&Path)` and `since(&self, u64)`; `since` reads its `path` field only so the
   field is read. The leaf replaces the body.

## Spec defects

- scaffold.md step 4.2 says `RecordRef` and `Referrer` move: they were in `rdm-schema/src/links.rs` before
  this campaign. Only `ReverseIndex` (and `Record`) moved.
- scaffold.md step 4.3 says the mutators "return the prior values", and R01 4.1 adds "plus duplicate entries
  removed". `Inverse = Vec<(NodeId, Option<Node>)>` cannot carry a removed duplicate count, so an `undo` of an
  `insert` over a duplicated id restores the node but not `duplicates`. `campaign_index` has to decide: carry
  the count in `Inverse`, or state that a write on a duplicated id is refused before it mutates.
- The roadmap says the spans are "frozen at the scaffold in `EXPECTED`" (R01 5), and the scaffold step says
  each leaf adds its own rows. `span_sites_cover_the_stage_list` fails on a row with no site, so the new names
  cannot be listed first: each leaf adds site and row together, as the step says.
- `every_listed_stage_has_a_block` (profile-on bench test) failed on `feat/rdm-write-path` before this leaf:
  no step of it published a snapshot, so `cached.publish_snapshot` never ran. Fixed in the test (it now
  publishes after recovering), in commit 2.
- `cargo test -p rdm-engine span_sites` runs nothing without `--features profile`: the module is compiled
  only with it. The gate is run with the feature.
- Hygiene dead-code: a frozen declaration with no caller warns. `journal.rs`, `layout::journal_path` and
  `Revisions` are kept live by public items or by `Store`, with no `allow`.

## Gates

| Gate | Command | Result |
|:--|:--|:--|
| 1 | `cargo test --workspace --locked` | PASS |
| 1 | `cargo test --workspace --features rdm-engine/profile --locked` | PASS |
| 1 | `cargo +1.88 check --workspace --locked` | PASS |
| 2 | `cargo clippy --workspace --all-targets --locked -- -D warnings`, and with `--features rdm-bench/profile` | PASS, PASS |
| 3 | `uv run crates/rdm-bench/study/check_default_build.py` | PASS, red on both mutants (table above) |
| 4 | `uv run crates/rdm-bench/study/hygiene.py --check-ownership --roadmap __roadmap__/rdm-write-path` | PASS |
| 5 | `cargo test -p rdm-engine --features profile --lib span_sites` | PASS (2 tests) |
| 5 | `uv run crates/rdm-bench/study/seams.py --negative-control --nodes 1600` | NOT RUN, see below |
| 6 | frozen interfaces of steps 4 and 5 | [static], for the coordinator |

Also run: `test_hygiene.py` (all ok), `seams.py --self-test` (0 failures), `cargo test -p rdm-schema --features test-support --locked`.

### Why the negative control did not complete

No read-path bench master is on this machine, so the control builds its own 1.6k master, as it is designed to.
It then died with `ZeroDivisionError` at the pair ratio: the `off` build's `control_overhead` median is 0 on some
runs (`median_ns` reads 41, 42, 41, 41, 41, 0 on six direct runs of the off binary, also at `--k 2000`). The cell
is a warm read of about 41 ns on a Mac whose timer ticks at about 41.7 ns, so a sub-tick sample quantises to 0.
The cell, the binary and the harness are untouched by this leaf; `negative_control` divides without a guard. The
harness also refused to start several times because other agents' cargo processes ran (its own rule). The fix
belongs to the leaf that owns the seams harness: guard the zero, or measure the control over a batch of reads so
one sample spans many ticks.
