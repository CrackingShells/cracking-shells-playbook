> Superseded in part by `01-report.md` (read it first): the hash is FNV-1a 64, not `DefaultHasher`, and the master is keyed, locked and checked against a sidecar as that report says.

# bench_generator: design note

Leaf `bench_generator` of `rdm-read-path`. Written before any generator code; waits for the (sub-)coordinator's "go".
The question this note answers (R01): **the write strategy for about 176k records through the store's own create and amend API, and its time measured on the Mac.**

## Verdict

- **Strategy:** one store call per record on one long-lived `CachedCampaign` handle, `Durability::Process`, one op per call (never `batch`), node-major order, written into a temporary sibling directory.
- **The store's write path costs O(files) + O(nodes) per call** (revalidation stats every file; `Campaign` is cloned and re-derived). Generation is therefore quadratic in the campaign size. Plain `RealFs` is too slow beyond 1.6k (20.7 min at 1.6k aged). With a generator-owned `Fs` wrapper (`GenFs`, below) it is 4.4 to 4.9 times faster and byte-identical, but 16k x 10x still extrapolates to **about 8 to 13 hours** on the Mac. **This needs a ruling (Findings F1) before Step 5 is planned.**
- Measured on the Mac: 160 aged 4.5 s, 500 aged 29 s, 1.6k aged 283 s, 1.6k fresh 7.7 s, 16k fresh 846 s. 5k aged and 16k aged are extrapolated (about 45 min to 1.1 h, and 8 to 13 h).

## 1. What exists and is reused

colgrep scoped to this worktree; line numbers are those of the worktree.

| Need | Reused | Where |
|:--|:--|:--|
| Create a node (writes its first amendment) | `CachedCampaign::create(Request<CreateOp>)` | `cache.rs:647`, `write.rs:973`, algorithm `Store::run` `write.rs:286` |
| Amend a node | `CachedCampaign::replace(Request<ReplaceOp>)` with `header.note` (there is no function named amend: a noted replace is one amendment, `contracts.md` "The amendment rule") | `cache.rs:635`, `write.rs:653` `op_replace` |
| Comment | `CachedCampaign::comment` (one `create C`, no intent, no note) | `cache.rs:678` |
| Batch | `CachedCampaign::batch`: **one** amendment for all its ops (`write.rs:801`, `store.md` Write order, Batch row). Not usable: see section 4 | `cache.rs:689` |
| Durability tiers | `Durability::{Process, Fsync, Full}`, `Options.durability` | `fs.rs:13`, `store.rs:29` |
| Injected seams | `Options.fs`, `Options.rng` (`IdRng`), `Options.clock`: a seeded rng and a counter clock make a master byte-deterministic | `store.rs:27-38`, `ids.rs` `IdRng`, `mint_id`, `UlidMint` |
| `Fs` wrapper shape | `RecordingFs<F>` (`fs.rs:300`) and the scaffold's `CountingFs` (`countingfs.rs`) for `GenFs` | |
| Hash for `master_hash` | see below | |
| Schema types for nodes, headers | `rdm_schema::stored::*`, `rdm_schema::ops::*` | |

**Hash (decision).** The engine exposes no byte hash: `cache::digest` (`cache.rs:49`) is `pub(crate)`, and `rev::rev` (`rev.rs:31`, SHA-256) hashes a decoded `Node`, not file bytes. `Cargo.toml` is frozen and `rdm-bench` has no `sha2`. I reuse the same algorithm `digest` uses, **SipHash-1-3 through `std::hash::DefaultHasher::new()`**, from std. No second routine: one private `digest64` over `DefaultHasher` serves both `hash_tree` and the generator-source hash. Why it is safe: `DefaultHasher::new()` has fixed keys, so it is deterministic; its algorithm is documented as unspecified, but a toolchain that changed it changes `generator_sha` too, so the master key changes and the master is regenerated: a miss, never a stale reuse. `master_hash` is 64 bits, an identity and not a security boundary (as in `cache.rs`). Making `digest` public is an engine change outside this leaf (F4).

**No pre-existing equivalent found** for: a seeded `IdRng` (only `OsRng` in `src`; the tests' one is in `rdm-engine/tests/common`, not importable), node builders (only `tests/common/campaign.rs`, not importable), a tree hash or a read-only pass. `layout.rs` (the names `nodes`, `_amendments`, `_comments`) is `pub(crate)`, so the generator spells the three directory names itself; G5's recount spells them again on purpose (F5).

## 2. Data layout and record counts

`master_path(spec)` = `<bench_home>/masters/n{nodes}-h{history}-s{seed}-g{generator_sha}`, one directory per key. Inside, only the store's three record directories (the `.rdm/` scratch is removed, section 5):

```
nodes/<n_xxxxxxxx>.json     one file per node (rewritten by each amendment: the final version stays)
_amendments/<ULID>.json     one per create and one per noted replace
_comments/<ULID>.json       one per comment
```

Tree: nodes are numbered in creation order, node 0 is the root (slug `camp`), the parent of node i is node (i-1)/20, so a parent is always created before its children and fanout stays at 20 (no order-key rebalance: keys stay far below `MAX_KEY_LEN`). A node with children is a directory, otherwise a leaf. Names are drawn from the seeded rng with the index as suffix (unique among siblings).

| nodes | fresh files (2N) | aged amendments (10N) | aged comments (2N) | **aged files (13N)** |
|--:|--:|--:|--:|--:|
| 160 | 320 | 1,600 | 320 | **2,080** |
| 500 | 1,000 | 5,000 | 1,000 | **6,500** |
| 1,600 | 3,200 | 16,000 | 3,200 | **20,800** |
| 5,000 | 10,000 | 50,000 | 10,000 | **65,000** |
| 16,000 | 32,000 | 160,000 | 32,000 | **208,000** |

**Reconciling "about 176k".** 16,000 nodes + 160,000 amendments = 176,000: R01's figure leaves out the 32,000 comments. With them the master holds **208,000 record files**, which is what the profiler note estimated. I use 208,000. `Meta.files` = every file in the three record directories (what the store lists and stats on each revalidation), so it is the x of the SQ1 and SQ2 slope: 208,000 at 16k aged, 32,000 at 16k fresh; `.rdm/` is not counted. Measured by a `std::fs` walk (not by arithmetic) in the throwaway program: 320 / 2,080 / 6,500 / 20,800 files and 32,000 (16k fresh), each exactly 2N or 13N. The 16k aged count (208,000) is arithmetic until Step 5 measures it. Calls: 16k aged = 16,000 creates + 144,000 noted replaces + 32,000 comments = 192,000 store calls.

## 3. History shape: what each call writes

History is written **by the store, call by call, on a node that already exists**, never as ten creates and never with a file written by `std::fs`:

- Per node, in order: `create` (note "create", header `op_id` set, as M2 does on every write); then 9 noted `replace` calls with `expected_rev` taken from the previous receipt (that is the revision chain the store builds), alternating "edit `goal`" (one `set /goal` change) and "add a success criterion" (one `add` change with `item_id`); and 2 `comment` calls (after the 3rd and 7th replace). Fresh = the create only.
- Header: `actor` agent, `op_id` unique, `note` present on create and replace and absent on comment (the store refuses a note on a comment).

What one call writes (from `write.rs`, confirmed by call counters in the measuring program):

| Call | Files | Syncs at `Fsync` (none at `Process`) | Lock | Rebuilds |
|:--|:--|:--|:--|:--|
| create | intent (staged, renamed in, removed), node (created by link), amendment (created by link) | 3 file syncs, 7 dir syncs | 1 | 0 |
| noted replace | intent, node (`put`: staged, renamed over), amendment (link) | 3 + 7 | 1 | 0 |
| comment | comment (link), no intent | 1 + 2 | 1 | 0 |

Every call: one writer-lock acquisition (`lock.rs`, which bypasses `Fs`: flock plus `holder.json` written and removed), one read of `.rdm/.gitignore`, two `list_dir` of `.rdm/tmp` and `.rdm/intent`, then **`refresh()`: three `list_dir` and one `stat` per file of the campaign**, a re-read and digest of every file written in the last 2 s (`RACY_WINDOW`, `cache.rs:37`), then `Working.campaign = state.campaign.clone()`, `Campaign::insert` (`campaign.rs:433`, a full `derive()`), a scan of all nodes in `plan` (`write.rs:767`), and write-through. `Entries::build` (the index rebuild) runs 0 times per call in steady state: write-through updates the reverse and op indexes in place.

## 4. The hot loop, the tier, batching, and measured times

**Tier: `Process`.** A master is written once into a temporary directory and published by rename; nobody reads it back after a crash, an interrupted run is discarded and regenerated, and the tier changes no byte written. `Fsync` costs 10 syncs per create or replace and 3 per comment (about 1.7 million syncs at 16k aged) and buys nothing here. Measured on the Mac (APFS, `fsync(2)`, cheap): 3.5 s of 318 s, about 1%, at 1.6k aged; the saving is far larger on ext4 and NTFS (not measured; dlb2 and bic-msi). Reuse is guarded by counts (section 5), so an OS crash after publication is detected as missing files.

**Handle: one.** A reopen costs a full read of every file; one `CachedCampaign` is held for the whole generation.

**Batch: no.** A batch writes one intent, one amendment for all its ops. Measured (1.6k fresh, batches of 100): 2.9 s against 7.7 s, but it leaves **1,616 files instead of 3,200** (16 amendments for 1,600 nodes): history shape wrong, G5 red. It is the store's only bulk call and it cannot give one amendment per node.

**`GenFs`: a generator-owned `Fs` wrapper (needs your ruling).** The measured cost per call is `a + s*F + d*N` (F files, N nodes) and plain `RealFs` adds two taxes. (1) Every file just written is "racy" for 2 s and is re-read on every revalidation, so a fast writer throttles itself (about 1 M reads at 500 aged). (2) `stat` of every file, `s` about 4 to 5 us under load. `GenFs` wraps `RealFs` through `Options.fs` (the seam `CountingFs` uses), forwards every mutating call unchanged, and changes only what the store is told about the three record directories, which the generator owns exclusively (temp directory, writer lock held): `list_dir` and `stat` are answered from a mirror kept by the wrapper's own forwarded `hard_link`, `rename` and `remove_file`, and the `mtime` it reports is shifted one hour back so no entry is racy. **No byte differs**: the same `master_hash` (`95a099f925b1baa2`, 160 aged) came out of plain, shifted and mirrored runs, and from separate processes (the master is deterministic). The risk is a mirror that diverges from the disk, so the master's `Meta`, G5's recount and a cold `RealFs` open all read the files, never the mirror. Cost of not using it: 4.4 to 4.9 times the times below.

Measured on the Mac (M3 Pro, load 3 to 12 from other sessions, so times are upper-ish; `Process`, one handle, one op per call, aged = 9 rounds, rounds order):

| nodes x history | files | store calls | plain `RealFs` | with `GenFs` |
|:--|--:|--:|--:|--:|
| 160 aged | 2,080 | 1,920 | 21.5 s (`Fsync`: 26.2 s) | **4.5 s** |
| 500 aged | 6,500 | 6,000 | 142.7 s | **29.0 s** |
| 1,600 aged | 20,800 | 19,200 | 1,243.7 s (20.7 min) | **282.6 s** (`Fsync`: 317.8 s) |
| 1,600 fresh | 3,200 | 1,600 | n/a | **7.7 s** (the create phase of the 1.6k aged run; `Fsync` run: 7.7 s) |
| 5,000: creates + 1 of 9 rounds | 15,000 | 10,000 | n/a | 241.2 s (creates 72.6 s; 33.7 ms per replace at N = 5,000) |
| 16,000 fresh | 32,000 | 16,000 | n/a | **845.8 s** (52.9 ms per create) |

Per-call fit `a + s*F` (us; F = files before the call): `GenFs` 1,700 + 0.57F (160), 1,700 + 0.90F (500), 3,800 + 0.98F (1.6k), 1,400 + 2.6F (5k, confounded by the create phase); plain 7,000 + 3.8F (160), 11,000 + 3.7F (500), 4,500 + 5.4F (1.6k). Mean replace call at full N: 16.3 ms at 1.6k (F averaging 12k), 33.7 ms at 5k (F averaging 12.5k), so the node term is about **4 to 5 us per node per call** (clone and `derive`). Scaling is quadratic: 500 to 1.6k is x9.7 for x3.2 in size.

**Extrapolation (not measured; the measurement would take as long as the estimate).** Per call `c = 1.4 ms + 4.5 us*N + s*F`, summed over a node-major pass (node i at N = i, F = 13i): total = 12 * [1.4 ms * N + (4.5 + 13s) us * N^2 / 2].

| aged | s = 1 us/file | s = 2 us/file |
|:--|--:|--:|
| 5,000 | 45 min | 1.1 h |
| 16,000 | 7.5 h | 13 h |

The extrapolation is **not linear**: the per-write cost grows with the campaign (F and N), measured at four sizes (160, 500, 1.6k, 5k). `s` is 0.6 to 1 us/file for N up to 1.6k and the 5k fit suggests it grows; the table brackets it. Node-major order (a node's full history right after its create) averages half the nodes and 13% fewer files per call than creates-first; the on-disk shape is identical (file counts, per-node chain), only ULID interleaving differs. Hot loop at 16k aged = 192,000 store calls, each paying one revalidation of up to 208,000 files. Generation is single-threaded: it adds load 1 on the Mac (gate 1.5), so it cannot overlap a matrix run.

## 5. Master key, atomic publication, read-only, reuse

- **Key** `(nodes, history, seed, generator SHA)`, all four in the directory name. `generator_sha()` is the `digest64` of `include_str!("generator.rs")` (16 hex), so any edit of the generator orphans old masters; the engine's version is deliberately not in the key (the redesign reruns the bench on old masters).
- **Write:** `generate_master` builds in `<masters>/.tmp-<name>-<pid>` (stale `.tmp-<name>-*` siblings from a crash are removed first; one generator per key at a time), runs `generate` into it, then in the temporary directory: cold `RealFs` open that must give no diagnostics, remove `.rdm/` (no `tmp`, no `intent`, no lock or holder left: G3), `make_read_only`, settle, then **rename** to the final name. The master therefore appears only whole and already read-only. (Your text says read-only after the rename; doing it before is stricter and leaves no writable window. A read-only directory can be renamed inside its parent.)
- **`make_read_only`:** `Permissions::set_readonly(true)` on every file and directory: one portable path (0444/0555 on Unix, the read-only attribute on Windows). Cost: 0.87 s for 20,800 files measured, so about **9 s at 16k aged**. Deleting a master needs `chmod -R u+w` first (Step 5, campaign close).
- **Settle (G3, second half).** `generate_master` waits until every file is at least 3 s old before the rename (`RACY_WINDOW` is 2 s, `cache.rs:37`; the constant is `pub(crate)`, so the 3 is stated with its source). Cost: at most 3 s once per master, and it is what stops the 160-node master being all racy when a cell runs right after it. Copies keep mtimes (bench_cells), so the age travels.
- **Reuse:** the second `generate_master` with the same key finds the directory, writes nothing, and returns `Meta` **recomputed from the files** (no sidecar, no second format, nothing trusted): it counts the three directories, compares the counts with the spec (a missing file is an error, not a silent reuse) and hashes the tree. Cost = `hash_tree`: 0.70 s for 20,800 files (33 us per file) measured, so about **7 s at 16k aged** (208,000 files, about 84 MB of bytes; about 0.85 GB on disk with 4 KB blocks), 0.1 s at 160. `bench_cells` should call it once per matrix process and hold the `Meta`. `elapsed_ns` on reuse is that recompute time.
- **`hash_tree`:** walk `nodes`, `_amendments`, `_comments` in sorted order; feed, for each file, the length-prefixed relative path (`/`-separated) and the length-prefixed bytes; hex of the 64-bit result. Single pass, files read once.

## 6. Interface contract (signatures `bench_cells` and `main.rs` build on)

Frozen and kept as they are: `Spec`, `Meta` (fields kept; one added, below), `generate(&Spec, &Path) -> io::Result<Meta>`, `bench_home() -> PathBuf`, `master_path(&Spec) -> PathBuf`. `master_path` now appends `-g{generator_sha}` (its doc already says so).

Added to `crates/rdm-bench/src/generator.rs`:

```rust
/// Interface change to the frozen Meta: the root node's name, for Name::parse before
/// CachedCampaign::open. Returned by generate, and by generate_master on reuse as well.
pub struct Meta { /* ...frozen fields..., */ pub slug: String }
pub(crate) const SLUG: &str = "camp";                       // value of Meta.slug; "slug=camp" joins Meta::summary()

pub fn generator_sha() -> String;                           // 16 hex of include_str!("generator.rs")
pub fn generate_master(spec: &Spec) -> io::Result<(PathBuf, Meta)>;   // keyed, atomic, read-only; reuse writes nothing
pub fn make_read_only(root: &Path) -> io::Result<()>;
fn hash_tree(root: &Path) -> io::Result<(String, u64)>;     // (master_hash, files); private

// For the write cells (G2): the builders handed to the store's create, so cell nodes have the
// shape a real producer's have (panics on an invalid name: programmer error).
pub(crate) fn leaf_node(id: NodeId, name: &str, parent: &NodeId) -> Node;
pub(crate) fn dir_node(id: NodeId, name: &str, parent: Option<&NodeId>) -> Node;   // root when None
pub(crate) fn producer_header(op_id: &str, note: Option<&str>) -> Header;          // actor, op_id, note of a real write
```

`generate(&Spec, &Path)`: `dest` must be absent or an empty directory; writes through one `CachedCampaign` with `GenFs`, `Durability::Process`; returns `Meta` recounted from the files (`nodes`, `amendments`, `comments`, `files`, `master_hash`, `generator_sha`, `slug`, `elapsed_ns`). `Spec.history` must be 1 or 10, else `InvalidInput`. `elapsed_ns` = first create to hash complete, the settle sleep excluded.

**`main.rs`, `generate` subcommand (owned by `bench_cells`, one arm).** It should be

```rust
"generate" => {
    let (path, meta) = generate_master(&spec)?;
    println!("path={} {}", path.display(), meta.summary());
    Ok(())
}
```

Today it calls `generate(&spec, &master_path(&spec))`, which writes straight into the final directory (no key check, no temporary directory, not read-only, and it fails on a second run). Step 5's timing command is that subcommand.

## 7. Tests under "no lib.rs"

`rdm-bench` is a binary crate and no lib target will be added, so `tests/generator.rs` **drives the built binary** (`env!("CARGO_BIN_EXE_rdm-bench")`, `generate`, with `RDM_BENCH_HOME` set to a temporary directory) and uses `rdm-engine` and `std::fs` as the independent side:

- `generated_campaign_opens_cold_with_no_diagnostics`: `CachedCampaign::open` with default options and the `slug=` the binary printed, `read()?.diagnostics()` empty.
- `brute_force_recount_matches_the_cell`: walks the master with `std::fs`, counts node, amendment and comment files by directory and name, against expected counts computed in the test from R01's cell definition (fresh: N, N, 0; aged: N, 10N, 2N), never from `Meta`.
- `master_hash_is_recomputed_from_the_files`: the test re-derives the definition of section 5 with `DefaultHasher` and compares with `master_hash=`.
- `master_is_keyed_renamed_and_read_only`: two seeds give two directories; a second run with the same key leaves every mtime and inode unchanged and no `.tmp-*` sibling; files and directories are read-only; no `.rdm` in the master.
- `#[cfg(test)]` unit tests in `generator.rs` for the internals: the name function with a different SHA gives a different path, `expected_counts`, `hash_tree` on a hand-built tree, parent index below child index, and `GenFs` (its `stat` and `list_dir` equal `RealFs`'s after a scripted sequence of links, renames and removes).

**Sizes (spec correction, F2).** The spec asks for aged at 1.6k "so the suite stays quick": that is 283 s per run (21 min plain) and the mutant table runs it five times. The suite uses **aged 160 (4.5 s), fresh 160 and fresh 1.6k (7.7 s)**; every mutant of the gate changes the shape at 160 already.

## 8. Deliberately not built

No parallel writers (one handle, and the store allows one writer); no synthetic or hand-written files, no file outside the store, no sharded campaigns merged by file copy; no second hashing routine; no sidecar `Meta` file; no `batch` for bulk; no derivation of the smaller aged masters from one 16k pass (checkpoint copies: it would save about 10% and make a directory a leaf by size); no engine change (`digest` stays private). The measuring program lived in the scratchpad and is not in the diff.

## 9. Findings

- **F1 (needs a ruling): generation is quadratic and the 16k x 10x master takes about 8 to 13 h on the Mac, even with `GenFs`** (plain `RealFs`: days). The cost is the store's own read-path defect (R02) paid on every write: revalidation of all F files, clone and `derive` of all N nodes. The same applies to dlb2 and bic-msi, and CI cannot do it (R01 already lets CI drop 16k x 10x; 5k x 10x, 45 min to 1.1 h, is also over a CI job). Options for you: (a) accept: one background generation per host and key, kept read-only (Step 5 then runs the 16k aged generation as an overnight job, or records the extrapolation plus the measured 5k aged); (b) rule the top aged sizes down; (c) leave it to the redesign (the redesign speeds generation up, and the key excludes the engine). 16k fresh is measured at 14 min. Please say which, and whether Step 5 measures 16k aged for real.
- **F2:** spec test sizes (aged at 1.6k) are too slow; replaced as in section 7.
- **F3:** `main.rs`'s `generate` arm calls `generate`, not `generate_master`; the file is `bench_cells`'s. Without that call, `generate_master` is dead code in the binary and `clippy -D warnings` (hygiene) fails on my branch. Please have the arm changed (or give me that one arm) before I run hygiene; section 6 gives the text.
- **F4:** the engine exposes no byte hash (`cache::digest` is `pub(crate)`), so the spec's "hash the engine already exposes" is met by the algorithm, not the function (section 1).
- **F5:** the record directory names are `pub(crate)` in `layout.rs`; the generator and the G5 recount each spell them.
- **F6:** the run copy must be writable: `cp -p` keeps the master's 0444/0555, and the store writes (lock, intent) fail on it. `bench_cells` must `chmod -R u+w` the copy (the change moves `ctime`, not `mtime`, which is what `is_racy` reads). A master is also deleted only after `chmod -R u+w`.
- **F7:** the spec's "about 176k" omits the comments; 208,000 is used (section 2).
