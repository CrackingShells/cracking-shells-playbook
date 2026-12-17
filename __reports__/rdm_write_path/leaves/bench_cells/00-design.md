# bench_cells: design note

Leaf `instruments/bench_cells`. Written before the cells; the implementer proceeds unless a cell or grid below is not in the leaf spec (none is).

## What it means for the next step

After this leaf the baseline runs (four hosts) and every phase A leaf's Mac probe can time each write the battery asks about (C1 write slope, C2 k sweep and refusal/dry-run, C5 memory per process, C6 projection, C8 writers among readers). A cell whose effect calls differ from its signature is excluded before its timings count, so a wrong cell cannot poison a finding. Nothing new is measured about the engine here.

## Reuse (nothing is rewritten)

| Reused | By |
|:--|:--|
| `write.rs` `Write` state, `prepare`, `settle_aged`/`backdate`, `subtree`, `fresh_id`, `edit`, `batch` | all six write cells (one `Kind` each) |
| `write_calls`/`Plan`, the `PROLOGUE`/`*_EFFECT`/`INTENT` call constants | the six signatures (a new `Plan` per kind) |
| `producer_header`, `dir_node`, `leaf_node` (generator) | ops |
| `CountingFs` journal, `ceiling_for_reads` | reads are a ceiling, effects an equality: a leaf that makes reads incremental stays green |
| `concurrency.rs` `ReaderPool`, `reader_main`, line protocol, `Series.peak_rss_bytes` | writer role is a second child role on the same pool and protocol |
| `matrix.rs` `parse_expected`, `--skip`, `session_plan`, journal restore | grids, projection exclusion, restore of writer processes' files |
| `budget.py` `role_grid`, `per_host`, `emit_grid` | write-path grids and their pricing |

## Cells, signatures, cost at 16k x 10

Only the `_process` tier (no fsync twin: the battery asks about algorithm cost, today's fsync twins stay for P2). Effect counts are exact; stat/list/read counts are today's, held as a ceiling.

| Cell | What one iteration does | Effects (signature) | Today's cost at 16k x 10 |
|:--|:--|:--|:--|
| `write_move_dir_process` | moves a directory holding a subtree of `FANOUT` (20) nodes to another parent; alternates between two parents | 1 put (the directory), 1 create (amendment), intent record | one write (about 0.2 s Mac): the subtree term W2 removes shows only after A |
| `write_rename_dir_process` | renames that directory (same parent) | same as above, nodes read: node and parent | same |
| `write_batch_1_process`, `write_batch_100_process` | k replaces in one batch (k = 1, 100); with `write_batch_10_process` the C2(a) sweep | k puts, 1 amendment, intent record when k >= 1 puts + 1 create (>= 2 effects) | one write each; k = 100 adds 100 node reads and puts |
| `write_refused_batch_10_process` | 9 replaces then a create whose name collides with a sibling (`name_collision`, structural); the cell asserts the error is `InBatch{index 9, Invalid{NameCollision}}` | none: no put, create, delete, intent or sync | planning only: the plan's cost without I/O |
| `write_dryrun_batch_10_process` | the batch of 10 replaces with `dry_run: true` | none | same |

The 100 leaves a k = 100 batch needs exist from 160 nodes (the generator's leaves).

Not built: fsync twins of the six; a move across directories of leaves (today's `write_move_process` renames a leaf and is unchanged).

## Step 3 cells

- `conc_procs_p30_w4`: 26 snapshot reader processes and 4 writer processes (a new `writer` child role of the same `reader` subcommand and pool). A writer opens a `CachedCampaign`, and once per second does the next op of today's mix (create a leaf, replace, rename, comment, batch of 10) on its own scratch directory and its own leaves, so two writers never present the same `expected_rev`. Each prints `second=i writes=n`, `max_rss_bytes`, and the paths it touched (the parent journals them, so restore still works). `peak_rss_bytes` of the row is the maximum over all 30 processes (C5); a torn read is a read that returns an error, which already fails the child and excludes the run as `child_failed`, which `check_coverage.py` reports: no new column. The memory guard counts 4 store handles. Its signature is the existing window hold (no read calls on a pure thread window; nothing is held for processes).
- `project_outline`: registered with a stub body and excluded by the `skip_reason` column of the grid (`needs GraphView (graph_view)`), merged into `--skip` by the matrix (revised after verification; first built as a built-in list), so every matrix run (including the per-leaf probes) writes excluded rows with that reason and `check_coverage.py` counts them as declared skips. `graph_view` deletes the entry and fills the body.
- Grids: `budget.py --emit-grid --grid NAME` writes `write_leaf_probe` (profile-on write cells, 1.6k and 16k x 10, n = 3) and `write_path` (profile-off write cells, 160..16k x history 1, 10, n as the battery; the conc cell and the projection cell at 16k x 10). `matrix.rs` embeds both files and resolves the names `write_leaf_probe`, `write_path_baseline`, `write_path_after_a`, `write_path_after_b` (the three dataset versions run one grid; they are three names for one file until a leaf makes them differ). `--emit-grid` also prints each host's projected hours from the model. `data/write_path/{baseline,after_a,after_b}/<host>/` are created by the runs, not here (the manifests need real data).

## Cost of the leaf's own runs

Smoke only: a 160-node grid on the Mac, one run per cell. No master is regenerated.
