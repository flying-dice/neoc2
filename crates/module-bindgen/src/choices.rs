//! Finds out who chooses each type parameter of a function.

use std::collections::HashSet;

use rustdoc_types::{
    AssocItemConstraintKind, Function, GenericArgs, GenericBound, GenericParamDefKind, Generics,
    Type as SourceType, WherePredicate,
};
use serde_json::Value;

use crate::{crates::json, types::is_callable};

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
    MustBeNamed,
}

pub fn choices(function: &Function) -> Vec<(&str, Choice)> {
    let output = json(&function.sig.output);
    let bounds = bounds(&function.generics);
    let inferred = inferred(function, &bounds);
    let choose = |name: &str| {
        // As `T` in `R: RangeBounds<T>`. In `f64: From<T>`, nothing that is passed limits `T`.
        let is_loosely_tied = || {
            let is_passed = |of| inferred.iter().any(|known| mentions(of, known, &[]));
            bounds.iter().any(|(of, own)| {
                is_passed(of)
                    && is_decided(of, function, &inferred)
                    && mentions(&json(own), name, &["qualified_path"])
            })
        };
        if inferred.contains(name) && is_callback(name, &bounds) {
            Choice::Function
        } else if mentions(&output, name, &[]) {
            Choice::AnyValue
        } else if inferred.contains(name) {
            Choice::Open
        } else if is_loosely_tied() {
            Choice::AnyValue
        } else {
            Choice::MustBeNamed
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

/// Types, each with its bounds. The type is kept as JSON, to search it for parameters: it is one, as
/// `I`, or made of some, as `I::Item`.
type Bounds<'a> = [(Value, &'a [GenericBound])];

fn is_callback(parameter: &str, bounds: &Bounds) -> bool {
    bounds
        .iter()
        .any(|(of, own)| of["generic"] == parameter && is_callable(own))
}

/// The type parameters that the arguments decide, so that nobody has to name them: those of their
/// types, and those that a bound on such a type ties to it, as `T` in `I: Iterator<Item = T>`.
fn inferred<'a>(function: &'a Function, bounds: &Bounds) -> HashSet<&'a str> {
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
        for (of, own) in bounds {
            if is_decided(of, function, &inferred) {
                let tied = Value::Array(own.iter().flat_map(tied_types).collect());
                let names = parameter_names(function);
                inferred.extend(names.filter(|name| mentions(&tied, name, &not_deciding)));
            }
        }
        if inferred.len() == known {
            return inferred;
        }
    }
}

/// Whether nobody has to name this type, because every parameter of the function in it is inferred.
/// Any other parameter belongs to what the function is in, and has its type before the call.
fn is_decided(of: &Value, function: &Function, inferred: &HashSet<&str>) -> bool {
    parameter_names(function).all(|name| inferred.contains(name) || !mentions(of, name, &[]))
}

fn parameter_names(function: &Function) -> impl Iterator<Item = &str> {
    let parameters = function.generics.params.iter();
    parameters.map(|parameter| parameter.name.as_str())
}

/// What is said about types, where a parameter is declared and after `where`.
fn bounds(generics: &Generics) -> Vec<(Value, &[GenericBound])> {
    let declared = generics
        .params
        .iter()
        .filter_map(|parameter| match &parameter.kind {
            GenericParamDefKind::Type { bounds, .. } => Some((
                json(&SourceType::Generic(parameter.name.clone())),
                &bounds[..],
            )),
            _ => None,
        });
    let after_where = generics
        .where_predicates
        .iter()
        .filter_map(|predicate| match predicate {
            WherePredicate::BoundPredicate { type_, bounds, .. } => {
                Some((json(type_), &bounds[..]))
            }
            _ => None,
        });
    declared.chain(after_where).collect()
}

/// The parts of a bound that have only one answer for each type. Not `T` in `Into<T>`, which one type
/// can meet for many.
fn tied_types(bound: &GenericBound) -> Vec<Value> {
    let GenericBound::TraitBound { trait_, .. } = bound else {
        return Vec::new();
    };
    match trait_.args.as_deref() {
        Some(GenericArgs::AngleBracketed { constraints, .. }) => {
            let tied = constraints
                .iter()
                .map(|constraint| match &constraint.binding {
                    AssocItemConstraintKind::Equality(term) => vec![json(term)],
                    AssocItemConstraintKind::Constraint(bounds) => {
                        bounds.iter().flat_map(tied_types).collect()
                    }
                });
            tied.flatten().collect()
        }
        Some(function @ GenericArgs::Parenthesized { .. }) => vec![json(function)],
        Some(GenericArgs::ReturnTypeNotation) | None => Vec::new(),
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
