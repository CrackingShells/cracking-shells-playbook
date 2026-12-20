//! The campaign model (`contracts.md`, `Campaign model`): the nodes of one campaign as a table
//! by id, with everything about the tree kept in relations keyed by stored values (R01 W1) and
//! maintained per mutation, never rebuilt (`index.rs`, `diagnostics.rs`). Depth, path and the
//! validated set are computed by an ancestor walk and stored nowhere (R01 W2).
//!
//! Pure: no I/O. The engine's `Store` reads and decodes the files and calls [`Campaign::open`].

use std::collections::{BTreeMap, BTreeSet};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::error::StoreError;
use crate::ids::{Name, NodeId};
use crate::links::{Referrer, ReverseIndex};
use crate::stored::Node;
use crate::validate::check_node;
use crate::visits::{VisitKind, visit, visit_n};

mod diagnostics;
mod index;

pub use diagnostics::DiagDelta;
use diagnostics::{Owner, Tracked};

/// One warning: a defect the load reports and goes on from. An error is a `StoreError`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
pub struct Diagnostic {
    /// The file the defect is in, relative to the campaign root.
    pub file: String,
    pub rule: crate::error::Rule,
    /// What is wrong; for `unknown_key`, the key's JSON pointer.
    pub detail: String,
}

/// A record decoded from a file, with the warnings of the decode: one `unknown_key` per key kept
/// without interpretation (`contracts.md`, `Version chain`).
#[derive(Debug, Clone, PartialEq)]
pub struct Decoded<T> {
    pub value: T,
    pub diagnostics: Vec<Diagnostic>,
}

/// The file a node lives in, relative to the campaign root: `nodes/<id>.json`.
#[must_use]
pub fn node_file(id: &NodeId) -> String {
    format!("nodes/{id}.json")
}

/// The nodes of one campaign, by id, and the relations maintained over them. Every field is
/// canonical (a function of the nodes and the duplicate counts alone, whatever history built it),
/// so the derived equality is logical equality.
#[derive(Debug, PartialEq)]
pub struct Campaign {
    slug: Name,
    nodes: BTreeMap<NodeId, Node>,
    /// Ids that two or more records held, and how many; only the first record is kept.
    duplicates: BTreeMap<NodeId, usize>,
    /// Children by `parent_id`, a missing parent included, each list sorted by `(order, id)`.
    children: BTreeMap<NodeId, Vec<NodeId>>,
    /// The nodes with no `parent_id`.
    parentless: BTreeSet<NodeId>,
    /// The parentless nodes that carry the slug.
    named_roots: BTreeSet<NodeId>,
    /// The children of a parent that carry a name, sorted by id; more than one is a collision.
    names: BTreeMap<(NodeId, Name), Vec<NodeId>>,
    /// Each member of a `parent_id` cycle, with the smallest member of its cycle.
    cycles: BTreeMap<NodeId, NodeId>,
    /// Who points at each node, from node records.
    refs: ReverseIndex,
    /// Every structural and link diagnostic, with its multiplicity.
    diags: BTreeMap<Diagnostic, u32>,
    /// The net change of `diags` since [`Campaign::mark`]. Not part of equality: it is the
    /// history of the handle, not the state of the campaign.
    delta: Tracked,
}

impl Clone for Campaign {
    /// A copy of every relation: O(n), counted as the nodes it copies, so that a write that
    /// clones the campaign is seen by the op-cost guard.
    fn clone(&self) -> Self {
        visit_n(VisitKind::Campaign, self.nodes.len());
        Self {
            slug: self.slug.clone(),
            nodes: self.nodes.clone(),
            duplicates: self.duplicates.clone(),
            children: self.children.clone(),
            parentless: self.parentless.clone(),
            named_roots: self.named_roots.clone(),
            names: self.names.clone(),
            cycles: self.cycles.clone(),
            refs: self.refs.clone(),
            diags: self.diags.clone(),
            delta: self.delta.clone(),
        }
    }
}

/// What a mutator of [`Campaign`] returns so that it can be undone: for each id the mutation
/// touched, the node it held before (`None`: the id was absent), and the duplicate counts the
/// mutation cleared. [`Campaign::undo`] replays it newest first through the mutators, because
/// everything maintained is a function of the nodes and the duplicate counts (logical undo).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Inverse {
    nodes: Vec<(NodeId, Option<Node>)>,
    duplicates: Vec<(NodeId, usize)>,
}

impl Inverse {
    /// The ids the mutation touched, each with the node it held before, oldest first.
    #[must_use]
    pub fn entries(&self) -> &[(NodeId, Option<Node>)] {
        &self.nodes
    }

    /// Whether the mutation changed nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty() && self.duplicates.is_empty()
    }

    fn append(&mut self, mut later: Inverse) {
        self.nodes.append(&mut later.nodes);
        self.duplicates.append(&mut later.duplicates);
    }
}

/// The only surface the maintenance functions and the checks of the write path read (R01, W4): the
/// tree as relations keyed by stored values, never by positions. [`Campaign`] answers from its
/// in-memory indexes; the snapshot, with a write's pending changes over it, answers from sorted
/// fixed-width records, so one algorithm serves both containers.
pub trait TreeRead {
    /// A loaded node, validated or not.
    fn get(&self, id: &NodeId) -> Option<&Node>;
    /// The parent of a node; `None` for a root or an orphan.
    fn parent(&self, id: &NodeId) -> Option<&NodeId>;
    /// The children of a node, sorted by `(order, id)`; empty for a leaf.
    fn children(&self, id: &NodeId) -> &[NodeId];
    /// The children of `parent` that carry `name`: more than one is a name collision.
    fn named(&self, parent: &NodeId, name: &Name) -> &[NodeId];
    /// The nodes with no `parent_id`.
    fn parentless(&self) -> impl Iterator<Item = &NodeId>;
    /// The parentless nodes that carry the campaign's slug.
    fn named_roots(&self) -> impl Iterator<Item = &NodeId>;
    /// For a member of a `parent_id` cycle, the smallest member of that cycle.
    fn cycle_of(&self, id: &NodeId) -> Option<&NodeId>;
    /// Every record that points at `target`, ordered by `(from, at)`.
    fn referrers(&self, target: &NodeId) -> &[Referrer];
    /// Whether two or more records held this id when the campaign was opened.
    fn is_duplicate(&self, id: &NodeId) -> bool;
}

impl TreeRead for Campaign {
    fn get(&self, id: &NodeId) -> Option<&Node> {
        Campaign::get(self, id)
    }
    fn parent(&self, id: &NodeId) -> Option<&NodeId> {
        Campaign::parent(self, id)
    }
    fn children(&self, id: &NodeId) -> &[NodeId] {
        Campaign::children(self, id)
    }
    fn named(&self, parent: &NodeId, name: &Name) -> &[NodeId] {
        self.names
            .get(&(parent.clone(), name.clone()))
            .map_or(&[], Vec::as_slice)
    }
    fn parentless(&self) -> impl Iterator<Item = &NodeId> {
        self.parentless
            .iter()
            .inspect(|_| visit(VisitKind::Campaign))
    }
    fn named_roots(&self) -> impl Iterator<Item = &NodeId> {
        self.named_roots
            .iter()
            .inspect(|_| visit(VisitKind::Campaign))
    }
    fn cycle_of(&self, id: &NodeId) -> Option<&NodeId> {
        self.cycles.get(id)
    }
    fn referrers(&self, target: &NodeId) -> &[Referrer] {
        self.refs.referrers(target)
    }
    fn is_duplicate(&self, id: &NodeId) -> bool {
        self.duplicates.contains_key(id)
    }
}

/// An opened campaign with the diagnostics of its load.
#[must_use = "an opened campaign carries diagnostics; read them"]
#[derive(Debug, Clone, PartialEq)]
pub struct Opened {
    pub campaign: Campaign,
    pub diagnostics: Vec<Diagnostic>,
}

impl Campaign {
    /// The only constructor. `expected_slug` is the campaign's name as its caller knows it: the
    /// root is the parentless node that carries it. The nodes go through [`Campaign::insert`]'s
    /// own path in id order, so a cold open and a write share one code path.
    ///
    /// # Errors
    /// `Invalid` naming `nodes/<id>.json` and the rule, for the first node (in id order) that
    /// breaks a rule of its own record (`validate::check_node`). Damage between files is not an
    /// error: it loads, and is reported in [`Opened::diagnostics`].
    pub fn open(
        nodes: impl IntoIterator<Item = Node>,
        expected_slug: &Name,
    ) -> Result<Opened, StoreError> {
        let mut table = BTreeMap::new();
        let mut duplicates: BTreeMap<NodeId, usize> = BTreeMap::new();
        for node in nodes {
            let id = node.id().clone();
            match table.entry(id) {
                std::collections::btree_map::Entry::Occupied(e) => {
                    *duplicates.entry(e.key().clone()).or_insert(1) += 1;
                }
                std::collections::btree_map::Entry::Vacant(e) => {
                    e.insert(node);
                }
            }
        }
        for (id, node) in &table {
            check_node(node).map_err(|f| StoreError::invalid(node_file(id), f.rule, f.detail))?;
        }
        let mut campaign = Self::empty(expected_slug.clone());
        for (id, count) in duplicates {
            campaign.set_duplicate(&id, Some(count));
        }
        for (id, node) in table {
            campaign.replace(&id, Some(node));
        }
        campaign.mark();
        let diagnostics = campaign.diagnostics().cloned().collect();
        Ok(Opened {
            campaign,
            diagnostics,
        })
    }

    /// The campaign that holds no node: it reports the missing root.
    fn empty(slug: Name) -> Self {
        let mut campaign = Self {
            slug,
            nodes: BTreeMap::new(),
            duplicates: BTreeMap::new(),
            children: BTreeMap::new(),
            parentless: BTreeSet::new(),
            named_roots: BTreeSet::new(),
            names: BTreeMap::new(),
            cycles: BTreeMap::new(),
            refs: ReverseIndex::default(),
            diags: BTreeMap::new(),
            delta: Tracked::default(),
        };
        let mut owed = Vec::new();
        diagnostics::owner_diags(&campaign, &campaign.slug, &Owner::RootFamily, &mut owed);
        for d in owed {
            campaign.add_diag(d);
        }
        campaign
    }

    /// The campaign slug `open` was given.
    #[must_use]
    pub fn slug(&self) -> &Name {
        &self.slug
    }

    /// The validated root: the one parentless node that carries the slug, when it is not a
    /// duplicated id. `None` when no parentless node carries the slug, or more than one does.
    #[must_use]
    pub fn root(&self) -> Option<&NodeId> {
        let mut roots = self.named_roots.iter();
        match (roots.next(), roots.next()) {
            (Some(only), None) if !self.duplicates.contains_key(only) => Some(only),
            _ => None,
        }
    }

    /// A loaded node, validated or not.
    #[must_use]
    pub fn get(&self, id: &NodeId) -> Option<&Node> {
        self.nodes.get(id)
    }

    /// How many nodes the table holds, validated or not.
    #[must_use]
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Whether the table holds no node.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Every loaded node by `NodeId`, validated or not.
    pub fn nodes(&self) -> impl Iterator<Item = &Node> {
        self.nodes.values().inspect(|_| visit(VisitKind::Campaign))
    }

    /// The parent of a node; `None` for a root or an orphan.
    #[must_use]
    pub fn parent(&self, id: &NodeId) -> Option<&NodeId> {
        let p = self.nodes.get(id)?.parent_id()?;
        self.nodes.get(p).map(|n| n.id())
    }

    /// The children of a node, sorted by `(order, id)`; empty for a leaf.
    #[must_use]
    pub fn children(&self, id: &NodeId) -> &[NodeId] {
        match self.nodes.get(id) {
            Some(Node::Directory(_)) => self.children.get(id).map_or(&[], Vec::as_slice),
            _ => &[],
        }
    }

    /// The node and every descendant, in pre-order, the node first. A node that is not loaded
    /// has none. Never visits a node twice, so a cycle ends.
    pub fn subtree(&self, id: &NodeId) -> impl Iterator<Item = &NodeId> {
        let mut out: Vec<&NodeId> = Vec::new();
        if let Some((key, _)) = self.nodes.get_key_value(id) {
            let mut seen = BTreeSet::new();
            let mut stack = vec![key];
            while let Some(n) = stack.pop() {
                if !seen.insert(n) {
                    continue;
                }
                visit(VisitKind::Campaign);
                out.push(n);
                stack.extend(self.children(n).iter().rev());
            }
        }
        out.into_iter()
    }

    /// Adds a node, or replaces the one with its id, and brings every maintained relation up to
    /// date: O(log n + k + d + r). The result equals a fresh [`Campaign::open`] of the same
    /// nodes. A write on a duplicated id leaves one record holding it, so the duplicate count is
    /// cleared; the [`Inverse`] restores it.
    pub fn insert(&mut self, node: Node) -> Inverse {
        crate::span!(crate::span::COMPUTE, "campaign.insert");
        let id = node.id().clone();
        let mut inverse = self.clear_duplicate(&id);
        let prior = self.replace(&id, Some(node));
        inverse.nodes.push((id, prior));
        inverse
    }

    /// Removes one node. Its children stay, waiting under its id until a node with that id
    /// returns: O(log n + k + r).
    pub fn remove(&mut self, id: &NodeId) -> Inverse {
        crate::span!(crate::span::COMPUTE, "campaign.remove");
        let mut inverse = self.clear_duplicate(id);
        if let Some(prior) = self.replace(id, None) {
            inverse.nodes.push((id.clone(), Some(prior)));
        }
        inverse
    }

    /// Removes a node and every descendant, deepest first. Returns the removed ids, in
    /// pre-order, and the [`Inverse`]: each removed node as it was. O(|S| (log n + r)).
    pub fn remove_subtree(&mut self, id: &NodeId) -> (Vec<NodeId>, Inverse) {
        let removed: Vec<NodeId> = self.subtree(id).cloned().collect();
        let mut inverse = Inverse::default();
        for r in removed.iter().rev() {
            inverse.append(self.remove(r));
        }
        (removed, inverse)
    }

    /// Replays an [`Inverse`] newest first through the mutators, restoring the nodes and the
    /// duplicate counts the mutation held: O(touched).
    pub fn undo(&mut self, inverse: Inverse) {
        for (id, prior) in inverse.nodes.into_iter().rev() {
            self.replace(&id, prior);
        }
        for (id, count) in inverse.duplicates {
            self.set_duplicate(&id, Some(count));
        }
    }

    /// Drops the duplicate count of `id`, as a write leaves one record holding the id.
    fn clear_duplicate(&mut self, id: &NodeId) -> Inverse {
        let mut inverse = Inverse::default();
        if let Some(count) = self.duplicates.get(id).copied() {
            self.set_duplicate(id, None);
            inverse.duplicates.push((id.clone(), count));
        }
        inverse
    }
}

/// Paths, depth and the validated set are answered by walking to the root, never stored (R01 W2):
/// O(d log n) for a node at depth d.
impl Campaign {
    /// Walks from `id` towards the root, handing each node below the root to `each`, and says
    /// whether the walk got there. A hop is refused when the node is a duplicated id, a member
    /// of a cycle, or has a name collision, or when its parent is missing or is not a directory.
    fn climb<'a>(&'a self, id: &'a NodeId, mut each: impl FnMut(&'a Node)) -> bool {
        let root = self.root();
        let mut at = id;
        loop {
            visit(VisitKind::Campaign);
            if Some(at) == root {
                return true;
            }
            if self.duplicates.contains_key(at) || self.cycles.contains_key(at) {
                return false;
            }
            let Some(node) = self.nodes.get(at) else {
                return false;
            };
            each(node);
            let Some(parent) = node.parent_id() else {
                return false;
            };
            if !matches!(self.nodes.get(parent), Some(Node::Directory(_)))
                || self.named_len(parent, node.name()) != 1
            {
                return false;
            }
            at = parent;
        }
    }

    fn named_len(&self, parent: &NodeId, name: &Name) -> usize {
        TreeRead::named(self, parent, name).len()
    }

    /// Whether the node is loaded and traces back to the root. A node that is loaded but
    /// unvalidated, or not loaded, is not.
    #[must_use]
    pub fn is_validated(&self, id: &NodeId) -> bool {
        self.climb(id, |_| {})
    }

    /// The number of directories between the root and the node (I1): a node directly under the
    /// root has depth 0, and so does the root. `None` for an unvalidated node.
    #[must_use]
    pub fn depth(&self, id: &NodeId) -> Option<u32> {
        let mut below = 0_u32;
        self.climb(id, |_| below += 1)
            .then(|| below.saturating_sub(1))
    }

    /// The names from the root's child down to the node, joined by `/`; `""` for the root.
    /// `None` for an unvalidated node.
    #[must_use]
    pub fn path(&self, id: &NodeId) -> Option<String> {
        let mut names: Vec<&str> = Vec::new();
        self.climb(id, |n| names.push(n.name().as_str())).then(|| {
            names.reverse();
            names.join("/")
        })
    }

    /// The inverse of [`Campaign::path`], validated nodes only: walks the names down from the
    /// root through `names`.
    #[must_use]
    pub fn resolve(&self, path: &str) -> Option<&NodeId> {
        let mut at = self.root()?;
        if path.is_empty() {
            return Some(at);
        }
        for segment in path.split('/') {
            visit(VisitKind::Campaign);
            let name = Name::parse(segment).ok()?;
            if !matches!(self.nodes.get(at), Some(Node::Directory(_))) {
                return None;
            }
            match TreeRead::named(self, at, &name) {
                [only] if !self.duplicates.contains_key(only) => at = only,
                _ => return None,
            }
        }
        Some(at)
    }
}
