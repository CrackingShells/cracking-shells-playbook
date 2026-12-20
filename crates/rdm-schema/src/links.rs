//! The declared links (`contracts.md`, `Links`): every field of one record that holds the id of
//! another, so an update or a delete reaches every reference and a value derivable from an id is
//! never stored. The reverse index ([`ReverseIndex`], `contracts.md`, `Reverse index`) is derived
//! from [`LINKS`], never stored, and kept in step by write-through.

use std::collections::BTreeMap;
use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::campaign::Campaign;
use crate::ids::{AmendmentId, CommentId, NodeId};
use crate::stored::{Amendment, Comment, Node};
use crate::visits::{VisitKind, visit_n};

/// The file kind that holds a link field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Owner {
    Directory,
    Leaf,
    Comment,
    Amendment,
}

/// What a link points at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Target {
    Node,
    Criterion,
    Step,
    /// A criterion or a step (`ItemId`).
    Item,
}

/// Where the target of a link is looked up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Scope {
    /// A node anywhere in the campaign.
    Campaign,
    /// A criterion or step of the file that holds the link.
    OwnerFile,
    /// A criterion or step of the node a change names.
    ChangeNode,
}

/// What a delete of the target does to the record that holds the link.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OnDelete {
    /// The referrer is inside the deleted subtree and goes with it.
    Cascade,
    /// The referrer stays untouched and the delete reports it.
    Report,
    /// The referrer is history and is never edited.
    Keep,
}

/// One link: a field of one record that holds the id of another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Link {
    pub owner: Owner,
    /// JSON pointer to the field; `*` is any array index and `{key}` is a map key.
    pub pointer: &'static str,
    pub target: Target,
    pub scope: Scope,
    pub on_delete: OnDelete,
}

const fn link(
    owner: Owner,
    pointer: &'static str,
    target: Target,
    scope: Scope,
    on_delete: OnDelete,
) -> Link {
    Link {
        owner,
        pointer,
        target,
        scope,
        on_delete,
    }
}

/// Every link of every record. The `id` field of a record is its identity, not a link, and is
/// not listed. Values copied into opaque JSON (a snapshot's values, `old` and `new` of a change)
/// are historical copies, not links.
pub static LINKS: [Link; 11] = [
    link(
        Owner::Directory,
        "/parent_id",
        Target::Node,
        Scope::Campaign,
        OnDelete::Cascade,
    ),
    link(
        Owner::Leaf,
        "/parent_id",
        Target::Node,
        Scope::Campaign,
        OnDelete::Cascade,
    ),
    link(
        Owner::Directory,
        "/references/*/node_id",
        Target::Node,
        Scope::Campaign,
        OnDelete::Report,
    ),
    link(
        Owner::Leaf,
        "/references/*/node_id",
        Target::Node,
        Scope::Campaign,
        OnDelete::Report,
    ),
    link(
        Owner::Leaf,
        "/steps/*/references/*/node_id",
        Target::Node,
        Scope::Campaign,
        OnDelete::Report,
    ),
    link(
        Owner::Directory,
        "/marks/*/criterion_id",
        Target::Criterion,
        Scope::OwnerFile,
        OnDelete::Keep,
    ),
    link(
        Owner::Leaf,
        "/marks/*/criterion_id",
        Target::Criterion,
        Scope::OwnerFile,
        OnDelete::Keep,
    ),
    link(
        Owner::Comment,
        "/node_id",
        Target::Node,
        Scope::Campaign,
        OnDelete::Keep,
    ),
    link(
        Owner::Amendment,
        "/changes/*/node_id",
        Target::Node,
        Scope::Campaign,
        OnDelete::Keep,
    ),
    link(
        Owner::Amendment,
        "/changes/*/item_id",
        Target::Item,
        Scope::ChangeNode,
        OnDelete::Keep,
    ),
    link(
        Owner::Amendment,
        "/snapshot/{key}",
        Target::Node,
        Scope::Campaign,
        OnDelete::Keep,
    ),
];

/// A record that holds a link.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RecordRef {
    Node(NodeId),
    Comment(CommentId),
    Amendment(AmendmentId),
}

impl fmt::Display for RecordRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Node(id) => write!(f, "node {id}"),
            Self::Comment(id) => write!(f, "comment {id}"),
            Self::Amendment(id) => write!(f, "amendment {id}"),
        }
    }
}

/// One record that points at a node, as the reverse index and the delete report give it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
pub struct Referrer {
    /// The index of the row of [`LINKS`] this referrer follows.
    pub link: usize,
    pub from: RecordRef,
    /// The concrete JSON pointer of the field in `from`.
    pub at: String,
}

/// A record borrowed for the index: a node, a comment or an amendment.
#[derive(Debug, Clone, Copy)]
pub enum Record<'a> {
    Node(&'a Node),
    Comment(&'a Comment),
    Amendment(&'a Amendment),
}

impl Record<'_> {
    fn owner(&self) -> Owner {
        match self {
            Record::Node(Node::Directory(_)) => Owner::Directory,
            Record::Node(Node::Leaf(_)) => Owner::Leaf,
            Record::Comment(_) => Owner::Comment,
            Record::Amendment(_) => Owner::Amendment,
        }
    }

    /// The reference to this record.
    #[must_use]
    pub fn record_ref(&self) -> RecordRef {
        match self {
            Record::Node(n) => RecordRef::Node(n.id().clone()),
            Record::Comment(c) => RecordRef::Comment(c.id.clone()),
            Record::Amendment(a) => RecordRef::Amendment(a.id.clone()),
        }
    }

    fn value(&self) -> Value {
        fn to_json<T: Serialize>(record: &T) -> Value {
            serde_json::to_value(record).expect("a stored record serialises to JSON")
        }
        match self {
            Record::Node(n) => to_json(*n),
            Record::Comment(c) => to_json(*c),
            Record::Amendment(a) => to_json(*a),
        }
    }
}

fn escape(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}

/// Follows the segments of a `LINKS` pointer (`*` any array index, `{key}` any map key) through
/// `value` and collects the concrete pointer and the node id each one reaches.
fn follow(value: &Value, segments: &[&str], at: &str, out: &mut Vec<(String, NodeId)>) {
    let Some((first, rest)) = segments.split_first() else {
        if let Some(id) = value.as_str().and_then(|s| NodeId::parse(s).ok()) {
            out.push((at.to_owned(), id));
        }
        return;
    };
    match (*first, value) {
        ("*", Value::Array(items)) => {
            for (i, item) in items.iter().enumerate() {
                follow(item, rest, &format!("{at}/{i}"), out);
            }
        }
        ("{key}", Value::Object(map)) => {
            // The keys are the links; the values are historical copies.
            for key in map.keys() {
                if let Ok(id) = NodeId::parse(key) {
                    out.push((format!("{at}/{}", escape(key)), id));
                }
            }
        }
        (name, Value::Object(map)) => {
            if let Some(child) = map.get(name) {
                follow(child, rest, &format!("{at}/{name}"), out);
            }
        }
        _ => {}
    }
}

/// Every link of a record that points at a node: the `LINKS` row, the concrete pointer, the
/// target.
fn links_of(record: &Record) -> Vec<(usize, String, NodeId)> {
    let value = record.value();
    let owner = record.owner();
    let mut found = Vec::new();
    for (row, link) in LINKS.iter().enumerate() {
        if link.owner != owner || link.target != Target::Node {
            continue;
        }
        let segments: Vec<&str> = link.pointer.split('/').skip(1).collect();
        let mut hits = Vec::new();
        follow(&value, &segments, "", &mut hits);
        found.extend(hits.into_iter().map(|(at, id)| (row, at, id)));
    }
    found
}

/// Who points at each node, from every class of link.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReverseIndex {
    by_target: BTreeMap<NodeId, Vec<Referrer>>,
    /// The targets each record holds, so a replaced record drops its old entries by itself.
    by_record: BTreeMap<RecordRef, Vec<NodeId>>,
}

impl ReverseIndex {
    /// Walks each record once and follows every `LINKS` row whose owner matches:
    /// O(records x links).
    #[must_use]
    pub fn build(campaign: &Campaign, comments: &[Comment], amendments: &[Amendment]) -> Self {
        let mut index = Self::default();
        for n in campaign.nodes() {
            index.replace_record(RecordRef::Node(n.id().clone()), Some(&Record::Node(n)));
        }
        for c in comments {
            index.replace_record(RecordRef::Comment(c.id.clone()), Some(&Record::Comment(c)));
        }
        for a in amendments {
            index.replace_record(
                RecordRef::Amendment(a.id.clone()),
                Some(&Record::Amendment(a)),
            );
        }
        index
    }

    /// Every record that points at `target`, ordered by `(from, at)`.
    #[must_use]
    pub fn referrers(&self, target: &NodeId) -> &[Referrer] {
        self.by_target.get(target).map_or(&[], Vec::as_slice)
    }

    /// Drops the old entries of one record and adds its new ones; `None`: the record is gone.
    /// The work is in proportion to the record, not to the campaign.
    pub fn replace_record(&mut self, from: RecordRef, record: Option<&Record>) {
        if let Some(old) = self.by_record.remove(&from) {
            for target in old {
                if let Some(list) = self.by_target.get_mut(&target) {
                    visit_n(VisitKind::Campaign, list.len());
                    list.retain(|r| r.from != from);
                    if list.is_empty() {
                        self.by_target.remove(&target);
                    }
                }
            }
        }
        let Some(record) = record else { return };
        let mut targets = Vec::new();
        for (link, at, target) in links_of(record) {
            let list = self.by_target.entry(target.clone()).or_default();
            list.push(Referrer {
                link,
                from: from.clone(),
                at,
            });
            visit_n(VisitKind::Campaign, list.len());
            list.sort_by(|a, b| (&a.from, &a.at).cmp(&(&b.from, &b.at)));
            targets.push(target);
        }
        targets.sort();
        targets.dedup();
        if !targets.is_empty() {
            self.by_record.insert(from, targets);
        }
    }

    /// Every target that has a referrer, with its referrers: the whole index, for comparison.
    pub fn entries(&self) -> impl Iterator<Item = (&NodeId, &[Referrer])> {
        self.by_target.iter().map(|(k, v)| (k, v.as_slice()))
    }
}
