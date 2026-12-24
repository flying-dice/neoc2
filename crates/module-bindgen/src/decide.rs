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
    modules::{Namespace, namespace},
    plan::{Answer, Binding, ErrorCode, Item, Location, Missing, Never, Offer, Plan},
    public::{Found, public_items},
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
            Proposed::Answer(answer) => {
                let answers = found.locations().map(|location| (location, answer.clone()));
                items.extend(group(crates, place, answers));
            }
            Proposed::Calls(proposal) => {
                for location in found.locations() {
                    calls.extend(proposal.bindings.iter().map(|binding| Call {
                        function: place,
                        location: location.clone(),
                        binding: binding.clone(),
                        otherwise: proposal.otherwise.clone(),
                    }));
                }
            }
        }
    }
    let judged = judge(&rustc, calls)?;
    items.extend(answer_functions(crates, &found, &judged));

    // The kind tells a module from a macro of the same name.
    items.sort_by(|a, b| (&a.location.path, a.kind as u8).cmp(&(&b.location.path, b.kind as u8)));
    offer_types_with_functions(&mut items);
    Ok(Plan {
        crate_name: crates.name().to_owned(),
        items,
    })
}

/// One item for all paths that have the same answer. The best path comes first.
fn group(
    crates: &Crates,
    place: Place,
    answers: impl Iterator<Item = (Location, Answer)>,
) -> Vec<Item> {
    let mut items: Vec<Item> = Vec::new();
    for (location, answer) in answers {
        match items.iter_mut().find(|item| item.answer == answer) {
            Some(item) => item.also.push(location),
            None => items.push(Item {
                location,
                also: Vec::new(),
                kind: crates.item(place).inner.item_kind(),
                answer,
            }),
        }
    }
    items
}

/// What the rules say about an item.
enum Proposed {
    Answer(Answer),
    /// rustc has to say which of them work.
    Calls(Proposal),
}

fn propose(crates: &Crates, place: Place, found: &Found) -> Proposed {
    let route = found.best_route();
    if let Some(feature) = &route.unstable {
        let feature = feature.clone();
        return Proposed::Answer(Answer::Never(Never::Unstable { feature }));
    }
    match &route.refused {
        None => apply_rules(crates, place, found),
        Some(refusal) if refusal.is_missing => {
            Proposed::Answer(not_compiled(apply_rules(crates, place, found)))
        }
        Some(refusal) => Proposed::Answer(Answer::Never(Never::Refused(refusal.reason.clone()))),
    }
}

/// The answer to an item that the compiled crate does not have, from what it would be otherwise.
fn not_compiled(proposed: Proposed) -> Answer {
    match proposed {
        Proposed::Answer(Answer::NotYet(mut missing)) => {
            missing.insert(Missing::NotCompiled);
            Answer::NotYet(missing)
        }
        Proposed::Answer(Answer::Never(reason)) => Answer::Never(reason),
        Proposed::Answer(Answer::Offered(_)) | Proposed::Calls(_) => not_yet(Missing::NotCompiled),
    }
}

fn apply_rules(crates: &Crates, place: Place, found: &Found) -> Proposed {
    let answer = match &crates.item(place).inner {
        ItemEnum::Function(function) => {
            match functions::propose(crates, place, function, found.owner) {
                Err(answer) => answer,
                Ok(proposal) => return Proposed::Calls(proposal),
            }
        }
        ItemEnum::Module(module) if module.is_stripped => not_yet(Missing::Description),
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
        ItemEnum::Use(_) if namespace(crates, place) == Namespace::Macros => {
            Answer::Never(Never::Macro)
        }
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
    binding: Binding,
    /// See [`Proposal::otherwise`].
    otherwise: Option<Answer>,
}

/// What came of the calls of a function under one of its paths. There is one for each choice of types.
#[derive(Default)]
struct Judged {
    accepted: Vec<Binding>,
    /// What each refused call would mean, if there were no other choice.
    refused: Vec<Answer>,
}

/// Asks rustc about the calls. The keys are the functions and their paths.
fn judge(
    rustc: &Rustc,
    calls: Vec<Call>,
) -> Result<HashMap<(Place, String), Judged>, Box<dyn Error>> {
    let mut judged: HashMap<_, Judged> = HashMap::new();
    let question = |call: &Call| Question::call(&call.location, &call.binding);
    let accepted = rustc.settle(calls, question, |mut call, refusal| {
        if refusal.part == Part::Kind
            && let Some(ErrorCode::Kind { otherwise }) = call.binding.error.take()
        {
            call.binding.error = Some(ErrorCode::Fixed(otherwise));
            return Some(call);
        }
        let judged = judged.entry((call.function, call.location.path));
        let answer = answer_to(refusal, call.otherwise);
        judged.or_default().refused.push(answer);
        None
    })?;
    for call in accepted {
        let judged = judged.entry((call.function, call.location.path));
        judged.or_default().accepted.push(call.binding);
    }
    Ok(judged)
}

/// The answers to the functions that rustc has judged. A function is offered where a script finds nothing
/// else: Rust tells it from a module or a type of the same name, but a Luau table does not.
fn answer_functions(
    crates: &Crates,
    found: &BTreeMap<Place, Found>,
    judged: &HashMap<(Place, String), Judged>,
) -> Vec<Item> {
    let items_at = items_by_path(crates, found, judged);
    let mut items = Vec::new();
    for (&place, found) in found {
        let answers = found.locations().filter_map(|location| {
            let judged = judged.get(&(place, location.path.clone()))?;
            let answer = if judged.accepted.is_empty() {
                without_call(&judged.refused)
            } else if items_at[&location.path] > 1 {
                not_yet(Missing::SharedName)
            } else {
                Answer::Offered(Offer::Function(judged.accepted.clone()))
            };
            Some((location, answer))
        });
        items.extend(group(crates, place, answers));
    }
    items
}

/// How many items a script would find under each path: modules, types, and what rustc accepts of the
/// functions.
fn items_by_path(
    crates: &Crates,
    found: &BTreeMap<Place, Found>,
    judged: &HashMap<(Place, String), Judged>,
) -> HashMap<String, usize> {
    let mut items: HashMap<String, usize> = HashMap::new();
    for (&place, found) in found {
        if namespace(crates, place) == Namespace::Types {
            for location in found.locations() {
                *items.entry(location.path).or_default() += 1;
            }
        }
    }
    for ((_, path), judged) in judged {
        if !judged.accepted.is_empty() {
            *items.entry(path.clone()).or_default() += 1;
        }
    }
    items
}

/// The answer to a function, if rustc refuses the only call. `otherwise` is that of the rules.
fn answer_to(refusal: Refusal, otherwise: Option<Answer>) -> Answer {
    if refusal.is_missing {
        not_yet(Missing::NotCompiled)
    } else if refusal.part == Part::Error {
        not_yet(Missing::ErrorValues)
    } else {
        otherwise.unwrap_or(Answer::Never(Never::Refused(refusal.reason)))
    }
}

/// The answer to a function of which rustc refuses the call with every choice of types.
fn without_call(refused: &[Answer]) -> Answer {
    if let [only] = refused {
        return only.clone();
    }
    let mut not_yet_offered = refused
        .iter()
        .filter(|answer| matches!(answer, Answer::NotYet(_)));
    // Whatever rustc says about two types, it can still accept another one.
    not_yet_offered
        .next()
        .cloned()
        .unwrap_or_else(|| not_yet(Missing::FittingType))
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
