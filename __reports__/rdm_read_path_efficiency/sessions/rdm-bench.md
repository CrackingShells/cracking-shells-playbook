# Session hand-off: rdm-bench (`bench_generator`, `bench_cells`)

Written by the sub-coordinator on the branch of the group's last leaf. Nothing was merged into
`feat/rdm-read-path`, nothing was pushed, no roadmap status was touched, no file outside the two leaves'
globs was edited. The branches are **stacked**: `task/rdm-read-path-bench_cells` contains every commit of
`task/rdm-read-path-bench_generator` (merged in four times as the generator's fixes landed).

## How to merge

1. Merge `task/rdm-read-path-bench_generator` first (head 9394cb4, `--no-ff`). On its own, clippy
   `-D warnings` is red on dead code (`generate_master` and the lock/sidecar cluster behind it), because the
   `generate` arm of `main.rs` belongs to `bench_cells`. That red clears with the second merge: merge the two
   back to back and run `hygiene.py bench_generator` on the merged tree, or with `--skip clippy`.
2. Then merge `task/rdm-read-path-bench_cells` (leaf head 6925187; this hand-off commit sits on top of it).
   Its own commits are the ones after the last generator merge; the generator commits it carries are already
   in `feat` after step 1, so a rebase skips them by patch id.
3. Run each leaf's hygiene at its own head, below this hand-off commit:
   `uv run crates/rdm-bench/study/hygiene.py bench_generator --skip clippy` (generator head) and
   `uv run crates/rdm-bench/study/hygiene.py bench_cells --base task/rdm-read-path-bench_generator` (cells head
   6925187). After step 1+2 on `feat`, plain `hygiene.py bench_cells` should pass.
4. Both leaves' `target/` dirs (about 0.7 GB each) are still in their worktrees for your cleanup.

## Leaf `bench_generator`

| | |
|:--|:--|
| Branch, head | `task/rdm-read-path-bench_generator`, **9394cb4** |
| Report | `__reports__/rdm_read_path_efficiency/leaves/bench_generator/01-report.md` (supersedes the design note `00-design.md` where they differ, e.g. the hash) |
| Gates (exit codes) | `cargo test -p rdm-bench --locked`: 0 (12 unit, 19 in `--test generator`); `hygiene.py bench_generator --skip clippy`: 0 (rerun by me at 9394cb4); clippy `-D warnings -A dead_code`, default and `--features profile`: 0; clippy without `-A dead_code`: **red, known and explained** (above) |
| Verifier | fresh Sonnet, attacked head 28148f4. Holds: history shape, durability tier, `GenFs`, hash independence, key. Broken, then fixed in 796aeb9..d083a5f and re-covered by mutants 19 to 32: two generators of one key destroyed each other (D1, now a per-key lock), read-only temp leftovers blocked the next run (D2, `make_writable`), reuse trusted counts only (D3, `masters/<name>.hash` sidecar checked on reuse), `generator_sha` depended on line endings (D8), `Spec.seed` doc (D10) |
| Mutants | 5 gate mutants and 27 more, all red except one explained survivor (a comment link that never joins the `GenFs` mirror: nothing reads it) |
| Gate not fully met | "time to generate 16k x 10x measured": **partly**, by my ruling. Measured: 160, 500, 1.6k and 5k aged (4.2 s, 26.9 s, 267 s, 2,684 s), 16k fresh (901 s). Fitted `c0 + 4.0 us*nodes + 0.95 us*files` per call, predicted 5k to 7%. 16k aged is extrapolated at about 8 h (7 to 10 h), not generated. The pilot (P7) must generate it and record the true time |

## Leaf `bench_cells`

| | |
|:--|:--|
| Branch, head | `task/rdm-read-path-bench_cells`, leaf head **6925187** (stacked on the generator head 9394cb4) |
| Report | `__reports__/rdm_read_path_efficiency/leaves/bench_cells/01-report.md` |
| Gates (exit codes) | `cargo test -p rdm-bench --locked`: 0 (27 unit, 23 in `tests/cells.rs`, 19 in `tests/generator.rs`); clippy `-D warnings`: 0 on default, `--features rdm-bench/profile` and `x86_64-pc-windows-msvc`; `cargo fmt --check`: 0; `hygiene.py bench_cells --base task/rdm-read-path-bench_generator`: 0 (rerun by me at 6925187); `check_coverage.py --help`: 0 |
| Verifier | fresh Sonnet, attacked head 9ca8d06. Holds: file mtimes on copy to the ns, `black_box` and the timed region, cold against warm, syscall signature of every cell it ran, planted delay (+0.6%), host probes, `study_contract.py check` OK on a 60-job matrix. Defects found and fixed in e891b8a..6925187, each with a mutant: delete cells broke under `--k`/`--warmup`; only iteration 0 was held to the signature; `check_coverage.py` passed cells never measured; `harness_sha` silently `unknown`; ignored `--seed`; nominal window times; stale-copy abort; the matrix's own load shutting its gate; reset-mtimes copy seen only by a unit test; a duplicate of the generator's `Fnv1a` |
| Mutants | every gate-listed mutant red, plus the engine's second `fs.stat` in `load_file` (temporary patch, never committed), the Windows pass dropped, a gate off by one, a disabled shuffle, and the verifier-driven ones. Uncovered by design: nothing (the planted delay leaking onto `read` was closed) |

Registry matches the 45 names of `cells_expected.csv`; 43 are measurable, 2 (`ceiling_decode_typed`,
`ceiling_digest`) are `Unsupported` and written as excluded rows with their reason (see finding 1).

## Findings for the coordinator

Decisions only you can take come first.

1. **Two cells cannot be built inside the frozen files.** `ceiling_decode_typed` needs `serde_json` as a normal
   dependency of `rdm-bench` (it is a dev-dependency). `ceiling_digest` needs the engine's `cache::digest`
   (`pub(crate)`); a hand copy was refused because it can diverge. Both are registered and write excluded rows
   `unsupported: <reason>`; `check_coverage.py` fails on them unless `--allow-unsupported ceiling_decode_typed,ceiling_digest`
   is passed. Also frozen: `windows-sys` features for the Windows filesystem name and a free-memory check
   (`--filesystem`, `--max-processes` flags are the fallback). Digest MB/s is still available from the profile
   build's `load_file.digest` span with bytes.
2. **Engine entry points that are not public** (engine files belong to another leaf): a `CachedCampaign` accessor
   returning `&Store` without revalidating (for `ceiling_read_no_revalidate`, now a quotient loop with 1 ns
   resolution, about 10% of a 10 ns lookup), and `layout::RecordKind` directory names (three literals, asserted
   against a generated campaign).
3. **`rdm-bench` has no lib target.** Tests drive the built binary (`CARGO_BIN_EXE_rdm-bench`) or `#[path]`-include
   leaf modules. A `src/lib.rs` would be outside every leaf's globs. Recommended for the redesign's rerun.
4. **Generating 16k x 10x through the store takes about 8 h per host** (quadratic: the read path is paid on every
   write). CI cannot generate 5k aged or above in a job (R01 already foresees dropping the cell, with an
   evolution-log entry). A master keyed without the engine version stays valid for the redesign's rerun, so it can
   be generated once and reused. The matrix at 16k x 10x is about 8 h on the Mac for n = 10, of which the run copy
   (about 24 s per 208k files, 3x the design estimate) is about half. `clonefile` is the obvious lever and the
   verifier's judgement is: valid on APFS only, keeps mtimes, but the clone starts with a cold page cache, so
   `cold_open` would mean something different there. Not built.
5. **Spec defects.** (S1) R01 and the leaf say a warm read makes "1 list"; the code makes 3 (one per record
   directory) and a cold open 4. (F4) the engine exposes no byte hash (`cache::digest` is `pub(crate)`), so the
   spec's "a hash the engine already exposes" is unsatisfiable; FNV-1a 64 over (path, length, bytes) is the
   algorithm of record, `std::hash::DefaultHasher` being unspecified across Rust releases. (F7) R01's "about 176k
   records" omits the 32,000 comments: 208,000 files at 16k aged (13 per node), 32,000 fresh (2 per node), each
   measured by directory walk at five sizes. (C1) the scaffold's `SIZES x HISTORIES` loop would run cells that
   were never expected; the matrix follows `cells_expected.csv`, embedded. (C2) no "racy" warm-read cell exists in
   `cells_expected.csv`, although R01 Part 1 and the leaf's gate list it; none was built. (C3) `signature_ok` is
   "NA when excluded" in the dictionary but a mismatch needs an excluded row with `signature_ok 0`.
6. **Dictionary edit for you at merge:** `dictionary.stages.json` should say the `unattributed` row's time is in
   `inclusive_ns` ("or the share no span covers"; `exclusive_ns`, `min_ns`, `max_ns`, `bytes`, `mb_per_s`, `track`,
   `file`, `line` are NA, `hits` 0). It is clamped at 0 (the column is bounded below), and a run whose spans cover
   more than the wall also writes a `harness.over_coverage` span row with the clamped amount, so the closure
   control can see it. Two more harness span rows exist: `harness.writer_lock_wait` (hits = lock acquisitions).
7. **For `seams`:** profile-off runs DO write system-call rows to `stages.csv` (`kind=syscall`, one per `Fs`
   method, from `CountingFs`, armed in both builds); span rows exist for profile-on runs only; `unattributed` is
   written in both (wall less the exclusive span time, or less the time in calls). `mb_per_s` is NA on syscall rows.
   Every kept row carries `signature_ok = 1`; a mismatch is an excluded row with reason `signature_mismatch`.
8. **For the run leaves:** every host's matrix call must pass `--filesystem` and `--av-state` (and
   `--run-location` on CI) because the defaults are `unknown` and `na`; real runs pass `--origin real` (default is
   `pilot`); set `RDM_BENCH_SHA`, `RDM_BENCH_RUSTC` (the matrix refuses `unknown` for real) and `RDM_BENCH_HOME`.
   Windows two-pass coverage (`runner_temp`, `workspace`) is enforced by `check_coverage.py --host windows`. The
   memory gate refuses a process count needing more than 70% of physical RAM (excluded row `memory`; `p30` at 16k
   x 10x on this 36 GB Mac), and uses physical RAM, not available memory. Windows has no memory gate (frozen
   `windows-sys` features). After a busy job the matrix waits, bounded to 15 min and without rows, for its own load
   to decay before the gate attempts, so the attrition record shows external load only.
9. **For the analysis:** `conc_threads_*_w1` rows must be keyed on `writes` and `writer_locks`: with one handle
   behind a plain `Mutex`, the writer starved (0 writes in 6 to 8 s at 4 and 16 readers at 160 aged). That is
   recorded, not hidden: writes per second in `throughput.csv`, the writer's wait as a `harness.writer_lock_wait`
   row, and `check_coverage.py` warns on a `_w1` cell whose writer wrote nothing. The `reads_per_s` of such a row
   is a writer-less number. The repo has no consumer sharing a `CachedCampaign`; the only statement is the doc of
   `CachedCampaign::read` ("a server shares the handle behind a mutex").
10. **Negative control will probably read above its line on the Mac.** The profile-on build costs +5.4% (3.9 to
    6.7% per pair, wall +3.3%) on `warm_read_nochange` at 500 aged against the 3% line. A finding for the profiler
    and engine spans, not a bench bug.
11. **Write cells measure the steady state of a writer:** later iterations re-read the files written in the
    previous 2 s (racy publish), so reads per iteration exceed the iteration-0 signature (160 aged, vs iteration 0:
    create 16 vs 3, replace 10.5 vs 3, move 11.5 vs 4, comment 8.5 vs 2, delete 19.5 vs 13, batch 28.5 vs 12). The
    effect shrinks at 16k where a write takes about 1 s. Stated in the cells report.
12. **Generated records are small and uniform** (479 B average, fixed status/actor/op_id lengths, comments on the
    node itself, no cross-links, the same 20-ary breadth-first tree for every seed, no existing 10-node subtree).
    Limits for byte-proportional stages (P1 shares, P3 digest MB/s) and for the reverse index; `seed` is not a
    replicate for depth- or fan-out-dependent effects. The prior probe's records were the same scale (about 510 B).
13. **Not in the key:** engine, `rdm-schema` and codec versions. A cached master stays "fresh" across an engine
    change; the sidecar and `master_hash` in `runs.csv` are the only detectors. Intended (reuse across the
    redesign) and documented. `.gitattributes` has no `eol=lf` rule for `*.rs`; the generator hashes its own
    source with CR removed, so no change is needed.
14. **`generator.rs` is large** (about 1.3k lines after the lock and sidecar). The per-key lock (heartbeat,
    takeover of a lock silent for 30 s, bounded wait of 24 h) is there because losing an 8 h generation to a
    second caller is the failure it prevents; a frozen holder (more than 30 s) can still be taken over, and one
    master is published anyway.

## Estimate of spend

Not priced from usage: I had no usage figure per subagent. Subagent token counts reported on completion (they
include cache reads, so they overstate fresh input): generator implementer about 0.3M over its last turns
(204 and 90 tool calls in the two long ones), cells implementer about 0.35M plus 0.1M, generator verifier 0.25M,
cells verifier 0.28M, four design-note and fix round trips included. At Sonnet prices that is on the order of the
plan's lines for these two leaves (15 + 8 and 25 + 8, plus 8 for the session); the two verifiers each found
real defects, and the cells leaf needed about twice its planned review rounds. The coordinator should read the
exact figure from the sessions' usage. Wall time was dominated by the generator's measurements (5k aged, 45
min, run under `nice -n 10`).
