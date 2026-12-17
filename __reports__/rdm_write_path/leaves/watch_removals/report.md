# Leaf report: watch_removals (rdm-write-path)

So what: a handle on macOS now stops listing a node whose file was removed, whoever removed it, for nodes published by the new path and for nodes already on disk from the old one. The fix costs a read with nothing to do about 0.8 us more (84 ns to about 880 ns, three `fstat`), and no measured write or read-after-change cell moved beyond its 95 % interval. The leaf's own spec had a defect: it assumed FSEvents delivers something for the legacy unlink, and it delivers nothing at all.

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

## The fix

1. New nodes are published by an exclusive rename (`Fs::rename_new`: `renameatx_np(RENAME_EXCL)` on macOS, `renameat2(RENAME_NOREPLACE)` on Linux, through `rustix`, already a dependency of both). A name made that way is reported when it is unlinked. Windows, and a volume without the flag (`Unsupported`), keep the hard-link path and its rename fallback. Never overwrites: `EEXIST` is `AlreadyExists`, as the link was. It saves a syscall and the orphan a crash between link and unlink could leave.
2. Nodes already on disk by hard link cannot be reported by the OS. The handle sees them go through the link count of the record directory: on APFS and HFS+ a directory has one link per entry plus two. `Watch::checked` records, after each node check, how many entries the directory held beyond the cache's (strays, kept only when at least zero and the link count did not move during the check); `Watch::shrunk` asks, at each notified read, whether the directory now holds fewer entries than the cache plus strays. Only then the node check runs. A directory that holds more (a create in flight, which the OS does report) is no sign. The three directories are held open and asked by `fstat`. A volume whose link count is not entries plus two (exFAT, SMB) never raises it: strays come out negative, nothing is followed there.

Not added: any check on a write or on a notification that names a file. The node check runs only when the directory holds fewer files than the cache does, which only a removal the OS did not report (or one still in flight) causes.

### Rejected
- `Gap` on every directory metadata event: no such event is delivered for the unlink (probe), and it would put the node check on every write if it were.
- `classify` mapping events of legacy names to a check of the names they carry: the legacy unlink carries no event, so there is no name.
- Rewriting legacy nodes (rename over, to clear the hard-link flag): nobody rewrites them, and a read must not write.
- A node check every N ms or every read: the cost the read-path campaign removed.
- Directory mtime as the sign: it moves on every create too, so every write would run the check. The link count gives a direction (fewer than the cache) and an in-flight create does not raise it.
- `stat` by path for the three directories: 3.4 us per read at 16k, against 0.8 us by `fstat`. Measured, then replaced.
- Publishing by `write_new(final)` with `O_EXCL`: a reader would see a torn file under its final name.

## Guard and mutants

`tests/watch_removals.rs`:
- `a_removed_node_leaves_every_handle` (9 rows: published by hard link before the handle opened, by hard link after, by the engine's `create`, times removed by another handle's `delete_subtree`, by `std::fs::remove_file`, by a restore). Seen red on the base on macOS, all nine rows: `still lists nodes [30, 31, 32]` for each. The record directories are made before the handle opens, so a directory appearing (a gap) cannot make the handle look by itself. Waits on `await_delivery`, no sleep.
- `a_notified_refresh_makes_no_node_check_beside_hard_linked_nodes`: an edit, a create by another handle, a removal the OS reports and the handle's own create each read with zero listings, beside hard-linked nodes.
- `publish::tests::create_never_replaces_a_name_that_is_taken`: the exclusivity of the new publish, with no staged file left.

| Mutant | Failing test |
|---|---|
| base (no fix) | `a_removed_node_leaves_every_handle`, all 9 rows |
| `shrunk` always false | `a_removed_node_leaves_every_handle`, the 6 hard-link rows |
| `shrunk` with `<=` (a check on every read) | `a_notified_refresh_makes_no_node_check...` |
| `publish_new` skips `rename_new` (links again) | `a_notified_refresh_makes_no_node_check...` (the engine-made node's removal then comes silent, and the link count has to find it) |
| `rename_new` replaces (flags empty) | `create_never_replaces_a_name_that_is_taken` |

Confirms were not kept.

## Measurement (Mac, loaded, profile on, n = 6 runs per side, 1.6k and 16k x 10)

Load average (1 min) is a covariate and was not waited out: base 5 to 25, branch 10 to 28 (the branch side ran at the higher load more often; see the last paragraph). Base is `1594ec0e`, branch is this head, same release profile binary, same masters (generated once, `n1600-h10`, `n16000-h10`, deleted after). `gain_table --per-stage` does not exist on this base and `gain_table` needs manifests, so this is medians of the per-run medians with a 95 % bootstrap interval of the ratio of medians (arms resampled independently, 20 000 draws), `rdm-bench matrix --host mac --runs 3`, two rounds in alternating order. Ratio above 1 is slower on the branch.

| Cell | size | base median | branch median | ratio [95 %] |
|---|---|---|---|---|
| warm_read_after_change | 1.6k | 81.9 ms | 95.4 ms (one slow run 478 ms at load 51) | 1.17 [0.96, 3.99] |
| warm_read_after_change | 16k | 1172 ms | 941 ms | 0.80 [0.29, 2.04] |
| warm_read_nochange | 1.6k | 84 ns | 875 ns | 10.5 [10.0, 15.6] |
| warm_read_nochange | 16k | 84 ns | 875 ns | 10.5 [10.3, 10.5] |
| write_create_process | 1.6k | 26.4 ms | 25.5 ms | 0.97 [0.22, 1.14] |
| write_replace_process | 1.6k | 33.2 ms | 24.2 ms | 0.73 [0.14, 1.04] |
| write_move_process | 1.6k | 28.8 ms | 24.0 ms | 0.83 [0.63, 1.13] |
| write_comment_process | 1.6k | 25.6 ms | 18.1 ms | 0.71 [0.28, 1.05] |
| write_delete_subtree_10_process | 1.6k | 32.0 ms | 24.8 ms | 0.78 [0.18, 1.05] |
| write_batch_10_process | 1.6k | 60.8 ms | 60.5 ms | 1.00 [0.90, 1.33] |
| write_create_process | 16k | 236.6 ms (n = 12) | 254.9 ms (n = 12) | 1.08 [0.97, 1.20] |
| write_replace_process | 16k | 233.8 ms (n = 12) | 242.2 ms (n = 12) | 1.04 [0.93, 1.09] |
| write_replace_fsync | 16k | 235.9 ms (n = 12) | 253.9 ms (n = 12) | 1.08 [0.98, 1.61] |
| write_move_process | 16k | 277.8 ms | 245.8 ms | 0.89 [0.75, 1.91] |
| write_comment_process | 16k | 181.7 ms | 187.4 ms | 1.03 [0.77, 1.87] |
| write_delete_subtree_10_process | 16k | 261.2 ms | 307.7 ms | 1.18 [0.88, 2.38] |
| write_batch_10_process | 16k | 724.6 ms | 866.8 ms | 1.20 [0.88, 1.62] |

The other write cells (fsync twins, 1.6k and 16k) are in the same range; every interval holds 1. No cell regressed beyond its interval. Two readings to hold:
- The 16k create, replace and delete cells read 4 to 18 % slower on the branch in the median at a higher load, inside the intervals. `write_replace` runs no code this leaf changed (it is a `put`) and reads +4 % in the same data, so that is the noise floor of this host under load, not the fix. The first pass at 16k (n = 6) had the lower bound of create at 1.01 and replace_fsync at 1.02; a third round in alternating order (n = 12) brought both back to 0.97 and 0.98. It is a measurement under load, not a proof of equal: the per-stage view `gain_table --per-stage` was meant for does not exist here.
- `warm_read_nochange` is the one cost the fix adds, and it is measured: 84 ns to 875 ns, three `fstat` of directory handles. By path (`stat`) it was 3.4 us. A read with a change, or one that follows an engine write, costs milliseconds and does not see it. Two of three directories could go (comments and amendments) for about 0.55 us if the campaign owner accepts their silent removal: one line in `Open::of` and `Links::of`.

The bench's `CountingFs` does not forward `Fs::rename_new`, so it falls back to the hard-link path (a default `Unsupported`), and its signatures hold. The branch numbers above were measured with an uncommitted local patch to `CountingFs` that forwards it (counted as one link and one unlink, so the signature holds), reverted before commit. The coordinator should add the forward, journaled like `rename`, and update `CREATE_EFFECT` (`hard_link: 1, remove_file: 1`) in `crates/rdm-bench/src/cells/write.rs` to one `rename` where the platform has it.

## Gaps, deviations and findings
- `cache.rs` (not in the leaf's globs): `revalidate_notified` takes one more branch (`else if self.shrunk()` runs the node check), `walk` records `watch.checked(...)` after a successful pass, and two small helpers `held` and `shrunk` (29 lines). Needed because only the cache knows how many entries it holds. The oracles leaf adds visit-counter call sites in the same file; the hunks do not overlap.
- `fs.rs` (not in the leaf's globs): `Fs::rename_new` with a default of `Unsupported`, the `RealFs` override for macOS and Linux and the `RecordingFs` forward (recorded as a `Rename`, as the target was free). A new method on the public trait was the only way to publish by an exclusive rename and keep the recording and crash tests seeing the effect. Implementors that do not forward it (`CountingFs`, the test hooked fs) publish by hard link as before.
- `hygiene.py watch_removals` fails ownership on those two files and nothing else.
- Spec defect: step 2 assumes `classify` can map the events of a legacy hard-link name to the names they carry. There are none. The heal is the link count.
- Not fixed: the snapshot reader's watcher polls names only, so a legacy hard-link node removed behind a `SnapshotReader` is still not seen there (the new publish is). It has no entry count to compare.
- A silent removal hidden by an unreported create of the same count in the same window is not seen until the next node check. A volume whose link count is not entries plus two keeps the old behaviour for legacy files.
- No master existed on this machine (the read-path ones were deleted at merge): `n1600-h10` and `n16000-h10` were generated once into a scratch home and deleted with it.
