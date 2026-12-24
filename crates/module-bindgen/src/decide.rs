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
    functions::{self, Attempt, Proposal},
    judge::{Cause, Part, Question, Rustc},
    modules::{Namespace, namespace},
    plan::{Answer, Binding, ErrorCode, Item, Location, Missing, Never, Offer, Plan},
    public::{Found, public_items},
    route::{Obstacle, Route},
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
        let is_refused = found.best_route().obstacle() >= Obstacle::Unstable;
        let answer = match propose(crates, place) {
            Proposal::Decided(answer) => answer,
            // There is no call to judge, and `answer_on` adds what is wrong with the way.
            Proposal::NeedsCheck(attempts) if is_refused => {
                Answer::NotYet(attempts[0].missing.clone())
            }
            Proposal::NeedsCheck(attempts) => {
                for location in found.locations() {
                    calls.extend(attempts.iter().map(|attempt| Call {
                        function: place,
                        location: location.clone(),
                        attempt: attempt.clone(),
                    }));
                }
                continue;
            }
        };
        let ways = found.best_routes();
        let answers = ways.map(|way| (way.location(), answer_on(way, answer.clone())));
        items.extend(group(crates, place, answers));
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

fn propose(crates: &Crates, place: Place) -> Proposal {
    Proposal::Decided(match &crates.item(place).inner {
        ItemEnum::Function(function) => return functions::propose(crates, place, function),
        ItemEnum::Module(module) if module.is_stripped => not_yet(Missing::Description),
        ItemEnum::Module(_) | ItemEnum::Primitive(_) => Answer::Offered(Offer::Table),
        ItemEnum::Macro(_) | ItemEnum::ProcMacro(_) => Answer::Never(Never::Macro),
        ItemEnum::Static(item) if item.is_mutable || item.is_unsafe => Answer::Never(Never::Unsafe),
        ItemEnum::Constant { .. } | ItemEnum::AssocConst { .. } | ItemEnum::Static(_) => {
            not_yet(Missing::Constants)
        }
        // The search finds no `Impl`, which has no name.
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
    })
}

/// The answer to an item on one way to it, from what it would be on a free one.
fn answer_on(way: &Route, answer: Answer) -> Answer {
    if let Some(feature) = &way.unstable {
        let feature = feature.clone();
        return Answer::Never(Never::Unstable { feature });
    }
    match (&way.refused, answer) {
        (Some(Cause::Path(reason)), _) => Answer::Never(reason.clone()),
        (Some(Cause::NotFound), Answer::Offered(_)) => not_yet(Missing::NotCompiled),
        (Some(Cause::NotFound), Answer::NotYet(mut missing)) => {
            missing.insert(Missing::NotCompiled);
            Answer::NotYet(missing)
        }
        (_, answer) => answer,
    }
}

fn not_yet(missing: Missing) -> Answer {
    Answer::NotYet(BTreeSet::from([missing]))
}

/// A function on one of the ways to it, with one choice of types.
struct Call {
    function: Place,
    location: Location,
    attempt: Attempt,
}

/// What rustc says about a function under one of its paths: all choices of types together.
#[derive(Default)]
struct Judged {
    accepted: Vec<Binding>,
    /// What each other call would mean, if there were no other choice. Those of which rustc knows the types
    /// come first.
    others: Vec<Answer>,
}

/// By the function, and its path.
type JudgedCalls = HashMap<(Place, String), Judged>;

fn judge(rustc: &Rustc, calls: Vec<Call>) -> Result<JudgedCalls, Box<dyn Error>> {
    let mut judged = JudgedCalls::new();
    let question = |call: &Call| Question::call(&call.location, &call.attempt);
    let accepted = rustc.settle(calls, question, |mut call, refusal| {
        // Perhaps only the use of `kind()` is wrong.
        if let Some(ErrorCode::Kind { otherwise }) = call.attempt.error.take() {
            call.attempt.error = Some(ErrorCode::Fixed(otherwise));
            return Some(call);
        }
        let judged = judged.entry((call.function, call.location.path));
        let others = &mut judged.or_default().others;
        let mut missing = call.attempt.missing;
        match refusal.part {
            Part::Error => {
                missing.insert(Missing::ErrorValues);
                others.insert(0, Answer::NotYet(missing));
            }
            Part::Itself if missing.is_empty() => {
                others.push(Answer::Never(Never::Refused(refusal.message)));
            }
            Part::Itself => others.push(Answer::NotYet(missing)),
        }
        None
    })?;
    for call in accepted {
        let judged = judged.entry((call.function, call.location.path));
        let judged = judged.or_default();
        match call.attempt.into_binding() {
            Ok(binding) => judged.accepted.push(binding),
            Err(missing) => judged.others.insert(0, Answer::NotYet(missing)),
        }
    }
    Ok(judged)
}

/// The answers to the functions that rustc has judged. A function is offered where a script finds nothing
/// else: Rust tells it from a module or a type of the same name, but a Luau table does not.
fn answer_functions(
    crates: &Crates,
    found: &BTreeMap<Place, Found>,
    judged: &JudgedCalls,
) -> Vec<Item> {
    let items_at = items_by_path(crates, found, judged);
    let mut items = Vec::new();
    for (&place, found) in found {
        let answers = found.locations().filter_map(|location| {
            let judged = judged.get(&(place, location.path.clone()))?;
            let answer = if judged.accepted.is_empty() {
                why_not_offered(&judged.others)
            } else if items_at[&location.path] > 1 {
                // `items_by_path` has counted this function too.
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

/// How many items a script would find under each path: modules, types, what could be one, and what rustc
/// accepts of the functions.
fn items_by_path(
    crates: &Crates,
    found: &BTreeMap<Place, Found>,
    judged: &JudgedCalls,
) -> HashMap<String, usize> {
    let mut items: HashMap<String, usize> = HashMap::new();
    for (&place, found) in found {
        if let Namespace::Types | Namespace::Unknown = namespace(crates, place) {
            let ways = found.best_routes();
            for way in ways.filter(|way| way.obstacle() == Obstacle::None) {
                *items.entry(way.location().path).or_default() += 1;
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

/// The answer to a function that neoc can call with no choice of types.
fn why_not_offered(others: &[Answer]) -> Answer {
    if let [only] = others {
        return only.clone();
    }
    // Whatever rustc says about two types, it can still accept another one.
    let is_not_yet = |answer: &&Answer| matches!(answer, Answer::NotYet(_));
    let known = others.iter().find(is_not_yet).cloned();
    known.unwrap_or_else(|| not_yet(Missing::FittingType))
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
