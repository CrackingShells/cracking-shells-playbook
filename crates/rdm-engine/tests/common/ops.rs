//! The shared op generator (R01 8.1): one stream of random steps, written once, that serves the
//! guards of the write path. A [`Step`] is chosen without looking at a campaign; [`edit_of`]
//! reads it against a campaign and says what it does ([`Edit`]); [`apply`] sends that through
//! the store, and [`Pure::apply`] through `Campaign`'s own mutators, so that one sequence can be
//! run at both interfaces and the results compared.
//!
//! Merge damage is a [`Damage`]: what `git merge` leaves in the files (a missing parent, a
//! cycle, two roots, a name twice), written under a running store by the hand that edits files.
//! A duplicate id exists only at open (a campaign built from two records of one id), so it is
//! a field of the [`Scenario`], not a step.

use std::collections::BTreeMap;

use proptest::prelude::*;
use rdm_engine::cache::CachedCampaign;
use rdm_engine::codec::encode;
use rdm_schema::campaign::{Campaign, node_file};
use rdm_schema::error::StoreError;
use rdm_schema::ids::{Name, NodeId};
use rdm_schema::ops::{
    BatchOp, CommentOp, CreateOp, DeleteOp, Op, Position, RelocateOp, ReplaceOp,
};
use rdm_schema::stored::*;

use super::after_delivery;
use super::campaign::*;

/// The campaign a scenario starts from: the sound `base()`, a nested directory, and a leaf that
/// links to two others, so that moves, deletes and links have something to act on.
pub fn start() -> Vec<Node> {
    let mut nodes = base();
    nodes.push(dir_n(10, "inner", Some(2), "t"));
    nodes.push(leaf_n(7, "deep", 10, "V"));
    nodes.push(step_reference(
        with_reference(leaf_n(6, "linked", 5, "V"), 3),
        4,
    ));
    nodes
}

/// What a merge leaves in the files, chosen by position among the nodes held.
#[derive(Debug, Clone)]
pub enum Damage {
    /// A node (not the root) whose parent no longer exists.
    MissingParent { id: u8 },
    /// Two directories (not the root) that are each other's parent; one alone is its own.
    Cycle { a: u8, b: u8 },
    /// A second parentless node that carries the campaign's name.
    SecondRoot,
    /// The root renamed: no parentless node carries the campaign's name.
    RootRenamed,
    /// A sibling under another id with the name of an existing node.
    NameTwin { id: u8 },
}

/// One step of a sequence: a request a client makes, or damage that appears under the store.
#[derive(Debug, Clone)]
pub enum Step {
    Create {
        dir: u8,
        link: Option<u8>,
    },
    /// A reference from a leaf to a node, in the leaf itself or in its first step.
    Link {
        leaf: u8,
        target: u8,
        in_step: bool,
    },
    Unlink {
        leaf: u8,
    },
    DirLink {
        dir: u8,
        target: u8,
    },
    Move {
        id: u8,
        dir: u8,
    },
    Rename {
        id: u8,
    },
    Delete {
        id: u8,
    },
    /// A leaf replaced by a directory of the same id and place, or the reverse.
    KindChange {
        id: u8,
    },
    Comment {
        id: u8,
    },
    /// One node deleted and its children left waiting under its id: what a merge leaves when
    /// one side deleted a directory and the other added under it. Not a request a client can
    /// make, so the store does not take it.
    Orphan {
        id: u8,
    },
    /// A node deleted earlier written again, by position among the deleted ones that are still
    /// gone: the parent an orphan was waiting for appears.
    Revive {
        pick: u8,
    },
    /// A create with a step reference, and a comment on another node.
    Batch {
        dir: u8,
        link: u8,
        on: u8,
    },
    Outside(Damage),
}

/// A starting point and a sequence.
#[derive(Debug, Clone)]
pub struct Scenario {
    /// Damage already in the files when the campaign is opened.
    pub damage: Vec<Damage>,
    /// Nodes held by a second record at open, by position.
    pub duplicates: Vec<u8>,
    pub steps: Vec<Step>,
}

pub fn arb_damage() -> impl Strategy<Value = Damage> {
    let b = any::<u8>();
    prop_oneof![
        3 => b.prop_map(|id| Damage::MissingParent { id }),
        2 => (b, b).prop_map(|(a, b)| Damage::Cycle { a, b }),
        1 => Just(Damage::SecondRoot),
        1 => Just(Damage::RootRenamed),
        2 => b.prop_map(|id| Damage::NameTwin { id }),
    ]
}

pub fn arb_step() -> impl Strategy<Value = Step> {
    let b = any::<u8>();
    prop_oneof![
        3 => (b, prop::option::of(b)).prop_map(|(dir, link)| Step::Create { dir, link }),
        2 => (b, b, any::<bool>())
            .prop_map(|(leaf, target, in_step)| Step::Link { leaf, target, in_step }),
        1 => b.prop_map(|leaf| Step::Unlink { leaf }),
        1 => (b, b).prop_map(|(dir, target)| Step::DirLink { dir, target }),
        2 => (b, b).prop_map(|(id, dir)| Step::Move { id, dir }),
        2 => b.prop_map(|id| Step::Rename { id }),
        2 => b.prop_map(|id| Step::Delete { id }),
        1 => b.prop_map(|id| Step::KindChange { id }),
        2 => b.prop_map(|id| Step::Comment { id }),
        5 => b.prop_map(|id| Step::Orphan { id }),
        10 => b.prop_map(|pick| Step::Revive { pick }),
        1 => (b, b, b).prop_map(|(dir, link, on)| Step::Batch { dir, link, on }),
        1 => arb_damage().prop_map(Step::Outside),
    ]
}

/// A sequence of `1..max` steps.
pub fn arb_ops(max: usize) -> impl Strategy<Value = Vec<Step>> {
    prop::collection::vec(arb_step(), 1..max)
}

/// A sequence with the damage a campaign can open with.
pub fn arb_scenario(max: usize) -> impl Strategy<Value = Scenario> {
    (
        prop::collection::vec(arb_damage(), 0..3),
        prop::collection::vec(any::<u8>(), 0..3),
        arb_ops(max),
    )
        .prop_map(|(damage, duplicates, steps)| Scenario {
            damage,
            duplicates,
            steps,
        })
}

/// The nodes of [`start`] with `damage` written over them, by id: what a merge leaves in the files
/// a campaign is opened from.
pub fn damaged_start(damage: &[Damage], next: &mut u32) -> BTreeMap<NodeId, Node> {
    let mut nodes: BTreeMap<NodeId, Node> =
        start().into_iter().map(|n| (n.id().clone(), n)).collect();
    for d in damage {
        let sound = Campaign::open(nodes.values().cloned(), &name("demo"))
            .expect("records that pass their own rules")
            .campaign;
        for n in damage_nodes(d, &sound, next) {
            nodes.insert(n.id().clone(), n);
        }
    }
    nodes
}

/// The records of `nodes` and a second record, under another title, for each node `duplicates`
/// picks: an id that two records held.
pub fn with_duplicates(nodes: &BTreeMap<NodeId, Node>, duplicates: &[u8]) -> Vec<Node> {
    let mut records: Vec<Node> = nodes.values().cloned().collect();
    for d in duplicates {
        let mut twin = records[*d as usize % nodes.len()].clone();
        match &mut twin {
            Node::Leaf(l) => l.title.push_str(" (again)"),
            Node::Directory(dir) => dir.title.push_str(" (again)"),
        }
        records.push(twin);
    }
    records
}

/// What a step does once it is read against a campaign.
#[derive(Debug, Clone)]
pub enum Edit {
    /// A node written: new (a create) or an existing id (a replace).
    Put {
        node: Box<Node>,
        new: bool,
    },
    /// A node's parent or name changed, nothing else.
    Move {
        id: NodeId,
        parent: Option<NodeId>,
        name: Option<Name>,
    },
    /// A node and its subtree deleted.
    Remove(NodeId),
    /// A node deleted alone, its children left waiting under its id.
    RemoveOne(NodeId),
    Comment(NodeId),
    /// Creates and comments, in one request.
    Batch(Vec<Edit>),
    /// Files written under the store by another hand.
    Outside(Vec<Node>),
}

pub fn create_op(node: Node, position: Option<Position>) -> CreateOp {
    CreateOp { node, position }
}

/// A reference from `node` (a leaf) to the node numbered `target`.
pub fn with_reference(node: Node, target: u32) -> Node {
    let Node::Leaf(mut l) = node else {
        panic!("a leaf")
    };
    l.references.push(reference_to(nid(target)));
    Node::Leaf(l)
}

fn reference_to(target: NodeId) -> Reference {
    Reference {
        label: None,
        title: "ref".into(),
        target: None,
        note: None,
        node_id: Some(target),
        extra: Default::default(),
    }
}

/// A reference from the first step of `node` (a leaf) to the node numbered `target`.
pub fn step_reference(node: Node, target: u32) -> Node {
    let Node::Leaf(mut l) = node else { return node };
    l.steps[0].references.push(reference_to(nid(target)));
    Node::Leaf(l)
}

/// `node` with its parent and its name replaced where given. A root has no parent to replace.
pub fn relocated(node: &Node, parent: Option<&NodeId>, name: Option<&Name>) -> Node {
    let mut node = node.clone();
    match &mut node {
        Node::Leaf(l) => {
            if let Some(p) = parent {
                l.parent_id = p.clone();
            }
            if let Some(n) = name {
                l.name = n.clone();
            }
        }
        Node::Directory(d) => {
            if let (Some(p), Some(_)) = (parent, &d.parent_id) {
                d.parent_id = Some(p.clone());
            }
            if let Some(n) = name {
                d.name = n.clone();
            }
        }
    }
    node
}

fn is_dir(n: &Node) -> bool {
    matches!(n, Node::Directory(_))
}

/// The nodes `damage` writes, read against `campaign`. Empty when the campaign has nothing it
/// can damage (the root is never given a parent: that is not a file a merge can leave).
pub fn damage_nodes(damage: &Damage, campaign: &Campaign, next: &mut u32) -> Vec<Node> {
    let all: Vec<&Node> = campaign.nodes().collect();
    let non_root: Vec<&Node> = all
        .iter()
        .copied()
        .filter(|n| n.parent_id().is_some())
        .collect();
    let dirs: Vec<&Node> = non_root.iter().copied().filter(|n| is_dir(n)).collect();
    fn pick<'a>(v: &[&'a Node], x: u8) -> Option<&'a Node> {
        v.get(x as usize % v.len().max(1)).copied()
    }
    match damage {
        Damage::MissingParent { id } => pick(&non_root, *id)
            .map(|n| {
                *next += 1;
                vec![relocated(n, Some(&nid(5_000 + *next)), None)]
            })
            .unwrap_or_default(),
        Damage::Cycle { a, b } => match (pick(&dirs, *a), pick(&dirs, *b)) {
            (Some(x), Some(y)) if x.id() != y.id() => vec![
                relocated(x, Some(y.id()), None),
                relocated(y, Some(x.id()), None),
            ],
            (Some(x), _) => vec![relocated(x, Some(&x.id().clone()), None)],
            _ => Vec::new(),
        },
        Damage::SecondRoot => {
            *next += 1;
            let slug = campaign.slug().to_string();
            vec![dir_node(nid(*next), &slug, None, "")]
        }
        Damage::RootRenamed => campaign
            .root()
            .and_then(|r| campaign.get(r))
            .map(|r| vec![relocated(r, None, Some(&name("renamed")))])
            .unwrap_or_default(),
        Damage::NameTwin { id } => pick(&non_root, *id)
            .map(|n| {
                *next += 1;
                let parent = n.parent_id().expect("non-root").clone();
                vec![leaf_node(nid(*next), n.name().as_str(), parent, "W")]
            })
            .unwrap_or_default(),
    }
}

/// What `step` does to `campaign`; `None` when it has nothing to act on. `next` numbers the ids
/// and names a step makes; `graveyard` holds the nodes deleted so far, which a revive writes again.
pub fn edit_of(
    step: &Step,
    campaign: &Campaign,
    graveyard: &[Node],
    next: &mut u32,
) -> Option<Edit> {
    let ids: Vec<&NodeId> = campaign.nodes().map(Node::id).collect();
    if ids.is_empty() {
        return None;
    }
    let pick = |x: u8| ids[x as usize % ids.len()].clone();
    let of_kind = |dir: bool| -> Vec<NodeId> {
        campaign
            .nodes()
            .filter(|n| is_dir(n) == dir)
            .map(|n| n.id().clone())
            .collect()
    };
    let leaves = of_kind(false);
    let dirs = of_kind(true);
    let nth = |v: &[NodeId], x: u8| (!v.is_empty()).then(|| v[x as usize % v.len()].clone());
    let held = |id: &NodeId| campaign.get(id).cloned();
    let has_children = |id: &NodeId| campaign.nodes().any(|n| n.parent_id() == Some(id));
    match step {
        Step::Create { dir, link } => {
            let parent = nth(&dirs, *dir)?;
            *next += 1;
            let mut node = leaf_node(nid(*next), &format!("x{next}"), parent, "V");
            if let Some(l) = link {
                node = link_to(node, pick(*l));
            }
            Some(Edit::Put {
                node: Box::new(node),
                new: true,
            })
        }
        Step::Link {
            leaf,
            target,
            in_step,
        } => {
            let node = held(&nth(&leaves, *leaf)?)?;
            let node = if *in_step {
                step_link_to(node, pick(*target))
            } else {
                link_to(node, pick(*target))
            };
            Some(Edit::Put {
                node: Box::new(node),
                new: false,
            })
        }
        Step::Unlink { leaf } => {
            let Node::Leaf(mut l) = held(&nth(&leaves, *leaf)?)? else {
                return None;
            };
            l.references.clear();
            l.steps[0].references.clear();
            Some(Edit::Put {
                node: Box::new(Node::Leaf(l)),
                new: false,
            })
        }
        Step::DirLink { dir, target } => {
            let Node::Directory(mut d) = held(&nth(&dirs, *dir)?)? else {
                return None;
            };
            d.references.push(reference_to(pick(*target)));
            Some(Edit::Put {
                node: Box::new(Node::Directory(d)),
                new: false,
            })
        }
        Step::Move { id, dir } => Some(Edit::Move {
            id: pick(*id),
            parent: Some(nth(&dirs, *dir)?),
            name: None,
        }),
        Step::Rename { id } => {
            *next += 1;
            Some(Edit::Move {
                id: pick(*id),
                parent: None,
                name: Some(name(&format!("r{next}"))),
            })
        }
        Step::Delete { id } => Some(Edit::Remove(pick(*id))),
        Step::KindChange { id } => {
            let node = held(&pick(*id))?;
            let parent = node.parent_id()?.clone();
            let order = node.order()?.as_str().to_owned();
            let nm = node.name().as_str().to_owned();
            let changed = if is_dir(&node) {
                leaf_node(node.id().clone(), &nm, parent, &order)
            } else {
                dir_node(node.id().clone(), &nm, Some(parent), &order)
            };
            Some(Edit::Put {
                node: Box::new(changed),
                new: false,
            })
        }
        Step::Comment { id } => Some(Edit::Comment(pick(*id))),
        Step::Orphan { id } => {
            // A node with children, when there is one: its children are left waiting.
            let parents: Vec<NodeId> = dirs.iter().filter(|d| has_children(d)).cloned().collect();
            Some(Edit::RemoveOne(
                nth(&parents, *id).unwrap_or_else(|| pick(*id)),
            ))
        }
        Step::Revive { pick: x } => {
            let mut gone: Vec<&Node> = graveyard
                .iter()
                .filter(|n| campaign.get(n.id()).is_none())
                .collect();
            // One whose children are waiting for it first: its appearing resolves them.
            if gone.iter().any(|n| has_children(n.id())) {
                gone.retain(|n| has_children(n.id()));
            }
            let node = gone.get(*x as usize % gone.len().max(1))?;
            Some(Edit::Put {
                node: Box::new((*node).clone()),
                new: true,
            })
        }
        Step::Batch { dir, link, on } => {
            let parent = nth(&dirs, *dir)?;
            *next += 1;
            let node = step_link_to(
                leaf_node(nid(*next), &format!("x{next}"), parent, "V"),
                pick(*link),
            );
            Some(Edit::Batch(vec![
                Edit::Put {
                    node: Box::new(node),
                    new: true,
                },
                Edit::Comment(pick(*on)),
            ]))
        }
        Step::Outside(damage) => {
            let nodes = damage_nodes(damage, campaign, next);
            (!nodes.is_empty()).then_some(Edit::Outside(nodes))
        }
    }
}

fn link_to(node: Node, target: NodeId) -> Node {
    let Node::Leaf(mut l) = node else { return node };
    l.references.push(reference_to(target));
    Node::Leaf(l)
}

fn step_link_to(node: Node, target: NodeId) -> Node {
    let Node::Leaf(mut l) = node else { return node };
    l.steps[0].references.push(reference_to(target));
    Node::Leaf(l)
}

/// Sends `step` through the store, as the request a client would make, and returns what the
/// store answered; `None` when the step had nothing to act on. A damage step writes the files
/// under the store and waits for the watcher to deliver them.
pub fn apply(
    store: &mut CachedCampaign,
    step: &Step,
    next: &mut u32,
) -> Option<Result<(), StoreError>> {
    // One read per step: each read revalidates every file.
    let edit = edit_of(step, store.read().unwrap().campaign(), &[], next)?;
    if matches!(edit, Edit::RemoveOne(_)) {
        return None;
    }
    Some(send(store, edit))
}

/// The op of one edit, with the revisions the store holds now; `None` for damage and for a
/// nested batch. Several of these make one batch.
pub fn to_op(store: &mut CachedCampaign, edit: Edit) -> Option<Op> {
    Some(match edit {
        Edit::Put { node, new: true } => Op::Create(create_op(*node, None)),
        Edit::Put { node, new: false } => Op::Replace(ReplaceOp {
            expected_rev: store.read().unwrap().rev(node.id()).cloned(),
            node: *node,
        }),
        Edit::Move { id, parent, name } => Op::Relocate(RelocateOp {
            expected_rev: store.read().unwrap().rev(&id).cloned(),
            id,
            parent_id: parent,
            name,
            position: None,
        }),
        Edit::Remove(id) => Op::Delete(DeleteOp {
            expected_subtree_rev: store.read().unwrap().subtree_rev(&id),
            id,
        }),
        Edit::Comment(node_id) => Op::Comment(CommentOp {
            node_id,
            text: vec!["c".into()],
        }),
        Edit::Batch(_) | Edit::Outside(_) | Edit::RemoveOne(_) => return None,
    })
}

/// A new `op_id` for each request, so that the op index of the store is filled and compared:
/// no request replays another.
fn fresh_op() -> String {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    format!(
        "op-{}",
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    )
}

fn send(store: &mut CachedCampaign, edit: Edit) -> Result<(), StoreError> {
    match edit {
        Edit::Put { node, new: true } => store
            .create(req(Some("c"), Some(&fresh_op()), create_op(*node, None)))
            .map(drop),
        Edit::Put { node, new: false } => {
            let rev = store.read().unwrap().rev(node.id()).cloned();
            store
                .replace(req(
                    Some("r"),
                    Some(&fresh_op()),
                    ReplaceOp {
                        expected_rev: rev,
                        node: *node,
                    },
                ))
                .map(drop)
        }
        Edit::Move { id, parent, name } => {
            let op = RelocateOp {
                expected_rev: store.read().unwrap().rev(&id).cloned(),
                id,
                parent_id: parent,
                name,
                position: None,
            };
            store
                .move_node(req(Some("m"), Some(&fresh_op()), op))
                .map(drop)
        }
        Edit::Remove(id) => {
            let op = DeleteOp {
                expected_subtree_rev: store.read().unwrap().subtree_rev(&id),
                id,
            };
            store
                .delete_subtree(req(Some("d"), Some(&fresh_op()), op))
                .map(drop)
        }
        Edit::RemoveOne(_) => unreachable!("a campaign-level edit is not a client request"),
        Edit::Comment(id) => store
            .comment(req(
                None,
                Some(&fresh_op()),
                CommentOp {
                    node_id: id,
                    text: vec!["c".into()],
                },
            ))
            .map(drop),
        Edit::Batch(edits) => {
            let ops = edits
                .into_iter()
                .map(|e| to_op(store, e).expect("a batch holds ops, not damage"))
                .collect();
            store
                .batch(req(
                    Some("b"),
                    Some(&fresh_op()),
                    BatchOp {
                        expected_tree_rev: None,
                        ops,
                        dry_run: false,
                    },
                ))
                .map(drop)
        }
        Edit::Outside(nodes) => {
            let root = store.read().unwrap().root().to_path_buf();
            for n in &nodes {
                std::fs::write(root.join(node_file(n.id())), encode(n)).unwrap();
            }
            after_delivery(store);
            Ok(())
        }
    }
}

/// A `Campaign` driven through its own mutators next to a model of what it holds: the nodes by
/// id and the duplicate counts, kept by plain map operations. The model is what the reference
/// derivation is given, so a mutator that loses a node or a duplicate disagrees with it.
pub struct Pure {
    pub slug: Name,
    pub campaign: Campaign,
    pub nodes: BTreeMap<NodeId, Node>,
    pub duplicates: BTreeMap<NodeId, usize>,
    /// The nodes deleted so far, which a revive step writes again.
    pub graveyard: Vec<Node>,
}

impl Pure {
    /// Opens `records` (an id twice is a duplicate; the first record is kept).
    pub fn open(slug: &Name, records: Vec<Node>) -> Self {
        let mut nodes = BTreeMap::new();
        let mut duplicates: BTreeMap<NodeId, usize> = BTreeMap::new();
        for n in &records {
            if nodes.contains_key(n.id()) {
                *duplicates.entry(n.id().clone()).or_insert(1) += 1;
            } else {
                nodes.insert(n.id().clone(), n.clone());
            }
        }
        let campaign = Campaign::open(records, slug)
            .expect("records that pass their own rules")
            .campaign;
        Self {
            slug: slug.clone(),
            campaign,
            nodes,
            duplicates,
            graveyard: Vec::new(),
        }
    }

    fn put(&mut self, node: Node) {
        self.duplicates.remove(node.id());
        self.nodes.insert(node.id().clone(), node.clone());
        self.campaign.insert(node);
    }

    /// Sends `edit` through the campaign's mutators, which accept what a client's request would
    /// be refused for, and through the model, where an id written or removed is no longer held
    /// by two records.
    pub fn apply(&mut self, edit: &Edit) {
        match edit {
            Edit::Put { node, .. } => self.put((**node).clone()),
            Edit::Move { id, parent, name } => {
                if let Some(n) = self.nodes.get(id) {
                    let moved = relocated(n, parent.as_ref(), name.as_ref());
                    self.put(moved);
                }
            }
            Edit::Remove(id) => {
                let gone = super::reference::reference(&self.slug, &self.nodes, &self.duplicates)
                    .subtree(&self.nodes, id);
                for r in &gone {
                    self.graveyard.extend(self.nodes.remove(r));
                    self.duplicates.remove(r);
                }
                self.campaign.remove_subtree(id);
            }
            Edit::RemoveOne(id) => {
                self.graveyard.extend(self.nodes.remove(id));
                self.duplicates.remove(id);
                self.campaign.remove(id);
            }
            Edit::Comment(_) => {}
            Edit::Batch(edits) => edits.iter().for_each(|e| self.apply(e)),
            Edit::Outside(nodes) => nodes.iter().for_each(|n| self.put(n.clone())),
        }
    }

    /// The first accessor of the campaign that differs from the reference over the model.
    pub fn disagreement(&self) -> Option<String> {
        super::reference::reference(&self.slug, &self.nodes, &self.duplicates)
            .disagreement(&self.nodes, &self.campaign)
    }
}
