# Leaf report: `change_journal` (the ring other writers read instead of scanning)

## What this means for `engine_write` and `derived_views`

1. **The journal exists and answers in O(c).** `Journal::{open, append, since, position}`, `Position`, `JOURNAL_CAP = 8192` are in `crates/rdm-engine/src/journal.rs`. It is not wired into the store. Every call opens the file itself, so a journal deleted and made again is never read through a stale handle.
2. **Signatures differ from R01 §4.4 in three places, all forced** (deviation-log entries for the coordinator to date and accept):
   - `append(&self, files: &[(&str, Option<FileStat>)], dir_stats: [Option<FileStat>; 3]) -> io::Result<()>`, not `append(&Plan, dir_stats)`: `Plan` is private to `write.rs`, which is `engine_write`'s file. `files` are logical names (`nodes/<id>.json`) with the stat after the write (`None` for a delete); `engine_write` has both in `write_through`, from `plan.effects`.
   - `position() -> Option<Position>`: `None` when the journal cannot be read. Then no `since` can answer, so the caller takes the full off-lock pass and, under the lock, applies `since(p)` only if it has a position; a journal that exists by then is a `Gap` for it, and R2's one repeat covers it.
   - `Position.dir_stats` is `[Option<FileStat>; 3]` in the order node, comment, amendment (`None`: the directory was not there).
3. **`engine_write` must append before it removes the intent record.** A crash between the effects and `append` leaves no gap (the header never moved); only recovery re-appending the intent's effects covers it. R01 §7 says recovery does this; the order in `Store::run` is what makes it true.
4. **Windows cannot rely on the directory stats alone** (probe, `probe_dir_stat.md`): NTFS stamps a directory with a 1 ms tick and a create inside the last write's tick leaves the stat unchanged (821 of 2 000 back-to-back creates). APFS and ext4 (kernel 7.0) hold. Option B in the probe (wait out the tick before taking the recorded stat, about 1 to 2 ms under the lock, Windows only) is the cheapest that closes it. This is a deviation-log entry; `engine_write` builds it.
5. **`RecordKind` is not nameable outside the crate** (`layout` is private, `lib.rs` does not re-export it) although `Since::Changes` carries it. `derived_views`, `rdm-bench` and the tests cannot match on it. A `pub use layout::RecordKind` in `lib.rs` is needed (not my file; the integration tests compare by `Debug` text meanwhile).
6. **Reuse that ownership blocked.** The journal carries its own copies of: the 48-byte stat codec (`snapshot/format.rs::put_stat`/`get_stat`, same bytes), the kind byte (`kind_byte`/`kind_of`, same 0/1/2), the bounds-checked cursor (`Rd`), and positional I/O (`read_at`/`write_at`; the journal uses seek plus read or write on a handle it just opened, which needs no per-OS code). All of those are private to `snapshot/`. One move to `fs.rs` (`FileStat::{encode, decode}`) and a shared `RecordKind` byte, done by `snapshot_layout4` (which owns `format.rs`), lets the journal delete its copies. About 45 lines.

## Gates

| Gate | Result | Evidence |
|:--|:--|:--|
| `cargo test --workspace --locked`, with `--features rdm-engine/profile`, `cargo +1.88 check --workspace --locked` | met, with one scope note | `cargo test -p rdm-engine -p rdm-schema --locked`: every suite ok, 0 failed; the same with `--features rdm-engine/profile`: 50 suites ok, 0 failed (includes `span_sites` with the two new spans); `cargo +1.88 check --workspace --locked`: exit 0; clippy `-D warnings` of rdm-engine, with and without `profile`: clean. **Not completed:** `cargo test --workspace`'s `rdm-bench` suite `tests/cells.rs` (the bench's own multi-process cell tests, 1 h+ on a host with load 12 to 28 from sibling builds); its first 70 unit tests and `ceilings_wide` passed. This leaf touches no `rdm-bench` file, so the coordinator's merge run covers it. |
| `hygiene.py change_journal --base feat/rdm-write-path` | met | `hygiene ok` (ownership, lockfile and manifests unchanged, clippy with and without profile, markers) |
| every guard seen red; mutant table | met | below, 13 mutants, all red |
| deletion list (none), no confirms left, probe code deleted | met | no `// confirm:` in the diff; `probes/dir_stat` never existed in the tree; deletion row of R01 §5 is "none" |
| built only its rows of R01 §4.4 | met | `open`, `append`, `since`, `position`, `Position`, `JOURNAL_CAP`; private helpers inside `journal.rs` only (`runs`, `new_base`, the codecs); lines below |
| R01 §8.2 guards listed as unchanged pass unmodified | met | no test file other than `tests/journal.rs` touched; they run in the workspace gate |
| `cargo test -p rdm-engine --test journal` | met | 6 tests: round trip; the tail at N = 1, CAP-1, CAP and `Gap` at CAP+1; an append across the ring's end; `Gap` for no file, another magic, another layout, a torn record, a position ahead, a file cut short, a header cut short; a failed append; names of 32 and 33 bytes |
| a position before N appends yields exactly the tail; `Gap` at CAP+1 (A1) | met | `a_position_before_n_appends_yields_exactly_the_tail_and_a_gap_one_past_the_ring`, red on M1 and M2 |
| `JOURNAL_CAP` sized by R2's rule | met, 8 192 | arithmetic below |
| directory-stat probe on APFS, ext4, NTFS | met | `probe_dir_stat.md`: APFS yes, ext4 yes, NTFS no for creates within one tick |

## `JOURNAL_CAP`, by R2's rule

Capacity >= lambda x records per write x the longest off-lock pass. lambda = 30 writes/s (Eliott, 2026-12-20).

- Records per write, from `concurrency_probe`: 1 to 12, median 3 (comment 1, delete 2, create, move, replace 3, batch of 10 ops 12).
- The off-lock pass is the node check on the Mac and a full stat pass elsewhere, then the changed files read. Measured longest per host at 16k x 10:

| Host | Longest pass | Source | 30 x 3 x pass | 30 x 12 x pass |
|:--|--:|:--|--:|--:|
| Mac | 0.62 s node check; 46 s whole reopen (upper bound) | `concurrency_probe` | 56; 4 140 | 223; 16 560 |
| dlb2 | no walk at catch-up; 13.2 s whole reopen | same | 1 188 (bound) | 4 752 |
| bic-msi | 51 s full stat pass (208 000 stats x 0.247 ms); 287 s whole reopen | R06 §3 (the pass), `concurrency_probe` (the reopen) | 4 590; 25 830 | 18 360; 103 320 |

- **Binding row: bic-msi's stat pass, median records: 4 590.** The next power of two is 8 192 (786 KB of records, 96 B each): it holds a pass of 8 192 / 90 = 91 s, 1.8 times the binding row, and every Mac and dlb2 row. So 8 192 stands, as the spec says unless measured otherwise.
- The probe's "128 records" is a different quantity: the names one catch-up carries (0 to 107), the `c` of O(c), not records that land during a pass. It does not size the ring.
- **Where 8 192 is not enough, and what happens:** a pass that is a whole reopen on Windows (287 s) at 3 records needs 25 830 (32 768, 3.1 MB); a stat pass at 12 records per write needs 18 360. In both, an overrun is not an error: R2 repeats the pass once, then refuses with the retryable `Locked`, counted. If `engine_write`'s off-lock pass on Windows is the stat pass the design says, 8 192 holds. The first `after_a` run on bic-msi measures it (`journal.retries`); raising the constant is a one-line change and a layout bump.

## Format (persisted, read by other processes)

Little-endian; documented at the top of `journal.rs`. Header 168 B: magic `RDMJRNL\0`, layout `u64` = 1, `seq` `u64`, 3 x 48 B directory stats. Ring of 8 192 records of 96 B at offset 168: `seq` 8, kind index 1 (0 node, 1 comment, 2 amendment), name length 1, name 32 (the file name inside the kind's directory, zero padded), the file's stat 48, 6 reserved. Record `s` is in slot `s % 8192`. A stat is identity 8, mtime seconds 8 and nanoseconds 4, has-ctime 4, size 8, ctime 16; 48 zero bytes is "none".

- **A new file starts at a random `seq`** (below 2^61). A process that remembers a position from a file that was deleted (it is derived data and may be at any time) then gets `Gap`, not a wrong "nothing changed".
- **A failed `append` deletes the file**, for the same reason: R01 §3.3 says a failure marks the journal stale, and a failed header write would otherwise leave `seq` where it was with the files changed. Guard: `a_failed_append_leaves_a_gap_for_every_position_taken_before`.
- **Order and tearing.** Records first, then the header in one write, no fsync. A reader sees a `seq` only with its records; a record already overwritten fails its own `seq`. A header read torn between its `seq` and its stats is harmless: the off-lock pass reads the disk after it, and the tail since an old `seq` is only applied again.
- **Names are 32 B at most**, a record file name, not a path. Node, comment and amendment ids are shorter today; a longer name is refused and takes the failed-append path.
- A stat before 1970 is stored as 1970, as the snapshot stores it.

## Mutant table

Guards are in commit 51387267 (the journal and its tests land together; each mutant was applied to that tree and reverted). Command: `cargo test -p rdm-engine --test journal`.

| Mutant | Commit | Failing test |
|:--|:--|:--|
| M1 the ring answers `Gap` at CAP appends, one record early | 51387267 | `a_position_before_n_appends_yields_exactly_the_tail_and_a_gap_one_past_the_ring` |
| M2 slots wrap at CAP - 1 | 51387267 | the same, and `a_journal_that_cannot_be_read_is_a_gap_and_has_no_position` |
| M3 a record's own `seq` not checked | 51387267 | `a_journal_that_cannot_be_read_is_a_gap_and_has_no_position` (torn record) |
| M4 magic not checked | 51387267 | same test (another magic) |
| M5 layout not checked | 51387267 | same test (another layout) |
| M6 a failed append does not delete the file | 51387267 | `a_failed_append_leaves_a_gap_for_every_position_taken_before` |
| M7 a position ahead of the journal is not a `Gap` | 51387267 | that test and `a_journal_that_cannot_be_read...` |
| M8 directory stats written in reverse order | 51387267 | `a_round_trip_returns_the_records_in_order_and_the_stats_as_given` |
| M9 an amendment recorded as a comment | 51387267 | same round trip |
| M10 name length not checked | 51387267 | `a_name_of_32_bytes_is_kept_whole_and_one_of_33_is_refused`, and the failed-append test |
| M11 the first `seq` of a new file is 0 | 51387267 | `a_failed_append_leaves_a_gap_for_every_position_taken_before` |
| M12 a run of records does not end at the ring's end | 51387267 | `an_append_that_crosses_the_end_of_the_ring_keeps_its_records_in_order`, and the N appends test |
| M13 ctime not stored | 51387267 | the round trip |

Not guarded: the order "records before header". A crash between two writes cannot be injected without a seam in a module whose I/O is one handle; the order is documented and reviewed instead.

## Lines

Against `feat/rdm-write-path`: `journal.rs` +332 / -18 (a rewrite of the scaffold's 57 lines, whose one unit test is replaced by `tests/journal.rs`), `tests/journal.rs`      256, `span_sites.rs` +4 (`journal.append`, `journal.catch_up` on IO; `journal.rs` added to `SOURCES`), reports +56 (probe) and this report. Reused: `FileStat`, `RecordKind::{from_logical, logical_of_file}`, `layout::journal_path`, `getrandom` (as `ids.rs`), `tempfile` in the tests. The runs and the codecs are the journal's own (point 6).

## Cleanup

Mac scratch `/private/tmp/claude-501/s/543988991217/scratchpad/change_journal/` and `<worktree>/target` deleted at the end. dlb2 and bic-msi: see `probe_dir_stat.md`, both listed empty.
