# store_b_notifications: design note (option B, ask the OS what changed, option A as the fallback)

**What this means for the next step.** B is worth building: a read with no event costs two `stat` calls of the git stamp and
two atomic loads, about 6 us on the Mac, 2.4 us on Linux and 0.36 ms on Windows at 16 000 nodes with 10x history (derived,
section 3), against A's 154 ms, 119 ms and 488 ms. It fills one arm of the `match` in `Store::refresh`, reuses A's check
unchanged as its fallback, and adds one module. Three things need Eliott before code, and the third is new:

1. **Linux (steering question 2 of report 07):** take (a), watch the record directories and re-check after one appears. Cost
   and evidence in section 5.
2. **Windows and the crate:** take `notify` on Mac and Linux plus our own `ReadDirectoryChangesW` on Windows. It is the only
   candidate that sees an overflow, and the only one that gives Windows a read of about 0.4 ms instead of 488 ms. The price is
   about 300 lines of `unsafe` and a second code path to test. Section 6.
3. **Freshness (not asked, found while designing):** a notification arrives *after* the write. No probe measured how long
   after. With a callback backend (`notify`) a read made right after an external write can miss it, so I10 ("a cached read
   equals a cold read at that moment") would hold only up to the delivery latency. Section 4.6 gives the three ways out. This
   one decides whether the Mac, and Linux if it keeps `notify`, need a barrier or a ruling.

Figures marked *derived* are computed from the ceilings and A's report; nothing here is a new measurement. Sources:
`leaves/store_a_check/01-report.md`, `leaves/ceilings_redesign/01-report.md`, `leaves/probe_notifications/01-report.md`,
`leaves/probe_notifications_linux_fix/01-report.md`, report 07 sections 5, 6, 10.

## 1. What is reused

colgrep note: the colgrep index of this repository was built on the main checkout before option A merged. It finds
`Entries.revalidate` (old line numbers) but not `revalidate_nodes`, `GitStamp` or `Check`. Those were read in this worktree
(`crates/rdm-engine/src/`), and the names below are what a reader should search for.

| Need | Existing thing | How B uses it |
|:--|:--|:--|
| A's check, whole | `Entries::revalidate_nodes` (`cache.rs`): git stamp, then `verify_all` if pending, else `walk([Listing, Name, Name])` | B's fallback, called as it is, for every loss gap (section 4) |
| A's walk without the guard | `Entries::walk` with `Check::{Stat, Listing, Name}`; `sync_kind`; `load_file` | the fallback of a stamp move with a healthy watcher (section 4.2); `load_file` also reads the changed paths |
| A's full verification | `Entries::verify_all`, field `verify_pending` | B sets `verify_pending` when a stamp move meets a loss gap, so `revalidate_nodes` verifies; no change to A's code |
| Rereading named files | `Entries::reread_nodes(fs, root, ids)` (`cache.rs`): `load_file` with `force`, drops a file that is gone | generalised from the node table to the three tables, and taken by file name instead of by node id; its body is unchanged |
| The git stamp | `GitStamp::find`, `GitStamp::moved` (`gitstamp.rs`), armed by `Entries::watch_git` before the first walk | B keeps it, read on every read |
| The fork | `ReadPath`, `ReadPath::ALL`, `name`, `from_name`, the `match` in `Store::refresh` (`store.rs`) | one variant `Notify`, named `notify`, and one arm |
| The only handle | `CachedCampaign`: `read(&mut self)`, `Store`, `Entries` | the handle already serialises readers, so the reader side needs no atomics of its own; its drop drops `Entries`, which owns the watcher |
| Rebuild after change | `Entries::generation`, `is_stale`, `Store::rebuild_if_stale` | unchanged: a reread that changed an entry bumps the generation |
| Layout | `RecordKind::{dir_path, from_dir, from_logical, file_name}` (`layout.rs`): three flat directories of `<id>.json` under the root | the watcher's scope (section 2) |
| Which files matter | `NodeId::is_valid`, `CommentId::is_valid`, `AmendmentId::is_valid` through `Dir.keep` | an event for a name the directory does not keep is dropped |
| Existing OS bindings | `windows-sys` 0.61 in `crates/rdm-bench/Cargo.toml` (`Win32_Foundation`, `Win32_System_LibraryLoader`, `Win32_System_ProcessStatus`, `Win32_System_Threading`), used in `matrix.rs` and `cells/ceilings.rs`; `rustix` 1.1.6 in the lock, a `rdm-engine` dependency on macOS only today, with an `fs::inotify` module (the Linux pull form adds a Linux line for the same package) | Windows candidate 2 and the Linux pull form (section 4.6). `rdm-engine` has no `windows-sys` line today: it is a new dependency line of the same version, not a new package |
| Test helpers | `tests/cache.rs` loops `for &p in ReadPath::ALL`; `tests/check_nodes.rs`; `git(dir, args)` in `tests/common/campaign.rs` | the oracle picks B up by `ALL`; the git burst rows reuse `git` |
| The probes' cases | `probes/notifications` (history), `leaves/probe_notifications*` | the cases the oracle must reproduce: checkout burst into new directories, flood, overflow |

No existing engine code watches the file system; `store.md` §Cache says "`notify` is not adopted in M1". B replaces that
paragraph in step 2.

## 2. The data layout and the hot path

**Scope of the watch: the layout is flat, so the watch is flat.** A campaign is three directories (`nodes/`, `_comments/`,
`_amendments/`) of files under a root, and the store's scratch in `.rdm/`. The watcher watches the root and the three record
directories, each non-recursively. This is the whole answer to "new directories" on Linux: the only directories that can
appear are the record directories, and the root watch reports them. Events under `.rdm/` (the writer's temp files) are not
watched on Linux and Windows. On macOS the stream is per tree, so they arrive and the handler drops them by parent.

```
Shared (Arc, one per handle)                        written by the backend, read by the reader
  seq:     AtomicU64        bumped (Release) after every insert into pending, and on a gap
  gap:     AtomicU8         bits: OVERFLOW | BURST | ERROR | DIR ; START is the reader's own state
  pending: Mutex<HashSet<(RecordKind, String)>>    file names reported since the reader last took the set
Watch (inside Entries, field `watch: Option<Watch>`, owned by the handle)
  shared:  Arc<Shared>
  seen:    u64              the seq the reader has accounted for; reader-only, no atomic
  backend: Backend         notify watcher (Mac, Linux) | own ReadDirectoryChangesW (Windows, candidate 2)
```

**What one read does when no event arrived** (`Entries::revalidate_notified`):

1. `GitStamp::moved()`: two `stat` calls (none when the campaign is in no repository).
2. `gap.load(Acquire)` and `seq.load(Acquire)`; both unchanged.
3. Return. `rebuild_if_stale` sees `generation == built` and does nothing.

No lock, no allocation, no directory call. The mutex is taken only by the backend when it inserts, and by the reader after
`seq` moved, to swap the set out (`mem::take`). Nothing on the hot path waits for the backend thread.

**What a read does when events arrived** (`seq != seen`): snapshot `s = seq`, take the set, `load_file` with `force` for each
name (a new name is read, a changed one is read, a gone one is dropped), bump the generation if anything changed,
`seen = s`. Events that land during the pass have `seq > s` and are handled by the next read, so none is lost and a
repeated one costs one `stat`. A write's own events come back this way: the entries it wrote through are racy or equal, so
they cost a `stat` each and no decode.

**The slot B fills.** `ReadPath::Notify` in the `match` of `Store::refresh`:
`ReadPath::Notify => self.entries.revalidate_notified(&*self.options.fs, &self.root)?`. `ALL`, `name` and `from_name` get the
variant. `Store::open` arms the watcher next to `watch_git`, before the first walk. A and `Full` are untouched, and so is the
fork's single place.

**Expected cost of the no-event read at 16 000 x 10x (derived).** The floor is `ceiling_read_unchecked`: 0.323 ns (Mac),
0.418 ns (dlb2), 0.965 ns (bic-msi). B adds the two stamp stats. A `stat` costs, from `ceiling_list_stat_nodes` over 16 000
files: Mac 46.4 ms / 16 000 = 2.9 us, dlb2 19.0 ms / 16 000 = 1.2 us, bic-msi 2 866 ms / 16 000 = 179 us.

| Host | A's warm read (measured) | B, no event (derived) | Gain over A | Gain over today's full read |
|:--|--:|--:|--:|--:|
| Mac | 153.9 ms | about 6 us | about 26 000x | about 140 000x (858 ms) |
| Linux (dlb2) | 119.1 ms | about 2.4 us | about 50 000x | about 260 000x (634 ms) |
| Windows (bic-msi), candidate 2 | 488.3 ms | about 0.36 ms | about 1 360x | about 119 000x (42.9 s, not a same-session pair) |
| Windows, candidate 1 (B off) | 488.3 ms | 488.3 ms | 1x | about 88x |
| Any host outside a git repository | | about 1 ns | | |

The Windows figure is an upper bound: HEAD and index are two files, not 16 000 in a directory of 208 000 names, so their
`stat` is probably cheaper than 179 us; I did not measure it and do not claim it. It does not scale with the campaign, which
is the flat-cost line that report 07 section 6 says only B can reach on Windows. A read after a change is not B's gain: it is
bound by the rebuild (767 ms of 980 ms on the Mac, A's report section 1), and stays so.

## 3. The watcher's lifetime

- **The handle owns it.** `Watch` is a field of `Entries`, which is a field of `Store`, which is the only field of
  `CachedCampaign`. Dropping the handle drops the watcher. Nothing is global, and no thread is detached from it.
- **Which thread.** For `notify` (Mac, Linux) the crate's own backend thread (the inotify loop; the FSEvents run loop) runs our
  callback. We start no thread of our own. The callback holds an `Arc<Shared>`. `notify`'s `Drop` for the inotify watcher sends
  `Shutdown` and wakes the loop, and does not join (read in `notify-8.2.2/src/inotify.rs`; it `unwrap`s the send, so a loop
  that already died would panic in the drop, which the step-2 test must exercise). So "stopped" means the thread ends soon
  after, and the closure, with its `Arc`, is dropped. The step-2 test observes that rather than assuming it: it keeps a
  `Weak<Shared>`, drops the handle, and waits (bounded) for `upgrade()` to fail; it is seen red by leaking the watcher with
  `mem::forget`. For Windows candidate 2 the form in section 6 has no thread: the reader polls, and `Drop` cancels the
  outstanding reads and waits for them before the buffers are freed.
- **How events reach `refresh` without a lock.** Through `Shared`: the callback inserts under the mutex and then bumps `seq`;
  the reader's hot path reads only atomics (section 2). The mutex is taken by the reader only after `seq` moved.
- **Start.** The watcher is armed before the first walk, and `seen` is the `seq` snapshot taken before that walk, so a change
  between arming and the walk is covered twice, never zero times.
- **Stop on error.** A backend that cannot start (inotify instance or watch limit, no access) leaves the handle with no
  watcher: the arm of the `match` then calls A's `revalidate_nodes` on every read, and the read is as exact as A. A watcher
  that dies later is the error gap (section 4).
- **One per handle.** Each handle costs one inotify instance on Linux (`max_user_instances` was 128 on dlb2) and four watches
  (`max_user_watches` 65 536). Sharing one watcher between handles is the snapshot option's problem (E), not B's.

## 4. What a gap is

A **gap** is any reason the set of reported paths may not be the set of changed paths. Each one falls back to A's check.
The flag is cleared **before** the fallback runs, so an event or a gap that lands during it is seen by the next read; a
fallback that fails leaves the gap set. The same order as the git stamp's in `verify_all`.

| Gap | What raises it | What the read does |
|:--|:--|:--|
| Overflow | `Event::need_rescan()` (the `Flag::Rescan` of FSEvents `MustScanSubDirs` and inotify `IN_Q_OVERFLOW`); on Windows a zero-length completion or `ERROR_NOTIFY_ENUM_DIR` (section 6) | A's check |
| Burst | more than `BURST` distinct names in `pending` between two reads; the callback sets the bit and drops the set, so memory is bounded | A's check |
| Start | the watcher is not armed yet, or it failed to arm: `Watch` is absent or `down` | A's check, with an attempt to arm again first |
| Error | the callback receives `Err(_)`; a watched directory is removed (`IN_IGNORED`, a remove event for it) | re-arm the four paths, then A's check; a re-arm that fails keeps the gap |
| Directory | the root watch reports a create, remove or rename of a record directory | re-arm the four paths (a no-op where already watched), then A's check. This is Linux option (a): section 5 |
| Git stamp | `GitStamp::moved()` | see 4.2 |

**4.1 Burst.** `BURST` is a constant, not a setting, chosen where rereading the names costs about what A's check costs. A
reread is a `stat` plus a decode for a changed file. The `stat` alone is 1.2 to 2.9 us on Unix and 179 us on Windows, so the
break-even by `stat` is about 100 000 names on Linux and 2 700 on Windows (488 ms / 179 us); the decode makes the real number
lower. I set no figure here: step 3 measures a read after k changed names and sets the constant from it (the gate
"fallback's cost is measured: a read after a burst" also lives there). A first value for step 2 to start from is 2 048.

**4.2 How B composes with A's git stamp and history-name guard.**
- A's guard exists because A trusts history files by name and cannot see a same-name rewrite. B hears a rewrite as a
  modify event, so with a healthy watcher the guard's job is done by the events. The stamp is still read, because a stamp move
  is the signal that a bulk operation ran, which is when a missed event is likeliest.
- **A stamp move with a healthy watcher** (no loss gap since the last read): A's walk, `walk([Listing, Name, Name])`, once.
  It does not run `verify_all`. The reason is a number: `verify_all` is today's full check, 600 ms on Linux, 0.95 to 1.08 s on
  the Mac and 42.9 s on Windows at 16 000 x 10x (A's report section 3.1; the Windows figure from `run_bicmsi`), and every
  `git add` and `git commit` moves the stamp. With it B would cost A's price at every move, and on Windows 43 s.
- **A stamp move together with a loss gap** (overflow, burst, start, error, directory): B sets `verify_pending` and calls
  `revalidate_nodes`, which verifies in full. Events were lost and a bulk operation ran: this is the case the guard was made
  for.
- **No stamp** (no repository, or created after open): as A, `read_verified` is the verified read. `read_verified` is
  unchanged and always verifies.
- **What this costs in exactness, plainly.** A history file rewritten under its name by git, whose modify event is lost
  without any gap (no overflow, no error) and without a burst, is seen by B only at `read_verified`. A would have verified it
  at the stamp move. The residual rests on the backend never losing an event silently. That is what the Linux probe shows is
  true with option (a) (0 of 170 100 missed) and what the Windows probe shows is false for `notify` (silent overflow), which is
  why Windows needs a backend that sees overflow. If Eliott prefers A's full guard kept at every stamp move, the price is the
  `verify_all` figures above per move; it is one line to switch and the step-3 matrix can measure both.

**4.3 Windows overflow.** Section 6.

**4.4 What a gap costs.** A's check at 16 000 x 10x: 154 ms (Mac), 119 ms (Linux), 488 ms (Windows). With a stamp move and a
loss gap together, the `verify_all` figures of 4.2. Step 3 measures "a read after a burst" per host; this note does not
predict it beyond A's numbers plus the rereads before the burst limit.

**4.5 What B does not change.** `read_verified`, the write path, the lock, `Full` and `CheckNodes`.

**4.6 The freshness hazard.** All three OS deliver an event *after* the change: the kernel queues it with the operation, a
backend thread reads it, a callback runs. A read that starts between the write's return and the callback sees the old state.
The probes counted whether every path was eventually reported; none timed the gap from the write to the event. Options:

| Option | Exact at read time? | Cost | Notes |
|:--|:--|:--|:--|
| Pull the events at the read (Linux: read the inotify fd without blocking, with `rustix::fs::inotify`, already in the lock; Windows: test the outstanding overlapped reads with a no-wait `GetOverlappedResult`) | yes: the kernel queues the event with the operation, so a drain at the read has it | one `read` call (about a `stat`) on Linux; four completion checks on Windows | no thread, no mutex, no `Shared`; the reader owns the backend. About 80 lines for Linux over what `notify` needs |
| A sync cookie (Watchman's method: create a file in a watched directory and wait to see its event, which proves every earlier event arrived) | yes | a create and a remove per read plus a wait; unmeasured | writes into the campaign on a read; fails on a read-only mount (falls to A) |
| Accept the window: a read is exact up to the delivery latency | no | none | a ruling: I10 for external changes becomes "within the delivery latency"; an I10 oracle row that writes with another process and reads at once can flake |

**Recommendation:** Windows is pull (it is our own code either way, and it costs nothing extra). Linux keeps `notify` for
now and the first act of step 2 is a small probe of the delivery latency on the Mac and Linux; if a read can beat the
callback, Linux moves to the pull form. macOS has only the callback form here; for it the choice is the cookie or the ruling,
and Eliott's. I did not find a way to flush an FSEvents stream through `notify`'s API and I do not claim there is none.

**4.7 Measured on the Mac (coordinator, 2026-12-10 09:09 JST, one run, load average 1.7).** A scratch probe on `notify`
8.2.2, which opens FSEvents with latency 0.0 and `NoDefer` (`fsevent.rs`, line 290), wrote 300 new files and then rewrote
300 files under their names, each 5 ms apart, and timed the event from the write's return:

| Case | Read at the write's return missed it | Missed 1 ms later | Never arrived (2 s) | Latency p50 / p90 / p99 / max |
|:--|--:|--:|--:|:--|
| Create | 300 of 300 | 299 of 300 | 0 | 11.2 / 11.3 / 11.4 / 11.5 ms |
| Rewrite under the same name | 300 of 300 | 298 of 300 | 0 | 11.2 / 11.3 / 11.4 / 11.5 ms |

So on macOS the hazard is not a corner case: a read made within about 11 ms of an external write misses it every time.
The narrow spread suggests a fixed delivery interval in `fseventsd`, which one run does not establish. What it means for the
three ways out: the ruling would read "exact up to about 11 ms after the write"; a barrier that waits for its own event
costs about that interval per read, so about 11 ms against A's 154 ms (about 14x, not 26 000x); keeping macOS on A costs
154 ms. Linux and Windows are not affected if they read their events at the read (the pull form). The probe source was
scratch and is deleted; step 2's oracle row "external write, then read at once" is the durable check.

## 5. Linux, for question 2

Option (a) "watch each new directory, then list it once" sits in this design as the **Directory gap**: the root watch
reports a record directory that appeared or disappeared, the reader re-arms the watches (idempotent), and runs A's check,
which lists it. Order matters and is the probe's: watch first, then list, so a file written before the watch is in the
listing and a file written after is an event. In a flat layout "each new directory" is at most three directories, so (a)
costs no per-directory bookkeeping. The probe's own fix walked each of about 500 new directories; here it is one A check.

| Option | Cost per read, no event (derived) | Cost when it fires | Exact? | Evidence |
|:--|:--|:--|:--|:--|
| (a) watch the new directory, then list it | 2.4 us | one A check, 119 ms, when a record directory appears or disappears (first comment or amendment of a campaign, a branch switch) | yes if the probe holds for this shape | `probe_notifications_linux_fix`: 0 of 170 100 missed over 30 repeats with the fix; the same session without it lost files in 27 of 30 repeats; no overflow or error flag in any of 60 runs |
| (b) A on every read | 119 ms | none | yes | A's report: 5.3x over today's full read. It is the merged `CheckNodes`; no code. B would not exist on Linux |
| (c) A after a burst and on an interval T | 2.4 us plus 119 ms / (reads per T): about 2 ms at one read a second with T = 60 s; about 7 us at 300 reads a second | 119 ms every T, and a stale window of up to T for a missed event | no: it sets a stale window by design | none: the interval is a number nobody measured; and an I10 oracle row cannot pass with a window |

**Recommendation: (a).** It is the only option that is both exact and keeps B's floor on Linux, and its evidence is the only
direct measurement of the loss it prevents. Three limits, stated: the probe's tree was recursive and `git checkout` into
about 500 new directories, not this flat shape, so the *mechanism* is proven and the *layout* is a subset of it, and the
oracle's "git checkout burst into new directories" row is the proof for this layout; Linux `IN_Q_OVERFLOW` (16 384 queued
events on dlb2) never fired in 54 + 60 repeats, so the overflow arm is covered by an injected gap in tests and by one flood
row on dlb2 in step 3, not by history; and a non-git actor that creates a record directory is covered by the same rule, and
a git actor is covered twice (the stamp moves too). If the oracle sees one miss on Linux, B ships off on Linux, which is
(b) with no code to write.

## 6. Windows and the crate

Both candidates keep `notify` 8.2.2 for macOS and Linux, with `notify-types` 2.2.0 (the lock the probe built under the 1.88
MSRV; the root's `resolver = "3"` and `rust-version = "1.88"` choose it, and a `cargo +1.88 check --locked` row in CI keeps
it chosen). They differ on Windows.

**What the OS says about overflow** (Microsoft Learn, `ReadDirectoryChangesW`, read through context7 on 2026-12-10): "If the
buffer overflows, `ReadDirectoryChangesW` will still return true, but the entire contents of the buffer are discarded and the
`lpBytesReturned` parameter will be zero"; "If the number of bytes transferred is zero ... you should compute the changes by
enumerating the directory or subtree"; and the function "fails with `ERROR_NOTIFY_ENUM_DIR` when the system was unable to
record all the changes to the directory. In this case, you should compute the changes by enumerating". So an overflow is
observable two ways, a zero-length completion and that error, and both mean the Overflow gap. `notify` 8.2.2 reads neither
(`windows.rs`, `handle_event`, takes the byte count as `_bytes_written`; the probe saw 475 to 18 087 files lost with no flag).

| | **Candidate 1: `notify` 8.2.2 on every OS** | **Candidate 2: `notify` on Mac and Linux, `ReadDirectoryChangesW` through `windows-sys` on Windows** |
|:--|:--|:--|
| What Windows runs | B is off: `ReadPath::Notify` opens as `CheckNodes` on Windows (A), because a backend that cannot report its own loss cannot be the base of an exact read | B, with the overflow seen |
| Lines of code (my estimate, not a count) | about 260 of source: shared core (`Shared`, gap bits, drain, classify) 140, `notify` adapter 50, `Entries` glue and the generalised `reread` 60, the `ReadPath` variant and the `cfg` 10 | about 560: the same 260 plus a `windows.rs` of about 300, with an `unsafe` block per OS call, each with its `SAFETY` note (Grit rules). Tests are on top in both: about 200 shared, about 80 more for Windows |
| What the Windows code is | none | four directory handles (root and the three record directories, non-recursive) opened with `CreateFileW`, `FILE_LIST_DIRECTORY`, `FILE_FLAG_BACKUP_SEMANTICS` and `FILE_FLAG_OVERLAPPED`, sharing read, write and delete; one `ReadDirectoryChangesW` outstanding on each with a 64 KiB buffer (the crate uses 16 KiB); at the read, a no-wait completion check per handle: zero bytes or `ERROR_NOTIFY_ENUM_DIR` sets Overflow, otherwise the `FILE_NOTIFY_INFORMATION` chain is parsed into `pending` and the read is re-armed; `Drop` cancels each read and waits for it to complete before the buffer is freed |
| `Cargo.toml` change (the coordinator's, precondition 4) | `notify = "=8.2.2"` for all targets; no other line | `notify = "=8.2.2"` under `cfg(not(windows))`; `windows-sys = { version = "0.61", features = [...] }` under `cfg(windows)` in `rdm-engine`. The features, from the bench's list plus `Win32_Storage_FileSystem`, `Win32_System_IO` and `Win32_Security` for `CreateFileW`, `OVERLAPPED` and `SECURITY_ATTRIBUTES`; the exact set is confirmed when it builds. Same version as the bench's: no new package, and Windows drops `notify`'s own Windows dependencies |
| MSRV effect | none beyond what the probe built under 1.88 (`notify` 8.2.2 declares 1.88; its Windows dependencies are at most 1.71) | none: `windows-sys` 0.61.2 declares 1.71. The pull form on Linux would use `rustix`, already locked |
| Windows warm read, 16 000 x 10x | 488 ms (A) | about 0.36 ms (derived, section 2): 1 360x over A, and the only candidate that reaches the flat-cost line on Windows |
| Windows read after an overflow | n/a | A's check, 488 ms; with a stamp move too, `verify_all` at today's price, 43 s |
| The gate "provoked overflow on Windows seen falling back to A" | cannot be met: no overflow is visible, so it would pass vacuously or not run | met, deterministically: a test opens the watcher with a 1 KiB buffer, makes a few dozen files, and asserts the Overflow gap and A's calls; the flood row of the probe is the real-world counterpart |
| Risk | Windows gets no gain from B. Nothing else changes; the Windows column of steering question 6 stays "A there, B unmet" | (1) `unsafe` and lifetimes: a buffer freed while the kernel can still write to it is memory corruption, so `Drop` must wait for the cancelled reads; (2) a directory handle without `FILE_SHARE_DELETE` stops git from removing a record directory; (3) a re-arm on a removed directory fails with an access error and is the Error gap; (4) the probe host's overflow thresholds (about 3 900 to 4 800 files a second with 16 KiB) say 64 KiB should hold about four times more, which is not measured; (5) tested on two Windows hosts only (bic-msi, the CI runner); (6) network drives cap the buffer at 64 KiB, which is the size chosen |

**Recommendation: candidate 2.** Candidate 1 gives up 488 ms to 0.36 ms on every Windows read, about 1 360x, to save about
300 lines, and it cannot meet its own overflow gate. A gain that size is not a small share and is not set aside here. The
cost is not argued away either: 300 lines of `unsafe`, whose worst failure (a freed buffer) is a crash and not a wrong read,
which is why `Drop` and the overflow row are the first tests written for it. If the Windows code cannot pass its own
oracle on bic-msi, the fallback is candidate 1's behaviour, which is a single `cfg`, so the decision can be reversed after
step 2 at the price of the lines written.

## 7. What is not built

- No debouncer, no event coalescing beyond the set, no persisted event log.
- No recursive watch and no per-directory bookkeeping: the flat layout does not need it.
- No watcher on `.rdm/`, and none on the git directory (the stamp stays two `stat` calls; watching `HEAD` and `index` would
  remove them, and would matter only on Windows, 0.36 ms, if step 3 shows it does).
- No sync cookie and no change to I10, unless Eliott chooses one in section 4.6.
- No setting for `BURST`, no timer, no interval: a clock is option (c), which is rejected.
- No shared watcher across handles, no push of changes to callers, no per-path rebuild of the derived views: those belong to
  the snapshot option and to the later rebuild leaves.
- No `ReadDirectoryChangesExW`, no network-drive support, no handling of a remount or a moved campaign root.
- No change to `Full`, `CheckNodes`, `read_verified` or the write path. A and `Full` stay selectable by the same enum.
- No `fanotify`, no `kqueue`.
- No Cargo, lock or workspace change in this leaf (the coordinator's, precondition 4).

## 8. What step 2 must show (so the gates are not a surprise)

Delivery latency probe first (section 4.6); then the oracle rows by `ALL` with B, a real-git checkout into a new record
directory on Linux, an injected gap per kind, a stamp move with and without a loss gap (the two paths of 4.2), the dropped-handle
test seen red with the stop removed, the Windows 1 KiB-buffer overflow, and an open that cannot arm falling back to A.

## Questions for Eliott

1. **Linux (question 2):** (a), as in section 5? If the oracle sees a miss on Linux, B is off there.
2. **Windows and the crate:** candidate 2, as in section 6, at about 300 lines of `unsafe`; or candidate 1 with Windows on A?
3. **Freshness on macOS (measured, 4.7: every read within about 11 ms of an external write misses it):** a ruling that I10
   for external changes holds "up to about 11 ms", a barrier at about 11 ms per read, or macOS on A at 154 ms? Linux and
   Windows take the pull form and stay exact.
4. **A stamp move with a healthy watcher:** a cheap walk (section 4.2, my choice, 119 to 488 ms) or A's full verification
   (0.6 s to 43 s per move)?

## Decisions (Eliott, 2026-12-10, "Approve all four", on the coordinator's recommendations)

1. **Linux:** option (a), the Directory gap of section 5, and the events are read at the read (the pull form of 4.6, through
   `rustix::fs::inotify`), so Linux has no delivery window. If the oracle sees one miss on Linux, B ships off there (A).
2. **Windows:** candidate 2, `ReadDirectoryChangesW` through `windows-sys`, in the pull form (no thread), with the overflow
   seen as the Overflow gap.
3. **Freshness on macOS:** the ruling. On macOS, I10 for changes made outside the handle holds up to the FSEvents delivery
   window (about 11 ms, 4.7); `read_verified()` stays exact, and writes through the handle are exact. Step 3 measures the
   window per run on the Mac and reports it; step 2 states the bound in `__design__/rdm/store.md` §Cache.
4. **A stamp move with a healthy watcher:** A's walk (4.2), not `verify_all`. This departs from the narrowed I10 of
   2026-12-09 ("history files verified at the next git operation"): with B, history files are fully verified at a git
   operation only when a loss gap was raised since the last read, and at `read_verified()`.
5. **Writes on macOS (Eliott, 2026-12-10):** "even at a latency cost, I think it's better to guarantee mutation correctness."
   Under `Notify` on macOS the revalidation a write runs under the lock is A's check (`check_nodes`), not a drain of the
   watcher, so replay by `op_id` and `expected_tree_rev` see every change another process made. Reads keep B's path; Linux
   and Windows are unchanged, their events being queued with the operation.

So the backends are: macOS `notify` (callback, `Shared` as in section 2); Linux and Windows our own, read at the read by the
reader that owns them (no thread, no mutex). The Cargo change is ae5bf792 on feat (`notify` on macOS only, `rustix` on Linux,
`windows-sys` on Windows).

