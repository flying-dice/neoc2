//! Finds out who chooses each type parameter of a function.

use std::collections::HashSet;

use rustdoc_types::{
    AssocItemConstraintKind, Function, GenericArgs, GenericBound, GenericParamDefKind, Generics,
    Type, WherePredicate,
};
use serde::Serialize;
use serde_json::Value;

use crate::types::is_callable;

/// What a type parameter that has a name can stand for.
pub enum Choice {
    /// What the caller passes is a function.
    Function,
    /// The arguments decide it, and the result does not have it: any type that fits its bounds and
    /// those of the others.
    Open,
    /// The result has it, with or without an argument that decides it, or an argument only fits
    /// together with it. So one type has to stand for everything that a script can have.
    AnyValue,
    /// No argument decides it, and the result does not have it. Only the caller can say, by naming
    /// a type.
    Named,
}

pub fn choices(function: &Function) -> Vec<(&str, Choice)> {
    let output = json(&function.sig.output);
    let bounds = bounds(&function.generics);
    let inferred = inferred(function, &bounds);
    let choose = |name: &str| {
        // As `T` in `R: RangeBounds<T>`.
        let is_loosely_tied = || {
            let mut bounds = bounds.iter().filter(|(of, _)| inferred.contains(of));
            bounds.any(|(_, bounds)| mentions(&json(bounds), name, &["qualified_path"]))
        };
        if is_callback(name, &bounds) {
            Choice::Function
        } else if mentions(&output, name, &[]) {
            Choice::AnyValue
        } else if inferred.contains(name) {
            Choice::Open
        } else if is_loosely_tied() {
            Choice::AnyValue
        } else {
            Choice::Named
        }
    };
    let parameters = function.generics.params.iter();
    parameters
        .filter(|parameter| {
            matches!(
                parameter.kind,
                GenericParamDefKind::Type {
                    is_synthetic: false,
                    ..
                }
            )
        })
        .map(|parameter| (parameter.name.as_str(), choose(&parameter.name)))
        .collect()
}

fn is_callback(parameter: &str, bounds: &[(&str, &[GenericBound])]) -> bool {
    bounds
        .iter()
        .any(|(name, bounds)| *name == parameter && is_callable(bounds))
}

/// The type parameters that the arguments decide, so that nobody has to name them: those of their
/// types, and those that a bound on such a type ties to it, as `T` in `I: Iterator<Item = T>`.
fn inferred<'a>(function: &'a Function, bounds: &[(&'a str, &[GenericBound])]) -> HashSet<&'a str> {
    // `T::Item` does not tell what `T` is, and neither does `impl Into<T>`.
    let not_deciding = ["qualified_path", "impl_trait"];
    let inputs = json(&function.sig.inputs);
    let mut inferred = HashSet::new();
    for parameter in &function.generics.params {
        // An `impl Trait` is a parameter too, and always the type of an argument.
        let is_synthetic = matches!(
            parameter.kind,
            GenericParamDefKind::Type {
                is_synthetic: true,
                ..
            }
        );
        if is_synthetic || mentions(&inputs, &parameter.name, &not_deciding) {
            inferred.insert(parameter.name.as_str());
        }
    }
    loop {
        let known = inferred.len();
        for (name, own) in bounds {
            if inferred.contains(name) {
                let tied = json(&own.iter().filter_map(tied_types).collect::<Vec<_>>());
                let names = bounds.iter().map(|&(name, _)| name);
                inferred.extend(names.filter(|name| mentions(&tied, name, &not_deciding)));
            }
        }
        if inferred.len() == known {
            return inferred;
        }
    }
}

/// What is said about each type parameter, where it is declared and after `where`.
fn bounds(generics: &Generics) -> Vec<(&str, &[GenericBound])> {
    let declared = generics
        .params
        .iter()
        .filter_map(|parameter| match &parameter.kind {
            GenericParamDefKind::Type { bounds, .. } => {
                Some((parameter.name.as_str(), &bounds[..]))
            }
            _ => None,
        });
    let after_where = generics
        .where_predicates
        .iter()
        .filter_map(|predicate| match predicate {
            WherePredicate::BoundPredicate {
                type_: Type::Generic(name),
                bounds,
                ..
            } => Some((name.as_str(), &bounds[..])),
            _ => None,
        });
    declared.chain(after_where).collect()
}

/// The part of a bound that has only one answer for each type.
fn tied_types(bound: &GenericBound) -> Option<Value> {
    let GenericBound::TraitBound { trait_, .. } = bound else {
        return None;
    };
    match trait_.args.as_deref()? {
        // Not `Item: Into<T>`, which many types can meet.
        GenericArgs::AngleBracketed { constraints, .. } => {
            let equalities =
                constraints
                    .iter()
                    .filter_map(|constraint| match &constraint.binding {
                        AssocItemConstraintKind::Equality(term) => Some(term),
                        AssocItemConstraintKind::Constraint(_) => None,
                    });
            Some(json(&equalities.collect::<Vec<_>>()))
        }
        function @ GenericArgs::Parenthesized { .. } => Some(json(function)),
        GenericArgs::ReturnTypeNotation => None,
    }
}

/// Whether a type parameter occurs anywhere in this part of rustdoc's JSON, other than `below`
/// these fields. Types can be nested in types, bounds and signatures in a dozen ways, but in JSON
/// all of them look alike.
fn mentions(json: &Value, parameter: &str, below: &[&str]) -> bool {
    match json {
        Value::Object(fields) => fields.iter().any(|(name, value)| {
            (name == "generic" && value == parameter)
                || !below.contains(&name.as_str()) && mentions(value, parameter, below)
        }),
        Value::Array(values) => values.iter().any(|value| mentions(value, parameter, below)),
        _ => false,
    }
}

pub fn json(part: &impl Serialize) -> Value {
    serde_json::to_value(part).expect("it was JSON before")
}
