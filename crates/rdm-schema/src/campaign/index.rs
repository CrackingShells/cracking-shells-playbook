//! The indexes behind [`TreeRead`](super::TreeRead): how one node's replacement or removal moves
//! it in and out of `children`, `names`, `parentless`, `named_roots`, `cycles` and `refs`.
//!
//! One primitive, [`Campaign::replace`], serves `insert`, `remove` and `undo`: it removes the old
//! node's keys, stores the new node and adds its keys, then lets `diagnostics.rs` settle the dirty
//! owners. A relation is an ordered map keyed by stored values (ids, names, order keys), so the
//! same node set reached by two histories holds the same relations (R01 W1).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::diagnostics::{
    Owner, Tracked, cycle_diags, duplicate_diag, family_diags, group_diags, owner_diags,
    parent_diags, refs_diags, root_diags,
};
use super::{Campaign, Diagnostic};
use crate::ids::{Name, NodeId};
use crate::links::{Record, RecordRef, ReverseIndex};
use crate::stored::Node;
use crate::visits::{VisitKind, visit, visit_n};

/// The order key a sibling list is sorted by: `""` for a node that has none.
pub(super) fn order_key(n: &Node) -> &str {
    n.order().map_or("", |o| o.as_str())
}

/// The campaign's cycles by one walk of every parent chain: each node is entered once, so the
/// whole table is O(n). A member maps to the smallest member of its cycle.
fn cycles_of(nodes: &BTreeMap<NodeId, Node>) -> BTreeMap<NodeId, NodeId> {
    let mut seen: HashMap<&NodeId, bool> = HashMap::with_capacity(nodes.len());
    let mut found: Vec<(NodeId, NodeId)> = Vec::new();
    for start in nodes.keys() {
        if seen.contains_key(start) {
            continue;
        }
        let mut path: Vec<&NodeId> = Vec::new();
        let mut at = start;
        loop {
            match seen.get(at) {
                Some(true) => break,
                Some(false) => {
                    let from = path.iter().position(|p| *p == at).unwrap_or(0);
                    let members = &path[from..];
                    if let Some(smallest) = members.iter().min() {
                        found.extend(members.iter().map(|m| ((*m).clone(), (*smallest).clone())));
                    }
                    break;
                }
                None => {
                    seen.insert(at, false);
                    path.push(at);
                    match nodes.get(at).and_then(Node::parent_id) {
                        Some(p) if nodes.contains_key(p) => at = p,
                        _ => break,
                    }
                }
            }
        }
        for p in path {
            seen.insert(p, true);
        }
    }
    found.into_iter().collect()
}

impl Campaign {
    /// The campaign of `nodes`, every relation and every diagnostic built in bulk (R01 4.3):
    /// the nodes are sorted once for `children` and once for `names`, the cycles come from one
    /// walk of the parent chains, `refs` is cut from one sorted run, and each owner's
    /// diagnostics are computed once and counted. O(n log n), the cost of `derive` it replaces,
    /// with no per-node insertion into a relation.
    pub(super) fn bulk(
        slug: Name,
        nodes: BTreeMap<NodeId, Node>,
        duplicates: BTreeMap<NodeId, usize>,
    ) -> Self {
        let mut kids: Vec<(&NodeId, &str, &NodeId)> = nodes
            .iter()
            .filter_map(|(id, n)| n.parent_id().map(|p| (p, order_key(n), id)))
            .collect();
        kids.sort_unstable();
        let mut runs: Vec<(NodeId, Vec<NodeId>)> = Vec::new();
        let mut last: Option<&NodeId> = None;
        for (parent, _, id) in &kids {
            if last == Some(*parent) {
                if let Some((_, list)) = runs.last_mut() {
                    list.push((*id).clone());
                }
            } else {
                runs.push(((*parent).clone(), vec![(*id).clone()]));
                last = Some(*parent);
            }
        }
        let children: BTreeMap<NodeId, Vec<NodeId>> = runs.into_iter().collect();

        let mut grouped: Vec<(&NodeId, &Name, &NodeId)> = nodes
            .iter()
            .filter_map(|(id, n)| n.parent_id().map(|p| (p, n.name(), id)))
            .collect();
        grouped.sort_unstable();
        let mut runs: Vec<((NodeId, Name), Vec<NodeId>)> = Vec::new();
        let mut last: Option<(&NodeId, &Name)> = None;
        for (parent, name, id) in &grouped {
            if last == Some((*parent, *name)) {
                if let Some((_, list)) = runs.last_mut() {
                    list.push((*id).clone());
                }
            } else {
                runs.push((((*parent).clone(), (*name).clone()), vec![(*id).clone()]));
                last = Some((*parent, *name));
            }
        }
        let names: BTreeMap<(NodeId, Name), Vec<NodeId>> = runs.into_iter().collect();

        let parentless: BTreeSet<NodeId> = nodes
            .iter()
            .filter(|(_, n)| n.parent_id().is_none())
            .map(|(id, _)| id.clone())
            .collect();
        let named_roots: BTreeSet<NodeId> = nodes
            .iter()
            .filter(|(_, n)| n.parent_id().is_none() && *n.name() == slug)
            .map(|(id, _)| id.clone())
            .collect();
        let cycles = cycles_of(&nodes);
        let refs = ReverseIndex::from_records(nodes.values().map(Record::Node));

        let mut campaign = Self {
            slug,
            nodes,
            duplicates,
            children,
            parentless,
            named_roots,
            names,
            cycles,
            refs,
            diags: BTreeMap::new(),
            delta: Tracked::default(),
        };
        let mut owed: Vec<Diagnostic> = Vec::new();
        family_diags(&campaign, &campaign.slug, &mut owed);
        for (id, node) in &campaign.nodes {
            if node.parent_id().is_none() {
                root_diags(&campaign, &campaign.slug, id, &mut owed);
            } else {
                parent_diags(&campaign, id, &mut owed);
            }
            refs_diags(&campaign, id, &mut owed);
        }
        for (member, smallest) in &campaign.cycles {
            if member == smallest {
                cycle_diags(&campaign, smallest, &mut owed);
            }
        }
        for ((parent, name), ids) in &campaign.names {
            if ids.len() > 1 {
                group_diags(&campaign, parent, name, &mut owed);
            }
        }
        owed.extend(
            campaign
                .duplicates
                .iter()
                .map(|(id, n)| duplicate_diag(id, *n)),
        );
        owed.sort_unstable();
        let mut counted: Vec<(Diagnostic, u32)> = Vec::new();
        for d in owed {
            match counted.last_mut() {
                Some((last, n)) if *last == d => *n += 1,
                _ => counted.push((d, 1)),
            }
        }
        campaign.diags = counted.into_iter().collect();
        campaign
    }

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
