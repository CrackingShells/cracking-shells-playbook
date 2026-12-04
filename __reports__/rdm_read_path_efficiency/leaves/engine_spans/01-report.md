# engine_spans: report

Branch `task/rdm-read-path-engine_spans`. Commits: `6a3a1b1` (site list test), `39cf403` (read path), `b44f6e9` (write path and lock). The `profile` build ran against the stub `stichotrope-rs`; no site depends on the real bodies.

## Mutants G2

G2 is `cargo test -p rdm-engine --features profile --locked`. Each mutant was a temporary patch on `b44f6e9`, reverted after the run. "Default" is the same suite with no feature.

| Mutant | Commit | Profile build | Default build | Failing tests (profile) |
|:--|:--|:--|:--|:--|
| M1, as specified: the `load_file.stat` span takes `bytes = usize::from(fs.stat(path).is_ok())`, a second `fs.stat` evaluated only when `profile` is on | `b44f6e9` | **green: survives** | green | none |
| M1', substitute of the same class: the `apply_plan.publish` span takes `bytes = plan.effects.iter().filter(\|e\| self.apply_effect(e, ..).is_ok()).count()`, every effect applied a second time when `profile` is on | `b44f6e9` | red | green (`cache`, `store`, `crash_prefix`) | `cache`: `a_write_by_this_process_then_a_read_equals_a_cold_read`, `a_write_recovers_an_interrupted_operation_and_the_cache_follows`, `write_through_visible_to_cold_reader_on_return`, `a_rebalance_rewrites_a_sibling_from_the_disk_not_the_cache`, `a_replayed_op_id_is_found_after_another_process_wrote_it`, `cached_read_equals_cold_read`; `crash_kill`: `killed_workers_lose_no_acknowledged_write`; `crash_prefix`: `every_write_prefix_loads_and_recovers_to_pre_or_post` |
| M2: inside `WriterLock::acquire`, the `Busy` return at the timeout becomes `break` when `cfg!(feature = "profile")`, so the block swallows the error and falls through to `Ok` | `b44f6e9` | red | green (`lock`, `store`) | `lock`: `second_writer_gets_locked_with_holder`, `a_writer_gives_up_with_busy_at_the_timeout_and_not_before_or_long_after`, `lock_survives_holder_kill`, `garbage_holder_record_does_not_break_locking`; `store`: `a_garbage_holder_record_gives_locked_with_no_holder_at_the_store` |

M1 is not caught: see finding 1. The Success Gate "G2 seen red against two named mutants" is met for M2 and for M1' only; for M1 it is not met.

## Sites

41 block names: the spec's list, with `entries.build.<index>` expanded to seven. `span_sites.rs` holds the table (`EXPECTED`); the test `span_sites_cover_the_stage_list` checks each name is inside a `span!(` call on the named track, and `every_span_in_the_files_is_on_the_list` checks the other direction. A `*` marks a track the spec did not give (finding 2).

| File | Block | Track | Where |
|:--|:--|:--|:--|
| `cache.rs` | `cached.open`, `cached.read`, `cached.recover`, `cached.replace`, `cached.create`, `cached.move_node`, `cached.delete_subtree`, `cached.comment`, `cached.batch` | CALL | top of each `CachedCampaign` entry point |
| `cache.rs` | `entries.revalidate` | CALL* | top of `Entries::revalidate` |
| `cache.rs` | `sync_kind` | IO* | top of `sync_kind`; its own time holds the unspanned `list_dir` |
| `cache.rs` | `load_file` | CALL* | top of `load_file` |
| `cache.rs` | `load_file.stat`, `load_file.read` | IO | a block around the stat, the read; `read` calls `add_bytes(bytes.len())` |
| `cache.rs` | `load_file.digest`, `load_file.decode` | COMPUTE | a block each, `bytes = bytes.len()`; the `?` of decode stays inside its block |
| `cache.rs` | `load_file.rev` | COMPUTE | a block around `(kind.aux_of)(..)` |
| `cache.rs` | `entries.build` | COMPUTE | top of `Entries::build` |
| `cache.rs` | `entries.build.campaign`, `.revs`, `.comments`, `.amendments`, `.file_diags`, `.reverse`, `.ops` | COMPUTE | one block per derived view of `State` |
| `store.rs` | `store.diagnostics` | COMPUTE* | top of `Store::diagnostics` |
| `rev.rs` | `rev.tree_rev` | COMPUTE | top of `rev::tree_rev` |
| `write.rs` | `store.run` | CALL | top of `Store::run` |
| `write.rs` | `run.refresh`, `run.read_touched` | CALL* | a block around each call in `run` |
| `write.rs` | `run.clone`, `run.apply`, `run.check_whole` | COMPUTE* | a block around the `Working` construction, the op loop, the whole check |
| `write.rs` | `run.plan` | COMPUTE | top of `Store::plan` |
| `write.rs` | `run.encode` | COMPUTE | a block around the effect assembly at the end of `Store::plan` |
| `write.rs` | `run.apply_plan` | IO* | a block around the call in `run` |
| `write.rs` | `apply_plan.intent` | IO* | two sites: `intent::begin`, `intent::complete` |
| `write.rs` | `apply_plan.publish` | IO* | a block around the effect loop |
| `write.rs` | `run.write_through` | COMPUTE* | a block around the call in `run` |
| `write.rs` | `run.tree_rev` | COMPUTE | three sites: the `expected_tree_rev` check, the dry-run receipt, the final receipt |
| `lock.rs` | `lock.acquire` | IO | top of `WriterLock::acquire`, so it holds the contention sleeps and the holder record |

Every `?` and `return` in a spanned block propagates the same error; the dry-run and final receipts compute `tree_rev` into a local before the struct, which moves no value.

## Reused

- `span!`, `NoSpan`, `CALL`, `IO`, `COMPUTE` from `span.rs`, unedited; no helper added.
- The engine's own suite (`tests/cache.rs`, `store.rs`, `lock.rs`, `crash_*.rs`) as G2.
- `check_default_build.py` for G1, `hygiene.py` for the ownership gate.
- Searched with colgrep for a counting `Fs` in the tests (none) and for any other `span!` site (none).

## Findings

1. **G2 has no row that counts reads or stats, so M1 as specified survives.** The spec says the engine's "effect-count rows in `tests/cache.rs`" catch it; there are none. `RecordingFs` logs writes only, and the `Hooked` file system in `tests/common/hooked.rs` acts on the first stat or read of a path, so a second stat of the same path changes nothing it can see. A span argument that adds a read-side system call is invisible to G2. The write side is covered (M1'). The read side is covered only if `bench_cells` asserts the system-call signature of each cell through `CountingFs`, which R01 already requires; a row in `tests/cache.rs` that counts stats, lists and reads of a warm read through a counting `Fs` would close it in G2 itself. `tests/**` is not mine: coordinator's call.
2. **Thirteen tracks are not in the spec.** I gave a block that only hands work to nested blocks (`entries.revalidate`, `load_file`, `run.refresh`, `run.read_touched`) `CALL`; a block whose own time is file system work (`sync_kind`, `run.apply_plan`, `apply_plan.*`) `IO`; the rest `COMPUTE` (`run.clone`, `run.apply`, `run.check_whole`, `run.write_through`, `store.diagnostics`). Marked `*` above. They are in `EXPECTED`, so `seams.py` reads them from one place; changing one is an edit there and at the site.
3. **`entries.build.<index>`: "index" has seven answers in the code.** `build` makes the seven fields of `State`. P1 names two (reverse index, op index). I gave all seven a block, so P1's `build` share can be split without a remainder; the five extra blocks cost seven spans per build, not per file.
4. **`run.encode` is not a separate stage in the code.** Encoding is done inside `Store::plan`, interleaved with building the effect list, and again in `write_through` (which encodes and decodes each written node). The `run.encode` block covers the effect assembly at the end of `plan`, which is the encode of each after-image plus its path and the `Vec` it goes in. The encode and decode in `write_through` are in `run.write_through`.
5. **Two names have more than one site.** `apply_plan.intent` (begin and complete are not adjacent) and `run.tree_rev` (three call sites). Their rows differ by `line`; `seams.py` must add `hits` and times by (`stage`, `track`), not take one row per name.
6. **Stages of P1 with no span, and where they are timed.** List: inside `sync_kind`'s exclusive time (IO), and counted and timed by `CountingFs` at the `Fs` boundary. fsync and directory sync: inside `apply_plan.intent` and `apply_plan.publish`'s exclusive time (IO), and by `CountingFs`. Also with no span, their time lands in `store.run`'s exclusive time (CALL): `ignore_scratch`, `recover_locked`, `replay`, `touched`, the `extra` scan after `plan`, and the error-path `refresh`. `Store::lock` is covered by `lock.acquire`. The stat of each published file in `write_through` is in `run.write_through` (COMPUTE).
7. **Cost at 16k nodes x 10x history (about 176k files): not measured, and cannot be on the stub.** Spans per file: a warm read opens `load_file` and `load_file.stat` (2, about 350k per read); a cold read opens six (about 1.06M per read). Everything else is per call, not per file. The per-span cost is `profiler_crate`'s measure, and the pilot's negative control bounds the total (3% of wall time); with the profiler off the sites compile to nothing (G1 green).
8. **`NoSpan::add_bytes(expr)` does evaluate `expr`** (a call evaluates its arguments); only the `bytes = expr` form of the macro leaves it unevaluated. The sites pass `bytes.len()`, which has no side effect and compiles away. The doc of `span.rs` and the brief should say "must be pure", not "is not evaluated". `span.rs` is frozen and unedited.
9. **G2 on Linux and Windows and the CI run URL: not done.** They run on CI after the coordinator pushes. Local G2 is macOS only.
