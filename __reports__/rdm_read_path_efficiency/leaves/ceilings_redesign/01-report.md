# ceilings_redesign: B's real ceiling and the two uncovered stages (report)

## What this means for the next step

- **B passes its 2x gate on every OS, and the gate could not have failed.** Once the walk is gone a read costs under 1 ns here, against 0.64 to 42.9 s for today's warm read. That ceiling only bounds B from below; B's real floor (draining the OS notifications and the fallback walk after a missed event) is `store_b_notifications`' measurement, not this leaf's. Build B only if that leaf's own gate holds.
- **The reverse index is a clear target.** Updating it for one changed node takes 6 to 44 microseconds; rebuilding it takes 0.5 to 3.9 s on the same handle, about 87 000x to 91 000x on all three hosts. Today the rebuild is 34 % (Mac) and 38 % (dlb2) of a read after one change at 16 000 x 10x (P1 stage `entries.build.reverse`), so removing it takes a third of those reads.
- **Batch application gains at least 8x on its own stage on all three hosts**, as a lower bound, which is 37 % (Mac) and 49 % (dlb2) of a 10-op batch (P1 stage `run.apply`): the batch would fall by about 32 % and 43 %, derived by Amdahl. Floors after A and B should be measured against these rows.

## Rows, 16 000 x 10x, profile on, 3 runs each, harness `4d651721b85e`, master hash `bb0d5d525f93a003` on all hosts, every signature ok, nothing excluded

| Cell (what its `median_ns` is) | Mac | dlb2 | bic-msi |
|:--|--:|--:|--:|
| `ceiling_read_unchecked`, ns per call | 0.323 | 0.418 | 0.965 |
| Today's warm read (`warm_read_nochange`), median [min, max] | 836 ms [827, 844] (3 profile-on runs) | 636 ms [634, 636] (3 profile-on runs) | 42.9 s [41.3, 44.1] (16 profile-off runs; none profile-on) |
| `ceiling_reverse_index_incremental`, one `replace_record`, median [min, max] | 5.95 us [5.80, 5.95] | 7.33 us [7.10, 7.34] | 43.5 us [42.2, 50.4] |
| same runs, `ReverseIndex::build` (stage `ceiling.reverse_index_rebuild`) | 517 ms [512, 520] | 667 ms [648, 683] | 3.94 s [3.85, 4.26] |
| `ceiling_plan_batch`, one `Campaign::open`, median [min, max] | 60.5 ms [56.4, 62.8] | 88.6 ms [88.2, 89.0] | 351 ms [338, 542] |
| same runs, 10 sequential `Campaign::insert` (stage `ceiling.plan_ten_inserts`) | 482 ms [447, 522] | 726 ms [723, 731] | 3.10 s [3.09, 3.41] |
| plan ratio (inserts over open) | 8.0x | 8.2x | 8.8x |

Each pair comes from one host, size and run, so no ratio extrapolates from 1 600 x 10x. Data: the three hosts' `runs.csv` and `stages.csv` were read from their run directories and are summarised here; they are not committed (the study's datasets are the baseline's).

## B's gate, read as written

Two or more times on the warm read on every OS: the ceiling is 1.5e9x (dlb2) to 4.4e10x (bic-msi), so yes on all three. **It can only pass**: it times a field read, so its ratio is bounded by the cost of today's read and by nothing B pays. What B's ceiling assumes about missed events, independent of the notification crate chosen: on Linux none (watch each new directory, then list it once: 0 of 170 100 paths missed in the notification probe); on Windows the no-overflow case (`ReadDirectoryChangesW` can overflow and `notify` 8.2.2 reports nothing, so a read after an overflow falls back to option A's walk, bounded by the `list_with_meta` rows); on macOS none, which no probe has checked and is labelled untested.

## What each bound says, and its limits

- **`ceiling_plan_batch` is a lower bound of the one-pass gain.** `Campaign::open` is the only one-pass derivation reachable from outside `rdm-schema` and it also validates every node, so a real one-pass costs less than the timed open. A pass (the open well below the inserts, here 8x or more) says one-pass application gains at least that much on this stage; a fail would have said the bound was too coarse to decide, never that a one-pass would not gain. The node vector is made outside the timed region, as today's `run.clone` is a stage of its own.
- **`ceiling_reverse_index_incremental` is also conservative for the gain**: the rebuild is given the comments and amendments already collected, where today's stage collects them again.
- Both cells check themselves before the first timed iteration (the incremental result equals the rebuild; the one-pass campaign equals the ten inserts and differs from the campaign before), so a cell that did less work fails the run.

## The baseline rows are superseded

`ceiling_read_no_revalidate` (baseline P3 rows on Mac, dlb2 and bic-msi 1 600 x 10x) timed a map lookup, not a read (cell defect F6 of the findings report). Its cell is deleted from `ceilings.rs`; its rows stay in the baseline datasets and its `path` and `ceiling_mode` values stay in the dictionary, marked superseded by `read_unchecked`. `figures.py` and `simulate.py` still name it; that stays valid and is left to the findings leaf.

## Findings

1. **The bic-msi baseline warm read at 16 000 x 10x is 16 profile-off runs, not one** (the brief had expected one run with no interval): median 42.9 s, range 41.3 to 44.1 s. There is no profile-on run on bic-msi, so the ratio above compares profile-on ceilings to a profile-off baseline (about 5 % apart in the pilot, immaterial against 10^10). There is also no 16 000 x 10x P1 stage row on bic-msi for the two stages, which is why this leaf measured the comparator in the same run.
2. **bic-msi ran 33 min against 6 min projected** (ratio 5): the working copy of the 16 000 x 10x master took about 134 s per session and the open about 199 s; the cost table's model amortises one open across the three cells of a session, as the run did (3 sessions for 9 jobs). Mac took 2 min (projected 8 s) and dlb2 1 min. Load: Mac 4 to 8 (another agent's builds, recorded in `load_avg_1m`), dlb2 1.2 to 1.5, bic-msi not recorded.
3. `budget.py` now carries a per-cell exception (`BEYOND_PROBE_MAX`) so the three cells have bic-msi 16 000 x 10x rows without lifting the probe cap for any other cell, and the measured warm-open setup (`WARM_OPEN_16K_S`); `cells_expected.csv` and `cost_table.csv` are regenerated from it.
4. `matrix --ignore-builders` is refused for a real run, so the Mac run waited for this leaf's own test run to finish; other agents' load is a covariate, not a gate.

## Left behind and deleted

Deleted at hand-back: `~/rdm-redesign/ceilings_redesign` on dlb2 (source, target, binary, `out_dlb2`), `%USERPROFILE%\rdm-redesign\ceilings_redesign` on bic-msi (source, target, binary, `out_bicmsi`, logs) and the Mac scratch directory. Reused: `read::prepare_warm`, `Warm`, `Reported`, `no_calls`, `ceiling_row`, `CachedCampaign::read_unchecked_for_bench`, `ReverseIndex::build` and `replace_record`, `Campaign::open` and `insert`, the engine's `span!` macro for the comparator stages.
