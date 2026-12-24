//! Finds out from the signature of a function how a script would call it.

use std::collections::BTreeSet;

use rustdoc_types::{
    Function, GenericParamDefKind, Generics, ItemEnum, Type as SourceType, WherePredicate,
};

use crate::{
    crates::{Crates, Place, last_segment, processor_features},
    plan::{Answer, Binding, ErrorCode, Gives, MOST_PARAMETERS, Missing, NUMBERS, Never, Takes},
    types::{Meanings, Named, OwnValue, Reader, Type, is_callable},
};

/// What the rules say about an item, whichever way leads to it.
pub enum Proposal {
    Decided(Answer),
    /// The calls of a function that rustc has to judge, one for each choice of types. Never empty.
    NeedsCheck(Vec<Attempt>),
}

/// A call of a function, even if neoc cannot make it yet: rustc can tell more about the reasons.
#[derive(Clone)]
pub struct Attempt {
    /// `None` for each argument that neoc does not have.
    pub parameters: Vec<Option<Takes>>,
    /// `None` if neoc does not take what the function gives.
    pub result: Option<Gives>,
    pub error: Option<ErrorCode>,
    /// Whether a type that the caller chooses is in that of the error too.
    pub has_chosen_error: bool,
    /// What neoc must learn before it can make the call.
    pub missing: BTreeSet<Missing>,
}

impl Attempt {
    /// `Err` is what neoc must learn first.
    pub fn into_binding(self) -> Result<Binding, BTreeSet<Missing>> {
        let parameters = self.parameters.into_iter().collect();
        match (parameters, self.result) {
            (Some(parameters), Some(result)) if self.missing.is_empty() => Ok(Binding {
                parameters,
                result,
                error: self.error,
            }),
            _ => Err(self.missing),
        }
    }
}

pub fn propose(crates: &Crates, place: Place, function: &Function) -> Proposal {
    if function.header.is_unsafe {
        return Proposal::Decided(Answer::Never(Never::Unsafe));
    }
    let features = processor_features(crates.item(place));
    if !features.is_empty() {
        return Proposal::Decided(Answer::Never(Never::Processor { features }));
    }
    if let Some(ItemEnum::Trait(_)) = crates.block_of(place) {
        return Proposal::Decided(Answer::NotYet(BTreeSet::from([Missing::Traits])));
    }
    let mut gaps = Gaps::default();
    if function.header.is_async {
        gaps.miss(Missing::Async);
    }
    if function.sig.is_c_variadic || function.sig.inputs.len() > MOST_PARAMETERS {
        gaps.miss(Missing::ManyParameters);
    }
    let signature = Signature::read(crates, place, function);
    let signatures = signature.with_every_choice();
    let bind = |signature: &Signature| signature.bind(gaps.clone());
    let attempts: Vec<Attempt> = match signatures.iter().map(bind).collect() {
        Ok(attempts) => attempts,
        Err(reason) => return Proposal::Decided(Answer::Never(reason)),
    };
    let missing = &attempts[0].missing;
    let is_known = |call: &Attempt| call.missing == *missing && call.error.is_none();
    if !missing.is_empty() && attempts.iter().all(is_known) {
        return Proposal::Decided(Answer::NotYet(missing.clone()));
    }
    Proposal::NeedsCheck(attempts)
}

#[derive(Clone)]
struct Signature {
    parameters: Vec<Type>,
    result: Type,
    /// The error, if the function returns a `Result`.
    error: Option<Type>,
    /// Whether the caller has chosen the type of the error, or one in it.
    has_chosen_error: bool,
}

impl Signature {
    fn read(crates: &Crates, place: Place, function: &Function) -> Self {
        let mut meanings = Meanings::new();
        meanings.extend(callbacks(&function.generics));
        if let Some(ItemEnum::Impl(block)) = crates.block_of(place) {
            meanings.extend(callbacks(&block.generics));
            let itself = Reader::new(crates, place.krate, meanings.clone()).read(&block.for_);
            meanings.insert("Self".to_owned(), itself);
        }
        let reader = Reader::new(crates, place.krate, meanings);
        let inputs = function.sig.inputs.iter().enumerate();
        let parameters =
            inputs.map(|(position, (_, source))| reader.read_parameter(position, source));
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
            has_chosen_error: false,
        }
    }

    /// Puts a type that Luau has by itself where the caller chooses one by what it passes: the
    /// signature once for every choice, or just as it is if there is nothing to choose. What the first one
    /// misses is the reason if rustc refuses all.
    fn with_every_choice(self) -> Vec<Self> {
        let mut chosen: Vec<Type> = Vec::new();
        let mut signatures = vec![self.clone()];
        for parameter in self.parameters {
            let mut choices = match &parameter {
                _ if chosen.contains(&parameter) => continue,
                Type::Parameter(_) => {
                    vec![Type::Primitive("f64".to_owned()), Type::borrowed_text()]
                }
                // A script has a value for `&T` if that can be `&str`. Only rustc can say so.
                Type::Reference {
                    is_mutable: false,
                    to,
                } if matches!(**to, Type::Parameter(_)) => {
                    vec![parameter.clone(), Type::borrowed_text()]
                }
                _ => continue,
            };
            if signatures[0].parameters.len() > MOST_PARAMETERS {
                // neoc cannot offer it, and one choice is enough to see what else is missing.
                choices.truncate(1);
            }
            let with_choice = choices.iter().flat_map(|choice| {
                let signatures = signatures.iter();
                signatures.map(|signature| signature.replace(&parameter, choice))
            });
            signatures = with_choice.collect();
            chosen.push(parameter);
        }
        signatures
    }

    fn replace(&self, old: &Type, new: &Type) -> Self {
        let replace = |of: &Type| of.replace_outside_objects(old, new);
        Self {
            parameters: self.parameters.iter().map(replace).collect(),
            result: replace(&self.result),
            error: self.error.as_ref().map(replace),
            has_chosen_error: self.has_chosen_error
                || self.error.iter().any(|error| error.has(old)),
        }
    }

    /// Looks at every type, to find all that is missing.
    fn bind(&self, mut gaps: Gaps) -> Result<Attempt, Never> {
        let parameters = self.parameters.iter().map(|of| gaps.takes(of)).collect();
        let result = gaps.gives(&self.result);
        let error = self.error.as_ref();
        let error = error.and_then(|error| gaps.code(error, self.has_chosen_error));
        match gaps.never {
            Some(reason) => Err(reason),
            None => Ok(Attempt {
                parameters,
                result,
                error,
                has_chosen_error: self.has_chosen_error,
                missing: gaps.missing,
            }),
        }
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

fn is_supported_number(primitive: &str) -> bool {
    NUMBERS.contains(&primitive)
}

/// Why neoc cannot call a function.
#[derive(Clone, Default)]
struct Gaps {
    never: Option<Never>,
    missing: BTreeSet<Missing>,
}

impl Gaps {
    fn miss(&mut self, what: Missing) {
        self.missing.insert(what);
    }

    /// How neoc takes a value of this type. If it cannot, it notes why.
    fn takes(&mut self, parameter: &Type) -> Option<Takes> {
        match parameter {
            Type::Primitive(name) if is_supported_number(name) => {
                return Some(Takes::Number(name.clone()));
            }
            _ if parameter.is_borrowed_text() => return Some(Takes::Text),
            Type::Named(named) if named.is_text() => self.miss(Missing::OwnedText),
            Type::Primitive(name) if name == "never" => self.never = Some(Never::NoValue),
            _ => self.inspect_type(parameter),
        }
        None
    }

    /// How neoc gives a value of this type. If it cannot, it notes why.
    fn gives(&mut self, result: &Type) -> Option<Gives> {
        match result {
            Type::Primitive(name) if is_supported_number(name) => Some(Gives::Number(name.clone())),
            // A function that never returns gives nothing either.
            Type::Primitive(name) if name == "never" => Some(Gives::Nothing),
            Type::Tuple(inner) if inner.is_empty() => Some(Gives::Nothing),
            Type::Named(named) if named.is_text() => Some(Gives::Text),
            _ if result.is_borrowed_text() => Some(Gives::BorrowedText),
            _ => {
                self.inspect_type(result);
                None
            }
        }
    }

    /// Where the code of an error comes from. If there can be none, it notes why. Only rustc can say whether
    /// an object implements `Error` and has a `kind()`.
    fn code(&mut self, error: &Type, is_chosen: bool) -> Option<ErrorCode> {
        match error {
            Type::Named(object) if OwnValue::of(object).is_none() => {
                let otherwise = snake_case(last_segment(&object.path));
                return Some(ErrorCode::Kind { otherwise });
            }
            // Of the primitive types, only `!` implements `Error`. But perhaps the function does not take the one
            // that the caller has chosen, and only rustc can tell.
            Type::Primitive(name) if is_chosen || name == "never" => {
                return Some(ErrorCode::Fixed(name.clone()));
            }
            // If a type implements `Error`, so does a reference to it.
            Type::Reference { to, .. } => return self.code(to, is_chosen),
            Type::Tuple(inner) if inner.is_empty() => self.miss(Missing::ErrorValues),
            Type::Named(_)
            | Type::Primitive(_)
            | Type::Tuple(_)
            | Type::List(_)
            | Type::RawPointer
            | Type::Function => {
                self.miss(Missing::ErrorValues);
                self.inspect_type(error);
            }
            // It could implement `Error`, but has no name for a code.
            _ => self.inspect_type(error),
        }
        None
    }

    /// Notes what neoc must learn for a type that it cannot take or give as it is.
    fn inspect_type(&mut self, of: &Type) {
        match of {
            Type::Primitive(name) => match name.as_str() {
                "bool" => self.miss(Missing::Booleans),
                "char" => self.miss(Missing::Characters),
                "f16" | "f32" | "f128" => self.miss(Missing::OtherFloats),
                "i128" | "u128" => self.miss(Missing::WideIntegers),
                // These are only here inside another type, and that type is what is missing.
                "str" | "never" => {}
                name if is_supported_number(name) => {}
                _ => self.miss(Missing::Objects),
            },
            Type::Named(named) => self.inspect_named(named),
            Type::Parameter(_) => self.miss(Missing::AnyValue),
            Type::Reference { is_mutable, to } => {
                if needs_a_place(to, *is_mutable) {
                    self.miss(Missing::References);
                }
                self.inspect_type(to);
            }
            Type::List(inner) => {
                self.miss(Missing::Lists);
                self.inspect_type(inner);
            }
            Type::Tuple(inner) => {
                self.miss(Missing::Tuples);
                inner.iter().for_each(|inner| self.inspect_type(inner));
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

    fn inspect_named(&mut self, named: &Named) {
        let missing = match OwnValue::of(named) {
            // A `String` is only here inside another type, and that type is what is missing.
            Some(OwnValue::Text) => return,
            Some(OwnValue::Path) => Missing::Paths,
            Some(OwnValue::Option) => Missing::Optional,
            Some(OwnValue::Result) => Missing::NestedResults,
            None => Missing::Objects,
        };
        self.miss(missing);
        for argument in &named.arguments {
            match missing {
                Missing::Objects => self.inspect_in_object(argument),
                _ => self.inspect_type(argument),
            }
        }
    }

    /// Notes what is not a fixed type inside an object, however deep it is. A script only sees the object, so
    /// it does not matter what the fixed types in it are.
    fn inspect_in_object(&mut self, of: &Type) {
        match of {
            Type::Parameter(_)
            | Type::Function
            | Type::Implementor
            | Type::TraitObject
            | Type::Associated
            | Type::Undescribed => self.inspect_type(of),
            _ => of
                .parts()
                .iter()
                .for_each(|part| self.inspect_in_object(part)),
        }
    }
}

/// Whether a reference to such a value needs a place of its own for the value, since Luau copies it.
fn needs_a_place(to: &Type, is_mutable: bool) -> bool {
    match to {
        Type::Primitive(name) if name == "str" => is_mutable,
        Type::Primitive(_) | Type::Parameter(_) | Type::Reference { .. } => true,
        Type::TraitObject => false,
        Type::Named(named) => match OwnValue::of(named) {
            None => false,
            Some(OwnValue::Text) => true,
            Some(_) => is_mutable,
        },
        _ => is_mutable,
    }
}

/// The name in small letters, with `_` between its words: `ParseFloatError` becomes `parse_float_error`,
/// and `IOError` becomes `io_error`.
fn snake_case(name: &str) -> String {
    let mut letters = name.chars().peekable();
    let mut snake = String::new();
    let mut before = '_';
    while let Some(letter) = letters.next() {
        let is_before_small = letters.peek().is_some_and(|next| next.is_lowercase());
        let starts_word = letter.is_uppercase() && (!before.is_uppercase() || is_before_small);
        if starts_word && before != '_' {
            snake.push('_');
        }
        snake.extend(letter.to_lowercase());
        before = letter;
    }
    snake
}
