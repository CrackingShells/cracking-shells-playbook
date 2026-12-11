# store_a_check: design note (option A, check fewer files, as a value of the read setting)

**What this means for the next step.** A read under the new setting `check_nodes` lists the three directories, stats
only the node files, and trusts every comment and amendment file by its name. History is verified in full, once, when
a git operation is seen and when a caller asks for it. The cost of a warm read falls from today's list-and-stat of
every file (838 ms Mac, 618 ms Linux at 16 000 nodes with 10x history) to the ceilings of report 07: 149 ms, 102 ms,
and on Windows the form that reads the listing's metadata (about 0.46 s at 16 000, derived). It fills the slot that
`store_read_setting` left (the one `match` in `Store::refresh`) and adds no second fork. The build waits for the
coordinator's go. Figures marked *derived* come from report 07 sections 3 and 5; nothing here is a new measurement.

**The ruling this rests on** (Eliott, 2026-12-10, `README.md`, "Rulings"): option A may trust history files by name and
verify them in full at the next git operation or diagnostics call. His reason: "`rdm` and the MCP server will be the
main point of entry", agents already respect the instruction never to edit the leaves by hand, and "if it ever
happens, it will be small enough to not matter". The promise for history files becomes every change a real actor makes,
seen at the next git operation or diagnostics call; node files keep the full promise. The build quotes it in
`__design__/rdm/store.md` section Cache.

## 1. What exists and is reused (colgrep hits, scoped to this worktree)

| Need | Existing thing | Use |
|:--|:--|:--|
| The reference for what is cheap per OS | `crates/rdm-bench/src/cells/ceilings.rs`: `list_only` (3 directories by name), `list_stat_nodes` (node directory, `Fs::stat` per file), `walk_list_with_meta`/`list_with_meta` (`DirEntry::metadata`, no call of its own on Windows) | the shape of A's walk. **Not copied**: the engine reaches files through `Fs`, which the cells bypass for `list_with_meta`; the only new engine code is the one `Fs` method of section 2 |
| The one place that revalidates | `Entries::revalidate`, `sync_kind`, `load_file` (`cache.rs`), reached from `Store::refresh` (`store.rs`) | A's arm calls the same `sync_kind` and `load_file`, with one extra parameter (section 2); it never changes how a file is judged |
| The `Fs` trait and `Options.fs` | `Fs` (`fs.rs`: `list_dir`, `stat`, `read`), `FileStat` (identity, mtime, size, ctime), `Options.fs` | the git stamp is read through `Options.fs` (`stat`, `read`, `list_dir` are enough), so a test `Fs` drives it; no new dependency, no `Cargo.toml` change |
| The fork | `ReadPath`, `ReadPath::ALL`, `name`, `from_name`, the `match` in `Store::refresh` (`store.rs`) | one enum value, one arm |
| The oracle | `tests/cache.rs`, its 8 bodies loop `for &p in ReadPath::ALL`; helpers `opened`, `opts`, `on`, `read_same`; the independent loader `independent` and `assert_same_as_files` | picked up by parameter. Rows that change a history file in place get a deferred assertion (section 6) |
| Real git in a test | `git(dir, args)` in `tests/common/campaign.rs` | each change class of section 6 is made with the real git, not imitated |
| Diagnostics | `Store::diagnostics(&self)` (`store.rs`), called by the bench's `diagnostics` cell as `read().diagnostics()` | unchanged, so that cell keeps its meaning (section 5) |

No equivalent of a listing with metadata, a git stamp or a history guard exists in the engine: `grep` for "git" in
`crates/rdm-engine/src` finds only the `.rdm/.gitignore` constants.

## 2. The slot in the seam, and the one new `Fs` method

`ReadPath` gains `CheckNodes` (name `check_nodes`, in `ALL`, `name`, and one arm). The arm of `Store::refresh`
calls `Entries::revalidate_nodes(fs, root, stamp)`, a sibling of `revalidate`. It does two things:

1. **The history guard** (section 4): if the git stamp moved, run today's `revalidate` once over all three directories
   and keep the new stamp.
2. **Otherwise A's walk**: `sync_kind` for nodes as today (list, stat, read what differs), and `sync_kind` for comments
   and amendments in a *name* mode: a listed name not in the table is loaded (new record, read and decoded), a table
   name not listed is dropped, a name in both is skipped with no call. One enum parameter on `sync_kind`
   (`Check::Stat` or `Check::Name`), so there is one merge loop and no copy. `Full` passes `Stat` everywhere: its
   behaviour does not change.

Everything after the fork is shared and untouched: `is_stale`, `build`, the generation. The writer's own refreshes
under the lock go through the same arm and stay exact right after the handle's own write, by write-through. The error
path of `write.rs` (`forget` of the touched paths, then `refresh`) is covered: a forgotten history entry is missing
from the table, so the name walk finds it.

**The Windows form needs one new method on the trait**, because `Fs::list_dir` returns names only:
`fn list_dir_stat(&self, path) -> io::Result<Vec<(String, FileStat)>>`, with a **default body** (`list_dir` then
`stat` per name), so every existing implementor (`RealFs`, `RecordingFs`, `CountingFs`, `GenFs`, the test `Fs`) compiles
and behaves as today. Only `RealFs` overrides it, on Windows, from `DirEntry::metadata` (size, modified time and
creation time ride in the enumeration). On Unix the default stays: the cells measured listing with metadata at 1.5x
on the Mac and 2.7x on Linux because they stat all 208 000 files; A stats only 16 000, which is `list_stat_nodes`, and
that is its ceiling there. **Finding for the coordinator:** `crates/rdm-bench/src/countingfs.rs` wraps `Fs` and will
count the default's `list_dir` and `stat` but not a Windows override unless it forwards the new method; that is the
bench's file, not mine.

## 3. Data layout per handle, and the hot path at 16 000 x 10x

Kept beyond today's entries (about 1 GB per handle, mostly decoded records): **one git stamp**, `Option<GitStamp>`:
the resolved git directory (one `PathBuf`) and the `FileStat` of its `HEAD` and of its `index`, about 120 B plus the
path (derived). Nothing else. The per-entry `FileStat` and `racy` flag of the history entries are **kept** (about
11 MB of 1 GB, derived: 192 000 x 56 B), because the guard's full verification is today's walk and compares them.
Dropping them would save 1% and turn every verification into a re-read of 192 000 files.

Per read, 16 000 nodes with 10x history (16 000 node files, 192 000 history files, derived from the generator note):

| Step | Mac | Linux | Windows |
|:--|:--|:--|:--|
| Stat of `HEAD` and `index` (2 calls) | microseconds | microseconds | microseconds |
| Listing of the three directories (208 000 names) | 102 ms (`P3-mac-list_only-16000x10`) | 83.4 ms (`P3-dlb2-list_only-16000x10`) | included below |
| Node files: 16 000 stats | 47.1 ms (`P3-mac-list_stat_nodes-16000x10`) | 18.6 ms (`P3-dlb2-list_stat_nodes-16000x10`) | listing metadata: 45.9 ms at 1 600 (`P3-bicmsi-list_with_meta-1600x10`), about 0.46 s at 16 000 (derived, linear) |
| Name merge of 192 000 history names against the table | **unmeasured** | **unmeasured** | **unmeasured** |
| **A's ceiling** | **149 ms** (5.6x under today's 838 ms) | **102 ms** (6.1x under 618 ms) | 286 ms at 1 600 with a stat per file (14.5x); the listing form is the better A, 46 ms at 1 600 (90.5x) |

The sum for Mac and Linux double-counts the node listing, so it is conservative. **The cost that is not in the
ceilings** is the name merge: `listed` filters 208 000 names by id syntax and builds a `Vec<String>`, and the merge
loop does a binary search per name. The cells time only the listing. A's gap above the ceiling is that stage; the
step-3 profile build (`sync_kind` and `load_file.stat` spans) shows it by stage, and the gate is within 1.5x of the
ceiling or the gap explained by stage. If the gap is the name filter and the allocation, the fix is inside this
leaf's files (skip the id check for names already in the table) and is measured, not argued.

A still grows with the campaign (slope about 1.1 where the line is 0.1): it does not meet the flat-cost line or 300
reads/s on one handle, as report 07 says. B and E are the answers to that, not A.

## 4. How the history guard works, and what "next git operation" means in the engine

The engine has no git code today. A **git operation**, for this leaf, is a change of the stamp: the `FileStat` of
`<gitdir>/index` or `<gitdir>/HEAD`. Why those two: an operation that rewrites files in the working tree (checkout,
reset, restore, merge, rebase, cherry-pick, stash pop, `add --renormalize`, the renormalize recipe) writes the index
too, to refresh the stat data of the files it wrote. An operation that leaves the index alone (a bare `git commit`
rewrites no working file) cannot have rewritten a history file. That is an expectation, and section 6 makes the real
git prove it for every change class.

- **Finding the git directory, once, at open:** from the campaign root up, `Fs::stat` of `.git`. A directory is the
  git directory; a file holding `gitdir: <path>` (a worktree, as this one) is followed with `Fs::read`. None found: the
  stamp is `None`, the guard has nothing to watch, and only the explicit verification below applies.
- **Per read:** stat `HEAD` and `index`. If either differs from the stamp, take the new stamp **before** the walk, run
  today's full `revalidate` (it compares every history file's signature and re-reads what differs, so a value-changing
  rewrite is read and its record replaced), then resume the name mode. Taking the stamp before the walk means a git
  operation that lands during the walk is seen by the next read, never lost.
- **On demand (the "diagnostics call"):** `Store::diagnostics(&self)` cannot do I/O and its signature stays. The
  caller who wants the verified answer calls a new `CachedCampaign::read_verified(&mut self) -> Result<&Store, _>`:
  the full `revalidate` once, then the store, so `read_verified()?.diagnostics()` is the verified diagnostics. This is
  one additive public method on the handle; **it is an open question for the coordinator** (section 8). The bench's
  `diagnostics` cell keeps `read().diagnostics()` and so measures a warm read, as it does today.
- **A record that fails verification** keeps today's meaning: a file that does not decode fails the read naming the
  file, and its entry is dropped so the next read looks again. Report 07's "reported as a diagnostic naming the file"
  would be a softer behaviour than today's; I do not build it (section 7).
- **A name in the table whose file was replaced in the same instant as the guard fires** is read by the full pass; a
  racy history entry (read within 2 s of its mtime) is re-read by the full pass, as today, and ignored by the name mode.
- **Bounded staleness:** a history rewrite is seen no later than the first read after the operation's last index
  write. During the operation a read may see the old value. That is the narrowing, and it is for history files only.

## 5. The Windows form

Per node file: the listing gives `L` (size, mtime, creation time) with no call of its own; the entry holds `E`, taken
by a handle `stat` when the file was last read. The rule:

- `L == E` and the entry is not racy: **kept, no call**.
- `L != E`, the file is new, **or the entry is racy**: **one `Fs::stat` confirms** (`S`), and the file is judged from `S`
  exactly as today: `S == E` keeps it (the listing was stale, the cost is one stat), otherwise it is read.

This is the guard of report 07 section 5: metadata in a directory listing may lag after a rename-published file, so a
file in its first moments (racy, 2 s) or claimed changed is confirmed. The residual risk is a listing that stays equal
to `E` for longer than the racy window while the file has changed. That lag is what the guard test measures on the
real NTFS of the CI runner and of bic-msi (a store publish and an external rename, a listing straight after, `L`
against `S`, over many files). **If a lag longer than 2 s is observed, the Windows form is blocked** and A on Windows
falls back to a stat per file (about 2.8 s per read at 16 000, derived), which fails the gate for Windows, and the
verdict says so with the numbers. The test also plants the stale listing deterministically on every OS through a test
`Fs` whose `list_dir_stat` serves the old signature, so "red with the confirmation removed" does not depend on NTFS
misbehaving on the day.

## 6. Change classes of probe P5 (report `leaves/probe_amendment_rewrites/01-report.md`) against the oracle

P5 ran on the Mac only. The oracle makes each class with the real `git` through the `git` helper of
`tests/common/campaign.rs`, on a small campaign, on the three OS. "Exact now" means the cached read equals the cold read
at the next `read`; "deferred" means it equals it after the next git operation (the stamp moved) or `read_verified`.

| Class P5 found | Files it rewrites | Decoded value | Under `check_nodes` | Oracle asserts |
|:--|:--|:--|:--|:--|
| Line endings: `autocrlf=true`, `eol` attribute, `text=auto` renormalize | history and nodes | unchanged | node files: exact now (signature moves, digest same, `rev` same). History: the cached value is already right | exact now; the record equals the cold read |
| Indent filter (clean/smudge, value unchanged) | history and nodes | unchanged | same as above | exact now |
| Filter that changes values (adds a field), checkout or renormalize recipe | history and nodes | changed | node files exact now. History: deferred, the operation moved the index | after the operation's next `read` |
| Committed edit of a history record carried by checkout, merge, `am`; reverted by `revert`; discarded by `reset --hard`, `restore`, `checkout --` | history | changed | deferred to the operation (index moved); hand edit of a node: exact now | after the operation's next `read` |
| Same-name collision resolved by `merge -X theirs`, rerere, a person taking one side | history | changed | deferred to the operation | after the operation's next `read` |
| Hand edit of a history file (P5's positive control), no git operation | history | changed | **deferred to `read_verified`**: the stamp does not move. This is the case Eliott's ruling accepts | `read` may still return the old value; `read_verified` equals the cold read |
| Delete and recreate with identical bytes (checkout round trip, rebase, stash pop, `jq .`, sparse-checkout) | history and nodes | unchanged | no effect on a value; the new inode is seen on nodes now and on history at the operation | exact now for the value |
| Clean classes (merge, rebase, cherry-pick, `gc`, `apply --3way`, `-X ours`) | none | unchanged | no rewrite | exact now |

The existing 8 oracle bodies run for `check_nodes` by the loop. Their rows that edit a history file in place without
git (a same-size edit, a `touch -r` edit, a replace by rename keeping the old mtime) are the deferred row: under
`check_nodes` the assertion for a history file follows `read_verified`, and for a node file stays on `read`. That is a
parameter of the row, not a copy of the body. Two new test functions, both named by gates:

- **The history guard**, with one row per class above: a value-changing same-name rewrite of a history file is detected by the next
  git operation and by `read_verified`, **seen red with the guard removed** (the stamp check turned into a no-op: the
  rewrite is never seen).
- **The Windows listing-metadata guard**: the injected stale listing on every OS, and the real-NTFS lag measurement
  on the Windows runner and bic-msi, **seen red with the confirmation removed**.

## 7. What is not built

- No change to `Cargo.toml` or `Cargo.lock`; no git library (the stamp is two stats and one tiny read).
- No B (notifications), no E (snapshot), no D (typed decode); no second fork point.
- No `getattrlistbulk` on macOS and no batched `statx` on Linux: A's ceiling there is the plain stat of 16 000 files and
  io_uring was slower than the loop (254 against 225 ms, report 07).
- No change to `Store::diagnostics`'s signature, no persisted cache, no dropping of per-entry signatures of history.
- No directory-`stat` shortcut (store.md, "Why not the directory stat": it misses in-place edits).
- No softening of "a record that fails verification fails the read" into a diagnostic (section 4).
- No change to `crates/rdm-bench/**`, `dictionary.json`, `matrix.rs` or the CI workflow: they are other leaves' files.

## 8. The cost of a new `ReadPath` value, the name, and the open questions

**The name is `check_nodes`** (variant `ReadPath::CheckNodes`). Adding it to `ReadPath::ALL` makes `ReadPath::name`
and `from_name` accept it, and **`read_setting.allowed_values` in `crates/rdm-bench/study/dictionary.json` must list
`check_nodes` too**; a test in `crates/rdm-bench/src/matrix.rs` holds the two equal, so the workspace tests go red
until it does. Neither file is mine (the ceilings leaf owns both now). **The coordinator routes the dictionary edit
before my Step 2 commit lands**; I do not touch it.

**The measurement of Step 3.** The existing cells, run with `--read-setting check_nodes` and, for the baseline rows,
`--read-setting full`, at 16 000 nodes with 10x history (and 1 600 x 10x for the Windows ceiling comparison), 3 runs
per host, with the released bench binary built from this branch:
`warm_read_nochange` (the headline: a warm read with no change), `warm_read_after_change` (one node changed, so the
stat and the read of one file show), `tree_rev` (walks the same check, A fixes it for free), and the ceiling cells
`list_only` and `list_stat_nodes` (and `list_with_meta` on Windows) as A's bounds, rerun on the same hosts the same
day. `cold_open` and `diagnostics` are run once to show they did not move (A does not touch them). The stage profile
comes from the profile build. **Host order: the Mac, then dlb2 (Linux), then bic-msi (Windows, detached)**, one heavy
job per host at a time, load recorded as a covariate and the cell order randomized.

**Open questions and spec defects**

1. **`read_verified` is a public addition to `CachedCampaign`.** The spec says verification happens at a "diagnostics
   call", but `Store::diagnostics(&self)` has no way to do I/O. I propose the additive method of section 4. Alternative:
   change `diagnostics` to take `&mut` and return a `Result`, which breaks its callers (the bench cell, `write.rs`).
   Needs a ruling.
2. **Spec defect, "reported as a diagnostic naming the file"** (report 07, section 5): today a record that does not
   decode fails the whole read. I keep that. Say if you want the softer behaviour; it is a contract change beyond A.
3. **`countingfs.rs` and the new `Fs` method** (section 2): the bench's counter will not count a Windows override of
   `list_dir_stat` unless it forwards it. Report to the leaf that owns `countingfs.rs`.
4. **The Windows listing lag is unknown** and decides whether the listing form survives (section 5).
5. **The worktree was cut at `53ca2f46`, one commit behind `5cb5a2a5`** (the roadmap commit that starts this leaf); I
   fast-forwarded the branch to `5cb5a2a5` before writing this note.
