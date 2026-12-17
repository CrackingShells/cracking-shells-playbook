//! Revisions (`store.md`, §Revisions): SHA-256 over canonical text, the first 16 hexadecimal
//! characters, opaque to every consumer.

use std::collections::BTreeMap;

use crate::codec::encode;
use rdm_schema::campaign::Campaign;
use rdm_schema::ids::{NodeId, Rev, SubtreeRev, TreeRev};
use rdm_schema::stored::Node;
use sha2::{Digest, Sha256};

fn hex16(hash: impl AsRef<[u8]>) -> String {
    hash.as_ref()
        .iter()
        .take(8)
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn lines<'a>(domain: &str, entries: impl Iterator<Item = (&'a NodeId, &'a Rev)>) -> String {
    let mut text = format!("{domain}\n");
    for (id, rev) in entries {
        text.push_str(&format!("{id} {rev}\n"));
    }
    hex16(Sha256::digest(text.as_bytes()))
}

/// The `rev` of a node: the hash of the canonical encoding of the node as decoded, with
/// `schema_version` left out. Formatting of the file, and the stamp, do not count.
///
/// The node is encoded once. `schema_version` is the first field of both node types and the
/// canonical text puts each field on its own line, so the text without the key is the text
/// without its second line, and the hash is fed the two pieces around it.
#[must_use]
pub fn rev(node: &Node) -> Rev {
    let text = encode(node);
    let (open, rest) = text
        .split_once('\n')
        .expect("a canonical node text has lines");
    let (_stamp, after) = rest
        .split_once('\n')
        .expect("a canonical node text has a stamp line");
    debug_assert!(
        _stamp.starts_with("  \"schema_version\":"),
        "the stamp is the first field"
    );
    let mut hash = Sha256::new();
    hash.update(open.as_bytes());
    hash.update(b"\n");
    hash.update(after.as_bytes());
    Rev::new(hex16(hash.finalize()))
}

/// The `tree_rev`: the hash of `rdm-tree\n` and one line `<id> <rev>\n` per node in ascending
/// bytewise order of id.
#[must_use]
pub fn tree_rev(revs: &BTreeMap<NodeId, Rev>) -> TreeRev {
    crate::span!(crate::span::COMPUTE, "rev.tree_rev");
    TreeRev::new(lines("rdm-tree", revs.iter()))
}

/// The `SubtreeRev` of the nodes `ids` (a node and its descendants): the same form with the
/// domain `rdm-subtree`, over the lines of those nodes sorted by id.
#[must_use]
pub fn subtree_rev<'a>(
    ids: impl Iterator<Item = &'a NodeId>,
    revs: &BTreeMap<NodeId, Rev>,
) -> SubtreeRev {
    let mut picked: Vec<(&NodeId, &Rev)> = ids.filter_map(|id| revs.get_key_value(id)).collect();
    picked.sort();
    SubtreeRev::new(lines("rdm-subtree", picked.into_iter()))
}

/// The revisions of the nodes as read, and the `tree_rev` and `SubtreeRev`s derived from them: the
/// one owner of both, so that the value a read gives and the value a write presents come from one
/// place.
///
/// Today `tree` and `subtree` scan [`tree_rev`] and [`subtree_rev`]; the `revisions` leaf replaces
/// the bodies with accumulators kept in step by every write (R01, 4.3), and cost O(1) then.
/// `subtree` takes the campaign because a cycle component has no accumulator and is walked on
/// demand.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Revisions {
    /// The `rev` of every node as read, by id.
    pub(crate) revs: BTreeMap<NodeId, Rev>,
}

impl Revisions {
    /// The `tree_rev` of the nodes as read.
    pub(crate) fn tree(&self) -> TreeRev {
        tree_rev(&self.revs)
    }

    /// The `SubtreeRev` of a node and its descendants; `None` for a node that is not loaded.
    pub(crate) fn subtree(&self, id: &NodeId, campaign: &Campaign) -> Option<SubtreeRev> {
        campaign.get(id)?;
        Some(subtree_rev(campaign.subtree(id), &self.revs))
    }
}
