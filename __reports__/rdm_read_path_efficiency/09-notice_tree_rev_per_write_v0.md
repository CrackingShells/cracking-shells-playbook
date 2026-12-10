# Recompute only the revisions a write touches — Notice (v0)

Date: 2026-12-11

---
type: notice
title: Recompute only the revisions a write touches
tag: improvement
effort: M
reversibility: easy (one function behind the publish)
evidence: verified
spotted-during: measuring the in-place snapshot publish (amendment A7) on Mac, dlb2 and bic-msi
date: 2026-12-11
status: deferred
---

## TL;DR
- Update the tree revisions of the changed nodes and their ancestors, not all nodes.
- Every structural write rescans all nodes; the cost grows with campaign size.
- Touches the revision chain every reader trusts; a wrong revision serves stale answers.

## Context
Eliott deferred it on 2026-12-11: today it is 3 to 10% of a write and does not change what the MCP server
will feel. It is linear in nodes per write, so at 160 000 nodes it would be about ten times larger and no
longer a small share. Data accumulate below until a future campaign takes it.

## Evidence (16 000 nodes, 10x history, `process` durability)

| Host | Whole `create` (wall, median of 3) | Snapshot publish | `snapshot.tree_rev` | Share of the write |
|:--|--:|--:|--:|--:|
| Mac | 232 ms | 8.6 ms | 7.7 ms | about 3% |
| dlb2 (Linux) | 163 ms | 11.7 ms | 10.0 ms | about 6% |
| bic-msi (Windows) | 762 ms | 98 ms | 73 ms (`delete`: 45 ms) | about 6 to 10% |

Publish and stage figures come from separate profile runs, not the wall runs; the shares are approximate.
Source: `leaves/store_e_incremental_publish/01-report.md` section 3, data under that leaf's `data/raw/`.

## Scope Delta
- `crates/rdm-engine/src/snapshot/publish.rs`, `refresh_files`: the `revs_changed` branch calls `scan_nodes`
  over every node to rebuild a `BTreeMap<NodeId, Rev>`; replace with an update of the changed ids and their
  ancestor chain.
- The store's own tree revision (`tree_rev_changes_on_node_ops_not_comments` guards it) may share the same walk.
- The oracle `a_write_by_this_process_then_a_read_equals_a_cold_read` already compares against a cold read; no
  new test is needed beyond extending its rows.

## Accept / Decline

| | Accept | Decline |
|---|---|---|
| **Benefit** | Publish cost stops growing with node count; 3 to 10% off each structural write today, more at 160 000 nodes | The full rescan cannot miss an ancestor: it is correct by construction and simple to read |
| **Cost** | An incremental revision chain to get right and prove against the cold read; one more measured leaf | 7.7 to 73 ms a write today, growing linearly with nodes |

## If Accepted — Next Step
Open a leaf with a design note that names the ancestor walk and its oracle rows, then measure `snapshot.tree_rev`
on the three hosts at 16 000 and 160 000 nodes.

## If Declined — Next Step
Revisit when a campaign passes about 50 000 nodes or a write's profile shows `snapshot.tree_rev` above 20%.

## Observations log
Add dated lines here when a measurement or incident bears on this item.

- 2026-12-11: first measured (table above).
