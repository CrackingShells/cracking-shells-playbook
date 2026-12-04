# bench_generator: report

Leaf `bench_generator` of `rdm-read-path`, branch `task/rdm-read-path-bench_generator`. It follows `00-design.md` (approved by the (sub-)coordinator with the rulings that this report answers) and closes Step 5.

| commit | what |
|:--|:--|
| `a1486f2` | `docs(reports): design the bench generator` |
| `9069313` | `test(rdm-bench): guard the fidelity of generated campaigns` (G5, red against the stub) |
| `98d71b5` | `feat(rdm-bench): generate campaigns through the store` |
| `f90214e` | `feat(rdm-bench): key masters and keep them read-only` |
| `cb6d61e` | `test(rdm-bench): let the master watcher look once more after the rename` (F8, found while writing this table) |
| `28148f4` | `docs(reports): record the generator mutant table and its cost` (round 1 of this report) |
| `796aeb9` | `fix(rdm-bench): one generator per master key, and a sidecar the reuse checks` (round 2: D1, D2, D3, D8, D10) |
| `8f32955` | `test(rdm-bench): stop the watcher when a caller of the key fails` (a hang found by the first mutant of round 2) |
| `5b5316d` | `test(rdm-bench): let a generation outlast the lock's staleness in the tests` |
| this one | `docs(reports): record the second round of the generator` |

Round 2 answers the verifier's defects against `28148f4` (section "Second round"). The sections below were updated where the code moved; the mutant table was rerun in full on `5b5316d`.

## Verdict

- G5 and the master tests pass (`cargo test -p rdm-bench --test generator --locked`: 18 tests, about 50 s in debug). Every mutant of the gate and 13 more (hash, key, publication and the file-system mirror) turn the suite red, and so do the 14 mutants of round 2; one mirror mutant survives and is explained.
- **The gate "16k x 10x generation time measured" is only partly met here**, by ruling: the 16k aged master was not generated. Measured instead: 160, 500, 1.6k and 5k aged, and 16k fresh, with a model fitted to them. The 16k aged master is **about 8 h** on the Mac (range 7 to 10 h), a per-host job. The pilot (P7) generates it for real.
- Known explained red: `clippy -D warnings` fails on this branch alone, with 21 dead-code errors (the master cluster, reached only through `generate_master`), until `bench_cells` changes the `generate` arm of `main.rs` (F3).

## Mutants G5

Each row is one temporary patch to `crates/rdm-bench/src/generator.rs`, applied on top of commit `5b5316d`, run with `cargo test -p rdm-bench --test generator --locked`, and reverted (`git status` clean after each; the driver is a scratch script, not kept). The rows were first run at `f90214e` and again at `cb6d61e`; round 2 moved the code, so the whole table was run once more on `5b5316d`, and this is that pass. Test names are abbreviated: **recount** = `brute_force_recount_matches_the_cell`, **cold** = `generated_campaign_opens_cold_with_no_diagnostics`, **hash** = `master_hash_is_recomputed_from_the_files`, **same** = `a_mirrored_and_a_plain_campaign_are_the_same_bytes`, **keyed** = `master_is_keyed_renamed_and_read_only`, **callers** = `callers_of_one_key_generate_once`, **lock** = `a_live_lock_is_waited_for_and_a_dead_one_taken_over`, **leftover** = `a_read_only_leftover_is_removed_before_a_master_is_built`, **sidecar** = `a_master_is_checked_against_its_sidecar_on_reuse`, **unit** = a test inside `generator.rs` (`generator::tests::...`, also built into the integration binary). Once the new tests exist, a mutant that breaks every campaign (rows 3, 13, 16) turns them red as well; the first column of failures is the decisive one.

The gate's five mutants:

| # | mutant | commit | failing tests | what the red says |
|--:|:--|:--|:--|:--|
| 1 | aged history writes 9 amendments per node (`for round in 1..spec.history - 1`) | `5b5316d` | recount, cold, hash, same | "the campaign holds 160 nodes, 1440 amendments and 320 comments, not 160, 1600 and 320" |
| 2 | aged history writes 1 comment per node (`COMMENT_ROUNDS = [3, 3]`) | `5b5316d` | recount, cold, hash, same | "... 1600 amendments and 160 comments, not ... 320" |
| 3 | a node file written with `std::fs`, not the store: a copy of a node file under another name, no amendment (`std::fs::copy` after the create of node 5) | `5b5316d` | recount, cold, hash, same, keyed, callers, lock, leftover, sidecar | "the campaign holds 161 nodes, 160 amendments ..., not 160, 160" |
| 4 | the master key omits the seed (`master_name` without `-s{seed}`) | `5b5316d` | keyed | "nodes, history, seed and generator SHA each key the master": 4 names, not 5 |
| 5 | a `master_hash` that is not recomputed from the files (a constant) | `5b5316d` | hash, keyed, callers, sidecar | the generator's `master_hash` against the one recomputed from the files |

Rows 1 to 3 are first caught by the generator's own recount (`check_counts` in `generate_on`), which makes the binary exit non-zero. A mutant that broke the shape and also that recount would pass it, so row 6 switches the recount off: G5 does not rest on the generator checking itself.

More mutants, for the fidelity of the hash, the key and the publication, and the rulings on `GenFs`:

| # | mutant | commit | failing tests | what the red says |
|--:|:--|:--|:--|:--|
| 6 | row 1 with `check_counts` returning `Ok` (the generator no longer checks itself) | `5b5316d` | recount, cold, hash | the test's own `std::fs` walk: "160 x 10: amendment files: 1440, not 1600" |
| 7 | `master_hash` leaves the file bytes out (paths and lengths only) | `5b5316d` | unit `hash_tree_counts_and_hashes_the_record_directories_only`, sidecar, hash | the hash differs from the independent recomputation |
| 8 | the FNV-1a prime is wrong (`...01b5`) | `5b5316d` | unit `fnv1a_matches_the_published_vectors`, unit `hash_tree_...`, hash | the published test vectors differ |
| 9 | the master key omits the generator SHA | `5b5316d` | keyed | the name no longer ends in `-g{sha}` and two SHAs give one name |
| 10 | the master is not made read-only | `5b5316d` | keyed, callers | "appeared whole and read-only": `(320, false)` |
| 11 | the master is renamed without the settle wait | `5b5316d` | keyed | "a file is only 357 ms old" (the racy window is 2 s) |
| 12 | a master that is present goes through the lock and the generation path instead of being reused | `5b5316d` | keyed | "the masters directory was written to" (a reuse writes nothing) |
| 13 | `GenFs`: a linked file (node, amendment) never joins the mirror (`hard_link` without `learn`) | `5b5316d` | unit `the_mirror_answers_as_the_plain_file_system_does`, same, keyed, hash, recount, cold, callers, lock, leftover, sidecar | the store itself fails: "not found: node n_...", "ParentMissing" |
| 14 | `GenFs`: comments are never linked (a write dropped) | `5b5316d` | recount, cold, hash, same | "... and 0 comments, not ... 320" |
| 15 | `GenFs`: every write altered, by a trailing space (a valid file, the right counts, a clean cold open) | `5b5316d` | **same** only | `master_hash` of the mirrored build differs from the plain build's |
| 16 | `GenFs`: every write altered, one byte flipped | `5b5316d` | same, keyed, hash, recount, cold, callers, lock, leftover, sidecar | the store refuses its own file: `Parse`, "expected `:` ..." |
| 17 | `GenFs`: the mirror hides a node file (`stat` answers not found for names ending in `0.json`) | `5b5316d` | recount, cold, hash, same | the store fails: "not found: node n_..." |
| 18 | `GenFs`: the mirror reports the true mtimes (no one-hour shift) | `5b5316d` | unit `the_mirror_answers_as_the_plain_file_system_does` | the mirrored mtime is not the file's mtime minus one hour |

**What row 15 shows.** An altered write that keeps the file valid, the counts right and the cold open clean is invisible to every test except the equality of a mirrored build and a plain build: the coordinator's condition (b) is what catches it. Rows 13, 17 and 14 turn red through the store or the recount, as condition (c) asked.

**One survivor, not a row of the table.** `GenFs`: a linked **comment** never joins the mirror (`hard_link` that learns every file but the ones under `_comments`): the suite stays green, 16 tests passed, as it did on `cb6d61e`. It is an equivalent mutant for the output: the store lists `_comments` (`sync_kind`, `cache.rs:348`) only to fill an in-memory comment table that none of the generator's calls reads, and the bytes written are the same; a cold `RealFs` open and the recount read the files, never the mirror. Triage by actor: the actor is the store's write path, and it does not depend on that entry. It is not turned into a test. It becomes a real risk the day a generator call reads comments (a reply, a comment edit); rows 13 and 17 would then not be enough and the mirror's comment directory would need its own guard.

### Mutants of round 2

Each row was run on `5b5316d` like the ones above. The first run of row 19 hung instead of failing (the watcher of `callers` was never told to stop when a caller failed): that is `8f32955`. The first run of the heartbeat row survived, because the patch still renewed the lock and the tests were shorter than the staleness: the patch was corrected (row 23) and the tests now outlast the staleness (`5b5316d`). Both are in the history above.

| # | mutant | failing tests | what the red says |
|--:|:--|:--|:--|
| 19 | no lock: every caller is its own generator (the old behaviour, the stale cleanup deleting a live sibling's build) | lock, callers | callers: "cannot remove the leftover .tmp-n160-h1-s7-g...: No such file or directory" (one caller deleted the other's build); lock: the live lock was not waited for |
| 20 | a caller that finds the lock held does not wait for the master | lock, callers | the waiter checks a master that is not there: `no readable sidecar`, and no `TimedOut` |
| 21 | a dead lock is never taken over | lock | the call behind a lock an hour old fails |
| 22 | a live lock is taken over as if dead (staleness zero) | callers, lock | a waiter takes a live lock: two generators (callers) and no `TimedOut` (lock) |
| 23 | the heartbeat stamps the lock with an old time | callers | the generation (about 4 s) outlasts the staleness (2 s under test) and a waiter takes the lock over |
| 24 | the cleanup removes the temporaries of every key (`.tmp-` as the prefix) | leftover | another key's temporary was removed |
| 25 | the leftover is deleted without `make_writable` | leftover, sidecar | `PermissionDenied` on the read-only leftover |
| 26 | `make_writable` does nothing | leftover, sidecar | the same, and the tree stays read-only |
| 27 | the reuse does not compare with the sidecar | sidecar | a master with one flipped byte is reused |
| 28 | a missing sidecar is tolerated (the promise is taken from the files) | sidecar | a master without its sidecar is reused instead of refused |
| 29 | the sidecar is written after the master is renamed | keyed | "the sidecar was written after the master was renamed" (the sidecar's mtime is after the master directory's `ctime`) |
| 30 | the sidecar holds the counts in the wrong order | unit `the_sidecar_round_trips_and_refuses_other_text`, keyed, callers, sidecar | the sidecar text differs from `master_hash=...\nnodes=160\namendments=160\ncomments=0` |
| 31 | the leftover next to a valid master is not removed on the reuse path | sidecar | the leftover is still there after the reuse |
| 32 | `generator_sha` counts the carriage returns | unit `the_generator_sha_does_not_depend_on_line_endings` | a source with CRLF has another SHA |

## Second round: the verifier's defects against `28148f4`

New commits on top, history not rewritten: `796aeb9` (the product and the tests), `8f32955`, `5b5316d` and `4a1f857` (test fixes found by the mutants). Each defect was shown red by the mutants of round 2 above (rows 19 to 32) before the table was accepted; the tests were written with the code, so the red is shown by mutants, among them row 19, which is the old behaviour.

| defect | what was done |
|:--|:--|
| **D1** two callers of one key destroyed each other (the stale cleanup removed a live sibling's build) | One generator per key. The lock is a file `masters/.lock-<name>` made with `create_new` (atomic on every platform, no dependency) that holds the pid for whoever looks and is rewritten every 5 s by a thread, so its **mtime** says the holder is alive. A caller that finds it held waits (polling every 200 ms) until the master appears, then only checks it; a lock whose mtime is older than 30 s is taken over, by renaming it aside (of several callers that see it dead, one wins); a wait of more than 24 h is a `TimedOut` error that names the lock and the pid in it. **Only the lock holder removes leftovers**, so a live temporary is never touched. The decision uses the mtime and never the pid: it is the same on Windows (where `create_new` and `set_modified` work and there is no pid test without a dependency) and across hosts that share a disk. Residual case: a holder frozen for more than 30 s (a suspended laptop) can be taken over; the taker removes its temporary, the frozen one fails with a clear `NotFound`, and still exactly one master is published. Tests: `callers_of_one_key_generate_once` (four threads of one process, so the pid cannot tell them apart: exactly one generated, the same path and the same `Meta` but for `elapsed_ns`, no master seen that was not whole, read-only and with its sidecar) and `a_live_lock_is_waited_for_and_a_dead_one_taken_over`. |
| **D2** a read-only `.tmp-` leftover made the next call fail | `pub fn make_writable(root: &Path) -> io::Result<()>`, the inverse of `make_read_only` (the owner's write bit on Unix, the read-only attribute cleared on Windows; a path that is absent is not an error). It runs before every `remove_dir_all` of a temporary (the cleanup and the failure path), and the test file's private copy is gone: `Scratch` uses the product's. `bench_cells` can use it for the run copy. Test: `a_read_only_leftover_is_removed_before_a_master_is_built`, which also leaves another key's temporary alone. |
| **D3** the reuse trusted the counts only | At publication a sidecar `masters/<name>.hash` is written (the hash and the three counts, to a temporary renamed into place) **before the master is renamed**, so a master that is visible has its sidecar. It is a sibling, because the master stays read-only and holds nothing but its records. A reuse recomputes the hash and counts and compares: a difference is an `InvalidData` error that names both, the master and the sidecar, and **never a regeneration** over a read-only master; a missing or unreadable sidecar next to a present master is an error that names the sidecar. The leftover cleanup also runs on the reuse path, only when a leftover exists, so a clean reuse still writes nothing (`master_is_keyed_renamed_and_read_only` compares every size and mtime of `masters/`). The order is asserted: the sidecar's mtime is not after the master directory's `ctime` (the rename). Test: `a_master_is_checked_against_its_sidecar_on_reuse` (one flipped byte, a deleted sidecar, a stale temporary next to a valid master) and unit `the_sidecar_round_trips_and_refuses_other_text`. |
| **D6** no fsync | Not done, on purpose: the master is built in a temporary and published by rename, an interrupted generation is discarded, and **the sidecar comparison of D3 covers torn files** (a file that a crash left short or empty changes the hash and is refused with both hashes). |
| **D8a** `generate_with(.., mirrored)` was a product knob used by one test | Removed. `generate` goes through `GenFs` only; the plain file system is `generate_plain`, which exists under `#[cfg(test)]` only. |
| **D8b** `generator_sha` depended on the checkout's line endings | `source_sha` leaves the carriage returns out, so a Windows `autocrlf` checkout gives the SHA of a Unix one. Tested on strings (`the_generator_sha_does_not_depend_on_line_endings`), `.gitattributes` untouched. Every edit of the source changes the SHA, so masters made before this commit are orphaned (none are kept). |
| **D10** `Spec.seed` documented order keys as seeded | The doc says what follows the seed (ids and ULIDs, node names, text) and what does not: the shape (the same 20-ary tree in creation order for every seed), the order keys (assigned by the store from that order) and the clock (a counter). |
| **D4** `main.rs` | Not touched: the known explained red stays (the bin reports 21 dead-code errors without `-A dead_code`, all in the generator's master cluster, plus 1 in the bin's test build; they clear when the `generate` arm calls `generate_master`, F3). |

**Tests now** (`cargo test -p rdm-bench --locked`: 12 unit tests in the bin and 18 in `--test generator`, all passing; `--test generator` takes about 50 s): the 10 of round 1 (`generated_campaign_opens_cold_with_no_diagnostics`, `brute_force_recount_matches_the_cell`, `master_hash_is_recomputed_from_the_files`, `a_mirrored_and_a_plain_campaign_are_the_same_bytes`, `master_is_keyed_renamed_and_read_only` and the 5 unit tests), plus `callers_of_one_key_generate_once`, `a_live_lock_is_waited_for_and_a_dead_one_taken_over`, `a_read_only_leftover_is_removed_before_a_master_is_built`, `a_master_is_checked_against_its_sidecar_on_reuse`, and the unit tests `the_generator_sha_does_not_depend_on_line_endings`, `the_sidecar_round_trips_and_refuses_other_text`, `a_plain_and_a_mirrored_campaign_agree_on_a_few_nodes`, `a_master_is_generated_once_and_logged`. Under test the lock's staleness is 2 s and its beat 100 ms (a generation takes about 4 s, so a dead heartbeat fails the suite); in the product they are 30 s and 5 s.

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
| the lock of a key | `std` only: `OpenOptions::create_new`, `File::set_modified`, `rename`; no flock, no pid test, no dependency | |

No equivalent found, so written here: a seeded id stream (only `OsRng` in `src`), node builders (`leaf_node`, `dir_node`, `producer_header`: the tests' ones in `rdm-engine/tests/common` are not importable), a tree hash, the read-only pass and its inverse, and the lock of a key. **The engine exposes no byte hash** (`cache::digest` is `pub(crate)`, `rev::rev` hashes a decoded `Node`): see F4. No engine file was touched.

**The hash changed from the note.** `00-design.md` (sections 1, 5, 7) says `DefaultHasher` and `digest64`. The ruling replaced it: `master_hash` and `generator_sha` are **FNV-1a 64**, specified in the doc comment of `Fnv1a` (offset `0xcbf29ce484222325`, prime `0x100000001b3`, little-endian length prefix, `"{dir}/{name}"` and a zero byte before each file), checked against the published vectors (`fnv1a_matches_the_published_vectors`) and recomputed by an independent implementation in the tests. Unlike `DefaultHasher`, it does not depend on the toolchain.

## Deviations from the spec

- **Test sizes** (F2): aged 160, fresh 160 and fresh 1.6k, not aged 1.6k (which takes 267 s with the mirror). Every mutant of the gate changes the shape at 160 already.
- **Step 2 seen red against a stub**, not against the absent implementation: the scaffold had a stub `generate`, so the tests compile and fail on it.
- **Read-only before the rename** (stricter than the spec's "read-only afterwards"): the master never exists writable under its final name. `master_path` now ends in `-g{generator_sha}`.
- **The master directory layout** is `masters/n{nodes}-h{history}-s{seed}-g{sha}/{nodes,_amendments,_comments}` with no `.rdm`.

## Hygiene and clippy

- `uv run crates/rdm-bench/study/hygiene.py bench_generator --skip clippy`: ok (exit 0), at this commit.
- `cargo clippy -p rdm-bench --all-targets --locked -- -D warnings -A dead_code`, with and without `--features profile`: clean.
- **Known explained red:** without `-A dead_code`, clippy reports 21 dead-code errors in the bin (the master cluster: `SETTLE`, the lock and sidecar items, `make_read_only`, `make_writable`, `generate_master_in`, `generate_master` and the like) and 1 in the bin's test build (`generate_master`). There were 5 in round 1; the cluster grew with the lock and the sidecar, and every item is reached only through `generate_master`. The `generate` arm of `main.rs` still calls `generate`, not `generate_master`, and `main.rs` belongs to `bench_cells`. The gate clears when that arm is replaced (F3).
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
- **F6 (forwarded to `bench_cells`):** the run copy of a master must be made writable: `cp -p` keeps the 0444 and 0555 modes and the store's writes (lock, intent) fail on it, so the copy needs `make_writable` (the product helper of round 2; the change moves `ctime`, not `mtime`, which is what `is_racy` reads). A master is deleted the same way: `make_writable` first. The scratch masters of this step were removed with `chmod -R u+w`.
- **F7:** "about 176k" omits the comments; 208,000 is used and measured as 13N files.
- **F8 (a flaky guard, fixed in `cb6d61e`):** the watcher of `master_is_keyed_renamed_and_read_only` stopped as soon as the generator returned, and the rename and the return are microseconds apart, so a pass that was mid-way could miss the master (it did twice at `f90214e`, under the mutants of rows 8 and 18, with `None` where `(320, true)` was expected). It now reads the finish flag first and always makes one more pass; the table above was rerun in full on that fix.
- **F9 (mirror equivalence is bounded):** the `GenFs` mirror is guarded against nodes and amendments by the store failing, and against every altered write by the equality test; it is not guarded against its comment entries (the survivor), because nothing reads them. If a future generator call reads comments, that needs a guard.
- **F10:** the measuring programs (the strategy measurements of the note, the cost of the master steps) were throwaway programs in the scratchpad and are not in the diff.
- **F11 (the study's limits, from the verifier; D5 and D7):** the generated records are small and uniform, and the tree is the same for every seed. The average record is 479 bytes; status, actor and `op_id` are fixed-length strings; a comment hangs on its own node; there are no cross-links (`Reference.node_id` is always `None`); the tree is the same 20-ary breadth-first tree whatever the seed; and no subtree of 10 nodes exists (subtrees of that tree have 1, 21, 421, ... nodes), so a `delete_subtree` cell cannot use an existing one. Consequences: (a) the byte-proportional stages (P1 shares, P3 digest MB/s) are measured on 479-byte records and must be read per file, not extrapolated to larger records; (b) the reverse index is measured with parent and child links only, so its cost under a real density of cross-links is not measured; (c) **`seed` varies ids, names and text and not the structure, so it is not an independent replicate for any effect that depends on depth or fanout**: a limit of `seed` as the unit of replication, to be stated in the plan.
- **F12 (for `bench_cells`):** `matrix.rs:88` copies `master_path(&spec)` without generating, and `main.rs:93` passes `master_path(&spec)` to `cell.prepare`: both must call `generate_master` and use the path it returns, otherwise they read a master that is not there or, worse, one that was never checked against its sidecar.
- **F13:** `00-design.md` still says `DefaultHasher` in sections 1, 5 and 7; a one-line pointer to this report was added at its top.
