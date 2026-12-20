//! The scope of a rule: the part of the campaign a rule reads to decide one diagnostic, so that a
//! write can re-check only what it touched (R01, 4.1 and 4.2).

use crate::error::Rule;

/// What one rule reads. Not to be confused with [`links::Scope`](crate::links::Scope), which says
/// where the target of a link is looked up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Scope {
    /// The one file: its codec.
    File,
    /// The node alone.
    Node,
    /// The node and its siblings, the children of its parent.
    Siblings,
    /// The node and its parent.
    Parent,
    /// The node and its children.
    Children,
    /// The node and every ancestor up to the root.
    Ancestors,
    /// The node and every descendant.
    Subtree,
    /// The node and every record that points at it.
    Referrers,
    /// Every root candidate: the parentless nodes and the named roots.
    RootFamily,
    /// The operation index of the engine, not the tree.
    OpIndex,
    /// The request itself, not the stored campaign.
    Request,
}

/// What `rule` reads to decide one of its diagnostics. An exhaustive `match`: a rule added
/// without a scope does not build.
#[must_use]
pub fn scope_of(rule: Rule) -> Scope {
    match rule {
        Rule::Parse
        | Rule::SchemaVersion
        | Rule::UnknownFormat
        | Rule::NotInVersion
        | Rule::Kind
        | Rule::MalformedId
        | Rule::NameFormat
        | Rule::UnknownKey
        | Rule::FileIdMismatch => Scope::File,
        Rule::RootShape
        | Rule::SubItemIdUnique
        | Rule::GoalLine
        | Rule::CriteriaRequired
        | Rule::StepsRange
        | Rule::StatusSteps
        | Rule::StatusReason
        | Rule::StepState
        | Rule::MarkTarget
        | Rule::CorrectionReason
        | Rule::ReferenceTargetDerived
        | Rule::DuplicateId
        | Rule::RootNameMismatch
        | Rule::ReferencesEmpty => Scope::Node,
        Rule::NameCollision | Rule::PositionNotSibling => Scope::Siblings,
        Rule::ParentMissing | Rule::ParentNotDirectory => Scope::Parent,
        Rule::LeafHasChildren => Scope::Children,
        Rule::Cycle | Rule::UnvalidatedNode => Scope::Ancestors,
        Rule::DanglingReference | Rule::DanglingId => Scope::Referrers,
        Rule::RootCount => Scope::RootFamily,
        Rule::OpIdReused => Scope::OpIndex,
        Rule::ExpectedRevRequired
        | Rule::NoteRequired
        | Rule::NoteForbidden
        | Rule::EmptyEdit
        | Rule::IdChanged
        | Rule::UseRelocate
        | Rule::NothingToDo
        | Rule::RootDeleteOrMove => Scope::Request,
    }
}

/// Whether a write may not add a diagnostic of `rule`: the rules that report damage between
/// files, which `Store::run` checks per batch.
#[must_use]
pub fn is_structural(rule: Rule) -> bool {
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
