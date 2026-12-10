# store_b_notifications: report (option B, ask the OS what changed, option A as the fallback)

**What this means for the next step.** Option B is built and, on the Mac, it does what the design said: a warm read with no
change costs 1.8 us at 16 000 nodes with 10x history (42 ns outside a git repository), against 200 ms for option A and 1 238 ms for
today's full check, measured the same day, and it does not move with the size of the campaign (slope 0.00 across the five sizes,
against the 0.1 line). **It is not kept yet on three OS, because Linux and Windows were not run:** `dlb2` and `bic-msi` answered
"No route to host" at every attempt from 10:36 to 11:47 JST (bic-msi's ARP entry never resolved), so the Linux and Windows backends
are compiled and linted for their targets from the Mac but have run no test, and nothing was measured there. The Linux
and Windows rows of every table below are empty on purpose. Three findings change what the next leaves may assume (section 5): the
macOS delivery delay is not a constant 11 ms (it is about 21 ms through the engine, and over 100 ms for the first change after a
large copy), the changed-file cell of the bench could not run under B on the Mac until its untimed step waited the delay out, and
a recovery run by the handle itself needed a rule of its own. A read after a change is still bound by the rebuild of the derived
views (1 114 ms on the Mac at 16 000 nodes), so B does not move the line that option E and the rebuild leaves own.

## Delivered

| Commit | Subject |
|:--|:--|
| 5b7c106a | `feat(rdm-engine): read what the OS reports changed under the B read setting`: `ReadPath::Notify`, the `watch` module with its three backends, `Entries::reread`, `tests/notify.rs`, the oracle by `ALL`, `store.md` section Cache, the bench's warm-read expectation and `notify` in the dictionary |
| 6ab9144f | `fix(rdm-bench): wait out the FSEvents window in the changed-file cell under notify` |
| (this report's commit) | `docs(rdm): state the measured macOS delivery window in the cache section`, then `docs(reports): measure option B over A` |

## 1. The shared surface of the three backends, and what was reused

One module, `crates/rdm-engine/src/watch/`, designed once before any backend was written. A backend is two functions:
`Backend::open(root)` arms the root and the three record directories, and `Backend::drain(&mut self, &mut Reported)` moves what the
OS reported since the last call into a `Reported` (the names of the record files that changed, and the gaps). Everything else is
written once in `watch/mod.rs`: which events count (`Reported::entry`: a `<something>.json` name of a record directory, or a record
directory appearing at the root), the gap rules (`Gap`: overflow, burst, error, directory), when a backend is armed again (after
an error or a directory gap), what a read is told (`Polled`: the names, or "lost"), and that a gap is cleared before its check runs.
The reread of the named files, the fallback to A's check and the git-stamp rule are written once in `cache.rs`.

| Backend | Where | How events reach the read |
|:--|:--|:--|
| macOS | `watch/macos.rs`, `notify` 8.2.2 over FSEvents | the stream's thread calls a callback that fills a mutex-guarded `Reported` and bumps a counter; the drain is one atomic load when nothing is new |
| Linux | `watch/linux.rs`, `rustix::fs::inotify` | non-blocking `read` of the inotify fd at the drain; no thread, no mutex |
| Windows | `watch/windows.rs`, `ReadDirectoryChangesW` through `windows-sys` | one overlapped read outstanding per directory, a no-wait `GetOverlappedResult` at the drain, looped until a read is still outstanding; zero bytes or `ERROR_NOTIFY_ENUM_DIR` is an overflow; `Drop` cancels each read and waits for it before its buffer is freed; every `unsafe` block carries its `SAFETY` note |

**Reused:** `Entries::reread_nodes` (generalised to `Entries::reread` over named files of the three tables through one generic
`reread_file`, with `reread_nodes` kept as the four-line wrapper the writer calls, not copied); `load_file` and `Loaded`;
`Entries::revalidate_nodes`, `walk`, `verify_all` and `verify_pending` unchanged as A's check; `GitStamp`; `ReadPath::ALL`, `name`
and the one `match` in `Store::refresh`; `RecordKind` (derives `Ord` now, for the set of names); `Dir.keep` for the id syntax;
`tests/cache.rs`'s oracle by `ALL`; `tests/common`'s `Disk`, `git`, `rewrite_in_place`, `age`, and `Hooked`, which gained one hook
point (`At::List`) and a constructor `observing`; the bench's `warm_calls`, `changed_calls` and the dictionary's `read_setting`
values (held equal to `ReadPath::ALL` by a test in `matrix.rs`). `store.rs` and `write.rs` change by a few lines each: the variant and
its arm, the arming before the first walk, and one call after a recovery that redid a write.

## 2. Gates

| Gate | Result |
|:--|:--|
| [static] Design note with the coordinator's go | done before this leaf (`00-design.md`, Eliott's four decisions, binding) |
| [run] The I10 oracle passes for B on the three OS, including a `git checkout` burst into new directories on Linux and a provoked overflow on Windows, each seen falling back to A | **Mac only**: `cargo test -p rdm-engine --locked --test cache` 8 passed (B runs by `ReadPath::ALL`; reads after an outside change wait 100 ms on macOS, said in `after_delivery`); `--test notify` 4 passed; the checkout-into-a-new-directory row (`a_new_record_directory_is_listed`) and the one-injected-gap-per-kind row (`each_kind_of_gap_runs_a_check_once`) pass and see the fallback by the listings a read made. Linux, Windows: **not run, hosts unreachable**. The Windows overflow row is written (`watch/windows.rs`, a 1 KiB buffer, 300 files) and compiled for `x86_64-pc-windows-msvc`, not run |
| [run] Fallback's cost measured: a read after a burst at 16 000 x 10x, per host | **Mac** only, section 4. Linux, Windows: not run |
| [run] A dropped handle stops its watcher, seen red with the stop removed | Mac: `a_dropped_backend_stops_its_stream` passes; with the backend leaked (`mem::forget`) it fails with "the stream's callback still holds the state". Linux (counts inotify instances in `/proc/self/fd`) and Windows (counts process handles) versions are written, compiled, not run |
| [run] Exploratory slopes from a 3-run matrix over the five sizes, per host, against 0.1 | **Mac** only, section 3. Linux, Windows: not run |
| [static] Verdict against R08 section 3 | section 6 |
| [run] `uv run crates/rdm-bench/study/hygiene.py store_b_notifications` | `hygiene ok` |
| study contract check (`study_contract.py check crates/rdm-bench/study/manifest.json`) | `RESULT=OK` |
| `cargo test --workspace --locked`, `cargo clippy -p rdm-engine -p rdm-bench --locked --all-targets` | Mac: `cargo test --workspace --locked` exit 0 (every test binary ok, none failed); clippy is clean (0 warnings) for `aarch64-apple-darwin`, `x86_64-unknown-linux-gnu` and `x86_64-pc-windows-msvc` |

The rows of `tests/notify.rs` (each a gate's row, no more): a read with nothing reported lists nothing and a reported file is read
alone; each of overflow, burst, error and directory, raised on the watcher, makes the next read run A's check once and leaves the
watcher armed; a git stamp move with a healthy watcher runs A's walk and reads no history file, and with a loss gap verifies the
history and finds a rewrite the report did not carry; a record directory that appears (by `git checkout` and by a plain `mkdir`)
is listed; an open that cannot arm runs A's check on every read and stays exact.

Two oracle rows needed their premise adapted for B, and say so in their comments: the vanishing-file row rewrites the file first
(B reads only what the OS names, so the read that races the delete has to be one it makes), and the rebalance row skips the
"the edit is hidden" assertion (B is told of the edit whatever the signature says; nothing hides it).

## 3. The warm read and the slopes (Mac, M3 Pro, APFS)

16 000 x 10x, medians of 3 runs, one session on 2026-12-10, load average 1.2 to 2.9 (recorded in `runs.csv`, not waited for),
release builds, `--origin pilot --ignore-builders` as in A's report. Same-day pairs, so the day's speed of the Mac cancels.
**These tables are copied from `runs.csv` files kept in the scratchpad and deleted with it; none was committed** (as in A's
report). The command of every row is in section 7.

| Cell, 16 000 x 10x | `full` | `check_nodes` (A) | `notify` (B) | B over A | B over `full` |
|:--|--:|--:|--:|--:|--:|
| `warm_read_nochange`, outside a git repository (profile off) | 1 237.5 ms (1 237.5, 1 238.3, 1 225.4) | 200.4 ms (197.2, 200.4, 205.3) | 42 ns (42, 42, 42; the clock's tick is 41.7 ns) | 4.8 million x | 29 million x |
| `warm_read_nochange`, inside a git repository, so the stamp is read (profile off) | not run | 200.9 ms (200.9, 191.9, 208.0) | **1.8 us** (1.7, 1.9, 1.8) | **111 000x** | 690 000x |
| `warm_read_after_change` (profile on) | not run | 1 328.7 ms (1 334.9, 1 328.7, 1 317.4) | 1 113.7 ms (1 097.2, 1 187.0, 1 113.7) | 1.19x | not run |
| `tree_rev` (profile on) | not run | 200.7 ms (200.7, 199.1, 209.3) | 2.83 ms (2.78, 2.83, 2.85) | 71x | not run |

- **The design note's derived 6 us for the Mac was an overestimate; the measured stamp cost is 1.8 us.** The note's figures were what
  this section tests, and the Mac's passes by a wide margin. Linux (derived 2.4 us) and Windows (derived 0.36 ms) are untested.
- **A today is 200 ms, not the 154 ms of A's report, and `full` is 1 238 ms, not 858 ms:** the Mac was slower today, which is why
  the pairs are same-day.
- **`warm_read_after_change` gains little because the rebuild of the derived views is what it costs**, as A's report said: B's
  own part (the stat, read and decode of one file) is the difference to A, about 215 ms.
- **`tree_rev` is O(nodes) work on the cached state, not a check.** B removed A's 200 ms check from under it; 2.8 ms is the
  hash of 16 000 revisions.

**Slopes**, `log10(median ns)` on `log10(nodes)` over 160, 1 600 and 16 000 nodes at 10x history, 3 runs each, exploratory
(three points; the battery is the rerun's):

| Cell | 160 | 1 600 | 16 000 | Slope | Against 0.1 |
|:--|--:|--:|--:|--:|:--|
| `warm_read_nochange` | 42 ns | 41 ns | 42 ns | 0.00 | below (the floor of the clock; history 1 against 10x at 160 and 1 600 nodes: 42 against 42 ns, 41.5 against 41 ns) |
| `warm_read_after_change` | 22.2 ms | 118.5 ms | 1 113.7 ms | 0.85 | above: the rebuild is linear in the campaign, and B does not touch it |
| `tree_rev` | 30.1 us | 289.6 us | 2 832.5 us | 0.99 | above: linear by construction |

The slope that was B's to flatten, the warm read, is flat. The two that are not are the rebuild's and the hash's, and say what
the next leaves own.

## 4. The fallback's cost and the value of `BURST`

**Method.** The bench has no cell for a read after k changed names or after a burst, and the brief says to measure with what exists, so
this is the one scratch measurement, as A's report did for the stamp: a probe (a scratch crate in the scratchpad, never in the
worktree, built against a copy of the engine with `BURST` raised to 65 536 and the `test-support` feature on) opens a handle on a
fresh clone of the 16 000 x 10x master, rewrites k leaf files in place (the goal text grows by a character), waits 150 ms on
macOS, and times the next `read`, which re-reads or checks and rebuilds. Three modes: `reread` (B, the names re-read), `burst`
(B with a burst gap raised on the watcher, so A's check runs besides: the real fallback code), and `check` (A, for the same k). Nine k
from 1 to 15 199 (every leaf the campaign has), 3 reps each, one handle per mode. Medians in ms:

| k changed files | `reread` (B) | `burst` (B, fallback to A) | `check` (A) | B reread, less A |
|--:|--:|--:|--:|--:|
| 1 | 1 138.9 | 1 736.8 (first rep; the other two 1 343) | 1 303.9 | -165 |
| 16 | 1 154.7 | 1 343.4 | 1 328.7 | -174 |
| 128 | 1 136.7 | 1 356.8 | 1 333.7 | -197 |
| 512 | 1 154.5 | 1 357.1 | 1 352.4 | -198 |
| 1 024 | 1 194.7 | 1 384.4 | 1 376.9 | -182 |
| 2 048 | 1 253.6 | 1 426.5 | 1 438.8 | -185 |
| 4 096 | 1 376.6 | 1 556.2 | 1 559.5 | -183 |
| 8 192 | 1 637.5 | 1 815.2 | 1 819.0 | -182 |
| 15 199 | 2 121.3 | 2 296.7 | 2 273.5 | -152 |

- **A read after a burst on the Mac costs A's check plus the rereads**: 1 556 ms at 4 096 names against 1 377 ms for the same names
  re-read (the fallback adds about 180 ms, A's own cost), and it equals A's 1 560 ms.
- **On the Mac B's reread never loses to A's check, up to every leaf of the campaign**: the difference stays at about 150 to 200 ms in
  B's favour from k = 1 to k = 15 199, because the decode and the rebuild are the same in both and B skips A's listing and stats.
  So the Mac's break-even is above the number of nodes, and the cost says to raise `BURST` there.
- **`BURST` stays at 2 048 in this commit.** The Mac alone cannot set a constant that bounds the Windows host, where one `stat` is
  179 us (the ceilings' measurement) and a reread of 2 700 names costs about what A's check does; that is the one number that could
  lower it, and the host was unreachable. The memory the constant bounds is the set of names (about 100 bytes each), so a value of
  16 384 would cost 1.6 MB per handle in the worst case; whether to take it, on the Mac's evidence, is the coordinator's.
- The warm read after any of these (the second read of each pair) was warm again: 0.0000 to 0.0001 ms in the probe's 10-read
  average, with no listing.

## 5. Findings

1. **The two Linux and Windows hosts were unreachable, so those backends have not run.** `ssh dlb2` and `ssh bic-msi` fail with
   "No route to host"; `ping dlb2` times out; `arp -a` shows `10.5.1.171` (bic-msi) incomplete, and both are on the Mac's own
   `10.5.1.0/24`. I changed nothing and started nothing there. What was done instead: both backends compile and pass clippy with
   no warnings for their targets (`cargo clippy --target x86_64-unknown-linux-gnu` and `x86_64-pc-windows-msvc`, all targets,
   tests included), and every Linux and Windows test is written. Resuming needs `~/.local/share/rdm-read-path/store_b_notifications/`
   (the probe source and the run scripts) and the commands of section 7. Until they run, the oracle gate is met on one of three OS.
   The risk sits in the Windows code (the completion loop, the handle and buffer lifetime, the share mode of the directory handles)
   and in inotify's `IN_ISDIR` handling of the root: both are what the gate rows are for.
2. **The macOS delivery delay is not a constant 11 ms.** Through the engine (a handle on a 160-node campaign, 300 in-place
   rewrites, 3 runs) the delay from the write's return to the read that sees it is a median of 20.9 to 21.6 ms and a maximum of 21.8
   to 25.5 ms, about twice the probe of the design note (which called `notify` directly); and the first change after a 208 000-file
   working copy was made (a 16 000 x 10x clone) was **not delivered within 100 ms** (seen within 1 s; the next seven were seen
   within 100 ms), so right after a bulk change the bound is not 11 ms and I cannot give one. Eliott's ruling (I10 holds up to the
   delivery window on macOS) stands as written; `store.md` now states the measured figures and says the window is longer behind a
   bulk change. This is a finding against the decision's number, not a deviation from it, and the choice to keep or tighten the
   ruling is Eliott's.
3. **The bench's changed-file cell could not run on the Mac under B**: its timed read follows the harness's own write at once, so the
   read found nothing and every row was excluded as a signature mismatch (`read: 1, 0; stat: 1, 0`), and with a 100 ms wait it still failed
   for the first change after the working copy. The untimed arm step now waits 2 s on macOS under `notify` (commit 6ab9144f); with it
   all nine rows kept (3 sizes, 3 runs). The window is measured on its own, section 4's probe and finding 2.
4. **A recovery the handle runs itself had to be told to the watcher.** On macOS a write that redoes an interrupted operation changes
   files whose events arrive 20 ms later, so the next read missed them (the `a_write_recovers_an_interrupted_operation...` row of the
   oracle failed under B with a `name_collision`). Now a recovery that redid a write makes the next read run A's check
   (`Entries::changed_unreported`), and `Entries::forget`, which a failed write calls, tells the watcher the path. Neither
   is in the design note; both are inside its rules (a gap runs A's check).
5. **A write's checks on macOS see another process's change only once it is delivered.** Replay by `op_id` and `expected_tree_rev`
   over untouched nodes use the revalidation under the lock; under B on macOS that revalidation is as late as a read. The files a write
   touches are still read from the disk. The oracle's child-process row passes because its child has exited well over 20 ms
   before the retry. `store.md` says so. If a retry could follow the first write within the delay, a write on macOS under B would
   write twice instead of replaying: a macOS-only exposure that Eliott's ruling did not mention and I did not close.
6. **A failed reread leaves the next read to run A's check** (`Watch::unsettled`), because the names were taken and the entry dropped;
   without it a file that does not decode would be missing from the cache and the read would succeed. Not in the note.
7. **No bench cell exists for a read after k changed names or after a burst;** section 4 is a scratch probe, as A's stamp
   measurement was. If those reads are wanted in the battery, the cell goes through the coordinator.

## 6. Verdict against R08 section 3

B is kept when its real ceiling is 2x or more on the warm read on every OS and the Linux fix shows zero missing files (both settled
by the preconditions of this leaf), and its oracle passes on three OS. On the Mac the gain is 111 000x over A and 690 000x over
the full check at the largest cell, and the oracle passes. **Verdict: kept on macOS; not decided on Linux and Windows**, where the
oracle, the dropped-handle test, the overflow rows and the measurements are still to run. This is not a block: nothing run has
failed. By the design's own rule, a Linux oracle miss turns B off there (A runs), and a Windows backend that cannot pass its
oracle falls back to A with one `cfg`; both are decided by the runs this report lacks.

For the next leaves: the warm read is flat and tiny, so the rest of a read is the rebuild (option E and the rebuild leaves), and
the delivery delay on macOS is what an agent notices first. The snapshot option's readers can rely on `Reported`'s surface
(`Backend::open`, `drain`, the gap set) if they share one watcher between handles.

## 7. Commands

Hosts: Mac only. `RDM_BENCH_HOME=$HOME/rdm-bench-home`, `RDM_BENCH_SHA` the commit measured (5b7c106a7de4 for the matrix rows
other than `warm_read_after_change`, 6ab9144feed0 for those), release binaries of `-p rdm-bench` (and `--features profile` for
`warm_read_after_change` and `tree_rev`), run from the worktree root, one call per cell and size in a seeded shuffled order:

```
rdm-bench matrix --host mac --cell <warm_read_nochange|warm_read_after_change|tree_rev> --nodes <160|1600|16000> --history <1|10> \
  --runs 3 --read-setting <full|check_nodes|notify> --origin pilot --ignore-builders --filesystem apfs --av-state na \
  --out <dir> --accept-projection
```

The git-stamp rows: the same call for `warm_read_nochange` 16 000 x 10x with a scratch `git init` (one committed marker file) in
`RDM_BENCH_HOME`, removed afterwards. The scratch probe and its three modes (`window DIR REPS`, `late DIR`, `k DIR MODE K,K,K REPS`)
are in `~/.local/share/rdm-read-path/store_b_notifications/probe/`.

## What was deleted and what was left

Deleted: the scratchpad's masters clones (`w160`, `wk`), the probe tree, the matrix outputs, the three release binaries, the
scratch `.git` in the bench home. Left on purpose: `~/rdm-bench-home/masters/n160-h1-...-gc6c094b823ae1805`,
`n160-h10-...-gc6c094b823ae1805` and their working copies, which the matrix generated for the two 160-node sizes (the shared
cache the other leaves use), and the state notes and the probe source under `~/.local/share/rdm-read-path/store_b_notifications/`.
Nothing was created on dlb2 or bic-msi.
