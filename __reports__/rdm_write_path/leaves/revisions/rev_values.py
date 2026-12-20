"""Recomputes the pinned revision values of `crates/rdm-engine/tests/store.rs`
(`tree_rev_changes_on_node_ops_not_comments`) from the hash definition alone, with no engine code.

Definition (R01 W5): a line is `<id> <rev>\n`. Its hash is SHA-256, read as a 256-bit little-endian
integer. A revision set is the sum of its lines' hashes modulo 2^256, and the revision is the first
16 hex digits of SHA-256 over that sum as 32 little-endian bytes.

The per-node revs are those of the campaign `base()` writes: a rev is the first 16 hex digits of
SHA-256 of the node file without `schema_version` (unchanged by this leaf). To get them again:
  cd <campaign>/nodes
  for f in n_*.json; do echo "${f%.json} $(jq 'del(.schema_version)' $f | shasum -a 256 | cut -c1-16)"; done
"""

import hashlib

REVS = {
    "n_00000001": "d1435c612721e466",
    "n_00000002": "b1fde05f8ca2a52d",
    "n_00000003": "6215785c3422d3d9",
    "n_00000004": "81ce771f7ba78422",
    "n_00000005": "e84cf1828b77c147",
}


def revision(ids):
    total = 0
    for i in sorted(ids):
        digest = hashlib.sha256(f"{i} {REVS[i]}\n".encode()).digest()
        total = (total + int.from_bytes(digest, "little")) % (1 << 256)
    return hashlib.sha256(total.to_bytes(32, "little")).hexdigest()[:16]


tree = revision(REVS)
subtree_2 = revision(["n_00000002", "n_00000003", "n_00000004"])
print("tree_rev", tree)
print("subtree_rev(n_00000002)", subtree_2)
assert tree == "677ccf64e077b399" and subtree_2 == "f9c8a5c53874f91f"
