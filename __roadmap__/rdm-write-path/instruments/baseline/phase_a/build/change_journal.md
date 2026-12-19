# Change journal

**Goal**: `.rdm/journal` records every rdm write's files under the lock, so the next writer learns in O(c) what other writers changed.
**Pre-conditions**:
- [ ] `../findings_baseline.md` and `../concurrency_probe.md` are `done`
**Success Gates**:
- ⬜ [run] `cargo test --workspace --locked`, `cargo test --workspace --features rdm-engine/profile --locked` and `cargo +1.88 check --workspace --locked` pass
- ⬜ [run] `uv run crates/rdm-bench/study/hygiene.py change_journal --base feat/rdm-write-path` passes
- ⬜ [static] Every guard this leaf adds or strengthens was seen red against a named or injected bug; the leaf report's mutant table lists mutant, commit and failing test
- ⬜ [static] Deletion list (R01 §5): a `colgrep` search scoped to the worktree finds none of this leaf's deleted symbols on the named path; confirms marked `// confirm:` are culled; probe code is deleted and its answer recorded
- ⬜ [static] The leaf built only its rows of R01 §4; any other symbol is an entry of R01's deviation log, dated and agreed by the coordinator. The leaf report gives lines added and removed
- ⬜ [run] The guards of R01 §8.2 listed as unchanged pass unmodified
- ⬜ [run] `cargo test -p rdm-engine --test journal` passes: a round trip, and `Gap` on an overrun ring, a torn record, another layout and another magic, each seen red against its mutant
- ⬜ [run] A `Position` recorded before N appends, N below `JOURNAL_CAP`, yields exactly the tail of those N records; at `JOURNAL_CAP` + 1 it yields `Gap` (A1, R2 of R06); seen red against a mutant that wraps one record early
- ⬜ [static] `JOURNAL_CAP` is sized by R2's rule from `concurrency_probe`'s measurements (records per write, longest off-lock pass per host, λ = 30/s), 8192 unless they say otherwise; the leaf report shows the arithmetic
- ⬜ [static] Directory-stat probe answered on APFS (the Mac), ext4 (dlb2) and NTFS (bic-msi): does the stat of `nodes/` change on every create, rename-over and unlink inside it, including two changes within one timestamp tick? An OS that fails lists names on every write, recorded in the deviation log
**References**: [R01 §4.4, §3.3, W3](../../../../../../__reports__/rdm_write_path/01-design_write_path_v0.md) — the file layout, `since`, `append`, `position`, the error model; [R06 §5, §6, §10](../../../../../../__reports__/rdm_write_path/02-architecture_concurrency_model_v0.md) — R2 and the ring's size (amended 2026-12-20, A1); `crates/rdm-engine/src/journal.rs`, `crates/rdm-engine/src/layout.rs`

## Step 1: The directory-stat probe
**Goal**: W3's directory stats are known to hold, or not, on each OS before the design leans on them.
**Implementation Logic**:
A probe outside the suite (`probes/dir_stat/`), run on the three hosts: create, rename-over and unlink in a directory, singly and twice within one tick, and compare the directory's `FileStat` each time. Record the answers per OS; delete the code.
**Deliverables**: `__reports__/rdm_write_path/leaves/change_journal/probe_dir_stat.md`
**Consistency Checks**: `test ! -e probes/dir_stat` (expected: PASS)
**Commit**: `docs(reports): record the directory-stat probe on three filesystems`

## Step 2: The journal
**Goal**: `append` and `since` work on the file R01 §4.4 lays out.
**Implementation Logic**:
Header (magic, layout, `seq`, three `FileStat`s), then a ring of `JOURNAL_CAP` records of 96 B (`seq`, kind, name length, name, `FileStat`), sized by R2's rule (amended 2026-12-20: 8192 unless `concurrency_probe` measures otherwise). `position()` reads `seq` and the three directory stats without the lock, for a catch-up that runs off it. `append(&Plan, dir_stats)` writes one plan's files then the header with `pwrite`, no fsync. `since(seq)` returns `Changes` in O(c), or `Gap` when the ring overran, the magic or layout differs, or a record's `seq` does not match. Not wired into the store: `engine_write` calls it. The `journal.append` and `journal.catch_up` spans are placed here.
**Deliverables**: `crates/rdm-engine/src/journal.rs`: fns `open`, `append`, `since`, `position`, type `Position`, const `JOURNAL_CAP`; `crates/rdm-engine/tests/journal.rs`; `crates/rdm-engine/src/span_sites.rs`: `journal.append`, `journal.catch_up`
**Consistency Checks**: `cargo test -p rdm-engine --test journal --locked` (expected: PASS)
**Commit**: `feat(rdm-engine): add the change journal`

## Step 3: Leaf report
**Goal**: The coordinator has the leaf's record.
**Implementation Logic**:
No stage changes until `engine_write` wires the journal, so no per-leaf probe runs here; the journal's cost is measured there. Write the leaf report: rows built, mutant table, the probe's answers per OS, lines added and removed.
**Deliverables**: `__reports__/rdm_write_path/leaves/change_journal/report.md`
**Consistency Checks**: `uv run crates/rdm-bench/study/hygiene.py change_journal --base feat/rdm-write-path` (expected: PASS)
**Commit**: `docs(reports): record the change_journal leaf`
