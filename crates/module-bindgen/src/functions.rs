//! Finds out from the signature of a function how a script would call it.

use std::collections::BTreeSet;

use rustdoc_types::{
    Function, GenericParamDefKind, Generics, ItemEnum, Type as SourceType, WherePredicate,
};

use crate::{
    crates::{Crates, Place, processor_features},
    errors,
    plan::{Answer, Binding, ErrorCode, Gives, MOST_PARAMETERS, Missing, Never, Takes},
    public::Owner,
    types::{Meanings, Named, OwnValue, Reader, Type, is_callable},
};

/// A call for rustc to judge.
#[derive(Clone)]
pub struct Proposal {
    pub binding: Binding,
    /// Whether the caller chooses a type. Then this is one of several calls.
    pub has_chosen_types: bool,
    /// The code to take if rustc refuses the `kind()` of the error.
    pub code_without_kind: Option<ErrorCode>,
}

/// The calls that neoc can make: one, or one for each choice if the caller chooses a type. Without any,
/// the reason.
pub fn propose(
    crates: &Crates,
    place: Place,
    function: &Function,
    owner: Owner,
) -> Result<Vec<Proposal>, Answer> {
    if function.header.is_unsafe {
        return Err(Answer::Never(Never::Unsafe));
    }
    if let Some(features) = processor_features(crates.item(place)) {
        return Err(Answer::Never(Never::Processor { features }));
    }
    if let Owner::Trait = owner {
        return Err(Answer::NotYet(BTreeSet::from([Missing::Traits])));
    }

    let signature = Signature::read(crates, place, function, owner);
    // Every type is looked at, to find all that is missing.
    let mut gaps = Gaps::default();
    if function.header.is_async {
        gaps.miss(Missing::Async);
    }
    if function.sig.is_c_variadic || function.sig.inputs.len() > MOST_PARAMETERS {
        gaps.miss(Missing::ManyParameters);
    }
    for parameter in &signature.parameters {
        if !signature.is_chosen(parameter) && takes(parameter).is_none() {
            gaps.note_parameter(parameter);
        }
    }
    if !signature.is_chosen(&signature.result) && gives(&signature.result).is_none() {
        gaps.note(&signature.result);
    }
    let mut code = None;
    let mut code_without_kind = None;
    match &signature.error {
        None => {}
        Some(Type::Named(error)) => match errors::code(crates, error) {
            Ok(own) => {
                code = Some(own);
                code_without_kind = Some(errors::code_of_type(error));
            }
            Err(missing) => gaps.miss(missing),
        },
        Some(Type::Undescribed) => gaps.miss(Missing::Description),
        Some(error) => {
            gaps.miss(Missing::ErrorValues);
            gaps.note(error);
        }
    }
    gaps.into_result()?;

    let choices = signature.choices();
    let proposals = choices.iter().filter_map(|choice| {
        let parameters = signature.parameters.iter();
        Some(Proposal {
            binding: Binding {
                parameters: parameters
                    .map(|of| takes(chosen(of, choice)))
                    .collect::<Option<_>>()?,
                result: gives(chosen(&signature.result, choice))?,
                error: code.clone(),
            },
            has_chosen_types: !choice.is_empty(),
            code_without_kind: code_without_kind.clone(),
        })
    });
    Ok(proposals.collect())
}

struct Signature {
    parameters: Vec<Type>,
    result: Type,
    /// The error, if the function returns a `Result`.
    error: Option<Type>,
}

impl Signature {
    fn read(crates: &Crates, place: Place, function: &Function, owner: Owner) -> Self {
        let mut meanings = Meanings::new();
        meanings.extend(callbacks(&function.generics));
        if let Owner::Implementation(block) = owner
            && let ItemEnum::Impl(block) = &crates.item(block).inner
        {
            meanings.extend(callbacks(&block.generics));
            let itself = Reader::new(crates, place.krate, Meanings::new()).read(&block.for_);
            meanings.insert("Self".to_owned(), itself);
        }
        let reader = Reader::new(crates, place.krate, meanings);
        let inputs = function.sig.inputs.iter().enumerate();
        let parameters = inputs.map(|(index, (_, source))| match reader.read(source) {
            // The caller chooses each of them on its own.
            Type::Implementor => Type::Parameter(format!("impl {index}")),
            other => other,
        });
        let output = match &function.sig.output {
            Some(source) => reader.read(source),
            None => Type::Tuple(Vec::new()),
        };
        let (result, error) = match output {
            Type::Named(named) if matches!(OwnValue::of(&named), Some(OwnValue::Result)) => {
                match <[Type; 2]>::try_from(named.arguments) {
                    Ok([value, error]) => (value, Some(error)),
                    Err(_) => (Type::Undescribed, None),
                }
            }
            other => (other, None),
        };
        Self {
            parameters: parameters.collect(),
            result,
            error,
        }
    }

    /// Whether the caller chooses this type, by what it passes.
    fn is_chosen(&self, of: &Type) -> bool {
        matches!(of, Type::Parameter(name) if self.chosen_types().contains(name))
    }

    fn chosen_types(&self) -> BTreeSet<&String> {
        let parameters = self.parameters.iter();
        let names = parameters.filter_map(|of| match of {
            Type::Parameter(name) => Some(name),
            _ => None,
        });
        names.collect()
    }

    /// Every choice of the types that a Luau value has by itself. There is one, an empty one, if the
    /// caller has nothing to choose.
    fn choices(&self) -> Vec<Meanings> {
        let number = Type::Primitive("f64".to_owned());
        let text = Type::Reference {
            is_mutable: false,
            to: Box::new(Type::Primitive("str".to_owned())),
        };
        let mut choices = vec![Meanings::new()];
        for name in self.chosen_types() {
            let with = |of: &Type| {
                let of = of.clone();
                let choices = choices.iter().cloned();
                choices.map(move |mut choice| {
                    choice.insert(name.clone(), of.clone());
                    choice
                })
            };
            choices = with(&number).chain(with(&text)).collect();
        }
        choices
    }
}

/// The type parameters that stand for a function, as `F` in `F: Fn(u32)`.
fn callbacks(generics: &Generics) -> impl Iterator<Item = (String, Type)> {
    let declared = generics.params.iter().filter_map(|parameter| {
        let name = &parameter.name;
        matches!(&parameter.kind, GenericParamDefKind::Type { bounds, .. } if is_callable(bounds))
            .then_some(name)
    });
    let after_where = generics.where_predicates.iter();
    let after_where = after_where.filter_map(|predicate| match predicate {
        WherePredicate::BoundPredicate {
            type_: SourceType::Generic(name),
            bounds,
            ..
        } if is_callable(bounds) => Some(name),
        _ => None,
    });
    let names = declared.chain(after_where);
    names.map(|name| (name.clone(), Type::Function))
}

fn chosen<'a>(of: &'a Type, choice: &'a Meanings) -> &'a Type {
    match of {
        Type::Parameter(name) => choice.get(name).unwrap_or(of),
        _ => of,
    }
}

/// `None` if neoc cannot take a value of this type.
fn takes(parameter: &Type) -> Option<Takes> {
    match parameter {
        Type::Primitive(name) if is_supported_number(name) => Some(Takes::Number(name.clone())),
        _ if parameter.is_borrowed_text() => Some(Takes::Text),
        _ => None,
    }
}

/// `None` if neoc cannot give a value of this type.
fn gives(result: &Type) -> Option<Gives> {
    match result {
        Type::Primitive(name) if is_supported_number(name) => Some(Gives::Number(name.clone())),
        // A function that never returns gives nothing either.
        Type::Primitive(name) if name == "never" => Some(Gives::Nothing),
        Type::Tuple(inner) if inner.is_empty() => Some(Gives::Nothing),
        Type::Named(named) if named.is_text() => Some(Gives::Text),
        _ if result.is_borrowed_text() => Some(Gives::BorrowedText),
        _ => None,
    }
}

fn is_supported_number(primitive: &str) -> bool {
    matches!(
        primitive,
        "f64" | "i8" | "i16" | "i32" | "i64" | "isize" | "u8" | "u16" | "u32" | "u64" | "usize"
    )
}

/// Why neoc cannot call a function.
#[derive(Default)]
struct Gaps {
    never: Option<Never>,
    missing: BTreeSet<Missing>,
}

impl Gaps {
    fn into_result(self) -> Result<(), Answer> {
        if let Some(reason) = self.never {
            Err(Answer::Never(reason))
        } else if self.missing.is_empty() {
            Ok(())
        } else {
            Err(Answer::NotYet(self.missing))
        }
    }

    fn miss(&mut self, what: Missing) {
        self.missing.insert(what);
    }

    fn note_parameter(&mut self, of: &Type) {
        match of {
            Type::Named(named) if named.is_text() => self.miss(Missing::OwnedText),
            _ => self.note(of),
        }
    }

    /// Notes what neoc must learn for a type that it cannot take or give as it is.
    fn note(&mut self, of: &Type) {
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
            Type::Named(named) => self.note_named(named),
            Type::Parameter(_) => self.miss(Missing::AnyValue),
            Type::Reference { is_mutable, to } => {
                if !of.is_borrowed_text() && (*is_mutable && !is_object(to) || is_plain(to)) {
                    self.miss(Missing::References);
                }
                self.note(to);
            }
            Type::List(inner) => {
                self.miss(Missing::Lists);
                self.note(inner);
            }
            Type::Tuple(inner) => {
                self.miss(Missing::Tuples);
                inner.iter().for_each(|inner| self.note(inner));
            }
            Type::RawPointer => self.never = Some(Never::RawPointer),
            Type::Function => self.miss(Missing::Functions),
            Type::Implementor | Type::TraitObject => self.miss(Missing::Traits),
            Type::Associated => self.miss(Missing::AssociatedTypes),
            Type::Undescribed => self.miss(Missing::Description),
            // It is an argument of a generic type, and that type is what is missing.
            Type::Constant => {}
        }
    }

    fn note_named(&mut self, named: &Named) {
        match OwnValue::of(named) {
            // A `String` is only here inside another type, and that type is what is missing.
            Some(OwnValue::Text) => {}
            Some(OwnValue::Path) => self.miss(Missing::Paths),
            Some(OwnValue::Option) => self.note_with_arguments(Missing::Optional, named),
            Some(OwnValue::Result) => self.note_with_arguments(Missing::NestedResults, named),
            None => {
                self.miss(Missing::Objects);
                for argument in &named.arguments {
                    match argument {
                        Type::Parameter(_) => self.miss(Missing::AnyValue),
                        // `F` in `Map<F>` is a part of the object.
                        Type::Function => {}
                        _ => self.miss(Missing::FixedGeneric),
                    }
                }
            }
        }
    }

    fn note_with_arguments(&mut self, what: Missing, named: &Named) {
        self.miss(what);
        for argument in &named.arguments {
            self.note(argument);
        }
    }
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
