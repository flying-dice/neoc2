//! Finds out who chooses each type parameter of a function, and each constant.

use std::collections::{HashMap, HashSet};

use rustdoc_types::{
    AssocItemConstraintKind, Function, GenericArgs, GenericBound, GenericParamDef,
    GenericParamDefKind, Impl, Type as SourceType, WherePredicate,
};
use serde::Serialize;
use serde_json::Value;

use crate::{
    crates::Crates,
    json::{has_field, meaning_of_self, to_json, with_meanings, without_aliases},
    types::is_callable,
};

/// What a type parameter that has a name, or a constant, can stand for.
pub enum Choice {
    /// What the caller passes is a function.
    Function,
    /// The arguments decide it, and the result does not have it: any type that fits its bounds and
    /// those of the others.
    Open,
    /// The result has it, with or without an argument that decides it, or an argument only fits
    /// together with it. So one type has to stand for everything that a script can have.
    AnyValue,
    /// Nothing in a call decides it. Only the caller can say, by naming a type.
    TypeMustBeNamed,
    /// An argument has it as a part of its type, as `N` in `Grid<N>`.
    KnownConstant,
    /// Nothing in a call decides it, or it is the length of a list, as in `[u8; N]`. A list of Luau
    /// has none before the call.
    ConstantMustBeNamed,
}

pub fn choices<'a>(
    crates: &'a Crates,
    krate: usize,
    function: &'a Function,
    implementation: Option<&'a Impl>,
) -> Vec<(&'a str, Choice)> {
    let context = GenericContext {
        crates,
        krate,
        itself: meaning_of_self(implementation),
        parameters: parameters(function, implementation),
        bounds: bounds(function),
    };
    let inputs = context.read(&function.sig.inputs);
    let output = context.read(&function.sig.output);

    let by_arguments = context.decided(|parameter| {
        is_synthetic(parameter) || mentions(&inputs, name_of(parameter), NOT_DECIDING)
    });
    // What the caller does with the result can tell its type too.
    let by_call = context.decided(|parameter| {
        by_arguments.contains(name_of(parameter))
            || mentions(&output, name_of(parameter), &["qualified_path"])
    });
    let choose = |parameter| {
        let name = name_of(parameter);
        let is_passed = by_arguments.contains(name);
        if is_constant(parameter) {
            if is_passed {
                Choice::KnownConstant
            } else {
                Choice::ConstantMustBeNamed
            }
        } else if is_passed && context.is_callback(name) {
            Choice::Function
        } else if is_passed && !mentions(&output, name, &[]) {
            Choice::Open
        } else if by_call.contains(name) || context.is_loosely_tied(name, &by_call) {
            Choice::AnyValue
        } else {
            Choice::TypeMustBeNamed
        }
    };
    let parameters = context.parameters.iter();
    parameters
        .filter(|parameter| !is_synthetic(parameter) && !is_lifetime(parameter))
        .map(|parameter| (name_of(parameter), choose(parameter)))
        .collect()
}

/// `T::Item` does not tell what `T` is, and neither does `impl Into<T>`.
const NOT_DECIDING: &[&str] = &["qualified_path", "impl_trait"];

/// What the signature of a function says about its parameters.
struct GenericContext<'a> {
    crates: &'a Crates,
    krate: usize,
    /// What `Self` means.
    itself: HashMap<String, Value>,
    parameters: Vec<&'a GenericParamDef>,
    /// What is said about types, where a parameter is declared and after `where`. The type is one, as
    /// `I`, or made of some, as `I::Item`.
    bounds: Vec<(SourceType, &'a [GenericBound])>,
}

impl GenericContext<'_> {
    /// As JSON, with what they stand for in the place of `Self` and aliases.
    fn read(&self, part: &impl Serialize) -> Value {
        let part = with_meanings(to_json(part), &self.itself);
        without_aliases(self.crates, self.krate, part)
    }

    fn is_callback(&self, name: &str) -> bool {
        let mut bounds = self.bounds.iter();
        bounds.any(|(of, own)| {
            matches!(of, SourceType::Generic(other) if other == name) && is_callable(own)
        })
    }

    /// The parameters that nobody has to name: those that are known `at_first`, and those that a bound
    /// ties to them, as `T` in `I: Iterator<Item = T>`.
    fn decided(&self, at_first: impl Fn(&GenericParamDef) -> bool) -> HashSet<&str> {
        let mut decided: HashSet<&str> = self.names(at_first).collect();
        loop {
            let known = decided.len();
            for (of, own) in &self.bounds {
                if self.is_decided(&self.read(of), &decided) {
                    let tied = own
                        .iter()
                        .flat_map(|bound| self.tied_types(bound, &decided));
                    let tied = Value::Array(tied.collect());
                    let is_tied = |parameter: &_| mentions(&tied, name_of(parameter), NOT_DECIDING);
                    decided.extend(self.names(is_tied));
                }
            }
            if decided.len() == known {
                return decided;
            }
        }
    }

    fn names(&self, is_it: impl Fn(&GenericParamDef) -> bool) -> impl Iterator<Item = &str> {
        let parameters = self.parameters.iter();
        parameters
            .filter(move |parameter| is_it(parameter))
            .map(|parameter| name_of(parameter))
    }

    /// Whether nobody has to name this type, because every parameter of the function in it is decided.
    /// Any other parameter belongs to what the function is in, and has its type before the call.
    fn is_decided(&self, of: &Value, decided: &HashSet<&str>) -> bool {
        self.names(|_| true)
            .all(|name| decided.contains(name) || !mentions(of, name, &[]))
    }

    /// The parts of a bound that have only one answer for each type. Not `T` in `Into<T>`, which one
    /// type can meet for many. So `U` in `Mul<U, Output = U>` is only tied once `Mul<U>` is decided.
    fn tied_types(&self, bound: &GenericBound, decided: &HashSet<&str>) -> Vec<Value> {
        let GenericBound::TraitBound { trait_, .. } = bound else {
            return Vec::new();
        };
        match trait_.args.as_deref() {
            Some(GenericArgs::AngleBracketed { args, constraints })
                if self.is_decided(&self.read(args), decided) =>
            {
                let constraints = constraints
                    .iter()
                    .filter(|constraint| self.is_decided(&self.read(&constraint.args), decided));
                let tied = constraints.map(|constraint| match &constraint.binding {
                    AssocItemConstraintKind::Equality(term) => vec![self.read(term)],
                    AssocItemConstraintKind::Constraint(bounds) => {
                        let bounds = bounds.iter();
                        bounds
                            .flat_map(|bound| self.tied_types(bound, decided))
                            .collect()
                    }
                });
                tied.flatten().collect()
            }
            Some(function @ GenericArgs::Parenthesized { .. }) => vec![self.read(function)],
            _ => Vec::new(),
        }
    }

    /// As `T` in `R: RangeBounds<T>`. In `f64: From<T>`, nothing in the call limits `T`.
    fn is_loosely_tied(&self, name: &str, decided: &HashSet<&str>) -> bool {
        self.bounds.iter().any(|(of, own)| {
            let of = self.read(of);
            decided.iter().any(|known| mentions(&of, known, &[]))
                && self.is_decided(&of, decided)
                && mentions(&self.read(own), name, &["qualified_path"])
        })
    }
}

/// Those of the function, and the constants of the `impl` block that it is in.
fn parameters<'a>(
    function: &'a Function,
    implementation: Option<&'a Impl>,
) -> Vec<&'a GenericParamDef> {
    let around = implementation.map_or(&[][..], |block| &block.generics.params);
    let constants = around.iter().filter(|parameter| is_constant(parameter));
    constants.chain(&function.generics.params).collect()
}

fn bounds(function: &Function) -> Vec<(SourceType, &[GenericBound])> {
    let declared = function.generics.params.iter();
    let declared = declared.filter_map(|parameter| match &parameter.kind {
        GenericParamDefKind::Type { bounds, .. } => {
            Some((SourceType::Generic(parameter.name.clone()), &bounds[..]))
        }
        _ => None,
    });
    let after_where = function.generics.where_predicates.iter();
    let after_where = after_where.filter_map(|predicate| match predicate {
        WherePredicate::BoundPredicate { type_, bounds, .. } => Some((type_.clone(), &bounds[..])),
        _ => None,
    });
    declared.chain(after_where).collect()
}

fn name_of(parameter: &GenericParamDef) -> &str {
    &parameter.name
}

/// An `impl Trait` is a parameter too, and always the type of an argument.
fn is_synthetic(parameter: &GenericParamDef) -> bool {
    matches!(
        parameter.kind,
        GenericParamDefKind::Type {
            is_synthetic: true,
            ..
        }
    )
}

fn is_constant(parameter: &GenericParamDef) -> bool {
    matches!(parameter.kind, GenericParamDefKind::Const { .. })
}

fn is_lifetime(parameter: &GenericParamDef) -> bool {
    matches!(parameter.kind, GenericParamDefKind::Lifetime { .. })
}

/// Whether a type parameter or a constant is anywhere in this JSON, other than `below` these fields.
fn mentions(json: &Value, parameter: &str, below: &[&str]) -> bool {
    has_field(json, below, &|name, value| match name {
        "generic" => value == parameter,
        "const" => value["expr"] == parameter,
        _ => false,
    })
}
