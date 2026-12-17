# Watcher sees every node removal

**Goal**: A long-lived handle on macOS stops listing a node once its file is removed, whoever removed it, and the fix keeps a write and a notified refresh at the cost of what changed.
**Pre-conditions**:
- [ ] `scaffold` merged
**Success Gates**:
- ⬜ guard `a_removed_node_leaves_every_handle` passes on the three OS and was seen red on the base on macOS: a handle opened before the removal stops listing nodes removed by another handle's `delete_subtree`, by `std::fs::remove_file`, and by a restore, for nodes published by today's hard-link path and by the fixed path
- ⬜ nodes already on disk, published by the hard-link path before the fix, heal too (no campaign rewrite needed)
- ⬜ no per-write or per-notification whole-campaign node check is added: the Mac read-after-change and write cells at 1.6k and 16k × 10 do not regress beyond their 95 % intervals against the base (`gain_table.py --per-stage`)
- ⬜ the FSEvents probe is recorded in the leaf report (raw event flags delivered for the unlink of a hard-link-created name and of a rename-created name) and its code deleted
- ⬜ `cargo test --workspace --locked`, clippy `-D warnings`, `cargo +1.88 check`, `hygiene.py watch_removals --base feat/rdm-write-path`
**References**: [verifier report on bench_cells](../../../__reports__/rdm_write_path/leaves/watch_removals/00-defect.md) — the reproduction; `crates/rdm-engine/src/watch/macos.rs` `classify`; `crates/rdm-engine/src/publish.rs` `create`, `link_or_rename`; `crates/rdm-engine/src/cache.rs` `revalidate_notified`

## Step 1: Probe and guard
**Goal**: Know which events FSEvents delivers for each removal, and see the guard red.
**Implementation Logic**:
The bench_cells verifier found that FSEvents delivers no `Remove` for a node file created by `write tmp; hard_link(tmp, final); remove_file(tmp)`, while `classify` drops the `Modify(Metadata)` it does deliver on the record directory, and the poll reports `lost=false`, so the node check never runs. Probe the raw flags (`ItemRemoved`, `ItemIsHardlink`, the path they carry) for both publish forms, then write the guard through the public handle API on a real filesystem.
**Deliverables**: `crates/rdm-engine/tests/watch_removals.rs`: test `a_removed_node_leaves_every_handle`; probe answer in `__reports__/rdm_write_path/leaves/watch_removals/report.md`
**Consistency Checks**: `cargo test -p rdm-engine --test watch_removals --locked` (expected: FAIL on macOS at the base)
**Commit**: `test(rdm-engine): guard that a handle stops listing a removed node`

## Step 2: The fix
**Goal**: Every removal reaches the handle at the cost of the files it names.
**Implementation Logic**:
Choose from the probe. Candidates: publish a new node by an exclusive rename (`renamex_np(RENAME_EXCL)` on macOS, `renameat2(RENAME_NOREPLACE)` on Linux, the existing path on Windows) so its later unlink is reported, together with a `classify` that maps the events delivered for legacy hard-link-published names to a check of the names they carry, never to a whole-campaign check. A `Gap` on every directory metadata event is rejected unless the probe shows those events are rare: it would put the node check back on every write. Record the choice and the rejected options in the report.
**Deliverables**: `crates/rdm-engine/src/watch/macos.rs` `classify`; `crates/rdm-engine/src/publish.rs` `create`
**Consistency Checks**: `cargo test --workspace --locked` (expected: PASS)
**Commit**: `fix(rdm-engine): see the removal of a node published by hard link`
