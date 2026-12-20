use rdm_schema::error::Rule;
use rdm_schema::scope::{Scope, is_structural, scope_of};

/// The rules a write may not add (`Store::run` refuses a batch that adds one), by name: a rule
/// that joins or leaves this list changes what every write is refused for.
#[test]
fn exactly_the_seven_rules_of_damage_between_files_are_structural() {
    let structural = [
        Rule::ParentMissing,
        Rule::ParentNotDirectory,
        Rule::Cycle,
        Rule::RootCount,
        Rule::RootNameMismatch,
        Rule::NameCollision,
        Rule::DuplicateId,
    ];
    for rule in structural {
        assert!(is_structural(rule), "{rule:?}");
    }
    let others = [
        Rule::Parse,
        Rule::DanglingReference,
        Rule::ReferencesEmpty,
        Rule::UnvalidatedNode,
        Rule::DanglingId,
        Rule::LeafHasChildren,
        Rule::OpIdReused,
        Rule::UnknownKey,
    ];
    for rule in others {
        assert!(!is_structural(rule), "{rule:?}");
    }
}

/// Each structural rule reads the neighbourhood the dirty-owner table of R01 4.2 names, so that a
/// check re-reads only that.
#[test]
fn a_structural_rule_declares_the_scope_its_owner_reads() {
    let table = [
        (Rule::DuplicateId, Scope::Node),
        (Rule::RootNameMismatch, Scope::Node),
        (Rule::RootCount, Scope::RootFamily),
        (Rule::ParentMissing, Scope::Parent),
        (Rule::ParentNotDirectory, Scope::Parent),
        (Rule::Cycle, Scope::Ancestors),
        (Rule::NameCollision, Scope::Siblings),
        (Rule::DanglingReference, Scope::Referrers),
        (Rule::ReferencesEmpty, Scope::Node),
        (Rule::OpIdReused, Scope::OpIndex),
        (Rule::Parse, Scope::File),
        (Rule::NoteRequired, Scope::Request),
    ];
    for (rule, scope) in table {
        assert_eq!(scope_of(rule), scope, "{rule:?}");
    }
}
