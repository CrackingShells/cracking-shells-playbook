//! The oracles every phase A leaf is judged by (R01 8.1): what the write path maintains equals
//! what it would derive (O1), and a request that is refused changes nothing (O2). Both run the
//! shared op generator of `common/ops.rs`, and both pass on today's code, which derives
//! everything on every write: their red is seen by mutation, and each leaf that replaces a
//! derivation with a maintained structure reruns them.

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
use rdm_schema::campaign::{Campaign, DiagDelta, Diagnostic};
use rdm_schema::error::Rule;
use rdm_schema::ids::*;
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

/// `before` with a delta applied: the diagnostics a campaign must hold when it held `before` at
/// the mark.
fn with_delta(before: &[Diagnostic], delta: &DiagDelta) -> Vec<Diagnostic> {
    let mut counts: BTreeMap<Diagnostic, i64> = BTreeMap::new();
    for d in before {
        *counts.entry(d.clone()).or_insert(0) += 1;
    }
    for (d, n) in delta.added() {
        *counts.entry(d.clone()).or_insert(0) += i64::from(n);
    }
    for (d, n) in delta.removed() {
        *counts.entry(d.clone()).or_insert(0) -= i64::from(n);
    }
    counts
        .into_iter()
        .flat_map(|(d, n)| std::iter::repeat_n(d, usize::try_from(n).expect("a count below zero")))
        .collect()
}

/// Where `Campaign`'s computed paths differ from the reference's: depth and path of every node,
/// and `resolve` of every path a chain of names from a root spells, validated or not.
fn computed_paths_disagree(pure: &Pure) -> Option<String> {
    let derived = reference(&pure.slug, &pure.nodes, &pure.duplicates);
    let c = &pure.campaign;
    for id in pure.nodes.keys() {
        let want = derived.placed.get(id);
        let got = c.depth(id).zip(c.path(id));
        if got.as_ref() != want.map(|(d, p)| (*d, p.clone())).as_ref() {
            return Some(format!("depth and path of {id}: {got:?}, want {want:?}"));
        }
        let mut chain = vec![pure.nodes[id].name().to_string()];
        let mut at = pure.nodes[id].parent_id();
        while let Some(p) = at.filter(|_| chain.len() < 40) {
            let Some(n) = pure.nodes.get(p) else { break };
            chain.push(n.name().to_string());
            at = n.parent_id();
        }
        chain.reverse();
        for from in 0..chain.len() {
            let spelled = chain[from..].join("/");
            let want = derived.by_path.get(&spelled);
            if c.resolve(&spelled) != want {
                return Some(format!(
                    "resolve({spelled}): {:?}, want {want:?}",
                    c.resolve(&spelled)
                ));
            }
        }
    }
    None
}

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
        prop_assert_eq!(computed_paths_disagree(&pure), None, "paths after open, with {:?}", scenario);
        prop_assert_eq!(
            tree_read_disagreement(&pure.slug, &pure.nodes, &pure.duplicates, &pure.campaign),
            None,
            "TreeRead after open, with {:?}",
            scenario
        );
        for step in &scenario.steps {
            if let Some(edit) = edit_of(step, &pure.campaign, &pure.graveyard, &mut next) {
                let before: Vec<Diagnostic> = pure.campaign.diagnostics().cloned().collect();
                pure.campaign.mark();
                pure.apply(&edit);
                prop_assert_eq!(
                    with_delta(&before, pure.campaign.diag_delta()),
                    pure.campaign.diagnostics().cloned().collect::<Vec<_>>(),
                    "the diagnostics before, with the delta since the mark, after {:?}",
                    step
                );
                prop_assert_eq!(pure.disagreement(), None, "after {:?}", step);
                prop_assert_eq!(computed_paths_disagree(&pure), None, "paths after {:?}", step);
                prop_assert_eq!(
                    tree_read_disagreement(
                        &pure.slug,
                        &pure.nodes,
                        &pure.duplicates,
                        &pure.campaign
                    ),
                    None,
                    "TreeRead after {:?}",
                    step
                );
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
            let edit = edit_of(step, store.read().unwrap().campaign(), &[], &mut next);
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
/// by `Campaign::undo` of its `Inverse`, and the campaign must be what it was, the duplicate
/// count included: the `Inverse` carries the count the write cleared.
#[test]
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
    campaign.undo(inverse);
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

// O2 at `Campaign`'s interface, over random sequences with merge damage and duplicated ids: every
// mutator's `Inverse`, replayed by `undo` newest first, brings the campaign back to what it was
// (equal as a whole, so every maintained relation is covered) and leaves no net delta.
proptest! {
    #![proptest_config(ProptestConfig { cases: soak_cases(64), ..ProptestConfig::default() })]

    #[test]
    fn undoing_every_mutation_restores_the_campaign(scenario in arb_scenario(12)) {
        let mut next = 100;
        let nodes = damaged_start(&scenario.damage, &mut next);
        let mut campaign = Campaign::open(
            with_duplicates(&nodes, &scenario.duplicates),
            &name("demo"),
        )
        .unwrap()
        .campaign;
        let mut graveyard: Vec<Node> = Vec::new();
        for step in &scenario.steps {
            let Some(edit) = edit_of(step, &campaign, &graveyard, &mut next) else { continue };
            let before = campaign.clone();
            campaign.mark();
            let mut inverses = Vec::new();
            let mut pending = vec![edit];
            while let Some(edit) = pending.pop() {
                match edit {
                    Edit::Put { node, .. } => inverses.push(campaign.insert(*node)),
                    Edit::Move { id, parent, name } => {
                        if let Some(n) = campaign.get(&id) {
                            let moved = relocated(n, parent.as_ref(), name.as_ref());
                            inverses.push(campaign.insert(moved));
                        }
                    }
                    Edit::Remove(id) => {
                        let inverse = campaign.remove_subtree(&id).1;
                        graveyard.extend(inverse.entries().iter().filter_map(|(_, n)| n.clone()));
                        inverses.push(inverse);
                    }
                    Edit::RemoveOne(id) => {
                        let inverse = campaign.remove(&id);
                        graveyard.extend(inverse.entries().iter().filter_map(|(_, n)| n.clone()));
                        inverses.push(inverse);
                    }
                    Edit::Comment(_) => {}
                    Edit::Batch(edits) => pending.extend(edits.into_iter().rev()),
                    Edit::Outside(nodes) => {
                        inverses.extend(nodes.into_iter().map(|n| campaign.insert(n)));
                    }
                }
            }
            let applied = campaign.clone();
            for inverse in inverses.into_iter().rev() {
                campaign.undo(inverse);
            }
            prop_assert_eq!(&campaign, &before, "undo after {:?}", step);
            prop_assert!(campaign.diag_delta().is_empty(), "a net delta after the undo of {:?}", step);
            campaign = applied;
        }
    }
}

// ---------------------------------------------------------------------------------------------
// What `Campaign`'s own mutators and accessors cost

/// The start campaign with `pad` leaves under a directory of their own, which no op below touches.
fn padded(pad: u32) -> Campaign {
    let mut nodes = start();
    nodes.push(dir_n(50_000, "pad", Some(1), "z"));
    for i in 1..=pad {
        nodes.push(leaf_n(50_000 + i, &format!("p{i}"), 50_000, "V"));
    }
    Campaign::open(nodes, &name("demo")).unwrap().campaign
}

/// Every visit of each mutator and accessor, in a campaign of 160 nodes and in one of 16 000 with
/// the same neighbourhood around the nodes the ops act on: the counts must be equal (up to a log n on
/// the hot target). The
/// engine's loops over its own state are the op-cost guard's; this one is the campaign's alone.
#[test]
fn the_campaigns_own_operations_do_not_visit_more_in_a_larger_campaign() {
    fn costs(pad: u32) -> Vec<(&'static str, u64)> {
        let mut c = padded(pad);
        let mut out = Vec::new();
        let mut counted = |label: &'static str, run: &mut dyn FnMut(&mut Campaign)| {
            let _ = rdm_schema::visits::take();
            run(&mut c);
            out.push((label, rdm_schema::visits::take().campaign));
        };
        let mut edited = leaf_n(3, "alpha", 2, "V");
        if let Node::Leaf(l) = &mut edited {
            l.goal = "another goal".into();
        }
        counted("replace", &mut |c| drop(c.insert(edited.clone())));
        counted("create", &mut |c| {
            drop(c.insert(leaf_n(90_001, "fresh", 2, "m")))
        });
        counted("rename", &mut |c| {
            drop(c.insert(leaf_n(4, "gamma", 2, "k")))
        });
        counted("move", &mut |c| drop(c.insert(leaf_n(4, "gamma", 5, "k"))));
        counted("collide", &mut |c| {
            drop(c.insert(leaf_n(90_002, "gamma", 5, "m")))
        });
        counted("remove a leaf", &mut |c| drop(c.remove(&nid(90_002))));
        counted("remove a subtree", &mut |c| {
            drop(c.remove_subtree(&nid(10)))
        });
        counted("insert and undo", &mut |c| {
            let inverse = c.insert(leaf_n(90_003, "again", 2, "n"));
            c.undo(inverse);
        });
        // The padding is also a hot target: every pad leaf has the pad directory as its parent,
        // so it has as many referrers as the campaign has padding.
        counted("create under the hot parent", &mut |c| {
            drop(c.insert(with_reference(leaf_n(90_004, "hot", 50_000, "W"), 3)))
        });
        counted("refer to the hot node", &mut |c| {
            drop(c.insert(with_reference(leaf_n(90_005, "ref", 2, "p"), 50_000)))
        });
        counted("remove a referrer of the hot node", &mut |c| {
            drop(c.remove(&nid(90_005)))
        });
        counted("remove a child of the hot parent", &mut |c| {
            drop(c.remove(&nid(90_004)))
        });
        counted("accessors", &mut |c| {
            let id = nid(90_001);
            assert!(c.is_validated(&id));
            assert_eq!(c.path(&id).as_deref(), Some("core/fresh"));
            assert_eq!(c.depth(&id), Some(1));
            assert_eq!(c.resolve("core/fresh"), Some(&id));
            assert_eq!(c.diagnostics().count(), 0);
            c.mark();
            assert!(c.diag_delta().is_empty());
        });
        out
    }
    // The rows on the hot target pay the binary search of its referrers, a log n; every other row
    // is a constant. A slack of 40 holds the first and nowhere near the linear growth of 15 690.
    for ((label, small), (_, big)) in costs(150).into_iter().zip(costs(15_840)) {
        let slack = if label.contains("hot") { 40 } else { 0 };
        assert!(
            big <= small + slack,
            "{label}: {small} visits at 160 nodes, {big} at 16 000"
        );
    }
}

/// Two siblings that share a name under a parent that does not exist are not yet a collision; the
/// collision appears when the parent does, and goes when it is removed again. This is the row of
/// R01 4.2's NameCollision that a node appearing or disappearing dirties for its waiting children.
#[test]
fn a_collision_under_a_missing_parent_follows_the_parent() {
    let mut nodes = start();
    nodes.push(leaf_n(20, "twin", 60, "a"));
    nodes.push(leaf_n(21, "twin", 60, "b"));
    let mut pure = Pure::open(&name("demo"), nodes);
    assert_eq!(pure.disagreement(), None, "after open");
    for (what, edit) in [
        (
            "the parent appears",
            Edit::Put {
                node: Box::new(dir_n(60, "away", Some(1), "z")),
                new: true,
            },
        ),
        (
            "the parent goes, its children waiting",
            Edit::RemoveOne(nid(60)),
        ),
    ] {
        pure.campaign.mark();
        pure.apply(&edit);
        assert_eq!(pure.disagreement(), None, "{what}");
        assert_eq!(computed_paths_disagree(&pure), None, "{what}");
    }
}

/// The owner of a collision group reads the whole group to name the others, and says so: the
/// k of O(log n + k + d + r). Without the count a large group would be a scan the guard above
/// cannot see.
#[test]
fn a_collision_group_is_walked_and_counted() {
    let mut nodes = start();
    nodes.extend((1..=300).map(|i| leaf_n(70_000 + i, "twin", 5, "k")));
    let mut c = Campaign::open(nodes, &name("demo")).unwrap().campaign;
    let _ = rdm_schema::visits::take();
    drop(c.insert(leaf_n(90_010, "twin", 5, "m")));
    assert!(rdm_schema::visits::take().campaign >= 300);
}

/// A copy of the campaign is O(n) and says so to the visit counter, so that an op that clones it
/// shows in the op-cost guard.
#[test]
fn a_copy_of_the_campaign_is_counted_by_its_size() {
    let c = padded(500);
    let _ = rdm_schema::visits::take();
    let copy = c.clone();
    assert!(rdm_schema::visits::take().campaign >= 500);
    assert_eq!(copy, c);
}
