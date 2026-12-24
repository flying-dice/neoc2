//! Gives every public item its answer: the rules say what neoc would do with it, and rustc whether
//! that compiles.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    error::Error,
    ffi::OsString,
};

use rustdoc_types::{ItemEnum, ItemKind};

use crate::{
    crates::{Crates, Place},
    functions::{self, Proposal},
    judge::{Part, Question, Refusal, Rustc},
    plan::{Answer, Item, Location, Missing, Never, Offer, Plan},
    public::{Found, Namespace, namespaces, public_items},
};

pub fn plan(crates: &Crates, rustc_arguments: &[OsString]) -> Result<Plan, Box<dyn Error>> {
    let rustc = Rustc {
        crate_name: crates.name(),
        arguments: rustc_arguments,
    };
    let found = public_items(crates, &rustc)?;

    let mut items: BTreeMap<Place, Item> = BTreeMap::new();
    let mut calls = Vec::new();
    for (&place, found) in &found {
        let locations: Vec<Location> = found.locations().collect();
        match propose(crates, place, found) {
            Proposed::Answer(answer) => {
                items.insert(place, item(crates, place, locations, answer));
            }
            Proposed::Calls(proposals) => {
                for location in &locations {
                    calls.extend(proposals.iter().map(|proposal| Call {
                        function: place,
                        location: location.clone(),
                        proposal: proposal.clone(),
                        is_choice: proposals.len() > 1,
                    }));
                }
            }
        }
    }
    let question = |call: &Call| Question::call(&call.location, &call.proposal.binding);
    let accepted = rustc.settle(calls, question, |mut call, refusal| {
        if refusal.part == Part::Kind {
            call.proposal.binding.error = call.proposal.code_without_kind.take();
            return Some(call);
        }
        // The answer to the first call stands, if no other call is accepted.
        items.entry(call.function).or_insert_with(|| {
            let locations = found[&call.function].locations().collect();
            let answer = answer_to(refusal, call.is_choice);
            item(crates, call.function, locations, answer)
        });
        None
    })?;
    items.extend(offer(crates, &found, &accepted));

    let mut items: Vec<Item> = items.into_values().collect();
    // The kind tells a module from a macro of the same name.
    items.sort_by(|a, b| (&a.location.path, a.kind as u8).cmp(&(&b.location.path, b.kind as u8)));
    offer_types_with_functions(&mut items);
    Ok(Plan {
        crate_name: crates.name().to_owned(),
        items,
    })
}

/// There must be a location. The first is the one to use.
fn item(crates: &Crates, place: Place, mut locations: Vec<Location>, answer: Answer) -> Item {
    Item {
        location: locations.remove(0),
        also: locations,
        kind: crates.item(place).inner.item_kind(),
        answer,
    }
}

/// What the rules say about an item.
enum Proposed {
    Answer(Answer),
    /// rustc has to say which of them work.
    Calls(Vec<Proposal>),
}

fn propose(crates: &Crates, place: Place, found: &Found) -> Proposed {
    let route = found.best_route();
    if let Some(feature) = &route.unstable {
        let feature = feature.clone();
        return Proposed::Answer(Answer::Never(Never::Unstable { feature }));
    }
    if let Some(reason) = &route.refused {
        return Proposed::Answer(Answer::Never(Never::Refused(reason.clone())));
    }
    let answer = match &crates.item(place).inner {
        ItemEnum::Function(function) => {
            match functions::propose(crates, place, function, found.owner) {
                Err(answer) => answer,
                Ok(_) if route.is_elsewhere => not_yet(Missing::OtherConditions),
                Ok(proposals) => return Proposed::Calls(proposals),
            }
        }
        ItemEnum::Module(_) | ItemEnum::Primitive(_) if route.is_elsewhere => {
            not_yet(Missing::OtherConditions)
        }
        ItemEnum::Module(_) | ItemEnum::Primitive(_) => Answer::Offered(Offer::Table),
        ItemEnum::Macro(_) | ItemEnum::ProcMacro(_) => Answer::Never(Never::Macro),
        ItemEnum::Static(item) if item.is_mutable || item.is_unsafe => Answer::Never(Never::Unsafe),
        ItemEnum::Constant { .. } | ItemEnum::AssocConst { .. } | ItemEnum::Static(_) => {
            not_yet(Missing::Constants)
        }
        // An `impl` has no name, so the search does not find it.
        ItemEnum::Trait(_)
        | ItemEnum::TraitAlias(_)
        | ItemEnum::AssocType { .. }
        | ItemEnum::Impl(_) => not_yet(Missing::Traits),
        ItemEnum::TypeAlias(_) => not_yet(Missing::Aliases),
        ItemEnum::Use(_) | ItemEnum::ExternCrate { .. } => not_yet(Missing::Description),
        ItemEnum::Struct(_)
        | ItemEnum::StructField(_)
        | ItemEnum::Enum(_)
        | ItemEnum::Variant(_)
        | ItemEnum::Union(_)
        | ItemEnum::ExternType => not_yet(Missing::Objects),
    };
    Proposed::Answer(answer)
}

fn not_yet(missing: Missing) -> Answer {
    Answer::NotYet(BTreeSet::from([missing]))
}

/// A function under one of its paths, with one choice of types.
struct Call {
    function: Place,
    location: Location,
    proposal: Proposal,
    /// Whether the caller chooses a type, so that this is one of several calls.
    is_choice: bool,
}

fn answer_to(refusal: Refusal, is_choice: bool) -> Answer {
    if refusal.part == Part::Error {
        not_yet(Missing::ErrorValues)
    } else if is_choice {
        not_yet(Missing::FittingType)
    } else {
        Answer::Never(Never::Refused(refusal.reason))
    }
}

/// Offers each function under the paths where a script finds nothing else. Rust tells a function from
/// a module or a type of the same name, but a Luau table does not.
fn offer(crates: &Crates, found: &BTreeMap<Place, Found>, accepted: &[Call]) -> Vec<(Place, Item)> {
    let mut items_at: HashMap<String, HashSet<Place>> = HashMap::new();
    for (&place, found) in found {
        if namespaces(crates, place) == [Namespace::Types] {
            for location in found.locations() {
                items_at.entry(location.path).or_default().insert(place);
            }
        }
    }
    for call in accepted {
        let items = items_at.entry(call.location.path.clone()).or_default();
        items.insert(call.function);
    }

    let functions = accepted.chunk_by(|a, b| a.function == b.function);
    let functions = functions.map(|calls| {
        let mut locations: Vec<Location> = calls.iter().map(|call| call.location.clone()).collect();
        locations.dedup();
        let is_shared = |location: &Location| items_at[&location.path].len() > 1;
        let answer = if locations.iter().all(is_shared) {
            not_yet(Missing::SharedName)
        } else {
            locations.retain(|location| !is_shared(location));
            let calls = calls.iter().filter(|call| call.location == locations[0]);
            let bindings = calls.map(|call| call.proposal.binding.clone());
            Answer::Offered(Offer::Function(bindings.collect()))
        };
        let place = calls[0].function;
        (place, item(crates, place, locations, answer))
    });
    functions.collect()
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
