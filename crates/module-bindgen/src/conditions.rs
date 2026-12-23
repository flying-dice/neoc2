//! What a function demands besides the types of its arguments.

use std::collections::{HashMap, HashSet};

use rustdoc_types::{Function, GenericBound, GenericParamDefKind, Generics, Impl, WherePredicate};
use serde_json::Value;

use crate::json::{has_field, meaning_of_self, to_json, with_meanings};

pub struct Conditions {
    /// `'static`, and the lifetime parameters that must last as long, as `'a` in `'a: 'static` and in
    /// `&'a str: 'static`.
    pub lasting: HashSet<String>,
    /// Whether one is on a type that nobody chooses, but only a call shows if it holds. rustc checks
    /// `String: Copy` where the function is written, but not `for<'a> String: Copy` or `&'a str: Copy`.
    pub is_uncertain: bool,
}

pub fn conditions(function: &Function, implementation: Option<&Impl>) -> Conditions {
    let itself = meaning_of_self(implementation);
    let mut generics = vec![&function.generics];
    generics.extend(implementation.map(|block| &block.generics));

    let demands: Vec<Demand> = generics
        .iter()
        .flat_map(|generics| demands(generics, &itself))
        .collect();
    let mut predicates = generics
        .iter()
        .flat_map(|generics| &generics.where_predicates);
    Conditions {
        lasting: lasting(&demands),
        is_uncertain: predicates.any(|predicate| is_uncertain(predicate, &itself)),
    }
}

/// That some lifetimes last at least as long as others.
struct Demand {
    lifetimes: Vec<String>,
    others: Vec<String>,
}

fn demands(generics: &Generics, itself: &HashMap<String, Value>) -> Vec<Demand> {
    let declared = generics.params.iter();
    let declared = declared.filter_map(|parameter| match &parameter.kind {
        GenericParamDefKind::Lifetime { outlives } => Some(Demand {
            lifetimes: vec![parameter.name.clone()],
            others: outlives.clone(),
        }),
        _ => None,
    });
    let after_where = generics.where_predicates.iter();
    let after_where = after_where.filter_map(|predicate| match predicate {
        WherePredicate::LifetimePredicate { lifetime, outlives } => Some(Demand {
            lifetimes: vec![lifetime.clone()],
            others: outlives.clone(),
        }),
        WherePredicate::BoundPredicate { type_, bounds, .. } => {
            let others = bounds.iter().filter_map(|bound| match bound {
                GenericBound::Outlives(lifetime) => Some(lifetime.clone()),
                _ => None,
            });
            Some(Demand {
                lifetimes: lifetimes(&with_meanings(to_json(type_), itself)),
                others: others.collect(),
            })
        }
        WherePredicate::EqPredicate { .. } => None,
    });
    declared.chain(after_where).collect()
}

fn is_uncertain(predicate: &WherePredicate, itself: &HashMap<String, Value>) -> bool {
    let WherePredicate::BoundPredicate { bounds, .. } = predicate else {
        return false;
    };
    let mut bounds = bounds.iter();
    let is_about_a_trait = bounds.any(|bound| matches!(bound, GenericBound::TraitBound { .. }));
    let predicate = with_meanings(to_json(predicate), itself);
    let has_parameter = has_field(&predicate, &[], &|name, _| name == "generic");
    is_about_a_trait && !has_parameter && has_unknown_lifetime(&predicate)
}

fn lasting(demands: &[Demand]) -> HashSet<String> {
    let mut lasting = HashSet::from(["'static".to_owned()]);
    loop {
        let known = lasting.len();
        for Demand { lifetimes, others } in demands {
            if others.iter().any(|lifetime| lasting.contains(lifetime)) {
                lasting.extend(lifetimes.iter().cloned());
            }
        }
        if lasting.len() == known {
            return lasting;
        }
    }
}

/// Whether there is a lifetime other than `'static`, written or not.
fn has_unknown_lifetime(json: &Value) -> bool {
    let is_left_out =
        |name: &str, value: &Value| name == "borrowed_ref" && value["lifetime"].is_null();
    let is_unknown = |lifetime: &String| lifetime != "'static";
    has_field(json, &[], &is_left_out) || lifetimes(json).iter().any(is_unknown)
}

/// The lifetimes that are written anywhere in this JSON.
fn lifetimes(json: &Value) -> Vec<String> {
    match json {
        Value::String(name) if name.starts_with('\'') => vec![name.clone()],
        Value::Array(values) => values.iter().flat_map(lifetimes).collect(),
        Value::Object(fields) => fields.values().flat_map(lifetimes).collect(),
        _ => Vec::new(),
    }
}
