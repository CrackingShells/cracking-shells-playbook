//! Revisions (`store.md`, §Revisions): SHA-256 over canonical text, the first 16 hexadecimal
//! characters, opaque to every consumer.
//!
//! A `rev` hashes one node. The `tree_rev` and every `SubtreeRev` are multiset hashes (Clarke et
//! al. 2003) over the lines `<id> <rev>\n` of their nodes: the sum, modulo 2^256, of the SHA-256 of
//! each line, kept in a [`RevAcc`]. The sum is order-free and has an inverse, so a change of one
//! rev adds a delta to the accumulators of the node's ancestors, O(d), and a read is O(1). The
//! width and the sum were fixed by the probe of `leaves/revisions/probe_rev_hash.md` (W5).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::{BuildHasherDefault, Hasher};
use std::ops::{AddAssign, SubAssign};

use crate::codec::encode;
use rdm_schema::campaign::Campaign;
use rdm_schema::ids::{NodeId, Rev, SubtreeRev, TreeRev};
use rdm_schema::stored::Node;
use rdm_schema::visits::{VisitKind, visit, visit_n};
use sha2::{Digest, Sha256};

fn hex16(hash: impl AsRef<[u8]>) -> String {
    hash.as_ref()
        .iter()
        .take(8)
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[cfg(feature = "test-support")]
thread_local! {
    static LINES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// The line hashes this thread computed since the last call, which clears the count: the SHA-256
/// work of the revisions, which the visit counters do not see.
#[cfg(all(test, feature = "test-support"))]
fn lines_hashed() -> u64 {
    LINES.with(std::cell::Cell::take)
}

/// A multiplicative hash of a short id, for the one table `Revisions::build` keeps while it runs.
/// Ids are written by the engine and checked on read; the table lives for one call. It is
/// unkeyed, so crafted colliding ids slow `build` but never make it wrong.
#[derive(Default)]
struct IdHasher(u64);

impl Hasher for IdHasher {
    fn write(&mut self, bytes: &[u8]) {
        for chunk in bytes.chunks(8) {
            let mut word = [0u8; 8];
            word[..chunk.len()].copy_from_slice(chunk);
            self.0 = (self.0.rotate_left(5) ^ u64::from_le_bytes(word))
                .wrapping_mul(0x517c_c1b7_2722_0a95);
        }
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

/// A multiset hash of `<id> <rev>\n` lines: the sum modulo 2^256 of the SHA-256 of each, as four
/// little-endian limbs. 32 bytes; `add` and `sub` cost one line hash and four limb additions.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct RevAcc([u64; 4]);

impl RevAcc {
    /// The hash of the line `<id> <rev>\n`, as limbs.
    fn line(id: &NodeId, rev: &Rev) -> [u64; 4] {
        #[cfg(feature = "test-support")]
        LINES.with(|n| n.set(n.get() + 1));
        let mut h = Sha256::new();
        h.update(id.as_str().as_bytes());
        h.update(b" ");
        h.update(rev.as_str().as_bytes());
        h.update(b"\n");
        let d = h.finalize();
        let mut limbs = [0u64; 4];
        for (limb, bytes) in limbs.iter_mut().zip(d.as_slice().as_chunks::<8>().0) {
            *limb = u64::from_le_bytes(*bytes);
        }
        limbs
    }

    /// Adds the line of one node.
    pub(crate) fn add(&mut self, id: &NodeId, rev: &Rev) {
        *self += &Self(Self::line(id, rev));
    }

    /// Takes away the line of one node.
    pub(crate) fn sub(&mut self, id: &NodeId, rev: &Rev) {
        *self -= &Self(Self::line(id, rev));
    }

    /// The revision: the first 16 hexadecimal characters of the SHA-256 of the 32 bytes of the
    /// sum. Hashing the sum keeps the 64 bits a function of all 256, not of the low limb alone.
    pub(crate) fn finish(&self) -> String {
        let mut h = Sha256::new();
        for limb in self.0 {
            h.update(limb.to_le_bytes());
        }
        hex16(h.finalize())
    }
}

impl AddAssign<&RevAcc> for RevAcc {
    fn add_assign(&mut self, other: &Self) {
        let mut carry = 0u64;
        for (a, b) in self.0.iter_mut().zip(other.0) {
            let (s, c1) = a.overflowing_add(b);
            let (s, c2) = s.overflowing_add(carry);
            *a = s;
            carry = u64::from(c1 || c2);
        }
    }
}

impl SubAssign<&RevAcc> for RevAcc {
    fn sub_assign(&mut self, other: &Self) {
        let mut borrow = 0u64;
        for (a, b) in self.0.iter_mut().zip(other.0) {
            let (s, b1) = a.overflowing_sub(b);
            let (s, b2) = s.overflowing_sub(borrow);
            *a = s;
            borrow = u64::from(b1 || b2);
        }
    }
}

/// The `rev` of a node: the hash of the canonical encoding of the node as decoded, with
/// `schema_version` left out. Formatting of the file, and the stamp, do not count.
///
/// The node is encoded once. `schema_version` is the first field of both node types and the
/// canonical text puts each field on its own line, so the text without the key is the text
/// without its second line, and the hash is fed the two pieces around it.
#[must_use]
pub fn rev(node: &Node) -> Rev {
    let text = encode(node);
    let (open, rest) = text
        .split_once('\n')
        .expect("a canonical node text has lines");
    let (_stamp, after) = rest
        .split_once('\n')
        .expect("a canonical node text has a stamp line");
    debug_assert!(
        _stamp.starts_with("  \"schema_version\":"),
        "the stamp is the first field"
    );
    let mut hash = Sha256::new();
    hash.update(open.as_bytes());
    hash.update(b"\n");
    hash.update(after.as_bytes());
    Rev::new(hex16(hash.finalize()))
}

/// The `tree_rev` of `revs`, recomputed from every line: O(n). The write path never calls it. Its
/// callers are the reader source of the snapshot, which holds no store, and the oracle of the
/// tests, which compares the maintained accumulators with it.
#[must_use]
pub fn tree_rev(revs: &BTreeMap<NodeId, Rev>) -> TreeRev {
    crate::span!(crate::span::COMPUTE, "rev.tree_rev");
    visit_n(VisitKind::State, revs.len());
    let mut acc = RevAcc::default();
    for (id, rev) in revs {
        acc.add(id, rev);
    }
    TreeRev::new(acc.finish())
}

/// The `SubtreeRev` of the nodes `ids` (a node and its descendants), recomputed from their lines:
/// O(the subtree). Callers are those of [`tree_rev`], and [`Revisions::subtree`] for a node in a
/// `parent_id` cycle, which has no accumulator.
#[must_use]
pub fn subtree_rev<'a>(
    ids: impl Iterator<Item = &'a NodeId>,
    revs: &BTreeMap<NodeId, Rev>,
) -> SubtreeRev {
    let mut acc = RevAcc::default();
    for id in ids {
        visit(VisitKind::State);
        if let Some((id, rev)) = revs.get_key_value(id) {
            acc.add(id, rev);
        }
    }
    SubtreeRev::new(acc.finish())
}

/// The two questions the revisions ask of a campaign before or after a change.
trait Shape {
    fn get(&self, id: &NodeId) -> Option<&Node>;
    /// The parent of `id`, when it is a node of the campaign.
    fn parent(&self, id: &NodeId) -> Option<&NodeId>;
}

impl Shape for Campaign {
    fn get(&self, id: &NodeId) -> Option<&Node> {
        Campaign::get(self, id)
    }
    fn parent(&self, id: &NodeId) -> Option<&NodeId> {
        Campaign::parent(self, id)
    }
}

/// The campaign as it was before a change, seen through the campaign after it and the
/// before-images of the nodes the change touched (`None`: the node did not exist). A node with no
/// image had the same parent and kind before as after, so nothing of the before campaign is built.
struct Prior<'a> {
    after: &'a Campaign,
    images: &'a BTreeMap<NodeId, Option<Node>>,
}

impl Shape for Prior<'_> {
    fn get(&self, id: &NodeId) -> Option<&Node> {
        match self.images.get(id) {
            Some(prior) => prior.as_ref(),
            None => self.after.get(id),
        }
    }
    fn parent(&self, id: &NodeId) -> Option<&NodeId> {
        let p = self.get(id)?.parent_id()?;
        self.get(p).map(Node::id)
    }
}

impl Prior<'_> {
    /// The children `id` had when it was a directory: those still under it and those the change
    /// moved away. A node that changed kind from a directory has its children among the images.
    fn children(&self, id: &NodeId) -> Vec<&NodeId> {
        if !matches!(self.get(id), Some(Node::Directory(_))) {
            return Vec::new();
        }
        let still = self
            .after
            .children(id)
            .iter()
            .filter(|c| !self.images.contains_key(*c));
        let imaged = self
            .images
            .iter()
            .filter(|(_, p)| p.as_ref().and_then(Node::parent_id) == Some(id))
            .map(|(c, _)| c);
        still.chain(imaged).collect()
    }
}

/// The ancestors of `id` that hold an accumulator: `id` and every directory above it, up to the
/// top of its component, nearest first. A parent that is not a directory is not an ancestor (a
/// node under a leaf is a top, as [`Campaign::subtree`] has it). When the walk comes back to a
/// node it has seen, the component has a `parent_id` cycle: the second value is a member of it, and
/// the members are not in the list, because a cycle component has no accumulator.
fn ascend<'a>(campaign: &'a impl Shape, id: &'a NodeId) -> (Vec<&'a NodeId>, Option<&'a NodeId>) {
    let mut chain = vec![id];
    let mut seen: BTreeSet<&NodeId> = BTreeSet::from([id]);
    let mut at = id;
    while let Some(p) = campaign.parent(at) {
        if !matches!(campaign.get(p), Some(Node::Directory(_))) {
            break;
        }
        visit(VisitKind::State);
        if !seen.insert(p) {
            let at_cycle = chain.iter().position(|n| *n == p).unwrap_or(0);
            chain.truncate(at_cycle);
            return (chain, Some(p));
        }
        chain.push(p);
        at = p;
    }
    (chain, None)
}

/// A node that changes place, with its ancestors before and after, nearest first.
struct Mover<'a> {
    id: &'a NodeId,
    from: Vec<&'a NodeId>,
    to: Vec<&'a NodeId>,
}

/// What a change moves, found without changing anything: the movers, the nodes whose components
/// are damaged (a cycle on either side) and the nodes that changed kind, with whether each is a
/// directory now.
struct Moves<'a> {
    movers: Vec<Mover<'a>>,
    damaged: Vec<&'a NodeId>,
    kind_changed: Vec<(&'a NodeId, bool)>,
}

/// The nodes of a change placed so far: each is placed once, however many reasons name it.
struct Placing<'a> {
    before: &'a Prior<'a>,
    after: &'a Campaign,
    placed: BTreeSet<&'a NodeId>,
    moves: Moves<'a>,
}

impl<'a> Placing<'a> {
    /// Where `id` sits before and after: a mover, or damage to sum again.
    fn place(&mut self, id: &'a NodeId) {
        visit(VisitKind::State);
        if !self.placed.insert(id) {
            return;
        }
        let (from, old_cycle) = ascend(self.before, id);
        let (to, new_cycle) = ascend(self.after, id);
        if old_cycle.is_some() || new_cycle.is_some() {
            self.moves.damaged.extend(
                from.iter()
                    .chain(&to)
                    .copied()
                    .chain(old_cycle)
                    .chain(new_cycle),
            );
        } else {
            self.moves.movers.push(Mover { id, from, to });
        }
    }
}

/// The moves of the change from `before` to `after`, among `candidates`.
fn plan_moves<'a>(
    before: &'a Prior<'a>,
    after: &'a Campaign,
    candidates: impl Iterator<Item = &'a NodeId>,
) -> Moves<'a> {
    let mut placing = Placing {
        before,
        after,
        placed: BTreeSet::new(),
        moves: Moves {
            movers: Vec::new(),
            damaged: Vec::new(),
            kind_changed: Vec::new(),
        },
    };
    for id in candidates {
        let (Some(old), Some(new)) = (before.get(id), after.get(id)) else {
            continue;
        };
        if std::mem::discriminant(old) != std::mem::discriminant(new) {
            // A leaf became a directory or the reverse: the nodes under it were tops, or are now,
            // so each is a move of its own, and the accumulator of the node itself is made or
            // dropped. A node under it that is deleted or created is not a move: the deletion
            // takes its lines, and its creation adds them.
            placing
                .moves
                .kind_changed
                .push((id, matches!(new, Node::Directory(_))));
            for c in before.children(id).into_iter().chain(after.children(id)) {
                if before.get(c).is_some() && after.get(c).is_some() {
                    placing.place(c);
                }
            }
        }
        if old.parent_id() != new.parent_id() {
            placing.place(id);
        }
    }
    placing.moves
}

/// The revisions of the nodes as read, and the `tree_rev` and `SubtreeRev`s derived from them: the
/// one owner of both, so that the value a read gives and the value a write presents come from one
/// place.
///
/// `tree` is the accumulator of every line, and `subtree` that of the lines of a directory and its
/// descendants, for every directory that is not in a `parent_id` cycle. The functions that change
/// `revs` change the accumulators with it: a change walks the ancestors of the node, O(d), and a
/// read is O(1), except a cycle member's `subtree`, walked on demand. `subtree` takes the
/// campaign for that walk and for a leaf, whose subtree is its own line.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Revisions {
    /// The `rev` of every node as read, by id. Read-only for callers: [`Revisions::set`] and
    /// [`Revisions::remove`] change it with the accumulators.
    pub(crate) revs: BTreeMap<NodeId, Rev>,
    tree: RevAcc,
    subtree: BTreeMap<NodeId, RevAcc>,
}

impl Revisions {
    /// The revisions of `revs`, accumulators included, for the nodes of `campaign`: O(n log n),
    /// once, when a store is opened or rebuilt, and one line hash per node.
    ///
    /// The nodes and the revs are both in id order and are walked together. Each line goes to the
    /// tree and to the accumulator of its directory (a directory's own line to its own); then each
    /// directory, once all the directories under it have, adds its sum to its parent's. A campaign
    /// with a `parent_id` cycle takes the slower way, [`Revisions::set`] per node.
    pub(crate) fn build(revs: BTreeMap<NodeId, Rev>, campaign: &Campaign) -> Self {
        crate::span!(crate::span::COMPUTE, "rev.build");
        let dirs: Vec<&Node> = campaign
            .nodes()
            .filter(|n| matches!(n, Node::Directory(_)))
            .collect();
        // The directories are in id order, as `campaign.nodes()` yields them. A leaf finds its
        // parent's slot by hash, which costs a fraction of a search in a map of strings.
        let slot: HashMap<&NodeId, usize, BuildHasherDefault<IdHasher>> =
            dirs.iter().enumerate().map(|(i, n)| (n.id(), i)).collect();
        let mut sums = vec![RevAcc::default(); dirs.len()];
        let mut tree = RevAcc::default();
        let mut nodes = campaign.nodes().peekable();
        for (id, rev) in &revs {
            visit(VisitKind::State);
            let line = RevAcc(RevAcc::line(id, rev));
            tree += &line;
            while nodes.next_if(|n| n.id() < id).is_some() {}
            let Some(n) = nodes.next_if(|n| n.id() == id) else {
                continue;
            };
            let at = if let Node::Directory(_) = n {
                slot.get(id)
            } else {
                n.parent_id().and_then(|p| slot.get(p))
            };
            if let Some(i) = at {
                sums[*i] += &line;
            }
        }
        // Children come before parents: a directory is added to its parent's sum once the sums
        // of all its own directory children are in, which a count of the children still to come
        // tells. A directory whose parent is not a directory of the campaign (missing, or a
        // leaf) is a top, as in `ascend`. One that is never ready is in a `parent_id` cycle, which
        // has no sums: the slower way is taken for the whole campaign.
        let up: Vec<Option<usize>> = dirs
            .iter()
            .map(|n| n.parent_id().and_then(|p| slot.get(p)).copied())
            .collect();
        let mut pending = vec![0u32; dirs.len()];
        for parent in up.iter().flatten() {
            pending[*parent] += 1;
        }
        let mut ready: Vec<usize> = (0..dirs.len()).filter(|&i| pending[i] == 0).collect();
        let mut done = 0;
        while let Some(i) = ready.pop() {
            visit(VisitKind::State);
            done += 1;
            let Some(parent) = up[i] else { continue };
            let sum = sums[i];
            sums[parent] += &sum;
            pending[parent] -= 1;
            if pending[parent] == 0 {
                ready.push(parent);
            }
        }
        if done != dirs.len() {
            return Self::by_sets(revs, campaign);
        }
        let subtree = dirs
            .iter()
            .zip(sums)
            .map(|(n, sum)| (n.id().clone(), sum))
            .collect();
        Self {
            revs,
            tree,
            subtree,
        }
    }

    /// [`Revisions::build`] by one [`Revisions::set`] per node: for a campaign with damage.
    fn by_sets(revs: BTreeMap<NodeId, Rev>, campaign: &Campaign) -> Self {
        let mut built = Self {
            revs: BTreeMap::new(),
            tree: RevAcc::default(),
            subtree: BTreeMap::new(),
        };
        for (id, rev) in revs {
            built.set(campaign, &id, rev);
        }
        built
    }

    /// Adds `delta` along the accumulators `id` belongs to in `campaign`, or takes it away.
    fn fold(&mut self, campaign: &impl Shape, id: &NodeId, delta: &RevAcc, add: bool) {
        let (chain, _) = ascend(campaign, id);
        if add {
            self.tree += delta;
        } else {
            self.tree -= delta;
        }
        for a in chain {
            if !matches!(campaign.get(a), Some(Node::Directory(_))) {
                continue;
            }
            if add {
                *self.subtree.entry(a.clone()).or_default() += delta;
            } else if let Some(acc) = self.subtree.get_mut(a) {
                *acc -= delta;
            }
        }
    }

    /// Records the `rev` of `id`, a node of `campaign` (the campaign after the change), created or
    /// changed: the difference of its two lines is added to the tree and to each ancestor. O(d).
    pub(crate) fn set(&mut self, campaign: &Campaign, id: &NodeId, rev: Rev) {
        crate::span!(crate::span::COMPUTE, "rev.delta");
        let mut delta = RevAcc::default();
        delta.add(id, &rev);
        if let Some(old) = self.revs.insert(id.clone(), rev) {
            delta.sub(id, &old);
        }
        self.fold(campaign, id, &delta, true);
    }

    /// Forgets the node `id`, which `campaign` (the campaign before the change) held: its line is
    /// taken from the tree and from each of its ancestors, and its own accumulator is dropped.
    /// O(d). [`Revisions::restructure`] calls it per node when it cannot take a subtree at once.
    fn remove(&mut self, campaign: &impl Shape, id: &NodeId) {
        crate::span!(crate::span::COMPUTE, "rev.delta");
        let Some(rev) = self.revs.remove(id) else {
            return;
        };
        let mut delta = RevAcc::default();
        delta.add(id, &rev);
        self.fold(campaign, id, &delta, false);
        self.subtree.remove(id);
    }

    /// The structure of a change, before any rev is set: the nodes of `deleted` leave, and the
    /// nodes among `candidates` whose parent differs before and after (or that changed kind)
    /// change place. `after` is the campaign after the change and `images` the before-images of
    /// every node it touched (`None`: created). A node with no image had the same parent and kind
    /// before; a node that changed kind from a directory has its children among the images. O(S + m d
    /// log m) for S deleted nodes and m moves, and no line is hashed but a leaf's that is deleted
    /// as a top.
    ///
    /// The moves run first. A node moved out of a deleted subtree leaves its accumulator on the way
    /// (deepest first), so what the deleted top holds afterwards is exactly the deleted lines. Each
    /// deleted top then takes that sum once from the tree and from the accumulators that hold it
    /// now (the ancestors of its parent in `after`), and the S entries go with no hashing.
    ///
    /// A move into or out of a `parent_id` cycle is summed again, and a deleted cycle member has
    /// no sum to take: for those the deleted nodes go one by one, then the moves. Only damage
    /// costs that.
    pub(crate) fn restructure<'a>(
        &mut self,
        after: &'a Campaign,
        images: &'a BTreeMap<NodeId, Option<Node>>,
        deleted: &[NodeId],
        candidates: impl Iterator<Item = &'a NodeId>,
    ) {
        crate::span!(crate::span::COMPUTE, "rev.delta");
        let before = &Prior { after, images };
        // The ids are held for as long as `before` lives, which is shorter than the caller's.
        let candidates: Vec<&NodeId> = candidates.collect();
        let moves = plan_moves(before, after, candidates.iter().copied());
        let summed = deleted.iter().all(|id| {
            !matches!(before.get(id), Some(Node::Directory(_))) || self.subtree.contains_key(id)
        });
        if moves.damaged.is_empty() && summed {
            self.apply_moves(after, moves);
            self.drop_deleted(before, after, deleted);
        } else {
            for id in deleted {
                self.remove(before, id);
            }
            self.apply_moves(after, moves);
        }
    }

    /// Takes the deleted nodes away once their movers have left: see [`Revisions::restructure`].
    fn drop_deleted(&mut self, before: &Prior<'_>, after: &Campaign, deleted: &[NodeId]) {
        let gone: BTreeSet<&NodeId> = deleted.iter().collect();
        for id in deleted {
            visit(VisitKind::State);
            let parent = before
                .parent(id)
                .filter(|p| matches!(before.get(p), Some(Node::Directory(_))));
            if parent.is_some_and(|p| gone.contains(p)) {
                continue;
            }
            let sum = self.carried(id);
            self.tree -= &sum;
            if let Some(p) = parent {
                for a in ascend(after, p).0 {
                    if matches!(after.get(a), Some(Node::Directory(_)))
                        && let Some(acc) = self.subtree.get_mut(a)
                    {
                        *acc -= &sum;
                    }
                }
            }
        }
        for id in deleted {
            self.revs.remove(id);
            self.subtree.remove(id);
        }
    }

    /// Moves what [`plan_moves`] found: each mover's accumulator is taken from the old ancestors
    /// and added to the new ones. A move whose old or new place is in a `parent_id` cycle has no
    /// accumulator to move: the components it touches are summed again, O(the component), which
    /// only damage costs.
    fn apply_moves(&mut self, after: &Campaign, moves: Moves<'_>) {
        let Moves {
            mut movers,
            damaged,
            kind_changed,
        } = moves;
        // Deepest first out of the old places, so that a mover inside another has left its
        // ancestor's accumulator before that ancestor leaves its own, and carries what remains.
        // Into the new places the order does not matter: each adds a fixed amount.
        movers.sort_by_key(|m| std::cmp::Reverse(m.from.len()));
        let mut carried: Vec<RevAcc> = Vec::with_capacity(movers.len());
        for m in &movers {
            let acc = self.carried(m.id);
            for a in &m.from[1..] {
                if let Some(s) = self.subtree.get_mut(*a) {
                    *s -= &acc;
                }
            }
            carried.push(acc);
        }
        for (m, acc) in movers.iter().zip(&carried) {
            for a in &m.to[1..] {
                *self.subtree.entry((*a).clone()).or_default() += acc;
            }
        }
        for (id, now_directory) in kind_changed {
            if !now_directory {
                self.subtree.remove(id);
            } else if let Some(rev) = self.revs.get(id) {
                let mut own = RevAcc::default();
                own.add(id, rev);
                *self.subtree.entry(id.clone()).or_default() += &own;
            }
        }
        let mut tops = BTreeSet::new();
        for id in damaged {
            if after.get(id).is_some() {
                let (chain, cycle) = ascend(after, id);
                let top = cycle.or_else(|| chain.last().copied()).unwrap_or(id);
                if tops.insert(top.clone()) {
                    self.resum(after, top);
                }
            }
        }
    }

    /// What `id` adds to each of its ancestors: its subtree's accumulator, or a leaf's one line.
    fn carried(&self, id: &NodeId) -> RevAcc {
        if let Some(acc) = self.subtree.get(id) {
            return *acc;
        }
        let mut acc = RevAcc::default();
        if let Some(rev) = self.revs.get(id) {
            acc.add(id, rev);
        }
        acc
    }

    /// Sums the component of `top` (a top, or a member of a cycle) again from its lines.
    fn resum(&mut self, campaign: &Campaign, top: &NodeId) {
        let members: BTreeSet<&NodeId> = match ascend(campaign, top) {
            (_, Some(first)) => {
                let mut ring = BTreeSet::from([first]);
                let mut at = first;
                while let Some(p) = campaign.parent(at) {
                    if !ring.insert(p) {
                        break;
                    }
                    at = p;
                }
                ring
            }
            _ => BTreeSet::new(),
        };
        let nodes: Vec<&NodeId> = campaign.subtree(top).collect();
        let mut sums: BTreeMap<&NodeId, RevAcc> = BTreeMap::new();
        for id in nodes.into_iter().rev() {
            visit(VisitKind::State);
            let mut sum = sums.remove(id).unwrap_or_default();
            if let Some(rev) = self.revs.get(id) {
                sum.add(id, rev);
            }
            if members.contains(id) {
                self.subtree.remove(id);
            } else {
                if matches!(campaign.get(id), Some(Node::Directory(_))) {
                    self.subtree.insert(id.clone(), sum);
                }
                if let Some(p) = campaign.parent(id)
                    && !members.contains(p)
                {
                    *sums.entry(p).or_default() += &sum;
                }
            }
        }
    }

    /// The `tree_rev` of the nodes as read. O(1).
    pub(crate) fn tree(&self) -> TreeRev {
        TreeRev::new(self.tree.finish())
    }

    /// The `SubtreeRev` of a node and its descendants; `None` for a node that is not loaded. O(1)
    /// but for a member of a `parent_id` cycle, which is walked.
    pub(crate) fn subtree(&self, id: &NodeId, campaign: &Campaign) -> Option<SubtreeRev> {
        let node = campaign.get(id)?;
        if let Some(acc) = self.subtree.get(id) {
            return Some(SubtreeRev::new(acc.finish()));
        }
        if let Node::Leaf(_) = node {
            return Some(subtree_rev(std::iter::once(id), &self.revs));
        }
        Some(subtree_rev(campaign.subtree(id), &self.revs))
    }
}

/// Guards of the accumulators, at `Revisions`' own interface: a change that went through
/// `restructure` and `set`, in the order of `Store::write_through`, leaves exactly what a build
/// from the new nodes holds, and costs the nodes it touches.
#[cfg(all(test, feature = "test-support"))]
mod guards {
    use super::*;
    use rdm_schema::ids::Name;
    use rdm_schema::visits::take;
    use serde_json::json;

    fn id(n: u32) -> NodeId {
        let alphabet = rdm_schema::ids::ID_ALPHABET.as_bytes();
        let body: String = (0..8)
            .rev()
            .map(|i| char::from(alphabet[(u64::from(n) >> (5 * i) & 31) as usize]))
            .collect();
        NodeId::parse(&format!("n_{body}")).unwrap()
    }

    /// A criterion of node `n`: ids are unique per node.
    fn crit(lead: char, n: u32) -> serde_json::Value {
        let tail = id(n).as_str()[5..].to_owned();
        json!({ "id": format!("c_{lead}{tail}"), "text": "t", "met": false })
    }

    fn step(n: u32) -> serde_json::Value {
        let tail = id(n).as_str()[5..].to_owned();
        json!({
            "id": format!("s_r{tail}"), "title": "t", "goal": "g", "implementation_logic": ["l"],
            "deliverables": ["d"], "references": [], "done": false,
            "checks": [{ "text": "c", "expected": "PASS" }],
            "commit": { "type": "feat", "summary": "s", "breaking": false }
        })
    }

    fn dir(n: u32, parent: Option<u32>) -> Node {
        serde_json::from_value(json!({
            "schema_version": "1.0.0", "id": id(n), "name": format!("d{n}"),
            "kind": if parent.is_some() { "directory" } else { "campaign" },
            "parent_id": parent.map(id), "order": parent.map(|_| format!("a{n:08}")),
            "title": "t", "context": [], "references": [], "goal": "g",
            "preconditions": [crit('p', n)], "success_gates": [crit('q', n)], "gotchas": [], "notes": [], "marks": []
        }))
        .unwrap()
    }

    fn leaf(n: u32, parent: u32) -> Node {
        serde_json::from_value(json!({
            "schema_version": "1.0.0", "id": id(n), "name": format!("l{n}"), "kind": "leaf",
            "parent_id": id(parent), "order": format!("a{n:08}"), "title": "t",
            "status": "planned", "goal": "g", "preconditions": [crit('p', n)], "success_gates": [crit('q', n)],
            "references": [], "steps": [step(n)], "progress": { "notes": [] }, "history": [], "marks": []
        }))
        .unwrap()
    }

    fn open(nodes: &[Node]) -> Campaign {
        let slug = Name::parse("d0").unwrap();
        Campaign::open(nodes.iter().cloned(), &slug)
            .unwrap()
            .campaign
    }

    fn revs_of(nodes: &[Node]) -> BTreeMap<NodeId, Rev> {
        nodes.iter().map(|n| (n.id().clone(), rev(n))).collect()
    }

    /// `write_through`'s revision steps for the change from `before` to `after`.
    fn through(held: &mut Revisions, before: &Campaign, after: &Campaign) {
        let mut images: BTreeMap<NodeId, Option<Node>> = BTreeMap::new();
        for n in before.nodes().filter(|n| after.get(n.id()) != Some(*n)) {
            images.insert(n.id().clone(), Some(n.clone()));
        }
        for n in after.nodes().filter(|n| before.get(n.id()).is_none()) {
            images.insert(n.id().clone(), None);
        }
        // A directory that became a leaf: its children are named, as the caller must.
        let was_directory: Vec<NodeId> = images
            .iter()
            .filter(|(id, prior)| {
                matches!(prior, Some(Node::Directory(_)))
                    && matches!(after.get(id), Some(Node::Leaf(_)))
            })
            .map(|(id, _)| id.clone())
            .collect();
        for d in was_directory {
            for c in before.children(&d) {
                images
                    .entry(c.clone())
                    .or_insert_with(|| before.get(c).cloned());
            }
        }
        let gone: Vec<NodeId> = before
            .nodes()
            .filter(|n| after.get(n.id()).is_none())
            .map(|n| n.id().clone())
            .collect();
        let changed: Vec<&Node> = after
            .nodes()
            .filter(|n| before.get(n.id()) != Some(*n))
            .collect();
        held.restructure(after, &images, &gone, changed.iter().map(|n| n.id()));
        for n in changed {
            held.set(after, n.id(), rev(n));
        }
    }

    /// What `held` answers equals the recomputation from the lines, and the accumulators equal a
    /// build of the nodes of `new` from nothing.
    fn agrees(held: &Revisions, new: &Campaign, after: &[Node]) {
        let built = Revisions::build(revs_of(after), new);
        assert_eq!(*held, built, "the accumulators by delta, and built");
        assert_eq!(held.tree(), tree_rev(&held.revs));
        for n in new.nodes() {
            assert_eq!(
                held.subtree(n.id(), new),
                Some(subtree_rev(new.subtree(n.id()), &held.revs)),
                "the subtree of {}",
                n.id()
            );
        }
    }

    /// The change `before` to `after` kept by delta equals the same nodes built from nothing, and
    /// every answer equals the recomputation from the lines.
    fn kept(before: &[Node], after: &[Node]) {
        let (old, new) = (open(before), open(after));
        let mut held = Revisions::build(revs_of(before), &old);
        through(&mut held, &old, &new);
        agrees(&held, &new, after);
    }

    /// root 0; 1 and 2 under it; 3 under 1; 4 under 3; leaves 5 (in 4), 6 (in 2), 7 (in 3).
    fn tree() -> Vec<Node> {
        vec![
            dir(0, None),
            dir(1, Some(0)),
            dir(2, Some(0)),
            dir(3, Some(1)),
            dir(4, Some(3)),
            leaf(5, 4),
            leaf(6, 2),
            leaf(7, 3),
        ]
    }

    fn with(mut nodes: Vec<Node>, edit: impl FnOnce(&mut Vec<Node>)) -> Vec<Node> {
        edit(&mut nodes);
        nodes
    }

    fn reparent(nodes: &mut [Node], n: u32, parent: u32) {
        let at = nodes.iter().position(|x| *x.id() == id(n)).unwrap();
        nodes[at] = match &nodes[at] {
            Node::Directory(_) => dir(n, Some(parent)),
            Node::Leaf(_) => leaf(n, parent),
        };
    }

    fn changed_title(nodes: &mut [Node], n: u32) {
        let at = nodes.iter().position(|x| *x.id() == id(n)).unwrap();
        if let Node::Leaf(l) = &mut nodes[at] {
            l.title = "changed".into();
        }
    }

    #[test]
    fn a_changed_leaf_reaches_every_ancestor() {
        kept(&tree(), &with(tree(), |n| changed_title(n, 5)));
    }

    #[test]
    fn a_moved_directory_leaves_every_old_ancestor_and_reaches_every_new_one() {
        kept(&tree(), &with(tree(), |n| reparent(n, 3, 2)));
    }

    #[test]
    fn a_moved_leaf_is_moved_with_its_one_line() {
        kept(&tree(), &with(tree(), |n| reparent(n, 5, 2)));
    }

    #[test]
    fn two_moves_in_one_batch_that_nest_keep_every_accumulator() {
        // 4 goes under 2 while 3, which held it, goes under 2 as well; and 1 goes under 4.
        kept(
            &tree(),
            &with(tree(), |n| {
                reparent(n, 4, 2);
                reparent(n, 3, 2);
                reparent(n, 1, 4);
            }),
        );
    }

    #[test]
    fn a_node_moved_out_of_a_deleted_subtree_is_kept_and_the_rest_goes() {
        kept(
            &tree(),
            &with(tree(), |n| {
                reparent(n, 4, 2);
                n.retain(|x| ![id(3), id(7)].contains(x.id()));
            }),
        );
    }

    #[test]
    fn a_created_directory_and_a_node_moved_into_it_in_one_change() {
        kept(
            &tree(),
            &with(tree(), |n| {
                n.push(dir(8, Some(2)));
                n.push(leaf(9, 8));
                reparent(n, 4, 8);
            }),
        );
    }

    #[test]
    fn a_node_that_changes_kind_takes_or_gives_up_the_nodes_under_it() {
        // 5 is a leaf with a node under it (damage): it becomes a directory, and 3's accumulator
        // gains the node under it. Then the reverse: 4 becomes a leaf with 5 under it.
        let under_leaf = with(tree(), |n| n.push(leaf(14, 5)));
        let dir_5 = with(under_leaf.clone(), |n| {
            let at = n.iter().position(|x| *x.id() == id(5)).unwrap();
            n[at] = dir(5, Some(4));
        });
        kept(&under_leaf, &dir_5);
        kept(&dir_5, &under_leaf);
        let leaf_4 = with(tree(), |n| {
            let at = n.iter().position(|x| *x.id() == id(4)).unwrap();
            n[at] = leaf(4, 3);
        });
        kept(&tree(), &leaf_4);
        kept(&leaf_4, &tree());
    }

    /// 10 and 11 are each other's parent: a cycle, with 12 below it and 13 below 12.
    fn damaged() -> Vec<Node> {
        with(tree(), |n| {
            n.push(dir(10, Some(11)));
            n.push(dir(11, Some(10)));
            n.push(dir(12, Some(10)));
            n.push(leaf(13, 12));
        })
    }

    #[test]
    fn a_cycle_has_no_accumulator_and_a_change_below_it_is_kept() {
        kept(&damaged(), &with(damaged(), |n| changed_title(n, 13)));
        let c = open(&damaged());
        let held = Revisions::build(revs_of(&damaged()), &c);
        assert!(!held.subtree.contains_key(&id(10)) && !held.subtree.contains_key(&id(11)));
        assert!(
            held.subtree.contains_key(&id(12)),
            "a directory below the cycle has one"
        );
    }

    #[test]
    fn a_move_that_breaks_a_cycle_and_one_that_closes_it_are_summed_again() {
        kept(&damaged(), &with(damaged(), |n| reparent(n, 10, 2)));
        kept(&tree(), &with(tree(), |n| reparent(n, 1, 4)));
    }

    /// `n` extra leaves in a subtree no op below touches.
    fn padded(n: u32) -> Vec<Node> {
        let mut nodes = tree();
        nodes.push(dir(20, Some(0)));
        nodes.extend((0..n).map(|i| leaf(100 + i, 20)));
        nodes
    }

    /// What a change costs in revision work: the state elements walked (the helper's own scan of
    /// the two campaigns is not counted), and the lines hashed. Also
    /// checks the result against a build from nothing.
    fn work(before: &[Node], after: &[Node]) -> (u64, u64) {
        let (old, new) = (open(before), open(after));
        let mut held = Revisions::build(revs_of(before), &old);
        let _ = (take(), lines_hashed());
        through(&mut held, &old, &new);
        let _ = (held.tree(), held.subtree(&id(0), &new));
        let seen = (take().state, lines_hashed());
        assert_eq!(held, Revisions::build(revs_of(after), &new));
        seen
    }

    /// An op's revision work is its ancestors and nothing of the campaign: the same neighbourhood
    /// in a campaign a hundred times larger walks the same number of elements and hashes the same
    /// number of lines. The batch has moves that nest, a subtree deleted, a node that changes kind
    /// with a node created under it, a change of rev and a create. The lines are counted apart
    /// because a hidden scan of the tree hashes every line without passing a visit site.
    #[test]
    fn the_work_of_a_change_does_not_grow_with_the_campaign() {
        let mut seen = Vec::new();
        for pad in [100, 10_000] {
            let before = with(padded(pad), |n| {
                n.push(dir(8, Some(1)));
                n.push(leaf(9, 8));
                n.push(leaf(10, 8));
            });
            let after = with(before.clone(), |n| {
                reparent(n, 3, 2);
                reparent(n, 5, 1);
                n.retain(|x| ![id(8), id(9), id(10)].contains(x.id()));
                let at = n.iter().position(|x| *x.id() == id(6)).unwrap();
                n[at] = dir(6, Some(2));
                n.push(leaf(11, 6));
                changed_title(n, 7);
                n.push(leaf(30, 4));
            });
            seen.push(work(&before, &after));
        }
        assert_eq!(
            seen[0], seen[1],
            "revision visits and line hashes at 100 and 10000 extra leaves"
        );
        assert!(seen[0].0 > 0 && seen[0].1 > 0, "the work is counted");
    }

    /// A batch of `m` leaves all moved from one directory to another.
    fn moving(m: u32) -> (Vec<Node>, Vec<Node>) {
        let mut before = tree();
        before.extend((0..m).map(|i| leaf(100 + i, 2)));
        let after = with(before.clone(), |n| {
            for i in 0..m {
                reparent(n, 100 + i, 1);
            }
        });
        (before, after)
    }

    /// The work of a batch of moves is linear in the moves: four times the movers is four times the
    /// walk, not sixteen. (A placement that looks each id up among those placed by a scan walks
    /// each of them once per mover.)
    #[test]
    fn a_batch_of_moves_costs_its_movers_and_no_more() {
        let walked = |m| {
            let (before, after) = moving(m);
            work(&before, &after).0
        };
        let (small, large) = (walked(250), walked(1000));
        assert!(
            large <= small * 4 + 50,
            "{small} elements for 250 moves, {large} for 1000"
        );
    }

    /// A subtree of `s` leaves under one directory, to be deleted with the directory.
    fn doomed(s: u32) -> (Vec<Node>, Vec<Node>) {
        let mut before = tree();
        before.push(dir(40, Some(2)));
        before.extend((0..s).map(|i| leaf(100 + i, 40)));
        let after = with(before.clone(), |n| {
            n.retain(|x| x.parent_id() != Some(&id(40)) && *x.id() != id(40));
        });
        (before, after)
    }

    /// Deleting a subtree hashes no line and costs its nodes plus the ancestors of its top: a
    /// hundred times the nodes is at most a hundred times the walk, and the same lines.
    #[test]
    fn a_deleted_subtree_is_taken_once_from_its_ancestors() {
        let walked = |s| {
            let (before, after) = doomed(s);
            work(&before, &after)
        };
        let (small, large) = (walked(10), walked(1000));
        assert_eq!(
            small.1, large.1,
            "lines hashed for 10 and 1000 deleted nodes"
        );
        assert_eq!(small.1, 0, "a directory goes with its sum, not its lines");
        assert!(
            large.0 <= small.0 * 100,
            "{} elements for 10 nodes, {} for 1000",
            small.0,
            large.0
        );
    }

    /// A directory becomes a leaf and its child moves out in the same batch: the child is a mover
    /// for two reasons and must be moved once.
    #[test]
    fn a_directory_that_becomes_a_leaf_and_its_child_moving_out_in_one_batch() {
        kept(
            &tree(),
            &with(tree(), |n| {
                let at = n.iter().position(|x| *x.id() == id(4)).unwrap();
                n[at] = leaf(4, 3);
                reparent(n, 5, 2);
            }),
        );
    }

    /// A chain of `depth` directories under the root, each with a leaf.
    fn deep(depth: u32) -> Vec<Node> {
        let mut nodes = vec![dir(0, None)];
        for i in 1..=depth {
            nodes.push(dir(i, Some(i - 1)));
            nodes.push(leaf(1000 + i, i));
        }
        nodes
    }

    /// `build` hashes each line once and walks each node and each directory once, whatever the
    /// depth (a build that climbs from every node walks a chain's depth for each), and sums every
    /// directory as the fold does; a campaign with a cycle takes its slower way and ends at the
    /// same sums.
    #[test]
    fn build_hashes_each_line_once_and_sums_every_directory() {
        for nodes in [tree(), padded(300), deep(60), damaged()] {
            let c = open(&nodes);
            let revs = revs_of(&nodes);
            let _ = (lines_hashed(), take());
            let built = Revisions::build(revs.clone(), &c);
            let (hashed, walked) = (lines_hashed(), take().state);
            if nodes.len() != damaged().len() {
                let n = u64::try_from(revs.len()).unwrap();
                assert_eq!(hashed, n, "one hash per node");
                assert!(walked <= 2 * n, "{walked} elements walked for {n} nodes");
            }
            assert_eq!(built.tree(), tree_rev(&revs));
            for n in c.nodes() {
                assert_eq!(
                    built.subtree(n.id(), &c),
                    Some(subtree_rev(c.subtree(n.id()), &revs)),
                    "the subtree of {}",
                    n.id()
                );
            }
        }
    }

    /// Mutation scenarios the random guard below also reaches, fixed so that no seed decides them.
    /// A moved directory with a leaf deleted from the tree, in the one batch: the ancestors of the
    /// deleted leaf are the ancestors it has after the move, not before.
    #[test]
    fn a_node_deleted_in_the_batch_that_moves_its_ancestor_leaves_the_new_ancestors() {
        kept(
            &tree(),
            &with(tree(), |n| {
                reparent(n, 3, 2);
                n.retain(|x| *x.id() != id(7));
            }),
        );
    }

    /// A directory that becomes a leaf with its child deleted, and a leaf that becomes a directory
    /// with its child deleted, in one batch: the child is not placed anywhere.
    #[test]
    fn a_node_that_changes_kind_with_its_child_deleted_places_no_child() {
        kept(
            &tree(),
            &with(tree(), |n| {
                n.retain(|x| *x.id() != id(5));
                let at = n.iter().position(|x| *x.id() == id(4)).unwrap();
                n[at] = leaf(4, 3);
            }),
        );
        let before = with(tree(), |n| n.push(leaf(14, 5)));
        let after = with(tree(), |n| {
            let at = n.iter().position(|x| *x.id() == id(5)).unwrap();
            n[at] = dir(5, Some(4));
        });
        kept(&before, &after);
    }

    /// A cycle's directories all deleted at once, and a node moved into a damaged directory while
    /// the leaf below it is deleted: the damaged components are summed again, not patched.
    #[test]
    fn a_deleted_cycle_and_a_move_into_a_damaged_component_are_summed_again() {
        kept(
            &damaged(),
            &with(damaged(), |n| {
                n.retain(|x| ![10, 11, 12, 13].iter().any(|k| *x.id() == id(*k)));
            }),
        );
        kept(
            &damaged(),
            &with(damaged(), |n| {
                reparent(n, 7, 12);
                n.retain(|x| *x.id() != id(13));
            }),
        );
    }

    /// A small deterministic generator: a splitmix64 stream, so that case `k` is the same on every
    /// machine and a failure names its seed.
    struct Dice(u64);

    impl Dice {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^ (z >> 31)
        }

        /// A number below `n`.
        fn below(&mut self, n: usize) -> usize {
            usize::try_from(self.next() % u64::try_from(n).unwrap()).unwrap()
        }

        fn chance(&mut self, percent: usize) -> bool {
            self.below(100) < percent
        }
    }

    /// One node of a model campaign: a directory or a leaf, its parent, and the version of its
    /// content (its `rev` changes with it).
    #[derive(Clone)]
    struct Spec {
        dir: bool,
        parent: Option<u32>,
        version: u32,
    }

    type Model = BTreeMap<u32, Spec>;

    fn nodes_of(model: &Model) -> Vec<Node> {
        model
            .iter()
            .map(|(n, s)| {
                let node = match (s.dir, s.parent) {
                    (true, p) => dir(*n, p),
                    (false, p) => leaf(*n, p.unwrap_or(9999)),
                };
                if s.version == 0 {
                    return node;
                }
                let mut value = serde_json::to_value(&node).unwrap();
                value["title"] = json!(format!("v{}", s.version));
                serde_json::from_value(value).unwrap()
            })
            .collect()
    }

    /// The ids at or below `top` by `parent`, each once, a cycle included.
    fn below(model: &Model, top: u32) -> Vec<u32> {
        let mut seen = vec![top];
        let mut at = 0;
        while at < seen.len() {
            let up = seen[at];
            at += 1;
            for (n, s) in model {
                if s.parent == Some(up) && !seen.contains(n) {
                    seen.push(*n);
                }
            }
        }
        seen
    }

    /// A random campaign of 3 to 13 nodes under root 0. With `damage` a node may also have a
    /// parent of any kind, in a cycle, missing, or none (a second root).
    fn random_model(dice: &mut Dice, damage: bool) -> Model {
        let count = 3 + dice.below(11);
        let mut model = Model::new();
        model.insert(
            0,
            Spec {
                dir: true,
                parent: None,
                version: 0,
            },
        );
        for i in 1..count {
            let n = u32::try_from(i).unwrap();
            let earlier: Vec<u32> = model
                .iter()
                .filter(|(_, s)| s.dir)
                .map(|(k, _)| *k)
                .collect();
            let parent = if damage && dice.chance(30) {
                match dice.below(3) {
                    0 => Some(u32::try_from(dice.below(count)).unwrap()),
                    1 => Some(50 + n),
                    _ => None,
                }
            } else if dice.chance(10) {
                Some(u32::try_from(dice.below(i)).unwrap())
            } else {
                Some(earlier[dice.below(earlier.len())])
            };
            let parent = parent.filter(|p| *p != n);
            model.insert(
                n,
                Spec {
                    dir: dice.chance(40),
                    parent,
                    version: 0,
                },
            );
        }
        model
    }

    /// One random change to `model`, as the ops do: a node reparented, a node that changes kind, a
    /// subtree deleted, a node created, a node whose rev changes. Root 0 stays as it is.
    fn random_op(dice: &mut Dice, model: &mut Model, damage: bool, fresh: &mut u32) {
        let ids: Vec<u32> = model.keys().copied().filter(|n| *n != 0).collect();
        let dirs: Vec<u32> = model
            .iter()
            .filter(|(_, s)| s.dir)
            .map(|(k, _)| *k)
            .collect();
        if ids.is_empty() {
            return;
        }
        let x = ids[dice.below(ids.len())];
        match dice.below(5) {
            0 => {
                let inside = below(model, x);
                let target = if damage {
                    let all: Vec<u32> = model.keys().copied().collect();
                    match dice.below(6) {
                        0 => None,
                        1 => Some(50 + x),
                        _ => Some(all[dice.below(all.len())]),
                    }
                } else {
                    let ok: Vec<u32> = dirs
                        .iter()
                        .copied()
                        .filter(|d| !inside.contains(d))
                        .collect();
                    Some(ok[dice.below(ok.len())])
                };
                if target != Some(x) {
                    model.get_mut(&x).unwrap().parent = target;
                }
            }
            1 => {
                let s = model.get_mut(&x).unwrap();
                s.dir = !s.dir;
            }
            2 => {
                for gone in below(model, x) {
                    model.remove(&gone);
                }
            }
            3 => {
                *fresh += 1;
                let parent = dirs[dice.below(dirs.len())];
                model.insert(
                    *fresh,
                    Spec {
                        dir: dice.chance(40),
                        parent: Some(parent),
                        version: 0,
                    },
                );
            }
            _ => model.get_mut(&x).unwrap().version += 1,
        }
    }

    /// The differential guard: random small campaigns, three rounds of one to six random changes
    /// each, kept by `restructure` and `set` in the order `write_through` uses, must equal a build
    /// of the new nodes, the full fold and the subtree fold of every node, after every round. In
    /// the strict mode the campaign stays a tree under root 0 (the fast ways of `restructure`); in
    /// the damage mode it starts and goes on with cycles, orphans and second roots (the slow ways).
    /// A fixed generator: each case is a seed, the same everywhere.
    #[test]
    fn random_changes_kept_by_delta_equal_the_build_and_the_fold() {
        for damage in [false, true] {
            for case in 0..CASES {
                let mut dice = Dice(case * 2 + u64::from(damage));
                let mut model = random_model(&mut dice, damage);
                let mut fresh = 100;
                let mut nodes = nodes_of(&model);
                let mut old = open(&nodes);
                let mut held = Revisions::build(revs_of(&nodes), &old);
                for round in 0..3 {
                    for _ in 0..=dice.below(6) {
                        random_op(&mut dice, &mut model, damage, &mut fresh);
                    }
                    let next = nodes_of(&model);
                    let new = open(&next);
                    through(&mut held, &old, &new);
                    let seen = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        agrees(&held, &new, &next);
                    }));
                    assert!(
                        seen.is_ok(),
                        "damage {damage}, case {case}, round {round} disagrees"
                    );
                    (nodes, old) = (next, new);
                }
                drop(nodes);
            }
        }
    }

    /// Cases of the differential guard per mode: the fewest that kill each planted mutant of
    /// `restructure` (see the leaf's report) with a margin of at least five (the dearest, K, needs 172 in the damage mode).
    const CASES: u64 = 1000;
}
