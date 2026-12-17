# Leaf report: watch_removals (rdm-write-path), second form: a one-time migration

So what: a handle stops listing a removed node on macOS, for new nodes (exclusive rename) and for legacy ones (migrated once by the first writer of the working directory). A read with nothing to do is back at its base cost (83 ns against 83 ns). The price is paid once per working directory by a writer: **about 60 s for a 16 000-node campaign with 10 amendments each (208 000 record files), of which about 4.5 s is the 16 000 nodes**; I recommend the coordinator decides whether comments and amendments (append-only, never unlinked by the engine) are worth the other 55 s. The leaf's own spec had a defect: FSEvents delivers nothing at all for the legacy unlink.

## Probe: what FSEvents delivers (macOS 26.x, APFS, `kFSEventStreamCreateFlagFileEvents`, raw flags from a C probe, code deleted)

| Step | Events delivered for the path |
|---|---|
| publish by `write tmp; link tmp final; rm tmp` | `final`: Created IsFile IsHardlink. `tmp`: Created Removed Modified IsFile IsHardlink. Parent of tmp: InodeMetaMod IsDir |
| publish by `write tmp; mv tmp final` | `final`: Renamed IsFile |
| **unlink of the hard-link-created name** | **nothing, for any path, not even the directory**; also when the stream was opened after the file existed, and after a `touch` of it (the touch gives InodeMetaMod IsFile IsHardlink; the unlink after it nothing) |
| unlink of the rename-created name | Removed IsFile |
| unlink of a plain-created name | Created Removed Modified IsFile |

Answer in two lines:
- The unlink of a name made by hard link is reported by FSEvents as no event at all, in any flag combination and on no path (the inode stays flagged IsHardlink for good).
- The unlink of a rename-created or plainly created name is reported with `Removed`.

The `Modify(Metadata)` on `nodes/` that the verifier saw did not reproduce for a bare unlink (the guard's run logged every event `classify` received: none under `nodes/`). So a `classify` that treats directory metadata as a gap cannot heal anything here, and it is rejected for a second reason: it would be wrong.

Second probe (the one the migration rests on), same setup: a hard-link-created name replaced by `cp` of its bytes to a staged file and `mv` over it, then unlinked. The replace gives `Renamed IsFile` (and a `Created Renamed IsFile IsHardlink` echo for the old inode), and **the unlink after it gives `Removed Renamed IsFile`**. An untouched legacy name unlinked in the same run gives nothing. So replace-by-rename of identical bytes makes a legacy node reportable.

## The fix

1. New nodes are published by an exclusive rename (`Fs::rename_new`: `renameatx_np(RENAME_EXCL)` on macOS, `renameat2(RENAME_NOREPLACE)` on Linux, through `rustix`, already a dependency). A name made that way is reported when it is unlinked. Windows and a volume without the flag (`Unsupported`) keep the hard-link path and its rename fallback. It never overwrites (`EEXIST` is `AlreadyExists`) and saves a syscall.
2. **Migration.** `layout::PUBLISH_FORM_MARKER_FILE` (`.rdm/publish-form.2`, one link of the layout version chain: a later form is another name). Every writer takes the lock through `Store::lock_migrated`: if the marker is absent (one `symlink_metadata`, outside `Fs` as the lock itself is), it lists the three record directories, and for each record file reads its bytes and republishes them by stage, sync, rename over its own name (a new inode, identical bytes), syncs each directory once, then writes the marker last. Crash: no marker, the next writer redoes it; every replace is atomic and of identical content, so a reader never sees a torn file. macOS only (every other OS reports each unlink; nothing to migrate there). Not on `publish_snapshot` (derived data, no record published; the bench's pure cells rely on that) and not on a reader.
3. Removed: the link-count machinery (`held`, `shrunk`, `checked`, strays, the three `fstat`, `Links`, `Open`). `cache.rs` and `watch/mod.rs` are byte for byte those of `feat/rdm-write-path`.

### Bound
A handle that only reads, opened before any writer migrated a legacy directory, still misses the removal of a legacy node on macOS until it is reopened or a writer has run (`read_verified` is exact). Readers never write. Written in `store.md` (notification section) and pinned by `a_reader_only_handle_misses_a_legacy_removal_until_a_writer_migrates`. The snapshot reader's watcher polls names only and has the same bound for legacy nodes.

### What escapes on a fallback-only volume
Where `rename_new` is `Unsupported` (Windows, and a volume that refuses `RENAME_EXCL`) a new node goes by hard link. Windows and Linux report every unlink, so nothing escapes there. On a macOS volume that refuses `RENAME_EXCL` (not seen: APFS and HFS+ have it) the nodes it creates keep the old loss, and the migration's replace-by-rename still heals the legacy ones.

### Rejected
`Gap` or `classify` on directory metadata (no event exists); per-read link counts (the first form of this leaf: 84 ns to 875 ns on a read with nothing to do, ruled too costly); `write_new(final)` with `O_EXCL` (a torn file under the final name); a migration that syncs each directory per file (the first form: two directory fsyncs per file).

## Guard and mutants

`tests/watch_removals.rs`:
- `a_removed_node_leaves_every_handle`, 9 rows (nodes published by hard link before the handle opened, by hard link after, by the engine; removed by another handle's `delete_subtree`, by `remove_file`, by a restore). The two legacy publishes open a writer, which migrates, before the removal. Red on the base (all 9 before the first fix; the 6 legacy rows without the migration).
- `a_reader_only_handle_misses_a_legacy_removal_until_a_writer_migrates`: the bound; also that a reader writes no marker.
- `the_first_writer_migrates_once_and_a_missing_marker_is_redone` (macOS): inode changes once, bytes equal, marker written, a second writer leaves it, a missing marker is redone.
- `a_notified_refresh_makes_no_node_check_beside_hard_linked_nodes` (kept): zero listings on notified reads.
- `a_read_with_no_change_makes_no_file_system_call`: through `CountingFs`, a read with nothing changed makes no `stat`, `list_dir` or `read`. (The removed `fstat` bypassed `Fs`, so the count could not have seen it; the bench cell is what measures that cost.)
- `publish::tests::create_never_replaces_a_name_that_is_taken`.

| Mutant | Failing test |
|---|---|
| migration skipped (`if true \|\| marker exists`) | 6 legacy rows of `a_removed_node_leaves_every_handle`, and `the_first_writer_migrates_once...` |
| `rename_new` replaces (flags empty) | `create_never_replaces_a_name_that_is_taken` |

Not re-run in this form: `publish_new` skipping `rename_new`. It passed the first form of the guard (the link count healed it). With the migration a hard-linked node is migrated by the next writer, so no row of this file is expected to catch it; the signature of a create in rdm-bench (`rename:1`, `hard_link:0`, `CREATE_EFFECT`) is what should. I did not run that mutant against the rdm-bench cells (about 2 minutes), so this is an expectation, not a result.

Confirms were not kept.

## Measurement (Mac, loaded, profile on, release, 3 runs per side, same masters)

Load average (1 min) 1.6 to 6.5 over the run, recorded and not waited out. Base is `feat/rdm-write-path` (cb1a1f0d), branch is this leaf, same masters (`n1600-h10`, `n16000-h10`, generated once, deleted after). Medians of per-run medians, 95 % bootstrap of the ratio of medians, arms resampled independently. Ratio above 1 is slower on the branch.

| Cell | size | base | branch | ratio [95 %] |
|---|---|---|---|---|
| warm_read_nochange | 1.6k | 62 ns | 83 ns | 1.33 [0.99, 1.98] (the timer ticks at 42 ns) |
| warm_read_nochange | 16k | 83 ns | 83 ns | 1.00 [0.51, 1.98] |
| warm_read_after_change | 1.6k | 75.3 ms | 75.9 ms | 1.01 [0.99, 1.01] |
| warm_read_after_change | 16k | 788.6 ms | 792.0 ms | 1.00 [1.00, 1.01] |
| write_create_process | 16k | 229.2 ms | 219.2 ms | 0.96 [0.95, 1.02] |

Migration cost at 16k x 10 on this Mac (APFS, loaded, a clone of the master, the first write of the directory): 208 000 record files in 57 s with no syncs and 64 s at the default `Fsync` tier (list 0.1 s, read 8.9 s, stage and rename 48 s: 0.27 ms a file, the same as a plain `python` replace loop). The 16 000 nodes alone are about 4.5 s. Once per working directory.

## Findings and deviations
- **rdm-bench write cells pay the migration in their untimed `prepare`**, because the masters carry no `.rdm/` and were generated by hard link: the 16k create cell took 433 s of wall clock (projected 32 s), each run migrating 208 000 files and then restoring them from the journal. The timed number is unaffected (above). To keep the campaign's bench time, the generator should forward `rename_new` in `GenFs` (so the master is of the current form) and the cells should start from a working copy that holds the marker. That is in `generator.rs` and `matrix.rs`, outside this leaf's ownership, and not done.
- Files outside the leaf's globs: `src/write.rs` (the migration), `src/layout.rs` (the marker), `src/fs.rs` and `src/fs/counting.rs` (`rename_new`, forwarded in `CountingFs`, counted as a `rename` and journaled like it), `crates/rdm-bench/src/cells/write.rs` (`CREATE_EFFECT` is one `rename` on macOS and Linux, the link form elsewhere), `__design__/rdm/store.md`.
- Spec defect: step 2 of the leaf assumed `classify` could map the events of a legacy hard-link name to the names they carry. There are none.
- `cargo test -p rdm-bench` keeps the known `the_dictionary_enumerates_every_path_and_ceiling_mode` failure of the integration order and nothing else.

## Last round (coordinator ruling)
- `.rdm/` is made in one place, `layout::make_rdm_dir`, called by `lock.rs` (it was a bare `create_dir` there; every other path under `.rdm/` is made after the lock). When it makes the directory it writes `.rdm/publish-form.2` at once, so a fresh clone, a new worktree or a bench copy without `.rdm/` never migrates. Only a `.rdm/` that existed without the marker is migrated. Bound (in `store.md`): an old engine's directory whose `.rdm/` was deleted by hand keeps its legacy names unhealed.
- The check is cached in the handle (`Store::publish_form_seen`): once seen or written, `lock_migrated` makes no stat.
- Masters: the generator and `restore` remove `.rdm/`, so a master and its clonefile copies carry none; no master needed a fix, none was regenerated. `prepare` of `write_create_process` at 16k: the cell's write phase took 53.6 s (3 runs, was 433 s with the migration, 55.6 s on the base).
- Mutants: marker not written at creation turns `a_directory_without_rdm_gets_the_marker_at_its_first_write_and_migrates_nothing` red (the first write then migrates, so it renames more); `publish_new` skipping `rename_new` turns the engine rows of `a_removed_node_leaves_every_handle` red.
