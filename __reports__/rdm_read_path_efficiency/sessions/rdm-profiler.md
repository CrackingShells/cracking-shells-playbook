# Session hand-off: rdm-profiler

Group `rdm-profiler`, level 1 of `rdm-read-path`: leaves `profiler_crate` [verifier] and `engine_spans`. Nothing was
pushed, merged or ticked. Both branches are ready for the coordinator to rebase and merge.

## Leaves

| Leaf | Branch | Head | Reports |
|:--|:--|:--|:--|
| `profiler_crate` | `task/rdm-read-path-profiler_crate` | the commit that adds this file (the leaf's own head is `f716fc8`) | `__reports__/rdm_read_path_efficiency/leaves/profiler_crate/00-design.md`, `01-report.md` |
| `engine_spans` | `task/rdm-read-path-engine_spans` | `42fafc6` | `__reports__/rdm_read_path_efficiency/leaves/engine_spans/01-report.md` |

Worktrees (with their `target/` dirs, left for the coordinator to remove at merge):
`/Users/hacker/Documents/tmp/claude-worktrees/cracking-shells-playbook/rdm-read-path-profiler_crate` and `.../rdm-read-path-engine_spans`.

## Gates

Exit codes are the implementers' reports; I reran `hygiene.py` on both branches myself (it printed "hygiene ok").

| Gate | profiler_crate | engine_spans |
|:--|:--|:--|
| `cargo test -p stichotrope-rs --locked` | 0 | n/a |
| `cargo test -p rdm-engine --features profile --locked` (G2) | n/a (`--lib span`: 0) | 0 |
| `cargo test --workspace --locked` | 0 | 0 |
| `span_sites_cover_the_stage_list` | n/a | 0 |
| `check_default_build.py` (G1) | 0 | 0 |
| clippy `--workspace --all-targets -D warnings`, with and without `--features rdm-bench/profile` | 0, 0 | 0, 0 |
| `cargo +1.88 check -p stichotrope-rs --all-targets --locked` | 0 | n/a |
| `hygiene.py <leaf>` | 0 | 0 |

Integration trial (a scratch worktree, since removed): `profiler_crate` with `engine_spans` merged, no conflict.
`cargo test -p rdm-engine --features profile --locked` exit 0 and clippy with `profile` exit 0, so the 41 span sites
compile and pass against the real profiler bodies.

Not done: G2 on Linux and Windows and the CI run URL (need the push, which is Eliott's word).

## Verifier verdict (profiler_crate)

FAIL (minor), then fixed. No unsound code, no race, no wrong maths found in 350 stress runs (16 threads, 800 sites)
and about 50 verifier mutants. The 12 surviving mutants were test holes (take() zeroing, a disabled child, CSV maths,
mb_per_s None guards, default track mask, overflow boundary), plus one code defect: a site whose name expression
panics hung every later use. All fixed in `cd17cfd`, `9d3d15a`, `f716fc8`, each new test seen red against its
mutant (table "Mutants (verifier round)" in `01-report.md`). Two survivors are not deterministically testable and are
named as such. I did not run a second verification pass: the fixes touch tests, the cold registration path and docs,
not the hot path.

`engine_spans` has no verifier. My sanity read of its diff: every span is in its own block or at a function's top;
`?` and `return` inside spanned blocks propagate as before; the two receipts compute `tree_rev` into a local first
(same order); no helper duplicates `span.rs`, which is untouched.

## Findings for the coordinator

1. **Frozen hidden item changed.** `Guard::new(track, name, file, line)` is replaced by `Guard::open(&'static Site)`;
   `Site` and the macro `__site!` are new and `#[doc(hidden)]`. The three macro forms and every documented public
   item are unchanged. Reason: the old signature cannot carry the per-site static, so each open would hash
   (file, line), which is bug (e).
2. **A track must now be a compile-time constant** in `block!`, `function!` and `span!`; a track `>= TRACKS` fails to
   compile (E0080), a runtime `u8` fails (E0435). The engine's `CALL`/`IO`/`COMPUTE` are constants; `rdm-bench`
   calls no macro yet. `bench_cells` must not pass a runtime track.
3. **Semantic change to the scaffold's doc:** `take()` restarts the wall clock (successive takes are windows). Docs
   and the test `wall_ns_restarts_at_take` say so.
4. **Scaffold deviations in the profiler:** no stack of open guards (the child total lives in the guards); `Site` has
   no `module_path` (no field to carry it, and `stages.csv` has no such column); the overflow is one `<overflow>`
   block per track with file `""` and line 0, which `bench_cells` maps to NA.
5. **Spec defect, `profiler_crate` Step 3 check:** `--test registry` does not run `distinct_sites_never_share_a_slot`
   and `overflow_slot_is_reported`; they live in `tests/overflow.rs` because the registry is process-wide. The check
   is `--test registry --test overflow`.
6. **Spec defect, `engine_spans` Success Gate 2, mutant 1:** the spec says the engine's effect-count rows in
   `tests/cache.rs` catch a `load_file.stat` span that evaluates a second `fs.stat`. No such rows exist
   (`RecordingFs` logs writes only; `Hooked` fires once per path), so that mutant survives. A substitute of the same
   class (the `apply_plan.publish` span applying every effect twice, with `profile` only) is red; mutant 2 is red as
   specified. A read-side extra system call is invisible to G2 until `bench_cells` asserts each cell's system-call
   signature through `CountingFs`, or someone adds a counting row to `tests/cache.rs` (not a file of this group).
   `span.rs` docs should say a `bytes = expr` argument and an `add_bytes(expr)` argument must be pure.
7. **`engine_spans` choices where the spec was silent:** 13 tracks assigned by a stated rule; all seven views of
   `State` get an `entries.build.*` block; `run.encode` covers only the effect assembly at the end of `plan`;
   `apply_plan.intent` has two sites and `run.tree_rev` three, so `seams.py` must sum by (stage, track).
   List, fsync and dir sync have no span and sit in `sync_kind`, `apply_plan.intent` and `apply_plan.publish`
   exclusive time (timed at the `Fs` boundary by `CountingFs`).
8. **Cost.** Measured on the M3 Pro (release): 43.4 to 44.2 ns per open + close, 41.7 to 42.4 per nested guard,
   1.9 ns disabled, clock tick 41.7 ns, +2.5 µs for a thread's first open. Seams rule: no block under about 1 µs;
   `load_file.rev` is probably under it (the spec mandates it, so `seams` should check). Warm read: 2 spans per file
   (about 350k per read, about 15 ms, 1.6% of 0.94 s); cold read: 6 per file (about 1.06M, about 46 ms); the 3%
   budget runs out near 650k spans. The two notes disagree on the file count at 16k × 10× (208k vs R01's about 176k).
9. **For `bench_cells` and `seams`** (also in `profiler_crate/01-report.md`): call `take()` only after threads have
   joined (a live `take()` over-counts, measured +6.7%); rows are in registration order, so sort for a diff; `% Track`
   and `% Total` are shares of exclusive time; a child's own open + close cost lands in its parent's exclusive time;
   call `take()` between waves of threads (an ended thread keeps about 80 KB until then).
10. **Hygiene and this file.** `hygiene.py profiler_crate` passes at `f716fc8` (the leaf's own head, exit 0) and fails
    on the branch tip, because this hand-off file belongs to the session entry `rdm-profiler`, not to the leaf's
    globs; `hygiene.py rdm-profiler` fails the other way (leaf files). Run the leaf's hygiene at `f716fc8`, or
    on the tip with this file excluded. The roadmap's "commit it on the last leaf's branch" and the gate cannot both
    hold on one tip.
11. The verifier's colgrep run left an index of its scratch path (deleted); it was not pruned because `index_prune`
    would also drop other sessions' stale indexes.

## Spend (an estimate, not a measurement)

Subagent token counts as reported by the harness: `profiler_crate` implementer about 290k (design note, three steps,
mutants, verifier fixes), `engine_spans` implementer about 200k, verifier about 170k, plus this session's own
coordination. At Sonnet rates with caching I put it near USD 25 to 35 for the group, against the plan's 20 + 8 + 12
for the two leaves and the verifier plus 8 for sub-coordination. The coordinator should read the sessions' usage
for the real figure.
