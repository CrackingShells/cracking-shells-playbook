# cells_ceilings: the two D ceilings

Leaf `cells_ceilings` of the rdm-read-path campaign. `ceiling_decode_typed` and `ceiling_digest` were `Unsupported` stubs (findings D1, E2 of `bench_cells`); both now measure. Code: `crates/rdm-bench/src/cells/ceilings.rs` (`decode_typed`, `digest_bytes`); tests: `ceiling_decode_typed_matches_value_decode`, `ceiling_digest_reports_bytes` (profile builds) and `ceiling_digest_is_unsupported_without_the_profile_feature` (profile-off builds), all in `crates/rdm-bench/tests/cells.rs`.

## What the cells do

- **`ceiling_decode_typed`** decodes the sampled node bytes with `serde_json::from_slice` straight into `Leaf` or `Directory` (`Node` has no `Deserialize`, so a leaf is tried first; a directory fails the leaf at its third field, `kind`). `prepare` runs one iteration and holds its records to `decode::<Node>` of the same bytes (`PartialEq`), so the two D ceilings compare the same work; a cell that stops producing the records fails the run. The engine's scan for unknown keys is not in this ceiling; neither the cell's `Vec` push of each record nor its drop of the previous iteration's records is avoided (the drop is real work of any decode).
- **`ceiling_digest`** hashes the same sample with `rdm_engine::cache::digest_for_bench`, inside a `COMPUTE` span `ceiling.digest` that carries the sample's bytes, so the profile reports MB/s as for every stage. `prepare` holds each hash to `digest_for_bench` of that file taken apart. Profile-off builds keep answering `Unsupported` ("needs a profile build"), as every ceiling is a `build_profile = on` row.
- Both make no store call in the timed region (no-calls signature held, asserted by the tests).

Existing tests in `tests/cells.rs` used `ceiling_decode_typed` as their one unsupported cell; they now use `ceiling_digest`, which is unsupported exactly in profile-off builds (the profile build asserts it is measured instead).

## Mutants

Each applied to `ceilings.rs` at c19a9a1 with `cargo test -p rdm-bench --features profile --test cells ceiling_`, then reverted.

| Mutant | Commit | Failing test |
|---|---|---|
| typed cell decodes into `serde_json::Value` (no records kept) | c19a9a1 + patch | `ceiling_decode_typed_matches_value_decode` (the run fails in `prepare`: 0 records from 160 files) |
| digest cell hashes an empty slice (`&bytes[..0]`) | c19a9a1 + patch | `ceiling_digest_reports_bytes` (the run fails in `prepare`: a file "was not hashed from its bytes") |
| bytes left out of the digest span | c19a9a1 + patch | `ceiling_digest_reports_bytes` (the span's `bytes` is `NA`, no MB/s) |

## First numbers

Release build, `--features profile`, `--nodes 1600 --history 10`, the first 1000 node files as the sample (1,411,290 bytes), two runs each of k = 10 after the row's warm-up, on a shared machine (load average about 5), so read them as orders, not as the study's figures.

| Cell | Median per iteration | Per record | Second run |
|---|---|---|---|
| `ceiling_decode_value` | 16.60 ms, 16.64 ms | about 16.6 us | |
| `ceiling_decode_typed` | 4.03 ms, 3.67 ms | about 3.7 to 4.0 us | typed is about 4.1x to 4.5x faster |
| `ceiling_digest` | 0.332 ms, 0.332 ms | about 0.33 us | 4.2 GB/s (`mb_per_s` 4229, 4224) |

The digest is about 2% of the `Value` decode of the same bytes, and under a tenth of the typed one: it is not a target of option D.

## Reused

`sample` (first 1000 node files with logical names), `prepare_bytes`/`State::Bytes`, the `black_box` discipline and the no-calls signature (`no_calls`) of `ceiling_decode_value`; `read::NODES_DIR`; the profile build's span rows and `mb_per_s` (`csv::span_rows`) for the digest MB/s; `matrix`, `write_grid`, `small_cell`, `key_values` and `master_path_of` of the existing tests; `rdm_engine::cache::digest_for_bench` and the engine's `span!` macro.

## Findings for the coordinator

- `Bytes` and `PathDef` offer no way for a test to read a cell's output, so the equality of the two decodes is enforced inside `prepare` (the run fails) rather than asserted by the test on a returned value.
- The typed ceiling tries `Leaf` then `Directory` because `Node` has no `Deserialize`; an engine that adopted typed decode would need a tagged form. This is the cheapest correct ordering, not a measurement of a tagged enum.
