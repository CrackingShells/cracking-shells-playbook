# store_read_setting: design note (the one seam of the store level)

**What this means for the next step.** The store gets one switch, chosen when a handle opens, that says how a read
makes sure its cached view still equals the files. This leaf builds only the switch, with today's full check as its
only value, the oracle run once per value, and a bench-only hook. Every later store leaf (A: check fewer files;
B: change notifications over A; E: shared snapshot over B; the final prune) adds one enum value, one method and one
match arm, and says so in its own note. A leaf that needs a second place to branch stops and reports it. No option's
logic lands here. Figures marked *derived* come from R07 sections 3 to 5; nothing below is a new measurement except
the oracle's run time.

## 1. What exists and is reused (colgrep hits, scoped to this worktree)

| Need | Existing thing | Use |
|:--|:--|:--|
| An options field with a default | `Options` and `impl Default` (`store.rs:27-50`); every one of the 11 struct-literal callers in `rdm-engine` and `rdm-bench` ends in `..Options::default()` or `..seeded_options(..)`, so a new defaulted field compiles unchanged (checked by reading each) | the setting is a field of `Options` |
| A profile-gated bench hook | `digest_for_bench` (`cache.rs:58-62`, `#[cfg(feature = "profile")]`); its consumer `prepare_digest` in `rdm-bench/src/cells/ceilings.rs` has the matching `cfg(not(feature = "profile"))` stub | `read_unchecked_for_bench` copies this shape; no new gating mechanism |
| The default-build guard | `check_default_build.py` (G1: dependency checks by `cargo tree`) | unchanged, see section 6 |
| Oracle parameterisation | none: `tests/cache.rs` has no parameter pattern; the colgrep query for "test once per variant" returned only Python tests and unrelated Rust | a loop over one list inside the existing `#[test]` bodies (section 5) |
| The one place that revalidates | `Entries::revalidate` (`cache.rs:350`), called from `Store::open` (`store.rs:165`) and `Store::refresh` (`store.rs:182`); `refresh` is called by `CachedCampaign::read` and by the writer under its lock (`write.rs:318, 416, 996`) | the fork point |

## 2. The one fork point

`Store::refresh` (`store.rs:182`) is the fork: `match self.options.read_path { .. }`, one arm per setting, each arm
calling one method of `Entries`. `Store::open` does not fork: opening is a cold, full read for every setting (it
calls today's `Entries::revalidate`, which keeps its name and becomes the `Full` arm's method). Everything after the
fork is shared and untouched: `load_file` (stat, read, digest, decode, `rev`), `Entries::build`, the generation
counter and `is_stale`. An option only decides **which files `load_file` is asked about**; it never changes how a
file is judged. That is why one `match` is enough for A, B over A and E over B.

```mermaid
graph LR
    R[CachedCampaign::read / writer refresh] --> F{Store::refresh: match read_path}
    F -->|Full: today| V[Entries::revalidate: all three directories, stat every file]
    F -->|A| LA[node files by stat, history by name]
    F -->|B over A| LB[notified names, else A's method]
    F -->|E over B| LE[adopt the snapshot, its one writer runs B or A]
    V --> L[load_file, build: shared, unchanged]
    LA --> L
    LB --> L
```

A writer's own refreshes under the lock (`write.rs`) go through the same fork. Each option's note must show its arm
exact right after the handle's own write (for B: notification latency), by falling back to A or to `Full` inside its
own arm. That is a requirement on the arm, not a second fork.

## 3. The setting

`pub enum ReadPath { Full }` in `store.rs`, `#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]` with `Full` the
`#[default]`, and `pub const ALL: &'static [ReadPath]` beside it; `Options.read_path: ReadPath`, defaulting to `Full`.
Later values (names are the later leaves' to choose): A, B, E. D (typed decode) is not a read path and is not a value.
`CachedCampaign` needs no new field: it already owns a `Store`, which owns `Options`.

## 4. What each option keeps per handle, and the hot loop (16 000 nodes, 10x history)

10x history is read from the generator's design note (`leaves/bench_generator/00-design.md`, section 3): per node one create, 9 replaces and 2 comments, which is 13 files per node (20 800 files at 1 600 nodes, 208 000 at 16 000). So 16 000 node files and 192 000 comment and amendment files (derived). The 1 GB
per handle is measured (29 787 MB for 30 handles, `SQ3-mac-procs_p30_w0`); sizes of what is added are derived and
unmeasured, and a leaf's own note replaces them with a measurement.

| Setting | Kept per handle, beyond today's decoded entries (about 1 GB, mostly decoded records) | Hot loop per read, and its cost |
|:--|:--|:--|
| `Full` (today) | nothing | list three directories, stat every file: 838 ms Mac, 618 ms Linux (R07 section 3); 94% of a read |
| A | one history stamp (git HEAD and index signature, about 2 x 56 B = 112 B). May drop the 56 B `FileStat` of each history entry, about 11 MB of 1 GB (derived: 192 000 x 56 B); the leaf decides | list three directories and stat the 16 000 node files: 149 ms Mac, 102 ms Linux (derived sum, conservative); Windows 286 ms at 1 600 nodes, so list-with-metadata on Windows; still grows with the campaign (slope about 1.1) |
| B over A | A's, plus one watcher (3 directories) and a set of changed names, capped at the node count (about 16 000 x ~50 B = 0.8 MB worst case, derived); past the cap or on a lost event it holds "unknown", which means A's walk | drain the event queue, then `load_file` the names in it: cost proportional to the changes. The ceiling is **unmeasured** (probe 1a); the bound is 33x Mac, 17x Linux (Amdahl, not a ceiling); A's walk still runs after a burst and at a fixed interval |
| E over B | a reader: one mapping and one generation number, about 100 B of heap plus shared pages (size of the snapshot is **unmeasured**, probe 1b); drops the 1 GB per reader. The one writer per campaign keeps what B keeps | reader: compare the generation, then answer from the mapping, 13 to 72 ns per lookup (`read_no_revalidate`, which is a lookup and not a read); writer: B's or A's loop once per campaign, not once per handle |

**Composition.** B supplies the change set: the names for `load_file`. A is B's fallback: B's method calls A's method
when it cannot vouch for completeness, so there is no second walk to maintain. E's snapshot has one writer, a handle
whose arm is B's (or A's) arm followed by publishing; E's reader arm adopts the published view. E moves the check, it
does not remove it (R07 section 3).

## 5. The oracle once per variant, and the planted stale variant

`tests/cache.rs` stays at its 8 `#[test]` functions. Each body takes a `ReadPath` and runs once per element of
`ReadPath::ALL` (`for &p in ReadPath::ALL { .. }`); the helpers that open the handle under test (`opened`, the
`Options::default()` at lines 138, 550, 582, and `options_with` in `tests/common/hooked.rs`, which stays untouched
and gains the setting through `..`) take `p`. The `cold` oracle stays `Full`: it is the reference. The child-process
role (`child_role`, line 181) returns before the loop, as now. Adding a variant means adding it to the enum and to
`ALL`, and a private exhaustive `match` over the enum next to `ALL` fails to compile until `ALL` is updated.

**The plant** (shown in the leaf report, never committed): a throwaway variant `Stale` whose arm returns `Ok(())`
without revalidating, added to the enum and to `ALL`. Expected: `cached_read_equals_cold_read` and
`an_aged_file_changes_and_the_directory_does_not` go red with no edit to any test function; then the plant is deleted
and the same two go green. Evidence is the command and its output in the report.

## 6. `read_unchecked_for_bench` stays out of the default build

`#[cfg(feature = "profile")] #[must_use] pub fn read_unchecked_for_bench(&self) -> &Store` on `CachedCampaign`,
beside `digest_for_bench`, returning the view as of the last `read`. `ceilings_redesign` calls it on a handle it has
read once. **Spec gap (finding):** `check_default_build.py` checks dependencies, not symbols, so it cannot show a
function "absent". What it does guarantee (its check 4) is that no member turns `rdm-engine/profile` on in the
default workspace build, and that is what makes the gate absent. Evidence offered: G1 passes, plus a one-off
`cargo doc -p rdm-engine` (default features) whose output is searched for the name, recorded in the report. No new
script is added.

## 7. CI and the Windows job

The loop lives inside the existing test binary, so the existing `cargo test --workspace --locked` and the profile
step of `rust.yml` already run the oracle once per variant on all three OS: no step has to be added. The cost of
the oracle: `tests/cache.rs` takes 0.43 s on the Mac (measured here, debug build, 8 tests, `cargo test -p
rdm-engine --test cache`), so each variant adds a fraction of a second there; Windows is slower per file, but the
suite is small campaigns and the share of the 29 min (the figure the spec and R08 give; I could not find its
measurement in the repository) will be read from the first CI run of the leaf and stated in the report, not guessed.
**Open question for the coordinator:** keep `rust.yml` unchanged, or add a named step `cargo test -p rdm-engine
--test cache --locked` so a red variant reads by name in the log (the oracle would then run twice per job, about 1 s)?
Recommended: unchanged, since the spec's own charter says "extends a parameter of the existing guards".

## 8. How the setting is deleted at the end (the prune leaf)

Delete `ReadPath`, `ALL`, `Options.read_path`; the `match` in `Store::refresh` collapses to the one chosen method (a
direct call), the losing methods and variants are already gone (a failed option is deleted the day it fails); the
oracle bodies lose their `for` loop and `p` parameter and keep their asserts; `read_unchecked_for_bench` is deleted
unless the closing bench rerun still needs it, in which case the prune moves it onto the chosen path. Check: a
search for `ReadPath` and `read_path` across `crates` finds nothing, and `hygiene.py` keeps no dead variant.

## 9. Not built here

No A, B or E logic, no history stamp, watcher, snapshot or notification crate (and so no `Cargo.toml` change and no
MSRV question), no new test function, no new bench cell or timing loop, no new script, no D. This leaf delivers: the
enum with one value and `ALL`, the field, the `match` in `refresh`, the per-variant loop in `tests/cache.rs`, the
profile-gated hook, and the leaf report.
