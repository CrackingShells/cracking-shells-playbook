# stichotrope-rs

A block profiler for Rust in the CppProfiler / Stichotrope family. The package is `stichotrope-rs`
and the library is `stichotrope`, so a call site reads `stichotrope::block!(track, "name")`.
It has no dependencies and nothing in it is specific to rdm.

## Credits

The design is ported, not linked:

- [CppProfiler](https://github.com/LittleCoinCoin/CppProfiler) (MIT) is the origin of the
  block, track and slot model and of the byte-counting blocks.
- [Stichotrope](https://github.com/LittleCoinCoin/Stichotrope) (AGPL-3.0) is the Python port
  whose names (`block`, track index, `ProfileBlock`, `ProfileTrack`, `ProfilerResults`,
  `set_track_name`, `set_track_enabled`) and 9-column CSV this crate keeps.

The workspace is AGPL-3.0-or-later, so the port is compatible with both.

## Surface

| Item | Meaning |
|:--|:--|
| `block!(track, "name")`, `block!(track, "name", bytes = n)` | time the rest of the enclosing scope; the guard is bound to a hidden variable |
| `block!(let mut g = track, "name")` | the same, with the guard named `g` so `g.add_bytes(n)` can be called once a size is known |
| `function!(track)` | a block named after the enclosing function |
| `Guard` | the RAII value; `Drop` closes the block |
| `take()` / `reset()` | merge and zero the accumulators (the site registry is never cleared) |
| `set_name`, `set_track_name`, `set_track_enabled` | label the profiler and its tracks; switch a track off at run time |
| `TRACKS` = 8, `BLOCKS` = 1024 | capacities; past `BLOCKS`, sites share one overflow slot that the results report |
| `ProfilerResults`, `ProfileTrack`, `ProfileBlock` | what `take()` returns; every time is in nanoseconds |
| `ProfileBlock::mb_per_s` | bytes over inclusive seconds: the one place MB/s is computed |
| `write_csv` | Stichotrope's nine columns, then `Exclusive Time (ns), Bytes, File, Line` |

The timer is `std::time::Instant` (wall time). Track totals are sums of exclusive times, so tracks add up
to the wall time.

## Status

The public surface is frozen and the bodies are no-ops (`take()` returns empty results). They are filled in by the
`profiler_crate` leaf of the rdm read-path campaign.
