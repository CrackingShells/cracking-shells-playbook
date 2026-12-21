# The concurrency model of the write path: what we have, what we want, how we check it (v0)

Report type: architecture (before the fix). Code read at `7b17d03d` (`feat/rdm-write-path`, which carries the
baseline's engine fixes on top of `a77e29eb`): `lock.rs`, `write.rs` (`Store::run`), `store.rs`
(`refresh_for_write`, `rebuild_if_stale`) and `cache.rs` (`Entries`). Measurements: `baseline/{mac,dlb2}` and
`baseline_v2/{mac,dlb2,bicmsi}`, and the lock-hold probe of `leaves/bench_fix/report.md`. Verified by a separate
reviewer against the code and the data on 2026-12-20; its corrections are folded in. It is the write-side counterpart of
`../rdm_read_path_efficiency/10-architecture_concurrency_model_v0.md`, and it amends
[01-design_write_path_v0.md](01-design_write_path_v0.md) where that design breaks a rule below. Date: 2026-12-20.

Decided by Eliott on 2026-12-20: E1 to E5, section 10.

## What it means for the next step

1. **The read path has a rule; the write path has none.** The read path's rule is in `lock.rs`: a reader's
   answer never waits on the writer's lock, and a rebuild makes a writer wait for one rename at most. Nothing says how long a *writer* may hold
   the lock. Today a writer does work in proportion to the whole campaign while it holds the lock. Whenever
   another writer wrote first, it also rebuilds every derived structure there. The hold therefore grows with
   the campaign *and* with the number of writers. The read side is not untouched either: a reader's rebuild
   installs through `Swap`, which waits at most 250 ms for the same lock and drops the build when a write holds
   it longer.
2. **That is the whole multi-writer problem, and the arithmetic matches the measurement.** With 4 agents
   writing once a second at 16k × 10, a write holds the lock for about 3 s on dlb2 (measured), about 8 to 10 s
   on the Mac and 8 to 15 s on Windows (both inferred from throughput). The lock is offered 12 (Linux) to 30 or
   more (Mac, Windows) times the work it can do. Writes complete at about one per hold: 8 to 10 of 120 offered
   on dlb2, 3 to 4 on the Mac, 2 to 4 on Windows. The rest are refused at the 5 s timeout. The allocator and the directory layout change how long the work takes, not the
   fact that it is done under the lock.
3. **Design 01 already builds most of the target model** (the journal, change deltas, the undo log). This
   report adds four things it lacks:
   - **two fallback paths that still do whole-campaign work under the lock:** an unknown change set and a
     journal gap or overrun. The overrun is common with 30 agents: a write appends one record per file it
     writes, at least 2 (node and amendment), so the 1024-record ring wraps in at most 17 s at 30 writes/s;
   - **contract lines** on lock hold, wait, refusals and reader throughput with writers (C9 to C12);
   - **guard tests** for the case that bites: another writer wrote first;
   - **a probe** of Windows' 261 to 284 s overrun, which no single measured cost explains (section 3).
4. **The order of phase A stands:** `change_journal` and `derived_views` remove the rebuild, `engine_write`
   removes the rest, and `fair_lock` follows once holds are short. The allocator and the directory fan-out
   are judged after C9 to C12 are measured.

## 1. Who does what, and for how long

There is one lock, `.rdm/lock`, an advisory whole-file lock taken by polling (`lock.rs`, `acquire_as`). A
writer tries at once, then sleeps from 5 ms doubling to 50 ms until `lock_timeout` (5 s); nothing queues
the waiters. A reader can reach only `Patch` (one try, no wait), `Swap` (at most 250 ms, then a rename) and its
own `Builder` lock. A reader's answer never waits on a write; its rebuild can lose its install to one.

A write, `Store::run`, holds `Writer` from step 1 to the end:

| step | what it does today | cost class | at 16k × 10 |
|:--|:--|:--|:--|
| 1. `lock_migrated` | poll `.rdm/lock` (and migrate an old layout once) | waits for the holder | 0.3 ms alone; 6.9 s with 4 writers (dlb2) |
| 2. `recover_locked` | redo a crashed writer's intents | O(intents) | ~0 |
| 3. `refresh_for_write` | **macOS:** the node check (`revalidate_nodes`, a listing and a stat of every node file). **Elsewhere:** the watcher's report, or the node check when the watcher lost events | **O(n) on macOS**; O(changes) or O(n) elsewhere | Mac 146 ms (`sync_kind`); dlb2 0.1 ms alone |
| 3'. `rebuild_if_stale` | if any entry changed since this process last looked: `Entries::build`, a **full rebuild** of campaign, revisions, reverse index, op index and diagnostics | **O(n), whenever another writer's change has reached this process** (through the watcher's report, the node check, or a full verification when the git stamp moved) | dlb2 2.26 s of the 2.97 s hold (76 %), 1.03 builds per accepted write; 0 with one writer |
| 4. `replay`, read the touched files, `expected_tree_rev` | as named | O(touched); O(n) for `tree_rev` | ms |
| 5. `clone`, `apply`, `check_whole`, `plan`, in a loop | copy the whole state, apply, compare every diagnostic, diff every node. When the plan writes a file it did not read, it rereads it and, if that changed the entries, runs `Entries::build` again (`write.rs` ~506) | **O(n)** | dlb2 140 ms in memory; Windows 657 ms |
| 6. `apply_plan` | intent, effects, file publish | O(touched) | the 26 counted file calls of a whole write: dlb2 0.28 ms, Windows 46.5 ms |
| 7. `write_through`, `publish_snapshot`, `tree_rev` | update the state and the snapshot pages | O(n) for `tree_rev`; pages O(touched) | tens of ms |

Only step 6 and the page publish are meant to cost what the write touches. On Windows even that is not shown:
the file-bound stages there hold about 183 ms more than their counted calls (`windows_profile`). Everything
else costs what the campaign holds, and step 3' costs it again whenever someone else's write has reached this
process. The rebuild was traced on dlb2 only; on the Mac and Windows it is inferred from the same code path.

```mermaid
sequenceDiagram
    autonumber
    participant A as writer A (agent)
    participant B as writer B (agent)
    participant L as .rdm/lock
    participant F as record files
    A->>L: take (free)
    A->>A: refresh: nothing changed, 0.1 ms
    A->>F: write its node, publish
    A->>L: release after about 0.23 s
    B->>L: take
    B->>B: refresh: A changed a file, so full rebuild, 2.3 s
    B->>F: write, publish
    Note over A,B: meanwhile A's next write polls, C and D poll
    B->>L: release after about 3 s
    A->>L: take: B changed a file, so full rebuild again
    Note over A,L: each holder rebuilds what the previous holder changed: the lock never idles,<br/>and a waiter that polls for 5 s is refused
```

## 2. What happens when two events overlap

| first \ second | writer | reader's answer | reader's patch | reader's rebuild (builder) |
|:--|:--|:--|:--|:--|
| **writer** | the second waits for the whole hold. Past 5 s it fails `Locked`. **The second then rebuilds everything the first changed, under the lock** | no conflict: the reader answers from its snapshot generation | the reader's one try loses; it answers stale and looks again | builds off the lock (separate file); at `Swap` it waits ≤ 250 ms, so with today's holds it **drops the build** and its CPU is wasted |
| **reader's rebuild at `Swap`** | the writer waits for one rename (the overlap table of `lock.rs`) | — | — | one builder at a time |
| **reader's patch** | the writer waits milliseconds | | one wins | — |

The only overlap that refuses work is writer against writer. The failure scales with the length of the hold,
and a hold that grows with campaign size and with the number of writers is what turns it from rare to
constant.

## 3. Measured

`conc_procs_p30_w4`: 30 reader processes and 4 writer processes. Each writer is offered one write a second
(120 offers in the 30 measured seconds). `_w1`: the same with one writer (30 offers). Three runs per row, the
product build without profiling ("off"); a range is the three runs, a single figure their median.

| | Mac | Linux (dlb2) | Windows (bic-msi) |
|:--|--:|--:|--:|
| writes completed of 120, 4 writers, 1.6k × 10 | 13 to 17 | 89 to 92 | 28 to 29 |
| writes completed of 120, 4 writers, 16k × 10 | 3 to 4 | 8 to 10 | 2 to 4 |
| writes completed of 30, 1 writer, 16k × 10 | 23 to 26 | 30 | 30 |
| lock hold per accepted write, 4 writers, 16k | 8 to 10 s (inferred: 30 s ÷ completed) | **2.97 s (measured)** | 8 to 15 s (inferred) |
| reads/s, 1 writer → 4 writers, 16k (median of 3) | 22 218 → 15 221 | 348 972 → 243 297 | 4 359 → **269** (runs 261, 3148, 269) |
| window overrun past the deadline, 4 writers, 16k | 19 to 23 s | 0 | **261 to 284 s** |

How to read it:
- **The model predicts the throughput.** With the lock saturated, completed writes ≈ window ÷ hold.
  - dlb2: 30 s ÷ 2.97 s = 10, measured 8 to 10. The span probe measured the hold directly: 38 accepted and
    38 refused over 3 runs; `run.refresh` takes 2.43 s against 0.1 ms with one writer. Its 1-writer hold,
    0.23 s, is for a comment-only writer; the 4-writer cells use the six-kind mix, so a mixed write's
    1-writer hold may be longer.
  - The Mac and Windows holds are inferred the same way, from throughput: 30 s ÷ 3 to 4 completed writes on
    the Mac, ÷ 2 to 4 on Windows. (bench_fix's 5.8 s for the Mac divides 35 s, the warm-up included, by the
    accepted writes.)
- **The Mac fails even at 1.6k, and that is not explained.** It gets 13 to 17 writes of 120 there, with 7 to
  10 refusals, against 89 to 92 on dlb2: a hold near 2 s. The node check scales to about 15 ms at 1.6k, so it
  is not the cause. Nothing was profiled at 1.6k on the Mac; probe P1 does.
- **The Windows overrun is not explained either.** A write still running 4 to 5 minutes after the deadline
  needs a hold of minutes, and no measured cost alone gives one:
  - the node check (the watcher-gap fallback) lists and stats the 16 000 node files only, about 3.2 s at
    Windows' large-directory cost (`windows_profile`);
  - a full verification (`verify_all`, run when the git stamp moved or a verification is pending) stats all
    208 000 files, about 51 s at 0.247 ms a stat;
  - the rebuild at Windows' in-memory cost (4.7 times dlb2's) is about 10 s.

  `windows_profile` attributes the overrun to the rebuild; this report holds it open. Probe P1 records which
  path each slow write took.
- **Readers are hurt by writers too, but not by waiting on a write.** Their loss with 4 writers (1.4 to 16
  times) has four candidate causes:
  - CPU taken by the writers' rebuilds;
  - patches lost to the busy lock, which grow the readers' "look again" sets;
  - builder rebuilds after the shape changes in the writers' mix (create, delete, move);
  - builds dropped at `Swap`, whose 250 ms wait is shorter than every hold above, so the rebuild is redone.

  Which one it is is not measured: probe P1 counts them. Separately, Windows readers are 80 times slower than
  dlb2's with one writer (348 972 against 4 359 reads/s). The cause of that is not measured here; per-read
  file cost is the likely one, and it is outside this report.

## 4. The textbook patterns, and where ours departs from them

| our mechanism | textbook pattern | where it departs | cost |
|:--|:--|:--|:--|
| one lock for writers | single-writer mutex with a short critical section | the critical section is O(n), not O(write) | capacity is 1 ÷ hold: 0.33 writes/s on dlb2 at 16k with 4 writers |
| full rebuild when another writer changed files | log-based catch-up: a replica applies the log of what changed instead of re-reading the database (write-ahead-log shipping; state-machine replication) | we re-derive everything from the files | the 76 % of the hold |
| everything from refresh to publish under the lock | optimistic concurrency (Kung and Robinson 1981): a read phase with no lock, then validation and write in a short critical section | no read phase off the lock; on macOS validation is a walk of every node file | the Mac's 146 ms a write, before any rebuild |
| try-lock polling with backoff | a fair queue lock (ticket or MCS lock; ZooKeeper's lock recipe, Hunt et al. 2010) | whoever polls at the right moment wins | one writer refused after 5.003 s while three others were served repeatedly (bench_fix's probe) |
| copy-on-write snapshot, root last, per-page stamps | RCU with a seqlock check | as described in report 10; already fixed | none |
| one store of the whole campaign per writing process | a shared, versioned read state (the snapshot) with private write deltas | a write process peaks at 1.85 GB (Mac), 1.68 GB (dlb2), 1.12 GB (Windows) at 16k × 10 (`write_replace_process`) | phase B, `storefree_write` |

The queueing law behind every line above: with writes arriving at λ a second and a hold of h seconds, the lock
is busy ρ = λ h of the time (the utilisation law). Above ρ = 1 the queue grows without bound and waiters hit
their timeout. Waits rise steeply well before that: above ρ ≈ 0.5 for random arrivals. Agents write on their own
clocks, so arrivals at the lock are close to random; the M/M/1 curve is a guide, not a fit. So a hold must be sized against the write
rate the system must carry, not judged in isolation.

## 5. The target model: the rules a write must keep

| rule | statement | what it buys | how it is checked |
|:--|:--|:--|:--|
| **R1, the hold costs the write** | Under `.rdm/lock` a write does work in proportion to its own effects plus the changes other writers made since this process last looked: O(touched + c). Never O(n) | capacity independent of campaign size | guard "no O(n) work under the writer lock"; C9 |
| **R2, catch up off the lock, apply the tail under it** | Work that must be O(n) (opening, an unknown change set, a journal gap or overrun, a git checkout) happens with the lock *released*, from a journal position and three directory stats recorded *before* the pass. The writer then joins the queue, takes the lock, and applies the journal tail since that position: O(c) whatever its length, so R1 holds. Only if the ring overran during the pass (the position is gone) does it release and repeat the pass once; a second overrun refuses the write with today's retryable `Locked` error, counted (`journal.retries`). The ring is sized so one off-lock pass fits: capacity ≥ λ × records per write × the pass time | an outside change or a quiet agent never stalls every other writer | guards "catch-up costs what changed" and "no O(n) work under the writer lock" |
| **R3, waiters are served in order** | A writer joins the FIFO queue after its off-lock catch-up, and its timeout runs from there. It is refused only when the queue ahead of it cannot drain within its timeout | refusals become a capacity signal, not luck | `fair_lock`'s guard; C11 |
| **R4, a reader's answer never waits on a write** | As in report 10 and `lock.rs`, unchanged. A reader's rebuild waits at most 250 ms at `Swap`, then drops; R1's short holds are what make that wait enough | 30 readers at a few MB each and their read rate | existing guards; C12 counts dropped builds |
| **R5, a writer holds no whole store** | A writing agent writes over the shared snapshot plus its own undo log | memory per agent independent of n (C5, 32 MB) | phase B guard C7 and C5 |

**The capacity line.** R1 makes the hold small. How small comes from the write rate: h ≤ ρ_max ÷ λ. With
ρ_max = 0.5:

| writers and rate | λ | longest hold |
|:--|--:|--:|
| the bench: 4 agents, 1 write/s each | 4/s | 125 ms |
| 30 agents, 1 write/s each (peak) | 30/s | 17 ms |
| 30 agents, 1 write every 10 s each | 3/s | 167 ms |

Today's single-writer write is already 185 ms on dlb2, 224 ms on the Mac and 905 ms on Windows at 16k × 10
(`write_replace_process`). Even without the rebuild, it fails the bench's own rate. Phase A's end target fits
every row: C1's slope line of 0.1 over 160 to 16k nodes allows a 16k write of 100^0.1 = 1.58 times the 160-node
write, which is 1.75 ms on dlb2 and 3.13 ms on the Mac (`baseline/{dlb2,mac}`), so 2.8 ms and 4.9 ms. Windows
has no 160-node write measured.

## 6. Design 01 against the rules

| rule | what design 01 does | gap | change (owner; decided by E4 and E5) |
|:--|:--|:--|:--|
| R1 | the journal catch-up (O(c)), the undo log in place of the clone, `check_scoped`, the commit by delta, `tree_rev` from the accumulator | **G1.** `Entries::build` "remains only for `Store::open` and when the change set is unknown (verification gap), counted", which would be under the lock in a write. **G2.** A journal gap or overrun falls back to the node check (macOS) or a full stat pass, under the lock: 146 ms on the Mac, and tens of seconds at Windows' large-directory stat cost | both go through R2: release, catch up off the lock, retake, apply the tail (`change_journal` for the fallback, `derived_views` for the off-lock apply, `engine_write` for the retake loop) |
| R2 | absent: every catch-up is under the lock | **G3.** `JOURNAL_CAP = 1024` records, one per file written, at least 2 per write. A quiet agent finds the ring overrun after at most 17 s at 30 writes/s, 2.8 min at 3/s. So an overrun is the *common* case for an agent that writes now and then | the ring stays (bounded memory), and an overrun follows R2, so it costs that agent its own time, not everyone's hold. Size the ring by R2's rule: at 30 writes/s, 3 records each and a 51 s Windows verification pass, about 4 600 records (8 192 records of 96 B is 786 KB) (`change_journal`) |
| R1, macOS | `expected_tree_rev` keeps the node check, opt-in (Eliott, 2026-12-17); design 01 states its O(n) cost | **G4**, a cost to budget rather than a gap: 146 ms at 16k on the Mac for each such write | the ruling stands (E5): such a write keeps the node check under the lock; its hold is reported as its own class, outside C11's line |
| R3 | `fair_lock` in phase B | none: bench_fix showed fairness is second-order until holds are short | unchanged |
| R4 | unchanged | none | — |
| R5 | `storefree_write` in phase B | none | unchanged |
| all | contracts C1 to C6 and C8 (§9.2; C7 is a guard, §8.1) | **G5.** None bounds hold, wait, refusals, or reader throughput under writers. C8 asks only for 300 reads/s and no torn read | C9 to C12 (section 7) |
| all | keystone guard "op cost does not grow with the campaign" | **G6.** It runs one writer. The case that bites is "another writer wrote first" | two guards (section 8) |

R2 is optimistic concurrency applied to catch-up: do the expensive part with no lock, then apply the tail under
it. It loses no write: a write whose effects are on disk but whose journal record is not yet appended is under
the lock the catching-up writer then takes, so its record is in the tail. It differs from report 10's off-lock
rebuild, which drops a build that a write overtook; a writer cannot drop its catch-up, so it applies the tail. Conflicts are rare because agents write different nodes, and a failed validation costs only the
writer that failed.

## 7. Contracts added to the battery

Each line is fixed before the data. The margins of C10 and C12 follow E3: a fixed rule applied to a pilot on the phase A engine before the confirmatory runs, under a ceiling.

| contract | question | test | line |
|:--|:--|:--|:--|
| **C9, hold against size** | does the lock hold of an accepted write grow with the campaign? | the C1 slope estimator on the hold, 160 to 16k × 10, per host, 4 writers | upper bound of the slope < 0.1 |
| **C10, hold against writers** | does a write hold the lock longer when others write? | non-inferiority of the hold with 4 writers against 1 writer, mean log ratio over runs, at 1.6k and 16k × 10 | hold ratio ≤ 1 + δ; δ per host by E3's rule, at most 0.25 |
| **C11, capacity** | does the lock carry the agreed write rate without refusals? | at λ = 30/s (E2), refused writes, and the upper bound of the 99th-percentile hold against ρ_max ÷ λ; the 1 write in 10 that presents `expected_tree_rev` counts toward refusals and is reported as its own class, outside the hold line (E5) | 0 refused; hold p99 ≤ 17 ms (Linux, Mac), 170 ms (Windows) |
| **C12, readers under writers** | do writers cost readers their rate? | non-inferiority of reads/s with 4 writers against 1 writer, mean log ratio over runs, at 1.6k and 16k × 10 | reads/s ratio ≥ 1 − δ; δ per host by E3's rule, at most 0.10 |

C10 and C12 carry the same intersection-union reading as the rest of the battery: each holds on each host, so
no multiplicity correction. Holds need a per-write series that the harness does not record today (section 9).

## 8. Guards and the probe

**Guards** (software). Written first, each seen red on today's code, kept:

| guard | behaviour a consumer relies on | scope | the bug that turns it red |
|:--|:--|:--|:--|
| **catch-up costs what changed** | after another writer changed k records, my write's catch-up visits O(k) state, the same at 160 and 16k | integration, two handles on one campaign, the visit counter | `entries.build` on a foreign change (red today) |
| **no O(n) work under the writer lock** | the visits made while `Writer` is held are the same at 160 and 16k for the same op, including after a journal gap, an overrun and an outside change | integration; the visit counter scoped to the `Writer` hold (the `observe::Held` span of `lock.rs`) | any fallback that walks or rebuilds under the lock: today's node check, design 01's G1 and G2 |
| `fair_lock`'s FIFO guard | waiters are served in arrival order; a dead waiter is skipped | `fair_lock`, as designed | polling |

The keystone guard of design 01 stays and runs its one-writer case; the two guards above add the concurrent
cases rather than a second copy of it.

**Probe P1** (answer recorded, code deleted): where do the Windows overrun and the readers' loss come from?
- **Setup:** a `lock-trace` and profile build; the 4-writer and 1-writer cells (`conc_procs_p30_w4`,
  `conc_procs_p30_w1`) at 1.6k and 16k × 10, 3 runs each, on the Mac, dlb2 and bic-msi.
- **What it records:** per write, the hold, `entries.revalidate` time and the path that ran it (watcher
  report, node check after a gap, `verify_all` with `verify_pending` and the git stamp), and `entries.build`.
  On the reader side: patch misses, builder rebuilds, builds dropped at `Swap`, and the CPU of each role.
- **The decision it feeds:** whether a watcher gap must also go through R2 in phase A, and what the Mac's
  1.6k failure and Windows' overrun are. It also tells whether C12 needs reader-side work beyond R1.
- **Cost:** the 4-writer cells once were estimated at about 40 min of bic-msi time and 15 on each of the other
  hosts; `budget.py` prices the whole P1 grid. It is a step of `concurrency_probe` (E4).

## 9. Effect on the roadmap (decided by E4; roadmap amendment A1)

| where | change |
|:--|:--|
| `change_journal` | an overrun or gap returns "catch up off the lock" rather than running the fallback in place; the ring is sized by R2's rule |
| `derived_views` | `State::apply` runs with the lock released for a large or unknown change set, from a recorded journal position; `Entries::build` never runs under `Writer` |
| `engine_write` | the retake loop of R2 (record the position, catch up off the lock, queue, take, apply the tail, validate the read set, commit; one repeat on an overrun, then `Locked`); the `expected_tree_rev` cost per E5 |
| `oracles` (done) | it has merged, so the guard "no O(n) work under the writer lock" grows by rows: "write after another writer's one-record write" (the first guard above) added `Red` by `concurrency_probe`, the overrun and outside-create rows added `Green` by `engine_write`, the first row flipped by `derived_views` |
| the harness | a per-write wait, hold and outcome series from the writer processes, the cells C9 to C12 need, and their known truth: `concurrency_probe`, before the journal level. It changes the harness, which the phase A reruns version anyway |
| `findings_baseline` | section 3's table and n; probe P1 and the capacity arithmetic go to `concurrency_probe` |
| `after_a_*` | a pilot on the phase A engine fixes each host's margins for C10 and C12 before the confirmatory runs (E3) |
| `findings_a`, `findings_report` | C9 to C12 judged per host |
| `fair_lock` | unchanged; it stays after phase A |

## 10. Eliott's decisions (2026-12-20)

1. **E1, the model: adopted.** R1 to R5 are the write path's concurrency model. `engine_write` writes them into
   `lock.rs`'s module doc beside the read side's table.
2. **E2, the write rate: adopted as proposed.** λ = 30 writes/s at peak (30 agents at 1 write/s each), so the
   99th-percentile hold is at most 17 ms at 16k × 10 on Linux and the Mac, and 170 ms on Windows (D4's ten
   times) until the directory fan-out is decided.
3. **E3, the margins: as strict as the noise allows.** Eliott's words: the proposed margins "are a start
   because I don't know what to expect", and the wish is "to be as strict as possible with 'within noise' the
   target". The rule that follows:
   - δ is a margin on the ratio scale: C10 holds when hold(4 writers) ÷ hold(1 writer) ≤ 1 + δ, C12 when
     reads/s(4 writers) ÷ reads/s(1 writer) ≥ 1 − δ. The test is one-sided (α = 0.05) on the mean log ratio
     over runs, the unit of replication, per host and per size (1.6k and 16k × 10);
   - n comes first, chosen against the budget at `findings_baseline`. δ follows from it: the smallest margin
     at which the test has 80 % power when the true ratio is 1. With s₄ and s₁ the run-to-run standard
     deviations of the log values of each arm and SE = √(s₄²/n + s₁²/n), δ = exp((t₀.₉₅ + t₀.₈₀) · SE) − 1
     for C10 and δ = 1 − exp(−(t₀.₉₅ + t₀.₈₀) · SE) for C12, at Welch's degrees of freedom computed from the pilot's s₄ and s₁ at the confirmatory n;
   - the spreads come from the engine being judged. Today's hold lasts seconds and grows with n, so its noise
     says nothing about a hold of milliseconds. Each `after_a` leaf first runs a pilot of 5 runs per arm,
     labelled exploratory and never pooled with the confirmatory runs. It computes δ from the point estimates
     of s₄ and s₁, the strictest choice: the risk is power under 80 %, so an inconclusive result, never a
     false pass. It also reports the power at the upper 80 % bound of the spreads, and records δ and its
     source in the evolution log before its first confirmatory run. `after_b` keeps the margins of `after_a`;
   - 0.25 (C10) and 0.10 (C12) are ceilings, not targets. A host whose δ exceeds a ceiling stops before its
     confirmatory runs and goes to Eliott, priced: more runs, a quieter cell, or a wider margin, his choice;
   - `concurrency_probe` gives a first estimate from today's engine (P1 and `baseline_v2`) so that n is priced
     knowing roughly what margin it buys. That estimate never sets the margin.
4. **E4, R2 in phase A: adopted.** Section 9's amendments apply to `change_journal`, `engine_write` and
   `derived_views`. The harness work, the C9 to C12 battery and probe P1 go to a new instrument leaf,
   `concurrency_probe`, beside `findings_baseline` (amendment A1 of the roadmap).
5. **E5, `expected_tree_rev` on macOS: the ruling stands.** A write that presents it keeps the node check
   under the lock (146 ms at 16k on the Mac). In C11's 30 writes/s cell, 1 write in 10 presents it, an
   assumption of the coordinator's that Eliott can change until `concurrency_probe`'s design note. Those writes
   count toward refusals, stay out of the 17 ms line (which they could never meet on the Mac), and are reported
   with their own hold p90, maximum and wait, so their cost is visible and not averaged away. Since no usage
   data exist, 1 in 10 is a test setting, not a forecast: C11 also reports the share at which the lock saturates,
   s* = (1 − λ·h̄) ÷ (λ·(h̄ₑ − h̄)) from the measured mean holds of that class (h̄ₑ) and of the other writes (h̄),
   so a usage share observed later is read against it without a rerun (Eliott, 2026-12-20). On the Mac at
   16k, with h̄ₑ = 146 ms and h̄ assumed at 5 ms, s* is about 0.20.

6. **E5 amended (Eliott, 2026-12-21).** A macOS write that presents `expected_tree_rev` no longer runs the node check under the lock. It runs the marker barrier before the lock and drains its watcher under the lock, like every other write: equally exact, about 13 ms of latency off the lock against 146 ms of hold at 16k (`05-findings_macos_delivery_barrier_v0.md`). C11's saturation share s* for that class is moot, because its hold is now the ordinary hold.

The allocator and the directory fan-out are judged after C9 to C12 are measured: they shorten what remains
under the lock and do not change what is there.

## Evidence

- Code: `lock.rs` (roles, `acquire_as` polling, `SWAP_WAIT`, the overlap table); `write.rs:397-565`
  (`Store::run`, the in-loop rebuild at ~506); `store.rs:251-287` (`refresh`, `refresh_for_write`,
  `rebuild_if_stale`); `cache.rs:489-512` (`revalidate`, `revalidate_nodes`, `verify_all`), `cache.rs:546-583`
  (`revalidate_notified`), `cache.rs:584` (`walk`), `cache.rs:710` (`Entries::build`).
- Design 01 §2 (proposed flow), §3.3 (journal fallback), §4.4 (`JOURNAL_CAP = 1024`), §4.5 to §4.7, §9.2 (C1 to
  C8).
- `leaves/bench_fix/report.md`: "Probe: what a write holds the lock for" (dlb2, spans of the writer
  processes, 3 runs pooled) and the rerun tables (Mac, dlb2).
- `crates/rdm-bench/study/data/write_path/baseline_v2/{mac,dlb2,bicmsi}/`: `runs.csv` (reads/s, window),
  `throughput.csv` (writes per second, summed over the 30 measured seconds). `baseline/{mac,dlb2}/runs.csv` and
  `baseline_v2/bicmsi/runs.csv`: `write_replace_process` medians and peak RSS at 160 and 16k × 10.
- `leaves/windows_profile/report.md`: the Windows stage table, the directory-size step, the cold open.
- Kung and Robinson 1981 (optimistic concurrency); Hunt et al. 2010 (ZooKeeper's lock recipe); the utilisation
  law and the M/M/1 waiting-time curve for the ρ argument.
