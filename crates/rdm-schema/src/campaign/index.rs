//! The indexes behind [`TreeRead`](super::TreeRead): how one node's replacement or removal moves
//! it in and out of `children`, `names`, `parentless`, `named_roots`, `cycles` and `refs`.
//!
//! One primitive, [`Campaign::replace`], serves `insert`, `remove` and `undo`: it removes the old
//! node's keys, stores the new node and adds its keys, then lets `diagnostics.rs` settle the dirty
//! owners. A relation is an ordered map keyed by stored values (ids, names, order keys), so the
//! same node set reached by two histories holds the same relations (R01 W1).

use std::collections::BTreeSet;

use super::diagnostics::{Owner, owner_diags};
use super::{Campaign, Diagnostic};
use crate::ids::NodeId;
use crate::links::{Record, RecordRef};
use crate::stored::Node;
use crate::visits::{VisitKind, visit, visit_n};

/// The order key a sibling list is sorted by: `""` for a node that has none.
pub(super) fn order_key(n: &Node) -> &str {
    n.order().map_or("", |o| o.as_str())
}

impl Campaign {
    /// Replaces the node held under `id` by `new` (`None`: removes it), keeping every maintained
    /// relation and the diagnostics in step. Returns the node the id held. O(log n + k + d + r).
    pub(super) fn replace(&mut self, id: &NodeId, new: Option<Node>) -> Option<Node> {
        let old = self.nodes.get(id).cloned();
        let dirty = self.dirty_owners(id, old.as_ref(), new.as_ref());
        let mut owed_before: Vec<Diagnostic> = Vec::new();
        for owner in &dirty {
            owner_diags(&*self, &self.slug, owner, &mut owed_before);
        }

        if let Some(old) = &old {
            self.unindex(id, old);
        }
        match new {
            Some(node) => {
                self.nodes.insert(id.clone(), node.clone());
                self.index(id, &node);
            }
            None => {
                self.nodes.remove(id);
            }
        }

        // The cycle the node now closes (or none) is the one owner that cannot be named before
        // the change.
        let mut dirty = dirty;
        if let Some(smallest) = self.cycles.get(id) {
            dirty.insert(Owner::Cycle(smallest.clone()));
        }
        let mut owed_after: Vec<Diagnostic> = Vec::new();
        for owner in &dirty {
            owner_diags(&*self, &self.slug, owner, &mut owed_after);
        }
        for d in owed_before {
            self.sub_diag(&d);
        }
        for d in owed_after {
            self.add_diag(d);
        }
        old
    }

    /// Removes every key of `old`, which `nodes` still holds.
    fn unindex(&mut self, id: &NodeId, old: &Node) {
        match old.parent_id() {
            Some(parent) => {
                if let Some(list) = self.children.get_mut(parent) {
                    let key = (order_key(old), id);
                    let nodes = &self.nodes;
                    if let Ok(at) = list.binary_search_by(|x| (order_key(&nodes[x]), x).cmp(&key)) {
                        visit_n(VisitKind::Campaign, list.len() - at);
                        list.remove(at);
                    }
                    if list.is_empty() {
                        self.children.remove(parent);
                    }
                }
                let group = (parent.clone(), old.name().clone());
                if let Some(list) = self.names.get_mut(&group) {
                    if let Ok(at) = list.binary_search(id) {
                        visit_n(VisitKind::Campaign, list.len() - at);
                        list.remove(at);
                    }
                    if list.is_empty() {
                        self.names.remove(&group);
                    }
                }
            }
            None => {
                self.parentless.remove(id);
                self.named_roots.remove(id);
            }
        }
        self.refs.replace_record(RecordRef::Node(id.clone()), None);
        if self.cycles.contains_key(id) {
            // A member of a cycle: every member goes, the chain led back to `id`.
            let mut at = id.clone();
            loop {
                visit(VisitKind::Campaign);
                self.cycles.remove(&at);
                match self.nodes.get(&at).and_then(Node::parent_id) {
                    Some(p) if p != id => at = p.clone(),
                    _ => break,
                }
            }
        }
    }

    /// Adds every key of `node`, which `nodes` now holds under `id`.
    fn index(&mut self, id: &NodeId, node: &Node) {
        match node.parent_id() {
            Some(parent) => {
                let list = self.children.entry(parent.clone()).or_default();
                let key = (order_key(node), id);
                let nodes = &self.nodes;
                let at = list
                    .binary_search_by(|x| (order_key(&nodes[x]), x).cmp(&key))
                    .unwrap_or_else(|at| at);
                visit_n(VisitKind::Campaign, list.len() - at);
                list.insert(at, id.clone());
                let list = self
                    .names
                    .entry((parent.clone(), node.name().clone()))
                    .or_default();
                let at = list.binary_search(id).unwrap_or_else(|at| at);
                visit_n(VisitKind::Campaign, list.len() - at);
                list.insert(at, id.clone());
            }
            None => {
                self.parentless.insert(id.clone());
                if *node.name() == self.slug {
                    self.named_roots.insert(id.clone());
                }
            }
        }
        self.refs
            .replace_record(RecordRef::Node(id.clone()), Some(&Record::Node(node)));
        self.close_cycle(id);
    }

    /// Records the cycle that `id` closes: follow `parent_id` through existing nodes; reaching
    /// `id` again is a cycle, reaching a member of another cycle or the end of the chain is not.
    /// O(d), or the cycle's length.
    fn close_cycle(&mut self, id: &NodeId) {
        let mut members: BTreeSet<&NodeId> = BTreeSet::new();
        members.insert(id);
        let mut at = self.nodes.get(id).and_then(Node::parent_id);
        while let Some(p) = at {
            visit(VisitKind::Campaign);
            if p == id {
                let smallest = members.iter().next().map(|m| (*m).clone());
                let all: Vec<NodeId> = members.iter().map(|m| (*m).clone()).collect();
                if let Some(smallest) = smallest {
                    for m in all {
                        self.cycles.insert(m, smallest.clone());
                    }
                }
                return;
            }
            if self.cycles.contains_key(p) || !self.nodes.contains_key(p) {
                return;
            }
            members.insert(p);
            at = self.nodes.get(p).and_then(Node::parent_id);
        }
    }
}
