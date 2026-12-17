//! The scope of a rule: the part of the campaign a rule reads to decide one diagnostic, so that a
//! write can re-check only what it touched (R01, 4.1 and 4.2).
//!
//! Declared here with the eleven scopes and no function: `campaign_index` adds `scope_of`, an
//! exhaustive `match` over every `Rule`, and `is_structural`.

/// What one rule reads. Not to be confused with [`links::Scope`](crate::links::Scope), which says
/// where the target of a link is looked up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Scope {
    /// The one file: its codec and its own record.
    File,
    /// The node alone.
    Node,
    /// The node and its siblings, the children of its parent.
    Siblings,
    /// The node and its parent.
    Parent,
    /// The node and its children.
    Children,
    /// The node and every ancestor up to the root.
    Ancestors,
    /// The node and every descendant.
    Subtree,
    /// The node and every record that points at it.
    Referrers,
    /// Every root candidate: the parentless nodes and the named roots.
    RootFamily,
    /// The operation index of the engine, not the tree.
    OpIndex,
    /// The request itself, not the stored campaign.
    Request,
}
