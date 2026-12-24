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
    judge::{Part, Question, Refusal, Rustc, Usage},
    plan::{Answer, Item, Location, Missing, Never, Offer, Plan},
    public::{Found, Namespace, namespaces, public_items},
};

pub fn plan(crates: &Crates, rustc_arguments: &[OsString]) -> Result<Plan, Box<dyn Error>> {
    let rustc = Rustc {
        crate_name: crates.name(),
        arguments: rustc_arguments,
    };
    let found = public_items(crates, &rustc)?;

    let mut items = Vec::new();
    let mut calls = Vec::new();
    for (&place, found) in &found {
        match propose(crates, place, found) {
            Err(answer) => items.push(item(crates, place, found.locations().collect(), answer)),
            Ok(proposals) => {
                for location in found.locations() {
                    calls.extend(proposals.iter().map(|proposal| Call {
                        function: place,
                        location: location.clone(),
                        proposal: proposal.clone(),
                    }));
                }
            }
        }
    }
    let Judgement { accepted, refused } = judge(calls, &rustc)?;
    for (place, answer) in refused {
        let locations = found[&place].locations().collect();
        items.push(item(crates, place, locations, answer));
    }
    items.extend(offer(crates, &found, accepted));

    // The kind tells a module from a macro of the same name.
    items.sort_by(|a, b| (&a.location.path, a.kind as u8).cmp(&(&b.location.path, b.kind as u8)));
    offer_types_with_functions(&mut items);
    Ok(Plan {
        crate_name: crates.name().to_owned(),
        items,
    })
}

/// With the locations that work equally well, the one to use first. There must be one.
fn item(crates: &Crates, place: Place, mut locations: Vec<Location>, answer: Answer) -> Item {
    Item {
        location: locations.remove(0),
        also: locations,
        kind: crates.item(place).inner.item_kind(),
        answer,
    }
}

/// The calls for rustc to judge, or the answer if there are none.
fn propose(crates: &Crates, place: Place, found: &Found) -> Result<Vec<Proposal>, Answer> {
    let proposals = propose_anywhere(crates, place, found);
    match proposals {
        Ok(_) | Err(Answer::Offered(_)) if found.best_route().is_elsewhere => {
            Err(not_yet(Missing::OtherConditions))
        }
        _ => proposals,
    }
}

/// Like [`propose`], but as if the conditions of every path held here.
fn propose_anywhere(crates: &Crates, place: Place, found: &Found) -> Result<Vec<Proposal>, Answer> {
    let route = found.best_route();
    if let Some(feature) = &route.unstable {
        let feature = feature.clone();
        return Err(Answer::Never(Never::Unstable { feature }));
    }
    if let Some(reason) = &route.refused {
        return Err(Answer::Never(Never::Refused(reason.clone())));
    }
    let missing = match &crates.item(place).inner {
        ItemEnum::Function(function) => {
            return functions::propose(crates, place, function, found.owner);
        }
        ItemEnum::Module(_) | ItemEnum::Primitive(_) => {
            return Err(Answer::Offered(Offer::Table));
        }
        ItemEnum::Macro(_) | ItemEnum::ProcMacro(_) => return Err(Answer::Never(Never::Macro)),
        ItemEnum::Static(item) if item.is_mutable || item.is_unsafe => {
            return Err(Answer::Never(Never::Unsafe));
        }
        ItemEnum::Constant { .. } | ItemEnum::AssocConst { .. } | ItemEnum::Static(_) => {
            Missing::Constants
        }
        // An `impl` has no name, so the search does not find it.
        ItemEnum::Trait(_)
        | ItemEnum::TraitAlias(_)
        | ItemEnum::AssocType { .. }
        | ItemEnum::Impl(_) => Missing::Traits,
        ItemEnum::TypeAlias(_) => Missing::Aliases,
        ItemEnum::Use(_) | ItemEnum::ExternCrate { .. } => Missing::Description,
        ItemEnum::Struct(_)
        | ItemEnum::StructField(_)
        | ItemEnum::Enum(_)
        | ItemEnum::Variant(_)
        | ItemEnum::Union(_)
        | ItemEnum::ExternType => Missing::Objects,
    };
    Err(not_yet(missing))
}

fn not_yet(missing: Missing) -> Answer {
    Answer::NotYet(BTreeSet::from([missing]))
}

/// A function under one of its paths, with one choice of types.
struct Call {
    function: Place,
    location: Location,
    proposal: Proposal,
}

struct Judgement {
    accepted: Vec<Call>,
    /// The functions of which no call is accepted.
    refused: BTreeMap<Place, Answer>,
}

/// Asks rustc until it refuses nothing any more.
fn judge(mut calls: Vec<Call>, rustc: &Rustc) -> Result<Judgement, Box<dyn Error>> {
    let mut refused = BTreeMap::new();
    loop {
        let questions = calls.iter().map(|call| Question {
            location: call.location.clone(),
            usage: Usage::Call(&call.proposal.binding),
        });
        let mut refusals = rustc.refusals(&questions.collect::<Vec<_>>())?;
        if refusals.is_empty() {
            break;
        }
        let mut left = Vec::new();
        for (position, mut call) in calls.into_iter().enumerate() {
            match refusals.remove(&position) {
                None => left.push(call),
                Some(refusal) if refusal.part == Part::Kind => {
                    call.proposal.binding.error = call.proposal.code_without_kind.take();
                    left.push(call);
                }
                Some(refusal) => {
                    let answer = || answer_to(refusal, call.proposal.has_chosen_types);
                    refused.entry(call.function).or_insert_with(answer);
                }
            }
        }
        calls = left;
    }
    for call in &calls {
        refused.remove(&call.function);
    }
    Ok(Judgement {
        accepted: calls,
        refused,
    })
}

fn answer_to(refusal: Refusal, has_chosen_types: bool) -> Answer {
    if refusal.part == Part::Error {
        not_yet(Missing::ErrorValues)
    } else if has_chosen_types {
        not_yet(Missing::FittingType)
    } else {
        Answer::Never(Never::Refused(refusal.reason))
    }
}

/// Offers each function under the paths where a script finds nothing else. Rust tells a function from
/// a module or a type of the same name, but a Luau table does not.
fn offer(crates: &Crates, found: &BTreeMap<Place, Found>, accepted: Vec<Call>) -> Vec<Item> {
    let types = found
        .iter()
        .filter(|&(&place, _)| namespaces(crates, place) == [Namespace::Types])
        .flat_map(|(&place, found)| {
            found
                .locations()
                .map(move |location| (location.path, place))
        });
    let functions = accepted
        .iter()
        .map(|call| (call.location.path.clone(), call.function));
    let mut items_at: HashMap<String, HashSet<Place>> = HashMap::new();
    for (path, place) in types.chain(functions) {
        items_at.entry(path).or_default().insert(place);
    }

    let mut calls_of: BTreeMap<Place, Vec<Call>> = BTreeMap::new();
    for call in accepted {
        calls_of.entry(call.function).or_default().push(call);
    }
    let functions = calls_of.into_iter().map(|(place, calls)| {
        let mut locations: Vec<Location> = calls.iter().map(|call| call.location.clone()).collect();
        locations.dedup();
        let is_shared = |location: &Location| items_at[&location.path].len() > 1;
        if locations.iter().all(is_shared) {
            return item(crates, place, locations, not_yet(Missing::SharedName));
        }
        locations.retain(|location| !is_shared(location));
        let calls = calls
            .into_iter()
            .filter(|call| call.location == locations[0]);
        let bindings = calls.map(|call| call.proposal.binding).collect();
        let answer = Answer::Offered(Offer::Function(bindings));
        item(crates, place, locations, answer)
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
