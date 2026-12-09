# store_read_setting: report

**What this means for the next step.** A handle now chooses its read path at open (`Options.read_path`, only `Full`, the
default and today's path). The oracle of the cache runs once per value of the setting, so A and B over A each add an
enum value, a method and a match arm in `Store::refresh` and are checked with no new test. E is not a slot of this fork
(design note, section 2). Nothing of A, B or E is built.

## Delivered
| Commit | Subject |
|:--|:--|
| 185784de, f2a1db4e, 13baefd3, a0312c65 | the design note and its three corrections (history count, CI and Windows, E out of the fork) |
| fe7987bf | `feat(rdm-engine): choose the read path at handle open`: `ReadPath`, `ReadPath::ALL`, `Options.read_path`, the one `match` in `Store::refresh` |
| 359f73f9 | `test(rdm-engine): run the cache oracle once per read setting`: loop over `ReadPath::ALL` inside the 8 existing test bodies, and `read_unchecked_for_bench` (profile-gated) |

## Gates
- **Existing callers unchanged.** `cargo test --workspace --locked --no-fail-fast` passed after fe7987bf (every result line ok; the two long suites 185 s and 105 s). All 11 `Options` literals use `..` update syntax.
- **Oracle once per variant, no new test function.** `cargo test -p rdm-engine --locked --test cache`: 8 passed in 0.56 s, and with `--features profile`: 8 passed in 0.54 s (0.43 s before the loop, one variant). Every read comparison names the variant in its row (`Full: ...`), and a scoped `Variant` guard prints `failed under the read path <name>` when a body panics, so a red variant reads by name in the CI log.
- **Planted stale variant (never committed).** A throwaway `Stale` variant, in `ALL`, whose arm in `refresh` did nothing: `cargo test -p rdm-engine --locked --test cache` gave `test result: FAILED. 2 passed; 6 failed`, each failure ending `failed under the read path Stale`. Red: `cached_read_equals_cold_read`, `an_aged_file_changes_and_the_directory_does_not`, `a_write_by_this_process_then_a_read_equals_a_cold_read`, `a_write_recovers_an_interrupted_operation_and_the_cache_follows`, `a_replayed_op_id_is_found_after_another_process_wrote_it` and `a_file_that_vanishes_between_the_listing_and_its_stat_or_read_is_absent_not_an_error`; green: `a_rebalance_rewrites_a_sibling_from_the_disk_not_the_cache` (frozen stat) and `write_through_visible_to_cold_reader_on_return`. That is four more than the two the note predicted: a stronger oracle. The plant was removed with `git checkout` and the tree was clean.
- **Hook absent from the default build.** `uv run crates/rdm-bench/study/check_default_build.py`: `G1 ok`. One-off: `cargo doc -p rdm-engine --no-deps --locked` (default features), then a search of `rdm_engine/cache/struct.CachedCampaign.html`: 0 hits; with `--features profile`: 2 hits. (The default build's rendered source page lists the cfg-gated text, which is not the API.) **Spec finding:** the gate wording "shows it absent" asks of `check_default_build.py` what it does not do (it checks dependencies); what it guarantees is that nothing turns `profile` on by default. No script added.
  Stronger evidence, first found by the verifier and rerun here: `cargo build -p rdm-engine --locked`, then `strings target-tmp/debug/librdm_engine.rlib | grep -c read_unchecked_for_bench` gave `0`; the same with `--features profile` gave `4`.
- **CI.** `rust.yml` is unchanged. The gate "CI runs the oracle per variant on the three OS" is met by the existing steps: `cargo test --workspace --locked` and `cargo test -p rdm-engine --features profile --locked` both run `tests/cache.rs`, and the variants are a loop inside its tests. Windows job time: `test (windows-latest)` took **28 min 05 s** on the merge's run 48323962186 (14:27 to 14:55 UTC), against 29 min 13 s (run 48234851621) and 33 min 13 s (run 48256902755), under the 45 min cap. The read-setting loop adds no measurable Windows time. The run's macOS job waited for a runner and was rerun; it passed in 16 min 00 s, and all three OS are green.
- **Lints.** `cargo clippy --locked --workspace --all-targets -- -D warnings` and the same with `--features rdm-bench/profile`: clean. `cargo fmt --all --check`: clean. `uv run crates/rdm-bench/study/hygiene.py store_read_setting`: `hygiene ok`.

## Round after the verifier (head after commit below)
`ReadPath::name` and `ReadPath::from_name` added (commit `refactor(rdm-engine): name the read settings once`); the `Variant` guard and the `read_same` rows use `name()`; the three `Options { read_path: p, .. }` literals are one helper `on(p, options)`; the `copied` closure no longer shadows `p`. Planted `Stale` again (never committed): 6 of 8 red, each ending `failed under the read path stale`, then removed. Note additions: the watcher setup at open and the writer's error path, as requirements on B's arm.

## Findings
- The fork lives in `store.rs` (`Store::refresh`), not `cache.rs` as the spec's Step 2 deliverables say: `refresh` is the one place both `read` and the writer's lock-held refreshes pass through.
- The `tests/cache.rs` diff is large (about 1 270 lines) only because the bodies are one indent deeper; `git diff -w` is 178 lines.
- `ReadPath::name` (exhaustive) and `ReadPath::from_name` (through `ALL`) give the bench its CSV and CLI value once. A variant left out of `ALL` is not enforced by the compiler; it is never run by the oracle and cannot be parsed by the bench, so it is noticed there. No macro or derive was added.

## Left behind and deleted
Nothing left behind. Deleted: the scratch target dir (about 350 MB to 1 GB, inside the worktree) and the scratchpad directory; the plant.
