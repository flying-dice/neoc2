//! Decides whether a script can call a function, from its signature.

use std::collections::{BTreeSet, HashSet};

use rustdoc_types::{
    Attribute, Function, GenericParamDef, GenericParamDefKind, Generics, Item, ItemEnum,
    Type as Source, WherePredicate,
};

use crate::{
    choices::{Choice, choices},
    crates::{Crates, Place},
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

    let mut signature = Signature {
        crates,
        krate: place.krate,
        meanings: Meanings::default(),
        lasting: HashSet::new(),
        open: Vec::new(),
        never: None,
        missing: BTreeSet::new(),
    };
    let mut generics = vec![&function.generics];
    if let Owner::Implementation(implementation) = owner
        && let ItemEnum::Impl(implementation) = &crates.item(implementation).inner
    {
        generics.push(&implementation.generics);
        signature.enter_implementation(implementation);
    }
    signature.lasting = lasting_lifetimes(&generics);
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

fn processor_features(item: &Item) -> Option<Vec<String>> {
    item.attrs.iter().find_map(|attribute| match attribute {
        Attribute::TargetFeature { enable } => Some(enable.clone()),
        _ => None,
    })
}

/// What is known about a signature so far. The checks go on after the first reason, to find one
/// that is for ever, and everything that is missing.
struct Signature<'a> {
    crates: &'a Crates,
    krate: usize,
    meanings: Meanings,
    /// The lifetimes that last as long as the program.
    lasting: HashSet<&'a str>,
    /// The type parameters that rustc can choose a type for.
    open: Vec<&'a str>,
    never: Option<Never>,
    missing: BTreeSet<Missing>,
}

impl<'a> Signature<'a> {
    fn enter_implementation(&mut self, implementation: &rustdoc_types::Impl) {
        for parameter in &implementation.generics.params {
            if is_constant(parameter) {
                self.refuse(Never::NamesConstant);
            } else if let GenericParamDefKind::Type { .. } = parameter.kind {
                self.miss(Missing::AnyValue);
            }
        }
        let itself = self.read(&implementation.for_);
        // Another one for another type can have a function of the same name.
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
                Choice::Named => self.refuse(Never::NamesType),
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
        let (result, error) = match &function.sig.output {
            None => (Some(Gives::Nothing), None),
            Some(source) => match self.read(source) {
                Type::Named(named) if matches!(OwnValue::of(&named), Some(OwnValue::Result)) => {
                    self.gives_result(&named)
                }
                result => (self.gives(&result), None),
            },
        };
        Some(Binding {
            parameters: parameters.into_iter().collect::<Option<_>>()?,
            result: result?,
            error,
        })
    }

    fn read(&self, source: &Source) -> Type {
        types::read(self.crates, self.krate, &self.meanings, source)
    }

    fn takes(&mut self, parameter: &Type) -> Option<Takes> {
        match parameter {
            Type::Primitive(name) if is_number(name) => return Some(Takes::Number(name.clone())),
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
            Type::Primitive(name) if is_number(name) => return Some(Gives::Number(name.clone())),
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
                "f16" | "f32" | "f128" => self.miss(Missing::SmallFloats),
                "i128" | "u128" => self.miss(Missing::WideIntegers),
                // Inside something else, which is what is missing.
                "str" => {}
                name if is_number(name) => {}
                _ => self.miss(Missing::Objects),
            },
            Type::Named(named) => self.miss_named(named),
            // One that is open is only here inside something else.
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
            // Only a generic type has one, and the type is what is missing.
            Type::Constant => {}
        }
    }

    fn miss_named(&mut self, named: &Named) {
        match OwnValue::of(named) {
            // Inside something else, which is what is missing.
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

/// `'static`, and the lifetime parameters that must outlive it.
fn lasting_lifetimes<'a>(generics: &[&'a Generics]) -> HashSet<&'a str> {
    let declared = generics.iter().flat_map(|generics| &generics.params);
    let declared = declared.filter_map(|parameter| match &parameter.kind {
        GenericParamDefKind::Lifetime { outlives } => Some((&parameter.name, outlives)),
        _ => None,
    });
    let after_where = generics
        .iter()
        .flat_map(|generics| &generics.where_predicates);
    let after_where = after_where.filter_map(|predicate| match predicate {
        WherePredicate::LifetimePredicate { lifetime, outlives } => Some((lifetime, outlives)),
        _ => None,
    });
    let bounds: Vec<_> = declared.chain(after_where).collect();
    let mut lasting = HashSet::from(["'static"]);
    loop {
        let known = lasting.len();
        for (lifetime, outlives) in &bounds {
            if outlives
                .iter()
                .any(|other| lasting.contains(other.as_str()))
            {
                lasting.insert(lifetime);
            }
        }
        if lasting.len() == known {
            return lasting;
        }
    }
}

fn is_constant(parameter: &GenericParamDef) -> bool {
    matches!(parameter.kind, GenericParamDefKind::Const { .. })
}

fn is_number(primitive: &str) -> bool {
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
