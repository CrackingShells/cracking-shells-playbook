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
use rdm_schema::ops::{
    BatchOp, CommentOp, CreateOp, DeleteOp, Op, Position, RelocateOp, ReplaceOp,
};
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

/// What the writer of O3 does besides a generated step, by `kind`: nothing, an order-only
/// reposition inside one parent (a relocate with a `position`), a leaf whose file decodes with a
/// warning (an unknown key, kept in `extra`), or two creates in two writes, so that the follower's
/// next write finds more than one node file to apply in one retake. A request that is refused is
/// not an error here: the step that came before may have taken what it needs away.
fn extra_step(writer: &mut CachedCampaign, kind: u8, next: &mut u32) {
    let made = |writer: &mut CachedCampaign, next: &mut u32, warn: bool| {
        let at = *next;
        *next += 1;
        let Some(parent) = writer
            .read()
            .unwrap()
            .campaign()
            .nodes()
            .find(|n| matches!(n, Node::Directory(_)))
            .map(|n| n.id().clone())
        else {
            return;
        };
        let mut node = leaf_node(nid(60_000 + at), &format!("x{at}"), parent, "V");
        if let (true, Node::Leaf(l)) = (warn, &mut node) {
            l.extra.insert("zz".into(), serde_json::json!(1));
        }
        let _ = writer.create(req(Some("x"), None, create_op(node, None)));
    };
    match kind % 4 {
        0 => {}
        1 => {
            let pick = {
                let s = writer.read().unwrap();
                let c = s.campaign();
                c.nodes().find_map(|n| {
                    let parent = n.parent_id()?;
                    (c.children(parent).len() >= 2).then(|| (n.id().clone(), parent.clone()))
                })
            };
            if let Some((id, parent)) = pick {
                let expected_rev = writer.read().unwrap().rev(&id).cloned();
                let _ = writer.move_node(req(
                    Some("x"),
                    None,
                    RelocateOp {
                        id,
                        expected_rev,
                        parent_id: Some(parent),
                        name: None,
                        position: Some(Position::First),
                    },
                ));
            }
        }
        2 => made(writer, next, true),
        _ => {
            made(writer, next, false);
            made(writer, next, false);
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: soak_cases(32), ..ProptestConfig::default() })]

    /// O3. A write that finds what another handle journaled applies it to its views in
    /// O(changes) instead of rebuilding them (R2): after each step another handle made, a write
    /// of the follower, whose watcher hears nothing, leaves it holding what a cold open of the
    /// files holds, down to the reverse index, the op index, each node's revisions and the files'
    /// warnings. The steps move, delete, rename, change the kind of and create nodes, and
    /// comment; each is followed by one of four more: nothing, an order-only reposition in one
    /// parent, a leaf whose file decodes with a warning, or two creates in two writes (several
    /// files in one retake). The follower's write must be accepted: a step that is skipped is a
    /// step that proved nothing. An edit outside any handle is left out: a write that does not
    /// read the edited file cannot see it, and that is I5's, not this oracle's.
    #[test]
    fn what_another_writer_did_is_applied_as_a_cold_open_holds_it(
        steps in arb_ops(10),
        extras in prop::collection::vec(0_u8..4, 10),
    ) {
        let mut next = 100;
        let nodes = damaged_start(&[], &mut next);
        let disk = Disk::with(&nodes.values().cloned().collect::<Vec<_>>());
        for dir in ["_comments", "_amendments", ".rdm/intent"] {
            std::fs::create_dir_all(disk.root.join(dir)).unwrap();
        }
        age(&disk.root);
        let comment_on = |h: &mut CachedCampaign| {
            let id = h.read().unwrap().campaign().nodes().next()?.id().clone();
            Some(h.comment(req(None, None, CommentOp { node_id: id, text: vec!["c".into()] })))
        };
        let (mut writer, mut follower) = (open(&disk), open(&disk));
        // Both write once, so the journal exists and each holds a position in it.
        prop_assert!(matches!(comment_on(&mut writer), Some(Ok(_))));
        prop_assert!(matches!(comment_on(&mut follower), Some(Ok(_))));
        follower.deafen_watch();
        let steps = steps.iter().filter(|s| !matches!(s, common::ops::Step::Outside(_)));
        for (step, kind) in steps.zip(extras.iter().cycle()) {
            let _ = apply(&mut writer, step, &mut next);
            extra_step(&mut writer, *kind, &mut next);
            match comment_on(&mut follower) {
                Some(written) => {
                    prop_assert!(written.is_ok(), "the follower's write after {:?}: {:?}", step, written);
                    prop_assert_eq!(
                        held_by(&mut follower),
                        held_by(&mut open(&disk)),
                        "the follower does not hold what a cold open holds after {:?}",
                        step
                    );
                }
                // A step can delete every node, the root with them: nothing is left to comment on.
                None => prop_assert!(
                    open(&disk).read().unwrap().campaign().nodes().next().is_none(),
                    "the follower sees no node and the files hold some after {:?}",
                    step
                ),
            }
        }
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

/// The rules that report damage between files, as the whole-campaign check listed them before
/// `check_scoped`: O3's reference, kept apart from `rdm_schema::scope::is_structural` so that a
/// rule dropped from that list is seen.
fn reference_structural(rule: Rule) -> bool {
    matches!(
        rule,
        Rule::ParentMissing
            | Rule::ParentNotDirectory
            | Rule::Cycle
            | Rule::RootCount
            | Rule::RootNameMismatch
            | Rule::NameCollision
            | Rule::DuplicateId
    )
}

proptest! {
    #![proptest_config(ProptestConfig { cases: soak_cases(48), ..ProptestConfig::default() })]

    /// O3. The scoped check agrees with the whole one: a write the store accepts adds no
    /// diagnostic of a structural rule that the campaign did not already hold for that file
    /// (the root family excepted while there was no validated root), over sequences that mix
    /// client writes with damage appearing under the store.
    #[test]
    fn scoped_equals_whole(steps in arb_ops(10)) {
        let disk = Disk::with(&start());
        let mut store = open(&disk);
        let mut next = 100;
        for step in &steps {
            let before = diagnostic_keys(&mut store);
            let no_root = store.read().unwrap().campaign().root().is_none();
            let Some(done) = apply(&mut store, step, &mut next) else { continue };
            let client = !matches!(
                step,
                common::ops::Step::Outside(_)
                    | common::ops::Step::Orphan { .. }
                    | common::ops::Step::Revive { .. }
            );
            if done.is_err() || !client {
                continue;
            }
            for (file, rule) in diagnostic_keys(&mut store) {
                let family = matches!(rule, Rule::RootCount | Rule::RootNameMismatch);
                if reference_structural(rule) && !(family && no_root) {
                    prop_assert!(
                        before.contains(&(file.clone(), rule)),
                        "an accepted write ({:?}) added {:?} to {}", step, rule, file
                    );
                }
            }
        }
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
// Bulk open equals the mutators

/// One generated record: ids 1 to 9, parents 1 to 12 (so parents are missing, and a node can be
/// its own parent), three names, three order keys, up to two references to nodes 1 to 12.
#[derive(Debug, Clone)]
struct Spec {
    id: u32,
    dir: bool,
    /// 0: none (a directory then is a root; a leaf falls back to node 1).
    parent: u32,
    name: usize,
    order: usize,
    refs: Vec<u32>,
}

fn arb_spec() -> impl Strategy<Value = Spec> {
    (
        1u32..=9,
        any::<bool>(),
        0u32..=12,
        0usize..3,
        0usize..3,
        prop::collection::vec(1u32..=12, 0..=2),
    )
        .prop_map(|(id, dir, parent, name, order, refs)| Spec {
            id,
            dir,
            parent,
            name,
            order,
            refs,
        })
}

fn spec_node(s: &Spec) -> Node {
    let nm = ["a", "b", "demo"][s.name];
    let ord = ["k", "m", "V"][s.order];
    let node = if s.dir {
        dir_n(s.id, nm, (s.parent != 0).then_some(s.parent), ord)
    } else {
        leaf_n(s.id, nm, s.parent.max(1), ord)
    };
    s.refs.iter().fold(node, |n, t| refer(n, *t))
}

/// `node` with one more reference to the node numbered `target`, in a leaf or a directory.
fn refer(node: Node, target: u32) -> Node {
    let r = Reference {
        label: None,
        title: "ref".into(),
        target: None,
        note: None,
        node_id: Some(nid(target)),
        extra: Default::default(),
    };
    match node {
        Node::Leaf(mut l) => {
            l.references.push(r);
            Node::Leaf(l)
        }
        Node::Directory(mut d) => {
            d.references.push(r);
            Node::Directory(d)
        }
    }
}

/// The first record of each id, in the order given.
fn first_records(specs: &[Spec]) -> Vec<Node> {
    let mut seen = std::collections::BTreeSet::new();
    specs
        .iter()
        .filter(|s| seen.insert(s.id))
        .map(spec_node)
        .collect()
}

/// `0..n` ordered by `keys`: a permutation.
fn permutation(keys: &[u16], n: usize) -> Vec<usize> {
    let mut at: Vec<usize> = (0..n).collect();
    at.sort_by_key(|i| keys[*i % keys.len()]);
    at
}

fn nothing() -> Campaign {
    Campaign::open(Vec::<Node>::new(), &name("demo"))
        .unwrap()
        .campaign
}

// `Campaign::open` builds every relation in bulk and the mutators build them one node at a time:
// the two must give the same campaign, whatever the damage (missing parents, self-parents, cycles
// with tails, collisions, dangling and repeated references, duplicated ids). O1 compares paths
// against the reference; this compares the private relations of the two builders.
proptest! {
    #![proptest_config(ProptestConfig { cases: soak_cases(64), ..ProptestConfig::default() })]

    #[test]
    fn a_bulk_open_equals_the_same_nodes_inserted_one_by_one(
        specs in prop::collection::vec(arb_spec(), 1..=14),
        keys in prop::collection::vec(any::<u16>(), 14),
        keys2 in prop::collection::vec(any::<u16>(), 14),
        dups in prop::collection::vec(any::<usize>(), 0..=4),
    ) {
        let records = first_records(&specs);
        let bulk = match Campaign::open(records.clone(), &name("demo")) {
            Ok(opened) => opened.campaign,
            Err(_) => return Err(TestCaseError::reject("a record breaks a rule of its own")),
        };
        let shuffled = permutation(&keys, records.len());

        // an empty open, then every record inserted in a shuffled order
        let mut grown = nothing();
        for i in &shuffled {
            let _ = grown.insert(records[*i].clone());
        }
        prop_assert!(grown == bulk, "inserting one by one differs from opening in bulk");

        // every node removed, then inserted again in another order
        let mut emptied = bulk.clone();
        for i in &shuffled {
            let _ = emptied.remove(records[*i].id());
        }
        prop_assert!(emptied == nothing(), "removing every node left something behind");
        for i in permutation(&keys2, records.len()) {
            let _ = emptied.insert(records[i].clone());
        }
        prop_assert!(emptied == bulk, "removing and inserting again differs from opening in bulk");

        // records held twice at open, then the first of each written: the clean campaign
        let mut twice = records.clone();
        for d in &dups {
            let mut again = records[d % records.len()].clone();
            if let Node::Leaf(l) = &mut again {
                l.goal = "the second record".into();
            }
            twice.push(again);
        }
        let mut held_twice = Campaign::open(twice, &name("demo")).unwrap().campaign;
        for i in &shuffled {
            let _ = held_twice.insert(records[*i].clone());
        }
        prop_assert!(held_twice == bulk, "writing each first record of a duplicated id differs from the clean open");
    }
}

/// Four hundred siblings under one parent, two names and mixed order keys, given in id order: a
/// sort that drops the id tiebreak is hidden below twenty elements by insertion sort.
#[test]
fn a_large_group_of_siblings_opens_as_it_is_inserted() {
    let mut records = vec![dir_n(1, "demo", None, ""), dir_n(2, "pad", Some(1), "V")];
    for i in 0..400u32 {
        let order = ["k", "m", "V"][(i % 3) as usize];
        let nm = if i % 2 == 0 { "even" } else { "odd" };
        records.push(leaf_n(100 + i, nm, 2, order));
    }
    let bulk = Campaign::open(records.clone(), &name("demo"))
        .unwrap()
        .campaign;
    let mut grown = nothing();
    for r in records.iter().rev() {
        let _ = grown.insert(r.clone());
    }
    assert!(
        grown == bulk,
        "400 siblings inserted in reverse order differ from a bulk open in id order"
    );
}

/// One leaf with twelve references to one node and a second referrer: the referrers of the target
/// are ordered by `(from, at)` as strings (`/references/10` before `/references/2`), in the bulk
/// build and in the mutator alike.
#[test]
fn many_references_to_one_node_are_ordered_by_record_then_pointer() {
    use rdm_schema::campaign::TreeRead;
    let mut many = leaf_n(4, "many", 2, "V");
    for _ in 0..12 {
        many = refer(many, 3);
    }
    let records = vec![
        dir_n(1, "demo", None, ""),
        dir_n(2, "d", Some(1), "V"),
        leaf_n(3, "target", 2, "k"),
        many,
        refer(leaf_n(5, "other", 2, "m"), 3),
    ];
    let bulk = Campaign::open(records.clone(), &name("demo"))
        .unwrap()
        .campaign;
    let mut grown = nothing();
    for r in records.iter().rev() {
        let _ = grown.insert(r.clone());
    }
    assert!(
        grown == bulk,
        "inserted one by one, the references differ from the bulk open"
    );
    for c in [&bulk, &grown] {
        let at = c.referrers(&nid(3));
        let mut sorted = at.to_vec();
        sorted.sort_by(|a, b| (&a.from, &a.at).cmp(&(&b.from, &b.at)));
        assert_eq!(
            at,
            sorted.as_slice(),
            "referrers are not ordered by (from, at)"
        );
        assert!(
            at.len() >= 13,
            "setup: the leaf's references were not all indexed"
        );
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

/// The file and rule of every diagnostic the campaign holds.
fn rule_keys(c: &Campaign) -> std::collections::BTreeSet<(String, Rule)> {
    c.diagnostics().map(|d| (d.file.clone(), d.rule)).collect()
}

proptest! {
    #![proptest_config(ProptestConfig { cases: soak_cases(48), ..ProptestConfig::default() })]

    /// O3, on deltas a client cannot make. Edits go through the campaign's own mutators, which
    /// accept a second root, a name twin, a node under a leaf and a cycle, and `check_scoped`'s
    /// judgement (`scoped_defect`, on the delta since the mark) must equal the whole check as it
    /// was: some structural pair of file and rule present after and absent before (the root
    /// family excepted while there was no validated root). Dropping `ParentNotDirectory`,
    /// `NameCollision`, `RootCount` or `Cycle` from `is_structural` makes them disagree.
    #[test]
    fn scoped_defect_equals_whole_on_raw_deltas(steps in arb_ops(12)) {
        let mut pure = Pure::open(&name("demo"), start());
        let mut next = 100;
        for step in &steps {
            let Some(edit) = edit_of(step, &pure.campaign, &pure.graveyard, &mut next) else {
                continue;
            };
            let held = rule_keys(&pure.campaign);
            let root_before = pure.campaign.root().is_some();
            pure.campaign.mark();
            pure.apply(&edit);
            let whole = rule_keys(&pure.campaign).into_iter().find(|(file, rule)| {
                let family = matches!(rule, Rule::RootCount | Rule::RootNameMismatch);
                reference_structural(*rule)
                    && !(family && !root_before)
                    && !held.contains(&(file.clone(), *rule))
            });
            let scoped = rdm_engine::write::scoped_defect(&pure.campaign, root_before);
            prop_assert_eq!(
                scoped.is_some(),
                whole.is_some(),
                "step {:?}: the scoped check says {:?}, the whole one {:?}",
                step, scoped, whole
            );
        }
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
