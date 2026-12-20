//! The structural diagnostics, maintained by counting (Gupta, Mumick and Subrahmanian 1993; R01
//! 4.2). Each diagnostic belongs to one **owner**, a small key whose neighbourhood decides it. A
//! mutation of node `v` marks a bounded set of owners dirty; each dirty owner's old diagnostics
//! are subtracted from `diags` and its new ones added. `diags` maps a diagnostic to the number of
//! owners that report it, so [`Campaign::diagnostics`] yields each key that many times, in
//! `Diagnostic` order, as the reference derivation's sorted `Vec` did.
//!
//! An owner's diagnostics are computed through [`TreeRead`] alone (W4), so the same function
//! serves the snapshot backing. The dirty-owner table, [`Campaign::dirty_owners`], is the one
//! reader outside it, and it reads five things `TreeRead` does not answer:
//!
//! - `children`, the raw map: the children waiting under a node whatever its kind, or whether it
//!   exists (`TreeRead::children` answers nothing for a missing or leaf parent);
//! - `nodes[c]`, the node of each waiting child, for its name;
//! - `refs.referrers`, the generic reverse index (also `TreeRead::referrers`);
//! - `cycles.get`, the cycle a node is in (also `TreeRead::cycle_of`);
//! - `slug`, the campaign's name, for the named-root test.
//!
//! A backing for `graph_view` therefore needs `waiting(&NodeId)`, the children under an id that
//! may not exist, next to the generic `referrers` and `cycle_of`, to run the same table.

use std::collections::{BTreeMap, BTreeSet};

use super::{Campaign, Diagnostic, TreeRead, node_file};
use crate::error::Rule;
use crate::ids::{Name, NodeId};
use crate::links::RecordRef;
use crate::stored::{Node, Reference, Step};
use crate::visits::{VisitKind, visit, visit_n};

/// The net change of the diagnostics since [`Campaign::mark`]: what a batch added and removed,
/// each with its count. A diagnostic removed and added again cancels.
#[derive(Debug, Clone, Default)]
pub struct DiagDelta {
    added: BTreeMap<Diagnostic, u32>,
    removed: BTreeMap<Diagnostic, u32>,
}

impl DiagDelta {
    /// The diagnostics present now and not at the mark, each with how many more.
    pub fn added(&self) -> impl Iterator<Item = (&Diagnostic, u32)> {
        self.added.iter().map(|(d, n)| (d, *n))
    }

    /// The diagnostics present at the mark and not now, each with how many fewer.
    pub fn removed(&self) -> impl Iterator<Item = (&Diagnostic, u32)> {
        self.removed.iter().map(|(d, n)| (d, *n))
    }

    /// Whether the diagnostics are what they were at the mark.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty()
    }

    fn add(&mut self, d: &Diagnostic) {
        Self::offset(&mut self.removed, &mut self.added, d);
    }

    fn sub(&mut self, d: &Diagnostic) {
        Self::offset(&mut self.added, &mut self.removed, d);
    }

    /// Cancels one of `against` if it holds `d`, else counts one in `into`.
    fn offset(
        against: &mut BTreeMap<Diagnostic, u32>,
        into: &mut BTreeMap<Diagnostic, u32>,
        d: &Diagnostic,
    ) {
        if let Some(n) = against.get_mut(d) {
            *n -= 1;
            if *n == 0 {
                against.remove(d);
            }
        } else {
            *into.entry(d.clone()).or_insert(0) += 1;
        }
    }
}

/// The history of a handle: equal to any other, so that equality of campaigns is logical.
#[derive(Debug, Clone, Default)]
pub(super) struct Tracked(DiagDelta);

impl PartialEq for Tracked {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// A key whose neighbourhood decides some diagnostics.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Owner {
    /// `RootNameMismatch` of a parentless node.
    Root(NodeId),
    /// `RootCount`: the named roots as a family.
    RootFamily,
    /// `ParentMissing` and `ParentNotDirectory` of a node.
    Parent(NodeId),
    /// `Cycle`, on the cycle's smallest member.
    Cycle(NodeId),
    /// `NameCollision` of the `(parent, name)` group.
    Group(NodeId, Name),
    /// `DanglingReference` and `ReferencesEmpty` of a node.
    Refs(NodeId),
}

fn diag(id: &NodeId, rule: Rule, detail: impl Into<String>) -> Diagnostic {
    Diagnostic {
        file: node_file(id),
        rule,
        detail: detail.into(),
    }
}

/// `DuplicateId`: `n` records held `id`.
pub(super) fn duplicate_diag(id: &NodeId, n: usize) -> Diagnostic {
    diag(
        id,
        Rule::DuplicateId,
        format!("{n} records hold the id {id}"),
    )
}

/// What `owner` reports in the tree `tree` answers for: its diagnostics, appended to `out`.
pub(super) fn owner_diags<T: TreeRead>(
    tree: &T,
    slug: &Name,
    owner: &Owner,
    out: &mut Vec<Diagnostic>,
) {
    match owner {
        Owner::Root(id) => root_diags(tree, slug, id, out),
        Owner::RootFamily => family_diags(tree, slug, out),
        Owner::Parent(id) => parent_diags(tree, id, out),
        Owner::Cycle(smallest) => cycle_diags(tree, smallest, out),
        Owner::Group(parent, name) => group_diags(tree, parent, name, out),
        Owner::Refs(id) => refs_diags(tree, id, out),
    }
}

/// `RootNameMismatch` of `id`.
pub(super) fn root_diags<T: TreeRead>(
    tree: &T,
    slug: &Name,
    id: &NodeId,
    out: &mut Vec<Diagnostic>,
) {
    let mismatched = tree
        .get(id)
        .filter(|n| n.parent_id().is_none() && n.name() != slug);
    if let Some(n) = mismatched {
        out.push(diag(
            id,
            Rule::RootNameMismatch,
            format!("the parentless node is named `{}`, not `{slug}`", n.name()),
        ));
    }
}

/// `RootCount`.
pub(super) fn family_diags<T: TreeRead>(tree: &T, slug: &Name, out: &mut Vec<Diagnostic>) {
    let named: Vec<&NodeId> = tree.named_roots().collect();
    match named.as_slice() {
        [] => out.push(Diagnostic {
            file: "nodes/".to_owned(),
            rule: Rule::RootCount,
            detail: format!("no parentless node is named `{slug}`"),
        }),
        [_] => {}
        [first, ..] => {
            let all: Vec<String> = named.iter().map(|id| id.to_string()).collect();
            out.push(diag(
                first,
                Rule::RootCount,
                format!(
                    "{} parentless nodes are named `{slug}`: {}",
                    named.len(),
                    all.join(", ")
                ),
            ));
        }
    }
}

/// `ParentMissing` and `ParentNotDirectory` of `id`.
pub(super) fn parent_diags<T: TreeRead>(tree: &T, id: &NodeId, out: &mut Vec<Diagnostic>) {
    let Some(p) = tree.get(id).and_then(Node::parent_id) else {
        return;
    };
    match tree.get(p) {
        None => out.push(diag(
            id,
            Rule::ParentMissing,
            format!("`parent_id` names no node: {p}"),
        )),
        Some(Node::Leaf(_)) => out.push(diag(
            id,
            Rule::ParentNotDirectory,
            format!("`parent_id` names a leaf: {p}"),
        )),
        Some(Node::Directory(_)) => {}
    }
}

/// `Cycle`, reported by the smallest member of the cycle.
pub(super) fn cycle_diags<T: TreeRead>(tree: &T, smallest: &NodeId, out: &mut Vec<Diagnostic>) {
    if tree.cycle_of(smallest) != Some(smallest) {
        return;
    }
    let mut members: Vec<&NodeId> = vec![smallest];
    let mut at = tree.parent(smallest);
    while let Some(p) = at.filter(|p| *p != smallest) {
        visit(VisitKind::Campaign);
        members.push(p);
        at = tree.parent(p);
    }
    members.sort();
    let list: Vec<String> = members.iter().map(|m| m.to_string()).collect();
    out.push(diag(
        smallest,
        Rule::Cycle,
        format!("following `parent_id` cycles through {}", list.join(", ")),
    ));
}

/// `NameCollision` of the `(parent, name)` group: the group is walked once to name the others.
pub(super) fn group_diags<T: TreeRead>(
    tree: &T,
    parent: &NodeId,
    name: &Name,
    out: &mut Vec<Diagnostic>,
) {
    let group = tree.named(parent, name);
    visit_n(VisitKind::Campaign, group.len());
    if group.len() < 2 || tree.get(parent).is_none() {
        return;
    }
    let others: Vec<String> = group.iter().skip(1).map(node_file).collect();
    out.push(diag(
        &group[0],
        Rule::NameCollision,
        format!("the name `{name}` is also used by {}", others.join(", ")),
    ));
}

/// `DanglingReference` and `ReferencesEmpty` of `id`.
pub(super) fn refs_diags<T: TreeRead>(tree: &T, id: &NodeId, out: &mut Vec<Diagnostic>) {
    let Some(node) = tree.get(id) else { return };
    let mut check = |pointer: String, r: &Reference| {
        if let Some(target) = r.node_id.as_ref().filter(|t| tree.get(t).is_none()) {
            out.push(diag(
                id,
                Rule::DanglingReference,
                format!("{pointer}/node_id names no node: {target}"),
            ));
        }
    };
    let (own, steps): (&[Reference], &[Step]) = match node {
        Node::Directory(d) => (&d.references, &[]),
        Node::Leaf(l) => (&l.references, &l.steps),
    };
    for (i, r) in own.iter().enumerate() {
        check(format!("/references/{i}"), r);
    }
    for (si, step) in steps.iter().enumerate() {
        for (i, r) in step.references.iter().enumerate() {
            check(format!("/steps/{si}/references/{i}"), r);
        }
    }
    if matches!(node, Node::Leaf(_)) && own.is_empty() {
        out.push(diag(id, Rule::ReferencesEmpty, "the leaf has no reference"));
    }
}

impl Campaign {
    /// The owners that a replacement of `id` (`old` to `new`, `None`: absent) can change the
    /// diagnostics of, read before the change. Over-marking costs a recomputation; a missing row
    /// is a stale diagnostic, which O1 catches by deleting each row in turn.
    pub(super) fn dirty_owners(
        &self,
        id: &NodeId,
        old: Option<&Node>,
        new: Option<&Node>,
    ) -> BTreeSet<Owner> {
        let mut dirty = BTreeSet::new();
        let is_dir = |n: Option<&Node>| n.map(|n| matches!(n, Node::Directory(_)));
        let named_root =
            |n: Option<&Node>| n.is_some_and(|n| n.parent_id().is_none() && *n.name() == self.slug);
        let group_of =
            |n: Option<&Node>| n.and_then(|n| n.parent_id().map(|p| (p.clone(), n.name().clone())));
        let appears = old.is_some() != new.is_some();
        let waiting = self.children.get(id).map_or(&[][..], Vec::as_slice);
        visit_n(VisitKind::Campaign, waiting.len());

        // RootNameMismatch: the node itself, whether it is, becomes or stops being parentless.
        dirty.insert(Owner::Root(id.clone()));

        // RootCount: the named roots change.
        if named_root(old) != named_root(new) {
            dirty.insert(Owner::RootFamily);
        }

        // ParentMissing, ParentNotDirectory: the node itself; and the children waiting under it
        // when it appears, disappears or changes kind.
        dirty.insert(Owner::Parent(id.clone()));
        if is_dir(old) != is_dir(new) {
            dirty.extend(waiting.iter().map(|c| Owner::Parent(c.clone())));
        }

        // NameCollision: the group the node leaves and the group it joins; and, when it appears
        // or disappears, the groups of its waiting children, whose parent now exists or not.
        if group_of(old) != group_of(new) {
            dirty.extend(
                [group_of(old), group_of(new)]
                    .into_iter()
                    .flatten()
                    .map(|(p, name)| Owner::Group(p, name)),
            );
        }
        if appears {
            dirty.extend(
                waiting
                    .iter()
                    .map(|c| Owner::Group(id.clone(), self.nodes[c].name().clone())),
            );
        }

        // DanglingReference, ReferencesEmpty: the node's own references; and, when it appears or
        // disappears, every node that points at it.
        dirty.insert(Owner::Refs(id.clone()));
        if appears {
            let referrers = self.refs.referrers(id);
            visit_n(VisitKind::Campaign, referrers.len());
            for r in referrers {
                if let RecordRef::Node(from) = &r.from {
                    dirty.insert(Owner::Refs(from.clone()));
                }
            }
        }

        // Cycle: the cycle the node is a member of now, which the change breaks or reshapes.
        // The cycle it closes is added once the indexes hold the new node.
        if let Some(smallest) = self.cycles.get(id) {
            dirty.insert(Owner::Cycle(smallest.clone()));
        }
        dirty
    }

    pub(super) fn add_diag(&mut self, d: Diagnostic) {
        self.delta.0.add(&d);
        *self.diags.entry(d).or_insert(0) += 1;
    }

    pub(super) fn sub_diag(&mut self, d: &Diagnostic) {
        self.delta.0.sub(d);
        if let Some(n) = self.diags.get_mut(d) {
            *n -= 1;
            if *n == 0 {
                self.diags.remove(d);
            }
        }
    }

    /// Sets how many records held `id` (`None`: one), and the `DuplicateId` it reports. The
    /// owner is the id alone: O(1).
    pub(super) fn set_duplicate(&mut self, id: &NodeId, count: Option<usize>) {
        let old = match count {
            Some(n) => self.duplicates.insert(id.clone(), n),
            None => self.duplicates.remove(id),
        };
        if let Some(n) = old {
            self.sub_diag(&duplicate_diag(id, n));
        }
        if let Some(n) = count {
            self.add_diag(duplicate_diag(id, n));
        }
    }

    /// The diagnostics of the campaign, in `Diagnostic` order, each as many times as owners
    /// report it. An iterator, so that the campaign answers without holding them in one `Vec`.
    pub fn diagnostics(&self) -> impl Iterator<Item = &Diagnostic> {
        self.diags
            .iter()
            .flat_map(|(d, n)| std::iter::repeat_n(d, *n as usize))
            .inspect(|_| visit(VisitKind::Campaign))
    }

    /// How many diagnostics the campaign holds now for `rule` in `file`, whatever their detail:
    /// a range over the diagnostics, O(log D + the details of that pair).
    #[must_use]
    pub fn diag_count(&self, file: &str, rule: crate::error::Rule) -> u32 {
        visit(VisitKind::Campaign);
        let from = Diagnostic {
            file: file.to_owned(),
            rule,
            detail: String::new(),
        };
        self.diags
            .range(from..)
            .take_while(|(d, _)| d.file == file && d.rule == rule)
            .map(|(_, n)| *n)
            .sum()
    }

    /// Starts counting the change of the diagnostics from here: [`Campaign::diag_delta`] is the
    /// net of every mutation since.
    pub fn mark(&mut self) {
        self.delta = Tracked::default();
    }

    /// The net change of the diagnostics since [`Campaign::mark`].
    #[must_use]
    pub fn diag_delta(&self) -> &DiagDelta {
        &self.delta.0
    }
}
