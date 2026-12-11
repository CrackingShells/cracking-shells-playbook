# store_d_typed_decode: design note (typed decode and one `rev` encode)

**What this means for the next step.** The coordinator's conditional go asked for the probe on dlb2 and bic-msi first (section 8). Measured on the 16 000 x 10x masters, the pre-pass plus typed pass costs 2.18x less than today's decode on Linux before the scan fix (2.1x projected with it), 2.9x less on Windows, and 2.2x to 2.5x on the Mac, so the 2x gate is projected as cleared on all three, **on Linux by a thin margin** (0.68 s against a 0.718 s limit). The change sits below the read seam of `store_read_setting`: it fills no slot, adds no switch, and serves every read setting. It touches `codec.rs`, `rev.rs` and `version.rs` (approved as the third file, section 6). The stored format stays byte-for-byte the same. The Windows model of the first version of this note (5.5x, from allocation counts) was wrong; the measurement replaces it.

## 1. Where the cost is, today

Per file, Mac probe, 20 800 files of the 1 600 x 10x master (1 600 nodes at 1 412 B, 3 200 comments at 264 B, 16 000 amendments at 429 B), release build, best of 5:

| Step of `decode::<T>` and `rev` today | Cost per file | What it does |
|:--|--:|:--|
| whole `decode` today | **5.34 us**, 123 allocations, 5.3 KB | parse to a `Value` with a duplicate-key check (`Unique`), read the stamp, `from_value` into the type, scan for unknown keys |
| of which: plain `Value` parse plus `from_value` | 2.79 us | what a `Value` route costs at best |
| of which: `Unique`'s pointer strings and the scan's path strings | about 2.5 us (the difference) | `Unique` formats a pointer (`format!`, two `replace`) for every key and every array element, and `Scan` allocates a `String` per field and per item, even when no key is unknown |
| `rev` of a node today | 6.55 us per node | the node is encoded twice: to a `Value` tree (`json_value`), then the tree to pretty text (`json_text`), then hashed |

From P1 (`load_file.decode`, 208 000 files, 100.5 MB, three runs per host): Linux 1.432 to 1.438 s (6.9 us per file, 70 MB/s); Mac 1.182 to 1.277 s (84 MB/s); Windows 12.2, 12.3 and 16.7 s (58 to 80 us per file, 6 to 8 MB/s). `load_file.rev` is 0.247 s on Linux (6.0 % of the cold open, which the P1 report folds into "rest"), 0.113 s on the Mac, 0.47 to 1.03 s on Windows. The Mac probe's 5.34 us reproduces the Mac stage's 5.7 us.

## 2. The tagged form, chosen on cost

The need: `kind` picks `Leaf` or `Directory`, and `rdm_schema::Node` has no derived `Deserialize` (it is `untagged` for writing; `Node::decode` reads a `Value`). `Leaf.kind` and `Directory.kind` are fields of the structs themselves.

| Form | Cost | Verdict |
|:--|:--|:--|
| serde `#[serde(tag = "kind")]` on `Node` | serde buffers the whole input into its `Content` tree before choosing, the same class as the `Value` route (2.79 us measured); and the tag key is consumed, so `Leaf` and `Directory` would then miss their own `kind` field | rejected: no gain, and it needs a schema change |
| `untagged` `Node` deserialiser | buffers as above, and tries each variant in turn | rejected |
| try `Leaf`, then `Directory` (the shape of the `ceiling_decode_typed` cell) | 1.50 us measured for the typed pass alone | rejected for the engine: the stamp must be read before anything is interpreted (`contracts.md`, version chain; the refused-files row "stamp before id"), a malformed leaf would be reported as a directory error and lose the `kind` rule, and every directory builds a boxed error first |
| **one streaming pre-pass that reads the head, then one typed pass by `kind`** | pre-pass 0.68 us, typed pass 1.50 us, together 2.25 us measured (with the scan, section 3, about 2.3 us) | **chosen** |

The pre-pass is one `serde_json` pass over the bytes that builds nothing. It does three jobs that the `Value` route does today: it records `schema_version` and `kind` of the top-level object (as borrowed text), it refuses a key written twice in any object at any level (the rule behind `duplicate key at /steps/0/commit/breaking`; the pointer is rendered from a path stack only when a duplicate is found), and it refuses what is not a JSON object. The layer is picked from the head, then the typed pass runs `serde_json::from_slice::<Leaf | Directory | Comment | Amendment>`. No typed enum is added to `rdm-schema`.

**What it reuses (colgrep hits, this worktree):** `Unique` and `parse` in `codec.rs` (the duplicate-key walk, replaced by the pre-pass, same contract, deleted); `typed` (the id and name tag mapping, `MALFORMED_ID_TAG`, `NAME_FORMAT_TAG`, kept, fed from `from_slice` errors); the `Scan` functions `scan_leaf`... `scan_amendment` (kept, made allocation-free, section 3); `read_version`, `layer_of`, `layer_for`, `CHAIN`, `V0_1` in `version.rs`; the `Stored` trait; `ceiling_decode_typed` in `rdm-bench` (unchanged, it is the ceiling); the `Serialize` derives and `PrettyFormatter` of `serde_json` for `rev`. Nothing new is added to `rdm-schema`, `cache.rs` or `store.rs`.

## 3. The data layout and the hot path

```mermaid
graph LR
    B[file bytes] --> P[pre-pass: head, duplicate keys, object check]
    P -->|stamp| L{layer_of}
    L -->|current layer V0_1| T[typed pass: from_slice by kind]
    T --> S[scan: unknown keys, path built only on a hit]
    S --> D[Decoded record]
    D --> R[rev: one encode, hash skips the stamp line]
```

- `Raw<'a>`: the bytes (BOM already stripped) and the `Head<'a>` (`schema_version` as absent, text or not-text; `kind` as borrowed text). It replaces `Value` in the three `FormatLayer::decode_*` methods; a future older layer parses `raw.bytes` the way it needs (a plain `Value` parse is enough, duplicates are already refused). No `Value` accessor is built until a second layer exists.
- The key stack of the pre-pass is one `Vec` per file, sized once (a file has under 40 keys open at once); keys borrow from the bytes, an escaped key allocates. Measured 3.9 allocations per file in the probe's unsized version; sized once, I expect 1 (not measured).
- The scan keeps its walk but its path is a stack of `Seg::Key(&str) | Seg::Idx(usize)`; the JSON pointer string is built only when a record has an unknown key, so a file with none allocates nothing there.
- `rev` encodes the node once with `PrettyFormatter` into one buffer and hashes that buffer in two slices, skipping the first field line. The cut is exact because `schema_version` is the first field of `Directory` and `Leaf` and pretty text puts each field on its own line; this equals the text of the value without the key, which is what `json_value` plus `shift_remove` produces today. Measured 1.98 us against 6.55 us per node, and the probe asserted all 1 600 revs equal.

Hot loop and cost at 16 000 x 10x (208 000 decodes, 16 000 revs), decode stage = `load_file.decode`:

| Host | Today (from P1) | Design D, estimate | Gain | Gate (2x) | Typed-pass ceiling (no head, no scan) |
|:--|--:|--:|--:|:--|--:|
| Mac | 1.195 s median | 0.50 s (0.48 to 0.54) | 2.2x to 2.5x | cleared by about 12 % | 0.27 s |
| Linux (dlb2) | 1.436 s | **0.68 s** (probe, section 8) | **2.1x** (2.0 to 2.2) | cleared by 5 %, thin: needs 0.718 s or less | 0.44 s (the dlb2 ceiling ratio, 6.17 against 20.2 ms per 1 000) |
| Windows (bic-msi) | 12.3 s median | about 4.4 s (probe, section 8) | 2.7x to 2.9x | cleared | not measured |

How the estimates come: Mac, the probe (2.25 us pre-pass plus typed, about 0.1 us for the scan, against 5.34 us). Linux, two bounds: the Mac ratio (2.3x) gives 0.60 s; the ceilings leaf found typed decode only 3.3x cheaper than the `Value` route on dlb2 against 4.5x on the Mac, and scaling the new path's cost by that gap gives 0.84 s. I do not know which holds, and Linux is the path that made the rule trigger, so it decides the leaf. Windows (superseded by section 8, kept for the record): an allocation-count model: today 123 allocations per file, the design about 19 (3.9 for the pre-pass sized down to 1, 17.9 for the typed pass), measured with a counting allocator; the Windows heap is at least 90 % of today's cost there (mimalloc decodes the same records 12.8 against 126.9 ms per 1 000, `leaves/run_bicmsi/01-report.md`, follow-up), so the cost falls roughly with the allocation count, about 58 to about 10 us per file.

In wall-clock of the cold open: Linux 0.6 to 0.84 s of 4.16 s saved (14 to 20 %, against the 24 % the typed ceiling alone would give); Mac about 0.7 s of 25.4 s (2.7 %); Windows about 10 s of 207 s (4.9 %). The `rev` change adds, on Linux, 0.17 s (4.1 % of the cold open, 0.247 to about 0.075 s by the measured ratio of 3.3x), Mac 0.08 s, Windows 0.1 to 0.2 s. The gate names the decode stage only; `load_file.rev` is reported beside it, and the gain is taken.

## 4. Where `rev` is encoded more than once, and the one encode

1. **`rev::rev`**: `json_value(node)` builds a `Value` tree (encode one), `json_text` prints it (encode two). One node, two encodes and a transient tree of the node's size. Called from `load_file` through `NODES.aux_of` (every node read) and from `write.rs`.
2. **The writer** (`write.rs`, not this leaf's file): a node put or created is encoded for the response (`rev::rev` at the lines that build `Written`, about 740, 1222 and 1379), then in `write_through` `rev::rev(n)` again, `encode(n)` for the file text, and `decode::<Node>(text)` to get the diagnostics: five encodes and a parse for one node.

**Built here:** `rev` encodes once (section 3). Its signature, `rev(&Node) -> Rev`, is unchanged, so `cache.rs`, `write.rs` and `store.rs` need no edit and the read path is the same code under every setting.
**Not built, a finding for the coordinator:** the writer's four extra encodes. A public `rev_of_canonical(text: &str) -> Rev` (the same hash over the text the writer already holds, no encode) and a `diagnostics_of(&Node)` (the scan, no round trip through text) would cut `write_through` to one encode and no decode; they need three call-site edits in `write.rs`. The P1 cells do not measure the write paths (the P1 report names them uncovered), so the gate cannot show it. Deriving a node's `rev` from the file bytes with no encode is not sound: the `rev` must not move with whitespace, CRLF or `\u` escapes (`rev_tracks_value_not_formatting`), so a file's bytes are not always the canonical text.

## 5. Windows, beside the allocator finding

On Windows the decode cost is largely the system heap (mimalloc decodes 10x faster, `run_bicmsi` follow-up), and D cuts allocations 6x, so part of D's Windows gain is the allocator's gain by another route, and they overlap rather than add. The first version of this note modelled D at 5.5x from the allocation count; the bic-msi probe measured 2.9x (38.4 to 13.05 us per file), because the typed pass still costs 10.7 us there for 17.9 allocations, so the model's 90 % allocator share did not hold for this record mix. Rewritten with the measurement:

| Windows decode stage, 16 000 x 10x | Estimate |
|:--|--:|
| today, system allocator (P1 median) | 12.3 s |
| D alone (2.7x to 2.9x) | about 4.4 s |
| mimalloc alone (the follow-up's 10x, measured at 1 600 x 10x only) | about 1.2 s |
| both | not estimated: the two overlap on the 17.9 allocations that remain |

**D's gain on Windows is partly masked by the allocator**, and cannot be separated from it without a mimalloc build of the probe, which I did not run: measured on today's binary D takes about 7.9 s off the stage and the cold open (3.8 % of 207 s); the part of that an allocator swap would also deliver is not known. The 2x gate on Windows is passed on a system allocator, so it says something about allocation count as well as parse speed. No allocator change is proposed here; the Windows cold open is also 65.7 % file read and 25.4 % stat, which D does not touch.

## 6. The slot in the read seam, the files, and the guards

- **Slot.** None. The seam of `store_read_setting` forks in `Store::refresh` on which files `load_file` is asked about; D is `load_file`'s step below that fork (`decode::<T>`, `aux_of`), the same for `Full`, A and B, as that note's section 3 says ("D is not a read path and is not a value"). `Entry`, `decode::<T>(file, bytes)`, `rev(&Node)` and `Stored` keep their signatures.
- **Files.** `crates/rdm-engine/src/codec.rs` and `rev.rs` as the spec says, **and `version.rs`**: `FormatLayer::decode_node`, `decode_comment`, `decode_amendment`, `layer_of` and `read_version` take the parsed `Value` today, and a typed decode cannot go through a `Value`. They take `&Raw` instead. No caller outside `codec.rs` and `version.rs` uses them (checked by search). **A finding against the spec**, which lists two deliverables; I take the third as in scope unless you say otherwise. **E's files** (`cache.rs`, `store.rs`, the snapshot) are not touched by this design, and `rdm-schema`, `Cargo.toml` and `Cargo.lock` are not touched either (no new dependency).
- **Guards, unchanged and extended by nothing.** The codec guards (`tests/codec.rs`: canonical round trip, non-canonical input, unknown keys at every level, the decode-encode identity proptest, newer file refused before parsing, refused files with the duplicate-key pointers) run through the new decode as they are. The jq-hex oracle (`tests/store.rs`, `rev_tracks_value_not_formatting` and the tree and subtree hex) runs through the new `rev`. The schema drift test (`rdm-schema/tests/schemas.rs`) is untouched because no type changes. The cached-equals-cold oracle runs once per read setting as before. A new test is added only if a mutant of the pre-pass survives the existing ones (for example, a pre-pass that stops checking duplicates inside an array of objects), and then as a row of the refused-files table, not a new function. The probe also asserted, on the 20 800 master files, that the typed decode equals today's decode (`PartialEq`).
- **Change of text, decided.** Errors from the typed pass come from `from_slice`, which appends ` at line L column C` to serde's message; today's come from `from_value`, which does not. The rule and file are the same, the duplicate-key detail is unchanged (the pointer comes from the pre-pass), and the tests assert rule and file, so none go red. Decided by the coordinator: keep the suffix, since it tells the agent reading the error where the fault is.

## 7. The probe, and what is not built

The throwaway probe (deleted) linked `rdm-engine` and `rdm-schema` by path and times, over the master's files, `decode::<T>` as it is, a typed pass alone, the pre-pass alone, pre-pass plus typed, a head-only variant, a `Value` parse plus `from_value`, `rev` today and one-encode `rev`, with a counting allocator. Mac M3 Pro, load not controlled (other agents building), best of 5: today 5.34 us and 123 allocations per file; typed pass 1.50 us and 17.9; pre-pass 0.68 us and 3.9; pre-pass plus typed 2.25 us; head only 0.36 us; `Value` parse plus `from_value` 2.79 us; `rev` 6.55 against 1.98 us.

Not built:
- A head-only variant (D-2) that replaces the pre-pass with the 0.36 us head: 1.90 us in all against 2.25 us, 0.35 us per file cheaper (about 7 % of today's decode, 15 % of the new stage). It needs the duplicate-key refusal moved to where a `Value` is built: `some_value`, `snapshot_keys` and the `Extra` flatten in `rdm-schema/src/stored.rs`, a schema crate change across every consumer, and the error pointer then needs the pre-pass anyway on the failure path. It is the fallback if the leaf's own measurement shows Linux under 2x; the schema crate is the coordinator's decision.
- The writer's single encode and its three `write.rs` edits (section 4); lazy `rev` at load (it would live in `cache.rs`, E's file); an allocator change; parallel decode on the cold open; zero-copy types; any new bench cell or timing loop (the gate is measured with the P1 cells, 3 runs per host, as the spec says); any change to the `ceiling_decode_typed` cell.
- If the Linux decode stage gains under 2x, the change is deleted and the leaf blocked with its numbers, as the spec says.

## 8. The probe on the two remote hosts (coordinator's condition before any code)

Same throwaway probe (deleted after this run; a release build against a git archive of this branch's `crates`), one run per host, over the 16 000 x 10x master read-only (16 000 nodes, 32 000 comments, 160 000 amendments, 100.5 MB), host scratch `~/rdm-redesign/store_d_typed_decode/` on dlb2 and `%USERPROFILE%\rdm-redesign\store_d_typed_decode\` on bic-msi, one job per host, after option E's runs there had finished. dlb2 load 0.03 to 1.2 before the run, 5 repeats, best of; bic-msi 3 repeats, best of, CPU not recorded. Per file, today's `decode::<T>` against the new path:

| Per file | Mac (1 600 x 10x, 20 800 files) | dlb2 (Linux) | bic-msi (Windows) |
|:--|--:|--:|--:|
| today, `decode` | 5.34 us | **6.44 us** | **38.41 us** |
| typed pass alone | 1.50 | 1.96 | 10.68 |
| pre-pass alone | 0.68 | 0.90 | 3.98 |
| pre-pass plus typed pass | 2.25 | **2.96** | **13.05** |
| head only plus typed pass (the rejected variant D-2) | 1.90 | 2.42 | 13.07 |
| `Value` parse plus `from_value` | 2.79 | 3.60 | 21.20 |
| ratio today / (pre-pass plus typed) | 2.37x | **2.18x** | **2.94x** |
| `rev` today, per node | 6.55 | 13.52 | 42.88 |
| `rev` one encode, per node | 1.98 | 7.13 | 9.94 |

Allocations per file are the same on every host (123 today, 17.85 typed, 3.92 pre-pass). dlb2's 6.44 us matches the stage's 6.9 us per file in P1, so the probe stands for the stage.

**Projected stage gain.** The scan fix is not in the probe; I assume it adds 0.1 us to the new path (an unmeasured assumption, which the leaf's own measurement settles). Decode stage, 208 000 files: Linux 6.44 / (2.96 + 0.1) = 2.1x, 1.436 s to about 0.68 s, against a limit of 0.718 s; Windows 38.41 / (13.05 + 0.1) = 2.9x, 12.3 s to about 4.2 s; Mac 2.2x to 2.5x. `load_file.rev` (reported beside the stage, not gated): Linux 1.9x (0.247 s to about 0.13 s; sha256 is most of it, 5 us per node), Mac 3.3x, Windows 4.3x. All three clear 2x; Linux has the least margin, and D-2 (not built) would add 0.54 us per file there (2.42 against 2.96).
