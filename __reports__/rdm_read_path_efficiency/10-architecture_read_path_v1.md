# rdm read path: the architecture choice (v1)

---
type: architecture
topic: rdm_read_path_efficiency
date: 2026-12-11
version: v1
prior-version: 07-architecture_read_path_v0.md
status: approved
approval: approved by Eliott Jacopin, 2026-12-11 (decisions 1, 2 and 3a)
decision-required: approve the mix and the prune
---

## What this means for the next step

**The store keeps one read path.** A read asks the operating system which files changed since the last read and reads only those (option B). When the system may have lost a change, the read falls back to checking the node files (option A). Each write also keeps a shared snapshot file up to date, so that other processes answer reads from it without loading a store of their own (option E). The typed decoding (option D) stays, as Eliott decided on 2026-12-10. Today's full walk of every file stays only as the verification behind `read_verified` and after a git operation. It is no longer a way to read.

**What it buys, measured.** A warm read with nothing changed falls from 116 ms, 178 ms and 486 ms (Linux, macOS and Windows runners, 16 000 nodes) to 3.2 µs, 2.2 µs and 20 µs (T-E-ubuntu-wrn-16000x1, T-E-macos-wrn-16000x1, T-E-windows-wrn-16000x1). The cost stays the same from 160 to 16 000 nodes. Thirty reader processes serve 5 000 reads/s on Windows, 23 000 on the Mac and 390 000 on Linux (E-SQ3-bicmsi-procs_p30_w0, E-SQ3-mac-procs_p30_w0, E-SQ3-dlb2-procs_p30_w0), against a line of 300. They use 0.3 to 0.5 GB in all, where thirty stores would use 30 GB.

**What it does not buy.** A read right after a change, and the write itself, still grow with the size of the campaign under every option. At 16 000 nodes with 10x history on Windows, the read after a change takes 6.3 s, and 66% of it is rebuilding the reverse index (P1-bicmsi-warm_read_after_change-16000x10). A write takes 0.15 to 0.69 s on the lab hosts. None of A, B, D or E addresses either cost. The two notices already filed name the next levers, starting with updating the reverse index in place (measured at 6 to 44 µs against a 0.5 to 3.9 s rebuild).

**Eliott decides** (section 7):
1. Approve this mix.
2. Approve that the prune deletes the read setting, so that no runtime choice of read path is left.
3. Choose whether every store publishes the snapshot, or only stores opened for readers. The snapshot costs a write 3 to 7% more on Mac and Linux and 17 to 49% more on Windows, and it takes 160 MB of disk at 16 000 x 10.

## 1. In plain language

A campaign is a folder of small files. Before the redesign, every read looked at every file to see whether it had changed: 208 000 files at the size we aim for. The redesign stops looking at files it has no reason to suspect:

- **B** asks the OS for the names of the files that changed since the last read. When nothing changed, a read is a check of that list plus a lookup in memory.
- **A** is what B falls back on whenever the OS's list may be incomplete. It checks only the node files and trusts the history files by name. A git operation triggers one full verification of the history files.
- **E** writes the campaign's current state to one shared file after each write. Many reader processes, such as one per agent, read that file directly instead of each loading the campaign.
- **D** turns file text into values faster when files do have to be read.

## 2. Each option against its gate

The gates are those of R08 section 3, fixed before anything was built. Row ids are those of `09-findings_redesign_v0.md` unless a leaf report is named.

| Option | Gate (R08 §3) | Evidence | Verdict |
|:--|:--|:--|:--|
| **A**: check the node files only, trust history by name, with the guard | The I10 oracle passes on three OS. A same-name rewrite of a history file is caught at the next git operation or diagnostics | Oracle green on the Mac, Linux (dlb2) and Windows (bic-msi) (`leaves/store_a_check/01-report.md`, section 5). The rewrite is caught, and red was seen with the guard removed on the Mac and bic-msi (same report). The engine suite is green on all three hosted runners at 9b6bfa86 | **kept**, as the fallback for B |
| **B**: ask the OS what changed, with A as fallback | Its real ceiling is 2x or more on the warm read on every OS. The Linux fix shows zero missing files | 119 000x, 93 000x and 1 556x over A on the Mac, Linux and Windows (`leaves/store_b_notifications/01-report.md`). The oracle passes on Linux with a `git checkout` burst into new directories, seen falling back to A (same report, section 2) | **kept**, as the read path |
| **E**: the shared snapshot | 300 reads/s with 30 readers. Total memory clearly below 30 GB. No torn read | 23 187, 386 792 and 4 989 reads/s (E-SQ3-mac-procs_p30_w0, E-SQ3-dlb2-procs_p30_w0, E-SQ3-bicmsi-procs_p30_w0), and with a writer running (E-SQ3-mac-procs_p30_w1, E-SQ3-dlb2-procs_p30_w1). Memory 0.46 GB on the Mac and 0.32 GB on Linux; not sampled on Windows. No torn read in 25 million calls on the Mac and Linux, and the planted-torn-page test holds the contract (`leaves/store_e_snapshot/01-report.md`) | **kept**, for every reader outside the writing process |
| **D**: typed decode, one `rev` encode | Decode is 10% or more of a path after A and B, and the change gains 2x or more on that stage | 10% met on Linux only (`cold_open`, 34.5%, `leaves/p1_rerun_after_ab/01-report.md`). The gain on the stage is 1.77x on Linux, 1.85x on the Mac and 1.70x on Windows (`leaves/store_d_typed_decode/01-report.md`), so the 2x line is not met | **gate not met. Kept on Eliott's decision of 2026-12-10** (the gain is measured) |

**Both lenses.**
- **Against the study's lines**, A alone stays above the flat-cost line on every host (L-A-mac, L-A-dlb2, L-A-macos, L-A-ubuntu, L-A-windows): a constant factor, as R07 predicted.
- **Against the baseline per OS**, A's warm-read gain is 5.9x on the Mac, 5.1x on Linux and 26.5x on the Windows runner, lower bound 20.3x (H05, G-A-wrn-16000x1). Eliott's Windows ruling (ship A where its gain is in the Mac and Linux range) is therefore met.
- **B and E remove the walk.** Their warm read is a time at the clock's floor, not a ratio to quote (H06 and H07 are bounded by the clock).
- **B and E cannot be told apart on a warm read** (T-B-ubuntu-wrn-16000x1 against T-E-ubuntu-wrn-16000x1), because E's in-process read is B's read. **E alone reaches the fleet line on all three OS.** B's Linux fleet value is one lookup per reader, not a fleet result (B-SQ3-dlb2-procs_p30_w0).

## 3. The chosen path

```mermaid
graph TB
    subgraph read [A read in the writing process]
        direction LR
        r0[read] --> r1{git operation seen?}
        r1 -- yes --> rv[verify every history file once<br/>today's walk]
        r1 -- no --> r2{gap in the OS's list?<br/>overflow, burst, error,<br/>new directory, macOS late event}
        r2 -- yes --> ra[A: check the node files once]
        r2 -- no --> rb[B: read only the files named]
        rv --> rd[rebuild derived views if stale]
        ra --> rd
        rb --> rd
    end
    subgraph write [A write, under the lock]
        direction LR
        w0[write] --> w1[revalidate: B; on macOS A's check]
        w1 --> w2[write the files, D's one encode]
        w2 --> w3[patch the snapshot in place<br/>rename only under the lock]
    end
    subgraph fleet [A read in another process]
        direction LR
        f0[SnapshotReader] --> f1{snapshot replaced?}
        f1 -- yes --> f2[reopen]
        f1 -- no --> f3[answer from the mapped pages,<br/>stamp checked]
        f2 --> f3
    end
    read --> write
    write --> fleet
```

In the code this means the following:
- `Store::refresh` keeps one arm, `revalidate_notified`. `revalidate_nodes` stays as its fallback, and `verify_all` stays behind `refresh_verified`.
- `refresh_for_write` keeps A's check on macOS, because FSEvents delivers late.
- `Entries::revalidate`, today's walk, remains only where `verify_all` and `Store::open` use it.

## 4. Contracts the mix changes, and the guards that hold them

| Contract | Under this mix | Guard |
|:--|:--|:--|
| **I10 for history files**: a cached read equals a cold read | Narrowed, as approved with v0, to "for every change a real actor makes". A value-changing same-name rewrite of a history file is seen at the next git operation (a change to HEAD or the index) or at `read_verified`, not at the next read. A line-ending rewrite changes no value and needs no detection | The git stamp is taken before the first walk. Any HEAD or index change triggers one full verification. The rewrite test is red without the guard (`leaves/store_a_check/01-report.md`). The I10 oracle runs on the one path after the prune |
| **Notification completeness** | Not trusted. Every gap makes the next read run A's check once: overflow, burst, error, a directory appearing, and on macOS a flagless or late directory event | `tests/notify.rs`, one case per gap kind. The oracle's `git checkout` burst on Linux |
| **Listing metadata on Windows** (amendment A2) | A revalidates node files from the directory listing's metadata | The first use of a listing's metadata for a file is confirmed by one stat, because the listing may lag after a rename-published file |
| **The snapshot's writer** | Only a writer, under the lock, brings `.rdm/snapshot` up to the files. It patches the file in place for creates and deletes (amendment A7). A reader never rebuilds under the writer's lock: it builds aside, one builder at a time, and takes the lock only for the rename (`10-architecture_concurrency_model_v0.md`) | Lock-trace rerun: 0 failed runs of 36 with a writer, no build installed, dropped or found busy (H08). The longest writer wait is 59 ms in one Mac cell and microseconds everywhere else (H09, K-mac-procs_p30_w1) |
| **Torn reads** | A reader trusts a page only if its stamp matches the table | `a_torn_page_is_stopped_by_its_stamp` (`tests/snapshot.rs`) is red without the stamp check |

## 5. Costs that remain, measured, not argued away

| Cost | Measured | Next lever |
|:--|:--|:--|
| Read after a change: the derived views are rebuilt | 6.30 s at 16 000 x 10 on bic-msi under E, 66% reverse index (P1-bicmsi-warm_read_after_change-16000x10); 0.46 s at 16 000 x 1 on the Windows runner; 767 ms of 980 ms on the Mac at 16 000 x 10 (`leaves/store_a_check/01-report.md`) | `09-notice_derived_views_after_change_v0.md`. The incremental reverse index's ceiling is 6 to 44 µs against a 0.5 to 3.9 s rebuild |
| The write | Slope near 1 under every setting (A-SQ2-mac-wrp-h10, E-SQ2-dlb2-wrp-h10). 0.15 to 0.69 s at 16 000 x 10; a few times faster than the baseline at most (G-E-wrp-16000x10) | `09-notice_tree_rev_per_write_v0.md` |
| E's publish on a structural write | +6.5 to +15 ms on the Mac, +11 ms on Linux (3 to 7%); +108 to +297 ms on Windows (17 to 49%) (`leaves/store_e_incremental_publish/01-report.md`) | Decision 3 below; then the same notice as the write |
| The snapshot file | 160 MB at 16 000 x 10 | Decision 3 |
| The first read after `git add`, `commit`, `checkout` or the first `git status` after a change | One full history verification at today's price | None proposed. It is the price of the I10 narrowing |
| Windows: the engine lists history directories at about 6x per name what the standalone listing costs (1 600 nodes) | `leaves/store_a_check/01-report.md`, section 2 | Open flag. It matters only on A's fallback |
| Not measured | E's memory and torn-read counters on Windows. A and B over A on bic-msi itself (AR-A-bicmsi, AR-B-bicmsi). The Mac drift control sits outside 1.0, so Mac gains carry that bias | Covered by the hosted Windows runner and the guard tests. Named, not closed |

## 6. What the prune does (`prune_to_chosen_mix`)

- **Delete:** `ReadPath`, `Options.read_path`, `ReadPath::from_name`, the three-way match in `Store::refresh`, and the CI bench loop over read settings. The `notifies()` checks become unconditional.
- **Keep:**
  - `revalidate_nodes` (the fallback);
  - `verify_all` behind `refresh_verified`;
  - `revalidate`, only where `verify_all` and `open` call it;
  - the snapshot publish (subject to decision 3);
  - the lock-trace and profile features.
- **The oracle:** the I10 oracle runs once, on the one path, so the per-setting loop goes.
- **The bench:** it keeps the `read_setting` column, holding the chosen value, so the baseline's and the redesign's rows still join.
- **Any bench dispatch** after the prune is a new run version under a new harness pin.

## 7. Decisions for Eliott

1. **The mix:** B as the read path, A as its fallback and for writes on macOS, E for the fleet, D kept, today's walk as verification only. *Recommended.*
2. **The prune deletes the read setting.** No runtime choice is left, and comparing against the old path needs the tagged baseline build (`rdm-redesign-*` tags, local). *Recommended,* by the no-accretion rule. The alternative of keeping a hidden setting for the bench keeps three code paths under test for one product path.
3. **Who publishes the snapshot:**
   - **(a) Every store publishes it.** One write path, and every campaign is ready for a fleet. Costs as in section 5.
   - **(b) Only a store opened for readers publishes it**, through one `Options` flag on the write side. A writer with no fleet pays nothing, but there is a second write path to test, and a reader that arrives first must wait for a first build.

   *Recommended: (a).* The product's consumer is the agent fleet, and (b) brings back a fork the prune exists to remove. The Windows write cost then joins the write's open line in section 5.

## 8. Approval

| Who | Date | Decision |
|:--|:--|:--|
| Eliott Jacopin | 2026-12-11 | 1. The mix: approved. 2. The prune deletes the read setting: approved. 3. Who publishes the snapshot: (a), every store |
