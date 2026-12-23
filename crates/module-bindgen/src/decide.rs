//! Gives every public item its answer.

use std::collections::{BTreeSet, HashSet};

use rustdoc_types::{Item as Source, ItemEnum, ItemKind};

use crate::{
    crates::{Crates, Place},
    functions,
    plan::{Answer, Item, Missing, Never, Offer, Plan},
    public::{Found, Route, public_items},
};

pub fn plan(crates: &Crates) -> Plan {
    let found = public_items(crates);
    let mut items: Vec<Item> = found
        .iter()
        .map(|(&place, found)| item(crates, place, found))
        .collect();
    // The kind tells a module from a macro of the same name.
    items.sort_by(|a, b| (&a.location.path, a.kind as u8).cmp(&(&b.location.path, b.kind as u8)));
    offer_types_with_functions(&mut items);
    refuse_shared_names(&mut items);

    Plan {
        crate_name: crates.item(crates.root()).name.clone().unwrap_or_default(),
        items,
        implementations: crates
            .described()
            .filter(|(_, item)| is_written_for_a_trait(item))
            .count(),
    }
}

fn item(crates: &Crates, place: Place, found: &Found) -> Item {
    let [route, others @ ..] = found.routes.as_slice() else {
        unreachable!("an item is found by a route")
    };
    let source = crates.item(place);
    let answer = match &route.unstable {
        Some(feature) => Answer::Never(Never::Unstable {
            feature: feature.clone(),
        }),
        None => match &source.inner {
            ItemEnum::Function(function) => functions::decide(crates, place, function, found.owner),
            other => decide(other),
        },
    };
    Item {
        location: route.location(),
        also: others
            .iter()
            .filter(|other| other.is_as_good_as(route))
            .map(Route::location)
            .collect(),
        kind: source.inner.item_kind(),
        answer,
    }
}

fn decide(item: &ItemEnum) -> Answer {
    let missing = match item {
        ItemEnum::Module(_) | ItemEnum::Primitive(_) => return Answer::Offered(Offer::Table),
        ItemEnum::Macro(_) | ItemEnum::ProcMacro(_) => return Answer::Never(Never::Macro),
        ItemEnum::Static(item) if item.is_mutable || item.is_unsafe => {
            return Answer::Never(Never::Unsafe);
        }
        ItemEnum::Constant { .. } | ItemEnum::AssocConst { .. } | ItemEnum::Static(_) => {
            Missing::Constants
        }
        ItemEnum::Trait(_) | ItemEnum::TraitAlias(_) | ItemEnum::AssocType { .. } => {
            Missing::Traits
        }
        ItemEnum::TypeAlias(_) => Missing::Aliases,
        ItemEnum::Use(_) | ItemEnum::ExternCrate { .. } => Missing::Description,
        ItemEnum::Struct(_)
        | ItemEnum::StructField(_)
        | ItemEnum::Enum(_)
        | ItemEnum::Variant(_)
        | ItemEnum::Union(_)
        | ItemEnum::ExternType => Missing::Objects,
        ItemEnum::Function(_) | ItemEnum::Impl(_) => unreachable!("decided elsewhere"),
    };
    Answer::NotYet(BTreeSet::from([missing]))
}

/// A type is offered as the table that its functions are in, once there is one.
fn offer_types_with_functions(items: &mut [Item]) {
    let with_functions: HashSet<String> = items
        .iter()
        .filter(|item| matches!(item.answer, Answer::Offered(Offer::Function(_))))
        .filter_map(|item| Some(item.location.path.rsplit_once("::")?.0.to_owned()))
        .collect();
    for item in items {
        if let ItemKind::Struct | ItemKind::Enum | ItemKind::Union = item.kind
            && with_functions.contains(&item.location.path)
        {
            item.answer = Answer::Offered(Offer::Table);
        }
    }
}

/// Rust tells a function from a module or a type of the same name, but a Luau table cannot. Two
/// functions have one path if two `*` lead to it, and then not even Rust can tell them apart.
fn refuse_shared_names(items: &mut [Item]) {
    let mut seen = HashSet::new();
    let shared: HashSet<String> = items
        .iter()
        .filter(|item| matches!(item.answer, Answer::Offered(_)))
        .filter(|item| !seen.insert(&item.location.path))
        .map(|item| item.location.path.clone())
        .collect();
    for item in items {
        if let Answer::Offered(Offer::Function(_)) = item.answer
            && shared.contains(&item.location.path)
        {
            item.answer = Answer::NotYet(BTreeSet::from([Missing::SharedName]));
        }
    }
}

/// Without what rustdoc adds itself, such as `Send`, and what every type gets.
fn is_written_for_a_trait(item: &Source) -> bool {
    matches!(&item.inner, ItemEnum::Impl(implementation)
        if implementation.trait_.is_some()
            && !implementation.is_synthetic
            && !implementation.is_negative
            && implementation.blanket_impl.is_none())
}
