# bench_generator: report

Leaf `bench_generator` of `rdm-read-path`, branch `task/rdm-read-path-bench_generator`. It follows `00-design.md` (approved by the (sub-)coordinator with the rulings that this report answers) and closes Step 5.

| commit | what |
|:--|:--|
| `a1486f2` | `docs(reports): design the bench generator` |
| `9069313` | `test(rdm-bench): guard the fidelity of generated campaigns` (G5, red against the stub) |
| `98d71b5` | `feat(rdm-bench): generate campaigns through the store` |
| `f90214e` | `feat(rdm-bench): key masters and keep them read-only` |
| `cb6d61e` | `test(rdm-bench): let the master watcher look once more after the rename` (F8, found while writing this table) |
| this one | `docs(reports): record the generator mutant table and its cost` |

## Verdict

- G5 and the master tests pass (`cargo test -p rdm-bench --test generator --locked`: 10 tests, about 50 s in debug). Every mutant of the gate and 13 more (hash, key, publication and the file-system mirror) turn the suite red; one further mirror mutant survives and is explained.
- **The gate "16k x 10x generation time measured" is only partly met here**, by ruling: the 16k aged master was not generated. Measured instead: 160, 500, 1.6k and 5k aged, and 16k fresh, with a model fitted to them. The 16k aged master is **about 8 h** on the Mac (range 7 to 10 h), a per-host job. The pilot (P7) generates it for real.
- Known explained red: `clippy -D warnings` fails on this branch alone, with 5 dead-code errors, until `bench_cells` changes the `generate` arm of `main.rs` (F3).

## Mutants G5

Each row is one temporary patch to `crates/rdm-bench/src/generator.rs`, applied on top of commit `cb6d61e`, run with `cargo test -p rdm-bench --test generator --locked`, and reverted (`git status` clean after each; the driver is a scratch script, not kept). The same patches were first run at `f90214e`; the results were the same except where F8 says otherwise, and the table below is the second, full pass. Test names are abbreviated: **recount** = `brute_force_recount_matches_the_cell`, **cold** = `generated_campaign_opens_cold_with_no_diagnostics`, **hash** = `master_hash_is_recomputed_from_the_files`, **same** = `a_mirrored_and_a_plain_campaign_are_the_same_bytes`, **keyed** = `master_is_keyed_renamed_and_read_only`, **unit** = a test inside `generator.rs` (`generator::tests::...`, also built into the integration binary).

The gate's five mutants:

| # | mutant | commit | failing tests | what the red says |
|--:|:--|:--|:--|:--|
| 1 | aged history writes 9 amendments per node (`for round in 1..spec.history - 1`) | `cb6d61e` | recount, cold, hash, same | "the campaign holds 160 nodes, 1440 amendments and 320 comments, not 160, 1600 and 320" |
| 2 | aged history writes 1 comment per node (`COMMENT_ROUNDS = [3, 3]`) | `cb6d61e` | recount, cold, hash, same | "... 1600 amendments and 160 comments, not ... 320" |
| 3 | a node file written with `std::fs`, not the store: a copy of a node file under another name, no amendment (`std::fs::copy` after the create of node 5) | `cb6d61e` | recount, cold, hash, same, keyed | "the campaign holds 161 nodes, 160 amendments ..., not 160, 160" |
| 4 | the master key omits the seed (`master_name` without `-s{seed}`) | `cb6d61e` | keyed | "nodes, history, seed and generator SHA each key the master": 4 names, not 5 |
| 5 | a `master_hash` that is not recomputed from the files (a constant) | `cb6d61e` | hash | the generator's `master_hash` against the one recomputed from the files |

Rows 1 to 3 are first caught by the generator's own recount (`check_counts` in `generate_with`), which makes the binary exit non-zero. A mutant that broke the shape and also that recount would pass it, so row 6 switches the recount off: G5 does not rest on the generator checking itself.

More mutants, for the fidelity of the hash, the key and the publication, and the rulings on `GenFs`:

| # | mutant | commit | failing tests | what the red says |
|--:|:--|:--|:--|:--|
| 6 | row 1 with `check_counts` returning `Ok` (the generator no longer checks itself) | `cb6d61e` | recount, cold, hash | the test's own `std::fs` walk: "160 x 10: amendment files: 1440, not 1600" |
| 7 | `master_hash` leaves the file bytes out (paths and lengths only) | `cb6d61e` | unit `hash_tree_counts_and_hashes_the_record_directories_only`, hash | the hash differs from the independent recomputation |
| 8 | the FNV-1a prime is wrong (`...01b5`) | `cb6d61e` | unit `fnv1a_matches_the_published_vectors`, unit `hash_tree_...`, hash | the published test vectors differ |
| 9 | the master key omits the generator SHA | `cb6d61e` | keyed | the name no longer ends in `-g{sha}` and two SHAs give one name |
| 10 | the master is not made read-only | `cb6d61e` | keyed | "appeared whole and read-only": `(320, false)` |
| 11 | the master is renamed without the settle wait | `cb6d61e` | keyed | "a file is only 214 ms old" (the racy window is 2 s) |
| 12 | a master that is present is regenerated instead of reused | `cb6d61e` | keyed | the second request fails: `PermissionDenied` on the read-only master |
| 13 | `GenFs`: a linked file (node, amendment) never joins the mirror (`hard_link` without `learn`) | `cb6d61e` | unit `the_mirror_answers_as_the_plain_file_system_does`, same, keyed, hash, recount, cold | the store itself fails: "not found: node n_...", "ParentMissing" |
| 14 | `GenFs`: comments are never linked (a write dropped) | `cb6d61e` | recount, cold, hash, same | "... and 0 comments, not ... 320" |
| 15 | `GenFs`: every write altered, by a trailing space (a valid file, the right counts, a clean cold open) | `cb6d61e` | **same** only | `master_hash` of the mirrored build `9cfa3660baf7df7d`, of the plain build `b41387fda05568d1` |
| 16 | `GenFs`: every write altered, one byte flipped | `cb6d61e` | same, keyed, hash, recount, cold | the store refuses its own file: `Parse`, "expected `:` at line 2 column 19" |
| 17 | `GenFs`: the mirror hides a node file (`stat` answers not found for names ending in `0.json`) | `cb6d61e` | recount, cold, hash, same | the store fails: "not found: node n_..." |
| 18 | `GenFs`: the mirror reports the true mtimes (no one-hour shift) | `cb6d61e` | unit `the_mirror_answers_as_the_plain_file_system_does` | the mirrored mtime is not the file's mtime minus one hour |

**What row 15 shows.** An altered write that keeps the file valid, the counts right and the cold open clean is invisible to every test except the equality of a mirrored build and a plain build: the coordinator's condition (b) is what catches it. Rows 13, 17 and 14 turn red through the store or the recount, as condition (c) asked.

**One survivor, not a row of the table.** `GenFs`: a linked **comment** never joins the mirror (`hard_link` that learns every file but the ones under `_comments`): the suite stays green, 10 tests passed. It is an equivalent mutant for the output: the store lists `_comments` (`sync_kind`, `cache.rs:348`) only to fill an in-memory comment table that none of the generator's calls reads, and the bytes written are the same; a cold `RealFs` open and the recount read the files, never the mirror. Triage by actor: the actor is the store's write path, and it does not depend on that entry. It is not turned into a test. It becomes a real risk the day a generator call reads comments (a reply, a comment edit); rows 13 and 17 would then not be enough and the mirror's comment directory would need its own guard.

## Why a read-side mirror does not change what the store writes

This is the fixtures rule of R01: only the store writes records, and the only thing the fixture fakes is the planted delay.

- `GenFs` forwards every mutating call to `RealFs` unchanged: `create_dir_all`, `write_new`, `sync_file`, `sync_dir`, `rename`, `hard_link`, `remove_file`, and `read`. The bytes that reach the disk are the bytes the store handed over.
- It answers only two questions differently, `list_dir` and `stat`, and only for the three record directories, from a mirror it keeps itself from the `hard_link`, `rename` and `remove_file` it forwarded. The `mtime` it reports is one hour older than the file's. That age is the planted delay: it is the same kind of fake as the counter clock, and it only says "this file is not racy, do not re-read it".
- The store takes from those two answers the list of files and whether each changed, to refresh its in-memory state. The records it writes come from that state and from the request, not from the mtimes. A mirror that lies about the list does change what the store believes, and rows 13, 14, 16 and 17 show where that ends: the store fails (`NotFound`, `ParentMissing`) or the files are wrong and the recount sees it. It does not end in different bytes that nobody sees, except for the one explained survivor, where nothing reads the entry.
- Evidence, from three places: (1) a master built through `GenFs` and a master built on the plain `RealFs` have the same `master_hash` and the same file list (`a_mirrored_and_a_plain_campaign_are_the_same_bytes`, 160 aged, and before it the same hash from plain, shifted and mirrored builds in the design note); (2) `the_mirror_answers_as_the_plain_file_system_does` runs a scripted sequence of links, renames and removes on `GenFs` and on `RealFs` and compares `list_dir` and `stat` (the mtime is the only difference, by exactly the shift); (3) rows 13 to 18.
- What it relies on: the generator is the only writer of the three directories (a temporary directory under the writer lock), so the mirror cannot go stale from outside. `Meta`, the recount, the hash and the cold open never read the mirror.

## Generation time at 16k x 10x

**This gate is only partly met in this leaf.** The 16k x 10x (aged) master was not generated here: by the coordinator's ruling, a run of that length is not run in a leaf, and the pilot P7 generates it for real. What this section holds is what was measured and what it implies.

Measured on the Mac with `cargo build --release -p rdm-bench --locked`, then `rdm-bench generate --nodes N --history H` with `RDM_BENCH_HOME` set to a scratch directory, under `nice -n 10` and `/usr/bin/time -l` (the `real` of each run agrees with the printed `elapsed_ns` to 0.1 s). `df -h /System/Volumes/Data` before: 169 GiB free, 82% used; after: 168 GiB free. Each master was deleted after its run. The 5k aged run (45 min) ran at the same time as the others, which were run one after the other, and the mutant runs overlapped the end of it: two to three busy cores of 12, with a load average of 5 to 6 from other sessions throughout, so the times are upper-ish.

| cell | files (measured) | wall | peak memory | on disk (`du`, 4 KB blocks) |
|:--|--:|--:|--:|--:|
| 160 aged | 2,080 | 4.17 s | 17 MB | 8.1 MiB |
| 500 aged | 6,500 | 26.9 s | 48 MB | 25.4 MiB |
| 1.6k aged | 20,800 | 267.2 s (4.5 min) | 141 MB | 81.3 MiB |
| 5k aged | 65,000 | **2,684.5 s (44.7 min)** | 434 MB | 254 MiB (260,000 KB) |
| 16k fresh | 32,000 | **900.8 s (15.0 min)** | 272 MB | 125 MiB (128,000 KB) |
| 1.6k fresh | 3,200 | 7.7 s (from the design note, not repeated) | | |
| **16k aged** | 208,000 (arithmetic) | **not generated: about 8 h (7 to 10 h), see below** | about 1.4 GB (extrapolated) | about 812 MiB (extrapolated) |

The files are small: the average record is 479 bytes (996,040 bytes for the 2,080 files of 160 aged, 3,115,603 for the 6,500 of 500 aged). Every file takes one 4 KB block, so the size on disk is 4 KB per file: the 16k aged master is about 100 MB of bytes and about 812 MiB on disk. Memory grows with the campaign (the store keeps it all): 434 MB at 5k, about 1.4 GB extrapolated at 16k (6.7 MB per 1,000 files across the aged points).

**The model.** One store call at a state of k nodes and F files costs `c0 + a*k + b*F` (revalidation lists and stats every file, and the `Campaign` is cloned and re-derived). Summed over the node-major pass (12 calls per aged node: the create, 9 noted replaces, 2 comments; 1 call per fresh node), the total is `c0*calls + a*sum(k) + b*sum(F)`. Fitted by least squares on the relative error of the five points that exist without the 5k run (aged 160, 500, 1.6k and fresh 1.6k, 16k): `c0 = 0.70 ms`, `a = 4.0 us` per node, `b = 0.95 us` per file. This agrees with the design note (`c0 = 1.4 ms`, `a = 4.5 us`, `b` 1 to 2 us), whose `b` range turned out to be too wide on the high side.

| point | measured | model (fitted without 5k) | error |
|:--|--:|--:|--:|
| aged 160 | 4.2 s | 3.8 s | -8% |
| aged 500 | 26.9 s | 28.7 s | +6% |
| aged 1.6k | 267.2 s | 264.3 s | -1% |
| fresh 1.6k | 7.7 s | 8.7 s | +13% |
| fresh 16k | 900.8 s | 767.6 s | -15% |
| **aged 5k (held out, predicted before the run: 2,494 s, 41.6 min)** | **2,684.5 s** | 2,494 s | **-7%** |

The model is good to about 15% and it is biased low at the large end: it under-predicted the 5k run by 7% and the 16k fresh run by 15%. The growth is slightly above quadratic: 1.6k to 5k aged is x10.05 for x3.1 in size (exponent 2.03), 1.6k to 16k fresh is x117 for x10 (exponent 2.07). Refitted on all six points: `c0 = 0.63 ms`, `a = 4.0 us`, `b = 1.0 us`.

**The 16k aged extrapolation (not measured).**

| method | 16k aged |
|:--|--:|
| model refitted on all six points | 7.25 h |
| the same, corrected by the -14% the model shows on 16k fresh | 8.3 h |
| the 5k run scaled by the exponent 2.0 / 2.07 / 2.2 | 7.6 h / 8.3 h / 9.6 h |
| **best estimate** | **about 8 h, range 7 to 10 h** |

The design note gave 7.5 to 13 h; the 5k measurement keeps the low end and drops the high end (that range was driven by `s` = 2 us per file, which the fits do not support). The estimate is for this Mac under a load of 5 to 6; an idle host is faster, a slower disk or a fuller page cache is not. 16k aged is 192,000 store calls, each revalidating up to 208,000 files; the process is single-threaded (load 1).

**Cost of the other steps of a master** (measured on 160 and 500 aged, warm cache, the code of `f90214e`; 3 repeats each):

| step | 2,080 files | 6,500 files | per file | at 208,000 files |
|:--|--:|--:|--:|--:|
| `make_read_only` (set read-only on every file and directory) | 52 ms | 171 to 187 ms | 25 to 28 us | about 6 s |
| reuse: recount and rehash of the files (`generate_master` on a present master) | 46 ms | 145 ms | 22 us | about 4.6 s |
| settle (every file at least 3 s old before the rename) | at most 3 s | at most 3 s | | at most 3 s, once |

These replace the design note's 0.87 s and 0.70 s for 20,800 files (42 and 34 us per file, measured under more load and with the first hash). A reuse writes nothing: after a second `generate_master_in` every path, length and mtime is unchanged (`master_is_keyed_renamed_and_read_only`).

**Record counts, measured and reconciled.** A `std::fs` walk of the real masters counted 2,080 (160), 6,500 (500), 20,800 (1.6k) and 65,000 (5k) files for the aged cells, each exactly 13N (N node files, 10N amendments, 2N comments), and 32,000 for 16k fresh (2N). 16k aged = 208,000 is arithmetic on a rule that held at four measured sizes. R01's "about 176k" is 16,000 nodes + 160,000 amendments and leaves out the 32,000 comments: 176,000 + 32,000 = 208,000. **208,000 is used**, and `Meta.files` counts all of it (it is the x of the slope the cells will fit).

## Reuse

Looked for with colgrep in this worktree before writing; nothing in the diff duplicates what exists.

| need | reused | where |
|:--|:--|:--|
| create, amend, comment a node | `CachedCampaign::{open, create, replace, comment}`; a noted `replace` is one amendment (`contracts.md`, the amendment rule). `batch` is not usable: one amendment for all its ops | `cache.rs`, `write.rs` |
| durability, injected seams | `Options { durability, fs, rng, clock, lock_timeout }`, `Durability::Process` | `store.rs`, `fs.rs` |
| ids and ULIDs from a seed | `IdRng` and `mint_id`, with a seeded `SplitMix` implementing the trait; the counter clock goes through `Options.clock` | `ids.rs` |
| the shape of an `Fs` wrapper | `Fs` trait, `RealFs`; the wrapper's shape from `RecordingFs` and the scaffold's `CountingFs` | `fs.rs`, `countingfs.rs` |
| reading a node back to amend it | `rdm_engine::codec::decode::<Node>` on the node file | `codec.rs` |
| node, header and op types | `rdm_schema::{stored, ops, ids}` | `rdm-schema` |
| the cold open | `CachedCampaign::open` with default options, on the plain file system, and `read()?.diagnostics()` | `cache.rs`, `store.rs` |

No equivalent found, so written here: a seeded id stream (only `OsRng` in `src`), node builders (`leaf_node`, `dir_node`, `producer_header`: the tests' ones in `rdm-engine/tests/common` are not importable), a tree hash, and the read-only pass. **The engine exposes no byte hash** (`cache::digest` is `pub(crate)`, `rev::rev` hashes a decoded `Node`): see F4. No engine file was touched.

**The hash changed from the note.** `00-design.md` (sections 1, 5, 7) says `DefaultHasher` and `digest64`. The ruling replaced it: `master_hash` and `generator_sha` are **FNV-1a 64**, specified in the doc comment of `Fnv1a` (offset `0xcbf29ce484222325`, prime `0x100000001b3`, little-endian length prefix, `"{dir}/{name}"` and a zero byte before each file), checked against the published vectors (`fnv1a_matches_the_published_vectors`) and recomputed by an independent implementation in the tests. Unlike `DefaultHasher`, it does not depend on the toolchain.

## Deviations from the spec

- **Test sizes** (F2): aged 160, fresh 160 and fresh 1.6k, not aged 1.6k (which takes 267 s with the mirror). Every mutant of the gate changes the shape at 160 already.
- **Step 2 seen red against a stub**, not against the absent implementation: the scaffold had a stub `generate`, so the tests compile and fail on it.
- **Read-only before the rename** (stricter than the spec's "read-only afterwards"): the master never exists writable under its final name. `master_path` now ends in `-g{generator_sha}`.
- **The master directory layout** is `masters/n{nodes}-h{history}-s{seed}-g{sha}/{nodes,_amendments,_comments}` with no `.rdm`.

## Hygiene and clippy

- `uv run crates/rdm-bench/study/hygiene.py bench_generator --skip clippy`: ok, at this commit.
- `cargo clippy -p rdm-bench --all-targets --locked -- -D warnings -A dead_code`, with and without `--features profile`: clean.
- **Known explained red:** without `-A dead_code`, clippy reports 5 dead-code errors (`SETTLE`, `make_read_only`, `set_read_only`, `generate_master_in`, `generate_master`). The `generate` arm of `main.rs` still calls `generate`, not `generate_master`, and `main.rs` belongs to `bench_cells`. The gate clears when that arm is replaced (F3).
- Consistency check: `cargo test -p rdm-bench --test generator --locked && test ! -e crates/rdm-bench/study/data/masters`.

## Findings

- **F1: generation is quadratic and the 16k aged master is a per-host job of about 8 hours** (7 to 10 h, section "Generation time"). The `GenFs` mirror already makes it 4.4 to 4.9 times faster than the plain `RealFs` (1.6k aged: 20.7 min plain, 4.5 min mirrored); without it 16k aged would take days. The cost is the store's own read path paid on every write (revalidation of all F files, clone and `derive` of all N nodes): **the quadratic cost is itself a symptom of the read path under study** (R02), and the redesign should speed up generation too. Three consequences: (a) a master keyed `(nodes, history, seed, generator SHA)` and **not** by the engine version stays valid for the redesign's rerun, so the 8 hours are paid once per host and key, not twice; (b) **CI cannot generate 5k aged or above inside a job** (5k aged is 45 min here; R01's decision is that CI drops the cell, with an evolution-log entry), and 16k fresh is 15 min; (c) the pilot P7 runs the 16k aged generation as a background or overnight job, then keeps the master read-only.
- **F2:** the spec's test sizes (aged 1.6k) are replaced as above.
- **F3 (for `bench_cells`, one arm of `main.rs`):** the `generate` subcommand calls `generate(&spec, &master_path(&spec))`, which writes straight into the final directory (no key check, no temporary directory, not read-only, and a second run fails because the destination is not empty). It should be:

  ```rust
  "generate" => {
      let (path, meta) = generate_master(&spec)?;
      println!("path={} {}", path.display(), meta.summary());
      Ok(())
  }
  ```

  Until then `generate_master` is dead code in the binary, which is the known red above. The timings in this report come from the old arm (they measure the same generation).
- **F4 (spec defect):** the spec says to use "any hashing the engine already exposes", but the engine exposes none (`cache::digest` is `pub(crate)`). FNV-1a 64 is specified here instead; making a byte hash public would be an engine change outside this leaf.
- **F5:** the record directory names are `pub(crate)` in `layout.rs`; the generator and the G5 recount each spell `nodes`, `_amendments`, `_comments`, the second on purpose.
- **F6 (forwarded to `bench_cells`):** the run copy of a master must be made writable: `cp -p` keeps the 0444 and 0555 modes and the store's writes (lock, intent) fail on it, so the copy needs `chmod -R u+w` (the change moves `ctime`, not `mtime`, which is what `is_racy` reads). A master is deleted the same way: `chmod -R u+w` first. The scratch masters of this step were removed that way.
- **F7:** "about 176k" omits the comments; 208,000 is used and measured as 13N files.
- **F8 (a flaky guard, fixed in `cb6d61e`):** the watcher of `master_is_keyed_renamed_and_read_only` stopped as soon as the generator returned, and the rename and the return are microseconds apart, so a pass that was mid-way could miss the master (it did twice at `f90214e`, under the mutants of rows 8 and 18, with `None` where `(320, true)` was expected). It now reads the finish flag first and always makes one more pass; the table above was rerun in full on that fix.
- **F9 (mirror equivalence is bounded):** the `GenFs` mirror is guarded against nodes and amendments by the store failing, and against every altered write by the equality test; it is not guarded against its comment entries (the survivor), because nothing reads them. If a future generator call reads comments, that needs a guard.
- **F10:** the measuring programs (the strategy measurements of the note, the cost of the master steps) were throwaway programs in the scratchpad and are not in the diff.
