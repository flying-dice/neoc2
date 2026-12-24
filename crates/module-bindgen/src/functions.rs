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

/// How neoc would call a function, before rustc has judged that.
pub struct Proposal {
    /// One, or one for each choice if the caller chooses a type. Never empty.
    pub bindings: Vec<Binding>,
    /// The answer if rustc refuses them. `None` if only rustc knows it.
    pub otherwise: Option<Answer>,
}

/// If neoc cannot call the function, this gives the reason.
pub fn propose(crates: &Crates, place: Place, function: &Function) -> Result<Proposal, Answer> {
    if function.header.is_unsafe {
        return Err(Answer::Never(Never::Unsafe));
    }
    let features = processor_features(crates.item(place));
    if !features.is_empty() {
        return Err(Answer::Never(Never::Processor { features }));
    }
    if let Some(ItemEnum::Trait(_)) = crates.block_of(place) {
        return Err(Answer::NotYet(BTreeSet::from([Missing::Traits])));
    }
    let mut gaps = Gaps::default();
    if function.header.is_async {
        gaps.miss(Missing::Async);
    }
    if function.sig.is_c_variadic || function.sig.inputs.len() > MOST_PARAMETERS {
        gaps.miss(Missing::ManyParameters);
    }
    let signatures = Signature::read(crates, place, function).with_every_choice();
    let otherwise = match bind_all(&signatures, &gaps) {
        Ok(bindings) => {
            return Ok(Proposal {
                bindings,
                otherwise: None,
            });
        }
        Err(answer) => answer,
    };
    // A script has a value for `&T` if that can be `&str`.
    let with_texts = signatures.iter().map(Signature::with_borrowed_texts);
    match bind_all(&with_texts.collect::<Vec<_>>(), &gaps) {
        Ok(bindings) => Ok(Proposal {
            bindings,
            otherwise: Some(otherwise),
        }),
        // Only rustc could say whether `&str` fits, and neoc cannot make that call either. So the reasons are
        // those of `&T`, even if a text needs fewer.
        Err(_) => Err(otherwise),
    }
}

fn bind_all(signatures: &[Signature], gaps: &Gaps) -> Result<Vec<Binding>, Answer> {
    let bindings = signatures
        .iter()
        .map(|signature| signature.bind(gaps.clone()));
    bindings.collect()
}

struct Signature {
    parameters: Vec<Type>,
    result: Type,
    /// The error, if the function returns a `Result`.
    error: Option<Type>,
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
        }
    }

    /// Puts a type that Luau has by itself where the caller chooses one by what it passes: the
    /// signature once for every choice, or just as it is if there is nothing to choose.
    fn with_every_choice(self) -> Vec<Self> {
        let mut choices = vec![Type::Primitive("f64".to_owned()), Type::borrowed_text()];
        if self.parameters.len() > MOST_PARAMETERS {
            // neoc cannot offer it, and one choice is enough to see what else is missing.
            choices.truncate(1);
        }
        // In the order of the parameters, whatever their types are called.
        let mut chosen = Vec::new();
        for parameter in &self.parameters {
            if let Type::Parameter(name) = parameter
                && !chosen.contains(name)
            {
                chosen.push(name.clone());
            }
        }
        let mut signatures = vec![self];
        for name in &chosen {
            let mut with_choice = Vec::new();
            for choice in &choices {
                for signature in &signatures {
                    with_choice.push(signature.with(&|of| match of {
                        Type::Parameter(other) if other == name => Some(choice.clone()),
                        _ => None,
                    }));
                }
            }
            signatures = with_choice;
        }
        signatures
    }

    /// The same with `&str` for each `&T`.
    fn with_borrowed_texts(&self) -> Self {
        self.with(&|of| match of {
            Type::Reference {
                is_mutable: false,
                to,
            } if matches!(**to, Type::Parameter(_)) => Some(Type::borrowed_text()),
            _ => None,
        })
    }

    /// The same with other types where `replace` gives one.
    fn with(&self, replace: &impl Fn(&Type) -> Option<Type>) -> Self {
        Self {
            parameters: self.parameters.iter().map(|of| of.with(replace)).collect(),
            result: self.result.with(replace),
            error: self.error.as_ref().map(|error| error.with(replace)),
        }
    }

    /// Looks at every type, to find all that is missing.
    fn bind(&self, mut gaps: Gaps) -> Result<Binding, Answer> {
        let parameters: Vec<_> = self.parameters.iter().map(|of| gaps.takes(of)).collect();
        let result = gaps.gives(&self.result);
        let error = self.error.as_ref().and_then(|error| gaps.code(error));
        match (gaps.never, parameters.into_iter().collect(), result) {
            (Some(reason), ..) => Err(Answer::Never(reason)),
            (None, Some(parameters), Some(result)) if gaps.missing.is_empty() => Ok(Binding {
                parameters,
                result,
                error,
            }),
            _ => Err(Answer::NotYet(gaps.missing)),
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
    /// an object implements `Error` and has a `kind()`, and it is asked once neoc misses nothing else.
    fn code(&mut self, error: &Type) -> Option<ErrorCode> {
        match error {
            Type::Named(object) if OwnValue::of(object).is_none() => {
                let otherwise = snake_case(last_segment(&object.path));
                return Some(ErrorCode::Kind { otherwise });
            }
            Type::Primitive(name) if name == "never" => {
                return Some(ErrorCode::Fixed(name.clone()));
            }
            // If a type implements `Error`, so does a reference to it.
            Type::Reference { to, .. } => return self.code(to),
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
                // A `str` is only here inside another type, and that type is what is missing.
                "str" => {}
                // Inside another type, it only says that a part of that is never there.
                "never" => {}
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
        match OwnValue::of(named) {
            // A `String` is only here inside another type, and that type is what is missing.
            Some(OwnValue::Text) => {}
            Some(OwnValue::Path) => self.miss(Missing::Paths),
            Some(OwnValue::Option) => self.inspect_with_arguments(Missing::Optional, named),
            Some(OwnValue::Result) => self.inspect_with_arguments(Missing::NestedResults, named),
            None => {
                self.miss(Missing::Objects);
                for argument in &named.arguments {
                    self.inspect_in_object(argument);
                }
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
            _ => {
                for part in of.parts() {
                    self.inspect_in_object(part);
                }
            }
        }
    }

    fn inspect_with_arguments(&mut self, what: Missing, named: &Named) {
        self.miss(what);
        for argument in &named.arguments {
            self.inspect_type(argument);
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
    let letters: Vec<char> = name.chars().collect();
    let mut snake = String::new();
    for (index, letter) in letters.iter().enumerate() {
        let after_small = index > 0 && !letters[index - 1].is_uppercase();
        let before_small = letters
            .get(index + 1)
            .is_some_and(|next| next.is_lowercase());
        if index > 0 && letter.is_uppercase() && (after_small || before_small) {
            snake.push('_');
        }
        snake.extend(letter.to_lowercase());
    }
    snake
}
