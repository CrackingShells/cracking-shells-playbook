//! The oracles every phase A leaf is judged by (R01 8.1): what the write path maintains equals
//! what it would derive (O1), and a request that is refused changes nothing (O2). Both run the
//! shared op generator of `common/ops.rs`, and both pass on today's code, which derives
//! everything on every write: their red is seen by mutation, and each leaf that replaces a
//! derivation with a maintained structure reruns them.
//!
//! `a_write_on_a_duplicated_id_is_undone_to_the_same_campaign` is the one expected failure: R01's
//! deviation log (2026-12-18) records that `Inverse` cannot restore a duplicate count, and
//! `campaign_index` decides how. The test is `should_panic`, so it fails the day it stops
//! failing and its leaf has to take the attribute off.

mod common;

use std::collections::BTreeMap;
use std::path::Path;

use common::campaign::*;
use common::ops::*;
use common::reference::{Derived, held, reference, scan, tree_read_disagreement};
use common::soak_cases;
use proptest::prelude::*;
use rdm_engine::cache::CachedCampaign;
use rdm_engine::rev;
use rdm_engine::store::{OpIndex, Options, Store};
use rdm_schema::campaign::{Campaign, Diagnostic, TreeRead};
use rdm_schema::error::Rule;
use rdm_schema::ids::*;
use rdm_schema::links::Referrer;
use rdm_schema::links::ReverseIndex;
use rdm_schema::ops::{BatchOp, CommentOp, CreateOp, DeleteOp, Op, ReplaceOp};
use rdm_schema::stored::*;

fn open(disk: &Disk) -> CachedCampaign {
    CachedCampaign::open(&disk.root, &name("demo"), Options::default()).unwrap()
}

// ---------------------------------------------------------------------------------------------
// What a handle holds

/// Everything a handle holds that a cold open of the same files must hold too: the campaign
/// (its derived `PartialEq` covers every private field, the ones later leaves add among them),
/// the comments and amendments, the reverse index, every diagnostic (the files' warnings and the
/// damage between them), the op index, and each node's `rev` and `subtree_rev`.
#[derive(Debug, PartialEq)]
struct Held {
    campaign: Campaign,
    comments: BTreeMap<CommentId, Comment>,
    amendments: BTreeMap<AmendmentId, Amendment>,
    tree_rev: TreeRev,
    revisions: BTreeMap<NodeId, (Option<Rev>, Option<SubtreeRev>)>,
    reverse: ReverseIndex,
    diagnostics: Vec<Diagnostic>,
    ops: OpIndex,
}

fn held_by(store: &mut CachedCampaign) -> Held {
    let s = store.read().unwrap();
    Held {
        campaign: s.campaign().clone(),
        comments: s.comments().clone(),
        amendments: s.amendments().clone(),
        tree_rev: s.tree_rev(),
        revisions: s
            .campaign()
            .nodes()
            .map(|n| {
                (
                    n.id().clone(),
                    (s.rev(n.id()).cloned(), s.subtree_rev(n.id())),
                )
            })
            .collect(),
        reverse: s.reverse().clone(),
        diagnostics: s.diagnostics(),
        ops: s.ops().clone(),
    }
}

/// Everything a refused request must leave as it was: the files, the derived files under
/// `.rdm/`, and what the handle holds.
#[derive(Debug, PartialEq)]
struct Observed {
    files: Files,
    derived_files: Files,
    held: Held,
}

/// The snapshot and the other derived files of `.rdm/`, by name; the lock and the scratch
/// directories are not state.
fn derived_files_of(root: &Path) -> Files {
    let mut out = Files::new();
    for name in ["snapshot", "journal", ".gitignore"] {
        if let Ok(bytes) = std::fs::read(root.join(".rdm").join(name)) {
            out.insert(name.to_owned(), bytes);
        }
    }
    out
}

fn observe(store: &mut CachedCampaign, root: &Path) -> Observed {
    Observed {
        files: files_of(root),
        derived_files: derived_files_of(root),
        held: held_by(store),
    }
}

// ---------------------------------------------------------------------------------------------
// O1: maintained equals derived

/// The first revision the store answers differently from a recomputation from the nodes: each
/// `rev`, the `tree_rev`, and the `SubtreeRev` of every node (a leaf's is a subtree of one).
fn revisions_disagree(
    store: &Store,
    derived: &Derived,
    nodes: &BTreeMap<NodeId, Node>,
) -> Option<String> {
    let revs: BTreeMap<NodeId, Rev> = nodes
        .iter()
        .map(|(id, n)| (id.clone(), rev::rev(n)))
        .collect();
    for id in nodes.keys() {
        if store.rev(id) != revs.get(id) {
            return Some(format!(
                "rev({id}): {:?}, want {:?}",
                store.rev(id),
                revs.get(id)
            ));
        }
        let want = rev::subtree_rev(derived.subtree(nodes, id).iter(), &revs);
        if store.subtree_rev(id).as_ref() != Some(&want) {
            return Some(format!(
                "subtree_rev({id}): {:?}, want {want:?}",
                store.subtree_rev(id)
            ));
        }
    }
    if store.tree_rev() != rev::tree_rev(&revs) {
        return Some("tree_rev differs from the hash of every rev".to_owned());
    }
    if store.rev(&nid(9_999)).is_some() || store.subtree_rev(&nid(9_999)).is_some() {
        return Some("a node nothing holds has a revision".to_owned());
    }
    None
}

/// What the store holds now against the reference derivation over its own nodes, and its
/// revisions against a recomputation.
fn store_disagrees(store: &mut CachedCampaign) -> Option<String> {
    let store = store.read().unwrap();
    let campaign = store.campaign();
    let nodes: BTreeMap<NodeId, Node> = campaign
        .nodes()
        .map(|n| (n.id().clone(), n.clone()))
        .collect();
    let derived = reference(campaign.slug(), &nodes, &BTreeMap::new());
    derived
        .disagreement(&nodes, campaign)
        .or_else(|| revisions_disagree(store, &derived, &nodes))
}

proptest! {
    // 64 cases of up to 12 steps: the store half writes real files and waits for the watcher on
    // every damage step.
    #![proptest_config(ProptestConfig { cases: soak_cases(64), ..ProptestConfig::default() })]

    /// O1. The same scenario is run at `Campaign`'s own interface, which can hold duplicate ids,
    /// and through the store, which adds the revisions: after every op, everything the campaign
    /// answers equals the reference derivation over the nodes it holds, and the revisions equal
    /// a recomputation.
    #[test]
    fn maintained_equals_derived(scenario in arb_scenario(12)) {
        let mut next = 100;
        let nodes = damaged_start(&scenario.damage, &mut next);

        let mut pure = Pure::open(
            &name("demo"),
            with_duplicates(&nodes, &scenario.duplicates),
        );
        prop_assert_eq!(pure.disagreement(), None, "after open, with {:?}", scenario);
        for step in &scenario.steps {
            if let Some(edit) = edit_of(step, &pure.campaign, &mut next) {
                pure.apply(&edit);
                prop_assert_eq!(pure.disagreement(), None, "after {:?}", step);
            }
        }

        let disk = Disk::with(&nodes.values().cloned().collect::<Vec<_>>());
        let mut store = open(&disk);
        prop_assert_eq!(store_disagrees(&mut store), None, "after open, with {:?}", scenario.damage);
        prop_assert_eq!(held(&mut store), scan(&disk), "the reverse index after open");
        for step in &scenario.steps {
            let _ = apply(&mut store, step, &mut next);
            prop_assert_eq!(store_disagrees(&mut store), None, "after {:?}", step);
            prop_assert_eq!(held(&mut store), scan(&disk), "the reverse index after {:?}", step);
        }
        // A cold open derives every table from the files: it is the total oracle of what the
        // handle that wrote maintained, down to the op index and each node's revisions.
        let mut cold = open(&disk);
        prop_assert_eq!(
            held_by(&mut store),
            held_by(&mut cold),
            "a cold open does not agree with the handle that wrote"
        );
    }
}

// ---------------------------------------------------------------------------------------------
// O2: a refusal changes nothing

/// An op that is refused whatever the campaign holds, by position among the nodes it does.
fn failing_op(kind: u8, store: &mut CachedCampaign, pick: u8) -> Op {
    let ids: Vec<NodeId> = store
        .read()
        .unwrap()
        .campaign()
        .nodes()
        .map(|n| n.id().clone())
        .collect();
    // A prefix can delete every node, the root with them.
    let id = ids
        .get(pick as usize % ids.len().max(1))
        .cloned()
        .unwrap_or_else(|| nid(8_003));
    match kind % 4 {
        // No parent of that id: `parent_missing`.
        0 => Op::Create(CreateOp {
            node: leaf_node(nid(8_000), "ghost", nid(8_001), "V"),
            position: None,
        }),
        // An id that exists: `duplicate_id`.
        1 => Op::Create(CreateOp {
            node: leaf_node(id, "again", nid(2), "V"),
            position: None,
        }),
        // A revision that is not the node's: `stale`.
        2 => {
            let node = store
                .read()
                .unwrap()
                .campaign()
                .get(&id)
                .cloned()
                .unwrap_or_else(|| leaf_node(id.clone(), "ghost", nid(8_001), "V"));
            Op::Replace(ReplaceOp {
                expected_rev: Some(Rev::new("0000000000000000".to_owned())),
                node,
            })
        }
        // A node nothing holds: `not_found`.
        _ => Op::Delete(DeleteOp {
            id: nid(8_002),
            expected_subtree_rev: None,
        }),
    }
}

proptest! {
    // 48 cases: a prefix of up to 6 steps, a batch of up to 4 ops that fails at a random place,
    // and a dry run, each compared byte for byte.
    #![proptest_config(ProptestConfig { cases: soak_cases(48), ..ProptestConfig::default() })]

    /// O2. A batch made to fail at a random op, and a dry run of one that would succeed, leave
    /// the files, the snapshot and every table the store holds as they were.
    #[test]
    fn a_refusal_changes_nothing(
        prefix in arb_ops(6),
        good in arb_ops(5),
        fail in (any::<u8>(), any::<u8>(), any::<u8>()),
    ) {
        let disk = Disk::with(&start());
        let mut store = open(&disk);
        // A first write creates `.rdm/.gitignore` and a first snapshot: the refusals are judged
        // against a campaign that has both.
        store
            .comment(req(None, None, CommentOp { node_id: nid(3), text: vec!["c".into()] }))
            .unwrap();
        store.publish_snapshot().unwrap();
        let mut next = 100;
        for step in &prefix {
            let _ = apply(&mut store, step, &mut next);
        }

        let mut ops: Vec<Op> = Vec::new();
        for step in good.iter().take(4) {
            let edit = edit_of(step, store.read().unwrap().campaign(), &mut next);
            ops.extend(edit.and_then(|e| to_op(&mut store, e)));
        }
        let at = fail.0 as usize % (ops.len() + 1);
        let before = observe(&mut store, &disk.root);

        // A dry run of ops that may or may not be valid: whatever it answers, it writes nothing.
        let dry = store.batch(req(
            Some("dry"),
            None,
            BatchOp { expected_tree_rev: None, ops: ops.clone(), dry_run: true },
        ));
        prop_assert_eq!(&observe(&mut store, &disk.root), &before, "a dry run ({:?}) changed state", dry.map(drop));

        let mut failing = ops;
        failing.insert(at, failing_op(fail.1, &mut store, fail.2));
        let refused = store.batch(req(
            Some("b"),
            None,
            BatchOp { expected_tree_rev: None, ops: failing, dry_run: false },
        ));
        prop_assert!(refused.is_err(), "a batch holding an op that cannot succeed was accepted");
        prop_assert_eq!(&observe(&mut store, &disk.root), &before, "a refused batch changed state");
        prop_assert!(scratch_is_empty(&disk.root), "a refusal left an intent or a temporary file");
        let mut cold = open(&disk);
        prop_assert_eq!(held_by(&mut cold), before.held, "a cold open agrees");
    }
}

/// O2 at `Campaign`'s interface, for an id two records held. A write that is refused is undone
/// by replaying its `Inverse` newest first (`campaign/mod.rs`, `Inverse`), and the campaign must
/// be what it was: but the `Inverse` of an `insert` holds the prior node and not the number of
/// records that held the id, so the duplicate count is lost. Expected red until `campaign_index`
/// either carries the count or refuses a write on a duplicated id before it mutates.
#[test]
#[should_panic(expected = "the undo lost the duplicate count")]
fn a_write_on_a_duplicated_id_is_undone_to_the_same_campaign() {
    let mut records = start();
    records.push(leaf_n(3, "alpha", 2, "V"));
    let mut campaign = Campaign::open(records, &name("demo")).unwrap().campaign;
    let before = campaign.clone();
    let duplicated = |c: &Campaign| {
        c.diagnostics()
            .filter(|d| d.rule == Rule::DuplicateId)
            .count()
    };
    assert_eq!(
        duplicated(&before),
        1,
        "setup: the campaign opened with one duplicated id"
    );

    let mut edited = leaf_n(3, "alpha", 2, "V");
    if let Node::Leaf(l) = &mut edited {
        l.goal = "another goal".into();
    }
    let inverse = campaign.insert(edited);
    for (id, prior) in inverse.into_iter().rev() {
        match prior {
            Some(node) => {
                campaign.insert(node);
            }
            None => {
                campaign.remove_subtree(&id);
            }
        }
    }
    assert_eq!(
        duplicated(&campaign),
        1,
        "the undo lost the duplicate count: the id is no longer reported twice"
    );
    assert_eq!(
        campaign, before,
        "the undone write left the campaign different from what it was"
    );
}

// ---------------------------------------------------------------------------------------------
// The `TreeRead` oracle, run once against a model

/// A `TreeRead` over a `Campaign` for what `Campaign` answers today (`get`, `parent`,
/// `children`) and tables computed here for the rest, which it does not implement yet: a model
/// the oracle can be run against, so that the oracle is itself seen to answer, and to fail. When
/// `campaign_index` implements `TreeRead` for `Campaign`, it instantiates
/// `tree_read_disagreement` on `Campaign` after every op of O1 and this model goes.
struct Model<'a> {
    campaign: &'a Campaign,
    named: BTreeMap<(NodeId, Name), Vec<NodeId>>,
    parentless: Vec<NodeId>,
    roots: Vec<NodeId>,
    referrers: BTreeMap<NodeId, Vec<Referrer>>,
}

impl<'a> Model<'a> {
    fn of(campaign: &'a Campaign) -> Self {
        let mut named: BTreeMap<(NodeId, Name), Vec<NodeId>> = BTreeMap::new();
        let (mut parentless, mut roots) = (Vec::new(), Vec::new());
        for n in campaign.nodes() {
            match n.parent_id() {
                Some(p) => named
                    .entry((p.clone(), n.name().clone()))
                    .or_default()
                    .push(n.id().clone()),
                None => {
                    parentless.push(n.id().clone());
                    if n.name() == campaign.slug() {
                        roots.push(n.id().clone());
                    }
                }
            }
        }
        let nodes: BTreeMap<NodeId, Node> = campaign
            .nodes()
            .map(|n| (n.id().clone(), n.clone()))
            .collect();
        let mut referrers: BTreeMap<NodeId, Vec<Referrer>> = BTreeMap::new();
        for (target, record, at) in common::reference::scan_nodes(&nodes) {
            let stem = record.strip_prefix("node:").unwrap();
            referrers
                .entry(NodeId::parse(&target).unwrap())
                .or_default()
                .push(Referrer {
                    link: 0,
                    from: rdm_schema::links::RecordRef::Node(NodeId::parse(stem).unwrap()),
                    at,
                });
        }
        for list in referrers.values_mut() {
            list.sort_by(|a, b| (&a.from, &a.at).cmp(&(&b.from, &b.at)));
        }
        Self {
            campaign,
            named,
            parentless,
            roots,
            referrers,
        }
    }
}

impl TreeRead for Model<'_> {
    fn get(&self, id: &NodeId) -> Option<&Node> {
        self.campaign.get(id)
    }
    fn parent(&self, id: &NodeId) -> Option<&NodeId> {
        self.campaign.parent(id)
    }
    fn children(&self, id: &NodeId) -> &[NodeId] {
        self.campaign.children(id)
    }
    fn named(&self, parent: &NodeId, name: &Name) -> &[NodeId] {
        self.named
            .get(&(parent.clone(), name.clone()))
            .map_or(&[], Vec::as_slice)
    }
    fn parentless(&self) -> impl Iterator<Item = &NodeId> {
        self.parentless.iter()
    }
    fn named_roots(&self) -> impl Iterator<Item = &NodeId> {
        self.roots.iter()
    }
    fn cycle_of(&self, _: &NodeId) -> Option<&NodeId> {
        None
    }
    fn referrers(&self, target: &NodeId) -> &[Referrer] {
        self.referrers.get(target).map_or(&[], Vec::as_slice)
    }
    fn is_duplicate(&self, _: &NodeId) -> bool {
        false
    }
}

#[test]
fn the_tree_read_oracle_answers_on_a_model_and_fails_on_a_wrong_one() {
    let nodes = start();
    let held: BTreeMap<NodeId, Node> = nodes.iter().map(|n| (n.id().clone(), n.clone())).collect();
    let campaign = Campaign::open(nodes, &name("demo")).unwrap().campaign;
    let none = BTreeMap::new();
    let model = Model::of(&campaign);
    assert_eq!(
        tree_read_disagreement(campaign.slug(), &held, &none, &model),
        None
    );

    let mut missing_referrer = Model::of(&campaign);
    missing_referrer.referrers.remove(&nid(3));
    assert!(
        tree_read_disagreement(campaign.slug(), &held, &none, &missing_referrer)
            .is_some_and(|m| m.contains("referrers"))
    );
    let mut twin = Model::of(&campaign);
    twin.named.clear();
    assert!(
        tree_read_disagreement(campaign.slug(), &held, &none, &twin)
            .is_some_and(|m| m.contains("named"))
    );
    let mut no_root = Model::of(&campaign);
    no_root.roots.clear();
    assert!(
        tree_read_disagreement(campaign.slug(), &held, &none, &no_root)
            .is_some_and(|m| m.contains("named_roots"))
    );
    let mut duplicated = BTreeMap::new();
    duplicated.insert(nid(3), 2);
    assert!(
        tree_read_disagreement(campaign.slug(), &held, &duplicated, &model)
            .is_some_and(|m| m.contains("is_duplicate"))
    );
}
