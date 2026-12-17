//! The reference derivation: what everything a `Campaign` maintains must equal (R01 I1). It is
//! today's `Campaign::derive()`, copied here whole, from nodes and duplicate counts alone, so
//! that it outlives the function it was copied from. It is compiled only in tests, and nothing
//! in it is shared with the product code: a fix to the maintained structures cannot reach it.

use std::collections::{BTreeMap, BTreeSet};

use rdm_engine::cache::CachedCampaign;
use rdm_engine::codec::encode;
use rdm_schema::campaign::{Campaign, Diagnostic, TreeRead, node_file};
use rdm_schema::error::Rule;
use rdm_schema::ids::{Name, NodeId};
use rdm_schema::links::RecordRef;
use rdm_schema::stored::{Node, Reference, Step};
use serde_json::Value;

use super::campaign::{Disk, nid};

/// Everything `Campaign` derives from its nodes.
#[derive(Debug, Clone, PartialEq)]
pub struct Derived {
    /// Children by parent, sorted by `(order, id)`.
    pub children: BTreeMap<NodeId, Vec<NodeId>>,
    pub root: Option<NodeId>,
    /// Depth and path of every validated node.
    pub placed: BTreeMap<NodeId, (u32, String)>,
    pub by_path: BTreeMap<String, NodeId>,
    pub diagnostics: Vec<Diagnostic>,
}

fn order_key(n: &Node) -> &str {
    n.order().map_or("", |o| o.as_str())
}

fn diag(id: &NodeId, rule: Rule, detail: impl Into<String>) -> Diagnostic {
    Diagnostic {
        file: node_file(id),
        rule,
        detail: detail.into(),
    }
}

/// The derivation of `nodes` (by id) under the campaign slug, `duplicates` being the ids that
/// two or more records held and how many.
pub fn reference(
    slug: &Name,
    nodes: &BTreeMap<NodeId, Node>,
    duplicates: &BTreeMap<NodeId, usize>,
) -> Derived {
    let mut children: BTreeMap<NodeId, Vec<NodeId>> = BTreeMap::new();
    for (id, node) in nodes {
        if let Some(p) = node.parent_id() {
            children.entry(p.clone()).or_default().push(id.clone());
        }
    }
    for list in children.values_mut() {
        list.sort_by(|a, b| (order_key(&nodes[a]), a).cmp(&(order_key(&nodes[b]), b)));
    }
    let mut diags = Vec::new();

    for (id, n) in duplicates {
        diags.push(diag(
            id,
            Rule::DuplicateId,
            format!("{n} records hold the id {id}"),
        ));
    }

    // The root: the parentless node that carries the slug.
    let parentless: Vec<&NodeId> = nodes
        .iter()
        .filter(|(_, n)| n.parent_id().is_none())
        .map(|(id, _)| id)
        .collect();
    let (named, others): (Vec<&NodeId>, Vec<&NodeId>) = parentless
        .into_iter()
        .partition(|id| nodes[*id].name() == slug);
    for id in &others {
        diags.push(diag(
            id,
            Rule::RootNameMismatch,
            format!(
                "the parentless node is named `{}`, not `{}`",
                nodes[*id].name(),
                slug
            ),
        ));
    }
    let root = match named.as_slice() {
        [only] if !duplicates.contains_key(*only) => Some((*only).clone()),
        _ => None,
    };
    match named.len() {
        0 => diags.push(Diagnostic {
            file: "nodes/".to_owned(),
            rule: Rule::RootCount,
            detail: format!("no parentless node is named `{slug}`"),
        }),
        1 => {}
        _ => {
            let all: Vec<String> = named.iter().map(|id| id.to_string()).collect();
            diags.push(diag(
                named[0],
                Rule::RootCount,
                format!(
                    "{} parentless nodes are named `{}`: {}",
                    named.len(),
                    slug,
                    all.join(", ")
                ),
            ));
        }
    }

    // A parent that is missing or is a leaf.
    for (id, node) in nodes {
        let Some(p) = node.parent_id() else { continue };
        match nodes.get(p) {
            None => diags.push(diag(
                id,
                Rule::ParentMissing,
                format!("`parent_id` names no node: {p}"),
            )),
            Some(Node::Leaf(_)) => diags.push(diag(
                id,
                Rule::ParentNotDirectory,
                format!("`parent_id` names a leaf: {p}"),
            )),
            Some(Node::Directory(_)) => {}
        }
    }

    // Cycles in the `parent_id` chain: one diagnostic per cycle.
    let mut settled: BTreeSet<&NodeId> = BTreeSet::new();
    for start in nodes.keys() {
        let mut path: Vec<&NodeId> = Vec::new();
        let mut at = Some(start);
        while let Some(id) = at {
            if settled.contains(id) {
                break;
            }
            if let Some(pos) = path.iter().position(|p| *p == id) {
                let mut members: Vec<&NodeId> = path[pos..].to_vec();
                members.sort();
                let list: Vec<String> = members.iter().map(|m| m.to_string()).collect();
                diags.push(diag(
                    members[0],
                    Rule::Cycle,
                    format!("following `parent_id` cycles through {}", list.join(", ")),
                ));
                break;
            }
            path.push(id);
            at = nodes
                .get(id)
                .and_then(Node::parent_id)
                .filter(|p| nodes.contains_key(*p));
        }
        settled.extend(path);
    }

    // Two siblings with one name.
    let mut colliding: BTreeSet<NodeId> = BTreeSet::new();
    for (parent, list) in &children {
        if !nodes.contains_key(parent) {
            continue;
        }
        let mut by_name: BTreeMap<&str, Vec<&NodeId>> = BTreeMap::new();
        for id in list {
            by_name
                .entry(nodes[id].name().as_str())
                .or_default()
                .push(id);
        }
        for (name, mut group) in by_name {
            if group.len() < 2 {
                continue;
            }
            group.sort();
            let others: Vec<String> = group.iter().skip(1).map(|g| node_file(g)).collect();
            diags.push(diag(
                group[0],
                Rule::NameCollision,
                format!("the name `{name}` is also used by {}", others.join(", ")),
            ));
            colliding.extend(group.into_iter().cloned());
        }
    }

    // Validated: reachable from the root through directories, skipping colliding siblings.
    let mut placed = BTreeMap::new();
    let mut by_path = BTreeMap::new();
    if let Some(r) = &root {
        placed.insert(r.clone(), (0, String::new()));
        by_path.insert(String::new(), r.clone());
        let mut queue = vec![r.clone()];
        while let Some(d) = queue.pop() {
            if !matches!(nodes[&d], Node::Directory(_)) {
                continue;
            }
            let (depth, path) = placed[&d].clone();
            for c in children.get(&d).map_or(&[][..], Vec::as_slice) {
                if colliding.contains(c) || duplicates.contains_key(c) || placed.contains_key(c) {
                    continue;
                }
                let name = nodes[c].name();
                let (cd, cp) = if d == *r {
                    (0, name.to_string())
                } else {
                    (depth + 1, format!("{path}/{name}"))
                };
                placed.insert(c.clone(), (cd, cp.clone()));
                by_path.insert(cp, c.clone());
                queue.push(c.clone());
            }
        }
    }

    // The warnings the link table gives.
    for (id, node) in nodes {
        let mut check = |pointer: String, r: &Reference| {
            if let Some(target) = r.node_id.as_ref().filter(|t| !nodes.contains_key(*t)) {
                diags.push(diag(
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
            diags.push(diag(id, Rule::ReferencesEmpty, "the leaf has no reference"));
        }
    }

    diags.sort();
    Derived {
        children,
        root,
        placed,
        by_path,
        diagnostics: diags,
    }
}

impl Derived {
    /// The children of a node as `Campaign::children` answers: those of a directory only.
    pub fn children_of(&self, nodes: &BTreeMap<NodeId, Node>, id: &NodeId) -> Vec<NodeId> {
        match nodes.get(id) {
            Some(Node::Directory(_)) => self.children.get(id).cloned().unwrap_or_default(),
            _ => Vec::new(),
        }
    }

    /// The node and every descendant, pre-order, as `Campaign::subtree` walks them: never a node
    /// twice, so a cycle ends. A node that is not loaded has none.
    pub fn subtree(&self, nodes: &BTreeMap<NodeId, Node>, id: &NodeId) -> Vec<NodeId> {
        let mut out = Vec::new();
        if nodes.contains_key(id) {
            let mut seen = BTreeSet::new();
            let mut stack = vec![id.clone()];
            while let Some(n) = stack.pop() {
                if !seen.insert(n.clone()) {
                    continue;
                }
                stack.extend(self.children_of(nodes, &n).into_iter().rev());
                out.push(n);
            }
        }
        out
    }

    /// The first thing `campaign` answers differently from the reference, or `None`: every
    /// accessor of `Campaign` is compared, for every node and for an id and a path nothing holds.
    pub fn disagreement(
        &self,
        nodes: &BTreeMap<NodeId, Node>,
        campaign: &Campaign,
    ) -> Option<String> {
        let held: Vec<&NodeId> = campaign.nodes().map(Node::id).collect();
        let want: Vec<&NodeId> = nodes.keys().collect();
        if held != want {
            return Some(format!("nodes(): {held:?}, want {want:?}"));
        }
        for (id, node) in nodes {
            let found = campaign.get(id);
            if found != Some(node) {
                return Some(format!("get({id}): {found:?}, want {node:?}"));
            }
            let parent = node.parent_id().filter(|p| nodes.contains_key(*p));
            if campaign.parent(id) != parent {
                return Some(format!(
                    "parent({id}): {:?}, want {parent:?}",
                    campaign.parent(id)
                ));
            }
            let children = self.children_of(nodes, id);
            if campaign.children(id) != children.as_slice() {
                return Some(format!(
                    "children({id}): {:?}, want {children:?}",
                    campaign.children(id)
                ));
            }
            let placed = self.placed.get(id);
            if campaign.depth(id) != placed.map(|p| p.0) {
                return Some(format!(
                    "depth({id}): {:?}, want {:?}",
                    campaign.depth(id),
                    placed.map(|p| p.0)
                ));
            }
            if campaign.path(id) != placed.map(|p| p.1.clone()) {
                return Some(format!(
                    "path({id}): {:?}, want {:?}",
                    campaign.path(id),
                    placed.map(|p| &p.1)
                ));
            }
            if campaign.is_validated(id) != placed.is_some() {
                return Some(format!("is_validated({id}): want {}", placed.is_some()));
            }
            let subtree: Vec<NodeId> = campaign.subtree(id).cloned().collect();
            let want = self.subtree(nodes, id);
            if subtree != want {
                return Some(format!("subtree({id}): {subtree:?}, want {want:?}"));
            }
        }
        for (path, id) in &self.by_path {
            if campaign.resolve(path) != Some(id) {
                return Some(format!(
                    "resolve({path:?}): {:?}, want {id}",
                    campaign.resolve(path)
                ));
            }
        }
        if campaign.resolve("no/such/path").is_some() {
            return Some("resolve of a path nothing holds".to_owned());
        }
        if campaign.root() != self.root.as_ref() {
            return Some(format!(
                "root(): {:?}, want {:?}",
                campaign.root(),
                self.root
            ));
        }
        let diagnostics: Vec<Diagnostic> = campaign.diagnostics().cloned().collect();
        if diagnostics != self.diagnostics {
            return Some(format!(
                "diagnostics(): {diagnostics:?}, want {:?}",
                self.diagnostics
            ));
        }
        None
    }
}

// ---------------------------------------------------------------------------------------------
// The reverse index against a scan (moved from `store.rs`, where its test still lives)

/// The ids in `v`, as `scan` reads them.
fn walk_ids(
    v: &Value,
    ptr: String,
    record: &str,
    own: bool,
    out: &mut BTreeSet<(String, String, String)>,
) {
    match v {
        Value::String(s) => {
            if NodeId::parse(s).is_ok() && !own {
                out.insert((s.clone(), record.to_owned(), ptr));
            }
        }
        Value::Array(a) => {
            for (i, x) in a.iter().enumerate() {
                walk_ids(x, format!("{ptr}/{i}"), record, false, out);
            }
        }
        Value::Object(m) => {
            for (k, x) in m {
                let p = format!("{ptr}/{k}");
                if record.starts_with("amendment:") {
                    if k == "old" || k == "new" {
                        continue;
                    }
                    if ptr == "/snapshot" {
                        if NodeId::parse(k).is_ok() {
                            out.insert((k.clone(), record.to_owned(), p));
                        }
                        continue;
                    }
                }
                walk_ids(x, p, record, ptr.is_empty() && k == "id", out);
            }
        }
        _ => {}
    }
}

/// Every string equal to a node id in every record file, with its record and pointer: what the
/// index must hold. Skipped: a record's own `id`, and the historical copies (`old`, `new`, the
/// values of a snapshot); the keys of a snapshot count.
pub fn scan(disk: &Disk) -> BTreeSet<(String, String, String)> {
    let mut out = BTreeSet::new();
    for (dir, kind) in [
        ("nodes", "node"),
        ("_comments", "comment"),
        ("_amendments", "amendment"),
    ] {
        let Ok(entries) = std::fs::read_dir(disk.path(dir)) else {
            continue;
        };
        for e in entries {
            let p = e.unwrap().path();
            let stem = p.file_stem().unwrap().to_string_lossy().into_owned();
            let v: Value = serde_json::from_slice(&std::fs::read(&p).unwrap()).unwrap();
            walk_ids(
                &v,
                String::new(),
                &format!("{kind}:{stem}"),
                false,
                &mut out,
            );
        }
    }
    out
}

pub fn held(store: &mut CachedCampaign) -> BTreeSet<(String, String, String)> {
    let mut out = BTreeSet::new();
    for (target, referrers) in store.read().unwrap().reverse().entries() {
        for r in referrers {
            let from = match &r.from {
                RecordRef::Node(n) => format!("node:{n}"),
                RecordRef::Comment(c) => format!("comment:{c}"),
                RecordRef::Amendment(a) => format!("amendment:{a}"),
            };
            out.insert((target.to_string(), from, r.at.clone()));
        }
    }
    out
}

/// What `scan` reads out of the files, read out of the nodes held in memory instead: every id in
/// the encoding of each node, with its record and pointer.
pub fn scan_nodes(nodes: &BTreeMap<NodeId, Node>) -> BTreeSet<(String, String, String)> {
    let mut out = BTreeSet::new();
    for (id, node) in nodes {
        let v: Value = serde_json::from_str(&encode(node)).unwrap();
        walk_ids(&v, String::new(), &format!("node:{id}"), false, &mut out);
    }
    out
}

// ---------------------------------------------------------------------------------------------
// The `TreeRead` surface

/// The first thing `tree` answers differently from the reference, or `None`, over everything
/// `TreeRead` declares: `get`, `parent`, `children`, `named`, `parentless`, `named_roots`,
/// `cycle_of`, `referrers` and `is_duplicate`. It is asked about every node, about an id nothing
/// holds, and about every name held by a node and one nothing holds.
///
/// It is generic so that the bound pins the signatures, and it computes each answer from `nodes`
/// and `duplicates` alone, by brute force: the leaf that implements `TreeRead` for something
/// instantiates it on that, and does not write the oracle of its own work. `Campaign` does not
/// implement `TreeRead` yet (R01 4 declares it, `campaign_index` implements it), so nothing
/// instantiates it today and it only has to compile: `campaign_index` adds the instantiation on
/// `Campaign` to `oracles.rs`, after every op of O1, and does not change this function.
pub fn tree_read_disagreement<T: TreeRead>(
    slug: &Name,
    nodes: &BTreeMap<NodeId, Node>,
    duplicates: &BTreeMap<NodeId, usize>,
    tree: &T,
) -> Option<String> {
    let derived = reference(slug, nodes, duplicates);
    let absent = nid(9_999_999);
    let mut ids: Vec<&NodeId> = nodes.keys().collect();
    ids.push(&absent);

    let referrers = scan_nodes(nodes);
    let sorted = |v: Vec<&NodeId>| {
        let mut v: Vec<NodeId> = v.into_iter().cloned().collect();
        v.sort();
        v
    };
    for id in &ids {
        let node = nodes.get(*id);
        if tree.get(id) != node {
            return Some(format!("get({id}): {:?}, want {node:?}", tree.get(id)));
        }
        let parent = node
            .and_then(|n| n.parent_id())
            .filter(|p| nodes.contains_key(*p));
        if tree.parent(id) != parent {
            return Some(format!(
                "parent({id}): {:?}, want {parent:?}",
                tree.parent(id)
            ));
        }
        let children = derived.children_of(nodes, id);
        if tree.children(id) != children.as_slice() {
            return Some(format!(
                "children({id}): {:?}, want {children:?}",
                tree.children(id)
            ));
        }
        if tree.is_duplicate(id) != duplicates.contains_key(*id) {
            return Some(format!(
                "is_duplicate({id}): {}, want {}",
                tree.is_duplicate(id),
                duplicates.contains_key(*id)
            ));
        }
        let want = cycle_of(nodes, id);
        if tree.cycle_of(id) != want.as_ref() {
            return Some(format!(
                "cycle_of({id}): {:?}, want {want:?}",
                tree.cycle_of(id)
            ));
        }
        let mut held: Vec<(RecordRef, String)> = tree
            .referrers(id)
            .iter()
            .map(|r| (r.from.clone(), r.at.clone()))
            .collect();
        let mut sorted_held = held.clone();
        sorted_held.sort();
        if held != sorted_held {
            return Some(format!(
                "referrers({id}) are not ordered by (from, at): {held:?}"
            ));
        }
        held.sort();
        let want: Vec<(RecordRef, String)> = referrers
            .iter()
            .filter(|(target, _, _)| target == id.as_str())
            .map(|(_, record, at)| {
                let stem = record.strip_prefix("node:").expect("only nodes are held");
                (RecordRef::Node(NodeId::parse(stem).unwrap()), at.clone())
            })
            .collect();
        let mut want = want;
        want.sort();
        if held != want {
            return Some(format!("referrers({id}): {held:?}, want {want:?}"));
        }
    }

    let parentless = sorted(
        nodes
            .values()
            .filter(|n| n.parent_id().is_none())
            .map(Node::id)
            .collect(),
    );
    if sorted(tree.parentless().collect()) != parentless {
        return Some(format!("parentless(): want {parentless:?}"));
    }
    let named_roots = sorted(
        nodes
            .values()
            .filter(|n| n.parent_id().is_none() && n.name() == slug)
            .map(Node::id)
            .collect(),
    );
    if sorted(tree.named_roots().collect()) != named_roots {
        return Some(format!("named_roots(): want {named_roots:?}"));
    }

    let mut names: Vec<Name> = nodes.values().map(|n| n.name().clone()).collect();
    names.push(Name::parse("absent-name").unwrap());
    names.sort();
    names.dedup();
    let mut parents: Vec<&NodeId> = nodes.keys().collect();
    parents.push(&absent);
    for parent in parents {
        for nm in &names {
            let want = sorted(
                nodes
                    .values()
                    .filter(|n| n.parent_id() == Some(parent) && n.name() == nm)
                    .map(Node::id)
                    .collect(),
            );
            let held = sorted(tree.named(parent, nm).iter().collect());
            if held != want {
                return Some(format!("named({parent}, {nm}): {held:?}, want {want:?}"));
            }
        }
    }
    None
}

/// For a member of a `parent_id` cycle, the smallest member of that cycle; `None` for a node that
/// is not on one (a node that leads into a cycle is not a member).
fn cycle_of(nodes: &BTreeMap<NodeId, Node>, start: &NodeId) -> Option<NodeId> {
    let mut members = vec![start.clone()];
    let mut at = nodes.get(start)?.parent_id()?.clone();
    for _ in 0..=nodes.len() {
        if &at == start {
            return members.into_iter().min();
        }
        members.push(at.clone());
        at = nodes.get(&at)?.parent_id()?.clone();
    }
    None
}
