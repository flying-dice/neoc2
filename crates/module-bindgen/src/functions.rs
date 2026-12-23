//! Decides whether a script can call a function, from its signature.

use std::collections::{BTreeSet, HashSet};

use rustdoc_types::{
    Function, GenericParamDef, GenericParamDefKind, Impl, ItemEnum, Type as SourceType,
    WherePredicate,
};
use serde_json::Value;

use crate::{
    choices::{Choice, choices},
    crates::{Crates, Place, json, processor_features},
    errors,
    plan::{Answer, Binding, ErrorCode, Gives, MOST_PARAMETERS, Missing, Never, Offer, Takes},
    public::Owner,
    types::{self, Meanings, Named, OwnValue, Type},
};

pub fn decide(crates: &Crates, place: Place, function: &Function, owner: Owner) -> Answer {
    if function.header.is_unsafe {
        return Answer::Never(Never::Unsafe);
    }
    if let Some(features) = processor_features(crates.item(place)) {
        return Answer::Never(Never::Processor { features });
    }
    if let Owner::Trait = owner {
        return Answer::NotYet(BTreeSet::from([Missing::Traits]));
    }

    let implementation = match owner {
        Owner::Implementation(place) => match &crates.item(place).inner {
            ItemEnum::Impl(implementation) => Some(implementation),
            _ => None,
        },
        _ => None,
    };
    let mut signature = Signature {
        crates,
        krate: place.krate,
        meanings: Meanings::default(),
        lasting: lasting_lifetimes(function, implementation),
        open: Vec::new(),
        never: None,
        missing: BTreeSet::new(),
    };
    if let Some(implementation) = implementation {
        signature.enter_implementation(implementation);
    }
    signature.read_type_parameters(function);
    let binding = signature.bind(function);

    if let Some(reason) = signature.never {
        return Answer::Never(reason);
    }
    match binding {
        Some(binding) if signature.missing.is_empty() => Answer::Offered(Offer::Function(binding)),
        _ => Answer::NotYet(signature.missing),
    }
}

/// What is known about a signature so far. The checks go on after the first reason, to find a
/// [`Never`] and everything that is missing.
struct Signature<'a> {
    crates: &'a Crates,
    krate: usize,
    meanings: Meanings,
    /// The lifetimes that last as long as the program.
    lasting: HashSet<String>,
    /// The type parameters that are [`Choice::Open`].
    open: Vec<&'a str>,
    never: Option<Never>,
    missing: BTreeSet<Missing>,
}

impl<'a> Signature<'a> {
    fn enter_implementation(&mut self, implementation: &Impl) {
        for parameter in &implementation.generics.params {
            if is_constant(parameter) {
                self.refuse(Never::NamesConstant);
            } else if let GenericParamDefKind::Type { .. } = parameter.kind {
                self.miss(Missing::AnyValue);
            }
        }
        let itself = self.read(&implementation.for_);
        // Another `impl` block, for another type of value, can have a function of the same name.
        if let Type::Named(named) = &itself
            && is_for_one_type(named)
        {
            self.miss(Missing::FixedGeneric);
        }
        self.meanings.types.insert("Self".to_owned(), itself);
    }

    fn read_type_parameters(&mut self, function: &'a Function) {
        if function.generics.params.iter().any(is_constant) {
            self.refuse(Never::NamesConstant);
        }
        for (name, choice) in choices(function) {
            match choice {
                Choice::Function => {
                    self.meanings.types.insert(name.to_owned(), Type::Function);
                }
                Choice::Open => self.open.push(name),
                Choice::AnyValue => self.miss(Missing::AnyValue),
                Choice::MustBeNamed => self.refuse(Never::NamesType),
            }
        }
    }

    fn bind(&mut self, function: &Function) -> Option<Binding> {
        if function.header.is_async {
            self.miss(Missing::Async);
        }
        if function.sig.is_c_variadic || function.sig.inputs.len() > MOST_PARAMETERS {
            self.miss(Missing::ManyParameters);
        }
        // Collected before `?`, so that every parameter is looked at.
        let parameters: Vec<Option<Takes>> = function
            .sig
            .inputs
            .iter()
            .map(|(_, source)| {
                let parameter = self.read(source);
                self.takes(&parameter)
            })
            .collect();
        let output = function.sig.output.as_ref().map(|source| self.read(source));
        let (result, error) = match output {
            None => (Some(Gives::Nothing), None),
            Some(Type::Named(named)) if matches!(OwnValue::of(&named), Some(OwnValue::Result)) => {
                self.gives_result(&named)
            }
            Some(result) => (self.gives(&result), None),
        };
        Some(Binding {
            parameters: parameters.into_iter().collect::<Option<_>>()?,
            result: result?,
            error,
        })
    }

    fn read(&self, source: &SourceType) -> Type {
        types::read(self.crates, self.krate, &self.meanings, source)
    }

    fn takes(&mut self, parameter: &Type) -> Option<Takes> {
        match parameter {
            Type::Primitive(name) if is_supported_number(name) => {
                return Some(Takes::Number(name.clone()));
            }
            Type::Parameter(name) if self.open.contains(&name.as_str()) => {
                return Some(Takes::Open(Some(name.clone())));
            }
            Type::Implementor => return Some(Takes::Open(None)),
            Type::Named(named) if named.is_text() => self.miss(Missing::OwnedText),
            Type::Reference { lifetime, .. } if parameter.is_borrowed_text() => {
                if lifetime
                    .as_deref()
                    .is_some_and(|name| self.lasting.contains(name))
                {
                    self.miss(Missing::LastingText);
                }
                return Some(Takes::Text(lifetime.clone()));
            }
            _ => self.miss_type(parameter),
        }
        None
    }

    fn gives(&mut self, result: &Type) -> Option<Gives> {
        match result {
            Type::Primitive(name) if is_supported_number(name) => {
                return Some(Gives::Number(name.clone()));
            }
            // A function that never returns gives nothing either.
            Type::Primitive(name) if name == "never" => return Some(Gives::Nothing),
            Type::Tuple(inner) if inner.is_empty() => return Some(Gives::Nothing),
            Type::Named(named) if named.is_text() => return Some(Gives::Text),
            Type::Reference { lifetime, .. } if result.is_borrowed_text() => {
                return Some(Gives::BorrowedText(lifetime.clone()));
            }
            _ => self.miss_type(result),
        }
        None
    }

    fn gives_result(&mut self, result: &Named) -> (Option<Gives>, Option<ErrorCode>) {
        let [value, error] = result.arguments.as_slice() else {
            self.miss(Missing::Description);
            return (None, None);
        };
        let Type::Named(error) = error else {
            self.miss(Missing::ErrorValues);
            self.miss_type(error);
            return (self.gives(value), None);
        };
        let code = errors::code(self.crates, error)
            .map_err(|missing| self.miss(missing))
            .ok();
        (self.gives(value), code)
    }

    /// Notes what neoc must learn for a type that it cannot take or give as it is.
    fn miss_type(&mut self, of: &Type) {
        match of {
            Type::Primitive(name) => match name.as_str() {
                "bool" => self.miss(Missing::Booleans),
                "char" => self.miss(Missing::Characters),
                "f16" | "f32" | "f128" => self.miss(Missing::OtherFloats),
                "i128" | "u128" => self.miss(Missing::WideIntegers),
                // A `str` is only here inside another type, and that type is what is missing.
                "str" => {}
                name if is_supported_number(name) => {}
                _ => self.miss(Missing::Objects),
            },
            Type::Named(named) => self.miss_named(named),
            // So is a type that the caller chooses.
            Type::Parameter(name) if self.open.contains(&name.as_str()) => {}
            Type::Parameter(_) => self.miss(Missing::AnyValue),
            Type::Reference { is_mutable, to, .. } => {
                if !of.is_borrowed_text() && (*is_mutable && !is_object(to) || is_plain(to)) {
                    self.miss(Missing::References);
                }
                self.miss_type(to);
            }
            Type::List(inner) => {
                self.miss(Missing::Lists);
                self.miss_type(inner);
            }
            Type::Tuple(inner) => {
                self.miss(Missing::Tuples);
                inner.iter().for_each(|inner| self.miss_type(inner));
            }
            Type::RawPointer => self.refuse(Never::RawPointer),
            Type::Function => self.miss(Missing::Functions),
            Type::Implementor | Type::TraitObject => self.miss(Missing::Traits),
            Type::Associated => self.miss(Missing::AssociatedTypes),
            Type::Undescribed => self.miss(Missing::Description),
            // A constant too: it is an argument of a generic type.
            Type::Constant => {}
        }
    }

    fn miss_named(&mut self, named: &Named) {
        match OwnValue::of(named) {
            // A `String` is only here inside another type, and that type is what is missing.
            Some(OwnValue::Text) => {}
            Some(OwnValue::Path) => self.miss(Missing::Paths),
            Some(OwnValue::Option) => self.miss_with_arguments(Missing::Optional, named),
            Some(OwnValue::Result) => self.miss_with_arguments(Missing::NestedResults, named),
            None => {
                self.miss(Missing::Objects);
                if is_for_one_type(named) {
                    self.miss(Missing::FixedGeneric);
                }
            }
        }
    }

    fn miss_with_arguments(&mut self, what: Missing, named: &Named) {
        self.miss(what);
        for argument in &named.arguments {
            self.miss_type(argument);
        }
    }

    fn miss(&mut self, what: Missing) {
        self.missing.insert(what);
    }

    fn refuse(&mut self, reason: Never) {
        self.never.get_or_insert(reason);
    }
}

/// `'static`, and the lifetime parameters that must last as long: `'a` in `'a: 'static`, and in
/// `&'a str: Into<&'static str>`.
fn lasting_lifetimes(function: &Function, implementation: Option<&Impl>) -> HashSet<String> {
    let mut generics = vec![&function.generics];
    generics.extend(implementation.map(|implementation| &implementation.generics));
    // What must last, if what comes after it does.
    let mut bounds: Vec<(Vec<String>, Vec<String>)> = Vec::new();
    for generics in generics {
        for parameter in &generics.params {
            if let GenericParamDefKind::Lifetime { outlives } = &parameter.kind {
                bounds.push((vec![parameter.name.clone()], outlives.clone()));
            }
        }
        for predicate in &generics.where_predicates {
            bounds.push(match predicate {
                WherePredicate::LifetimePredicate { lifetime, outlives } => {
                    (vec![lifetime.clone()], outlives.clone())
                }
                WherePredicate::BoundPredicate { type_, bounds, .. } => {
                    let is_itself = matches!(type_, SourceType::Generic(name) if name == "Self");
                    let of = match implementation {
                        Some(implementation) if is_itself => &implementation.for_,
                        _ => type_,
                    };
                    (lifetimes(&json(of)), lifetimes(&json(bounds)))
                }
                WherePredicate::EqPredicate { .. } => continue,
            });
        }
    }
    let mut lasting = HashSet::from(["'static".to_owned()]);
    loop {
        let known = lasting.len();
        for (lifetimes, outlived) in &bounds {
            if outlived.iter().any(|lifetime| lasting.contains(lifetime)) {
                lasting.extend(lifetimes.iter().cloned());
            }
        }
        if lasting.len() == known {
            return lasting;
        }
    }
}

/// The lifetimes that this part of rustdoc's JSON names, at any depth.
fn lifetimes(json: &Value) -> Vec<String> {
    match json {
        // Each `'_` is another one.
        Value::String(name) if name.starts_with('\'') && name != "'_" => vec![name.clone()],
        Value::Array(values) => values.iter().flat_map(lifetimes).collect(),
        Value::Object(fields) => fields.values().flat_map(lifetimes).collect(),
        _ => Vec::new(),
    }
}

fn is_constant(parameter: &GenericParamDef) -> bool {
    matches!(parameter.kind, GenericParamDefKind::Const { .. })
}

fn is_supported_number(primitive: &str) -> bool {
    matches!(
        primitive,
        "f64" | "i8" | "i16" | "i32" | "i64" | "isize" | "u8" | "u16" | "u32" | "u64" | "usize"
    )
}

/// Whether a generic type is used with a type that its caller does not choose.
fn is_for_one_type(named: &Named) -> bool {
    let is_open = |argument: &Type| matches!(argument, Type::Parameter(_) | Type::Function);
    !named.arguments.iter().all(is_open)
}

/// Whether Luau copies such a value, so that a reference to it needs a place of its own.
fn is_plain(of: &Type) -> bool {
    match of {
        Type::Primitive(name) => name != "str",
        Type::Named(named) => named.is_text(),
        Type::Parameter(_) | Type::Reference { .. } => true,
        _ => false,
    }
}

fn is_object(of: &Type) -> bool {
    match of {
        Type::Named(named) => OwnValue::of(named).is_none(),
        Type::TraitObject => true,
        _ => false,
    }
}
