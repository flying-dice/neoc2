//! Gives every public item its answer.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use rustdoc_types::{Id, Item as SourceItem, ItemEnum, ItemKind};
use serde::Deserialize;
use serde_json::Value;

use crate::{
    crates::{Crates, Place, json},
    functions,
    plan::{Answer, Item, Missing, Never, Offer, Plan},
    public::{Found, Route, public_items},
};

pub fn plan(crates: &Crates) -> Plan {
    let found = public_items(crates);
    let mut items: Vec<Item> = found
        .iter()
        .map(|(&place, one)| item(crates, place, one))
        .collect();
    // The kind tells a module from a macro of the same name.
    items.sort_by(|a, b| (&a.location.path, a.kind as u8).cmp(&(&b.location.path, b.kind as u8)));
    offer_types_with_functions(&mut items);

    Plan {
        crate_name: crates.item(crates.root()).name.clone().unwrap_or_default(),
        items,
        implementations: crates
            .described()
            .filter(|(_, item)| is_written_for_a_trait(crates, &found, item))
            .count(),
    }
}

fn item(crates: &Crates, place: Place, found: &Found) -> Item {
    let [route, others @ ..] = found.routes.as_slice() else {
        unreachable!("an item is found by a route")
    };
    let source = crates.item(place);
    let mut answer = match &route.unstable {
        Some(feature) => Answer::Never(Never::Unstable {
            feature: feature.clone(),
        }),
        None => match &source.inner {
            ItemEnum::Function(function) => functions::decide(crates, place, function, found.owner),
            other => decide_without_signature(other),
        },
    };
    if let Some(reason) = route.unclear {
        match &mut answer {
            Answer::Offered(_) => answer = Answer::NotYet(BTreeSet::from([reason])),
            Answer::NotYet(missing) => {
                missing.insert(reason);
            }
            Answer::Never(_) => {}
        }
    }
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

/// The answer for an item that is not a function.
fn decide_without_signature(item: &ItemEnum) -> Answer {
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
        ItemEnum::Function(_) => unreachable!("`functions::decide` answers for it"),
        ItemEnum::Impl(_) => unreachable!("it has no name, so the search does not find it"),
    };
    Answer::NotYet(BTreeSet::from([missing]))
}

/// Offers every type that has an offered function, as the table that its functions are in.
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

/// Whether this is an implementation of a trait that the crate itself writes. That leaves out what
/// rustdoc adds, such as `Send`, what every type gets, negative ones, and those whose header names
/// something private: the trait with its arguments, or the type it is for.
fn is_written_for_a_trait(
    crates: &Crates,
    found: &BTreeMap<Place, Found>,
    item: &SourceItem,
) -> bool {
    let ItemEnum::Impl(implementation) = &item.inner else {
        return false;
    };
    let Some(of_trait) = &implementation.trait_ else {
        return false;
    };
    let is_private = |id: Id| {
        let place = crates.resolve(crates.root().krate, id);
        place.is_some_and(|place| place.krate == crates.root().krate && !found.contains_key(&place))
    };
    !implementation.is_synthetic
        && !implementation.is_negative
        && implementation.blanket_impl.is_none()
        && !names_private(&json(&(of_trait, &implementation.for_)), &is_private)
}

/// Whether this part of rustdoc's JSON names, at any depth, an item that `is_private`.
fn names_private(json: &Value, is_private: &impl Fn(Id) -> bool) -> bool {
    match json {
        Value::Object(fields) => fields.iter().any(|(name, value)| {
            (name == "id" && Id::deserialize(value).is_ok_and(is_private))
                || names_private(value, is_private)
        }),
        Value::Array(values) => values.iter().any(|value| names_private(value, is_private)),
        _ => false,
    }
}
