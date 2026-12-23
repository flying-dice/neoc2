//! Finds out which code a script gets when a function fails.

use std::collections::HashSet;

use rustdoc_types::{
    Function, GenericArg, GenericArgs, GenericBound, GenericParamDef, GenericParamDefKind,
    Generics, Impl, Item, ItemEnum, Path, TraitBoundModifier, Type as SourceType, Visibility,
};

use crate::{
    crates::{Crates, Place, last_segment, members, processor_features, unstable_feature},
    plan::{ErrorCode, Missing},
    types::{self, Meanings, Named, OwnValue, Type, is_private},
};

pub fn code(crates: &Crates, error: &Named) -> Result<ErrorCode, Missing> {
    if OwnValue::of(error).is_some() {
        return Err(Missing::ErrorValues);
    }
    let place = error.place.ok_or(Missing::Description)?;
    // An `Error` has a message too, which the script gets with the code.
    if !implements(crates, place, "core::error::Error") {
        return Err(Missing::ErrorValues);
    }
    let of_its_type = ErrorCode::Fixed(snake_case(last_segment(&error.path)));
    let kind = match type_of_kind(crates, place) {
        None => return Ok(of_its_type),
        Some(kind) if is_private(crates, &kind) => return Ok(of_its_type),
        Some(Type::Reference { to, .. }) => *to,
        Some(kind) => kind,
    };
    match kind {
        Type::Primitive(name) if name == "str" => Ok(ErrorCode::Kind),
        Type::Named(named) if named.is_text() => Ok(ErrorCode::Kind),
        Type::Named(Named { place: None, .. }) | Type::Undescribed => Err(Missing::Description),
        Type::Named(Named {
            place: Some(kind_place),
            ..
        }) if matches!(crates.item(kind_place).inner, ItemEnum::Enum(_))
            && implements(crates, kind_place, "core::fmt::Debug") =>
        {
            Ok(ErrorCode::Kind)
        }
        _ => Ok(of_its_type),
    }
}

/// What the method `kind()` of an error returns, if it has one that takes nothing. One that names its
/// lifetimes, has a `where` or returns `Self` is not recognised.
fn type_of_kind(crates: &Crates, error: Place) -> Option<Type> {
    let output = implementations(crates, error)
        .filter(|implementation| implementation.trait_.is_none())
        .flat_map(|implementation| &implementation.items)
        .filter_map(|&id| as_kind_method(crates.item(Place { id, ..error })))
        .find_map(|method| method.sig.output.as_ref())?;
    Some(types::read(
        crates,
        error.krate,
        &Meanings::default(),
        output,
    ))
}

fn as_kind_method(item: &Item) -> Option<&Function> {
    let ItemEnum::Function(function) = &item.inner else {
        return None;
    };
    let is_usable = item.name.as_deref() == Some("kind")
        && item.visibility == Visibility::Public
        && unstable_feature(item).is_none()
        && processor_features(item).is_none()
        && !function.header.is_unsafe
        && !function.header.is_async
        && function.generics.params.is_empty()
        && function.generics.where_predicates.is_empty()
        && matches!(function.sig.inputs.as_slice(), [(name, parameter)]
            if name == "self" && is_itself(parameter));
    is_usable.then_some(function)
}

/// Whether a parameter is `self`, `&self` or `&mut self`, but not `self: Box<Self>` or `&'static self`.
fn is_itself(parameter: &SourceType) -> bool {
    let itself = match parameter {
        SourceType::BorrowedRef {
            lifetime: None,
            type_,
            ..
        } => type_,
        other => other,
    };
    matches!(itself, SourceType::Generic(name) if name == "Self")
}

fn implements(crates: &Crates, of: Place, trait_path: &str) -> bool {
    implementations(crates, of).any(|implementation| {
        let summary = implementation
            .trait_
            .as_ref()
            .and_then(|path| crates.summary(of.krate, path.id));
        !implementation.is_negative
            && summary.is_some_and(|summary| summary.path.join("::") == trait_path)
    })
}

/// The `impl` blocks of a type that hold whatever its parameters stand for.
fn implementations(crates: &Crates, of: Place) -> impl Iterator<Item = &Impl> {
    let of_type = &crates.item(of).inner;
    members(of_type)
        .implementations
        .iter()
        .filter_map(move |&id| match &crates.item(Place { id, ..of }).inner {
            ItemEnum::Impl(implementation) if is_unconditional(implementation, of_type) => {
                Some(implementation)
            }
            _ => None,
        })
}

/// Whether an `impl` block is for everything that its generic type can be. `impl Error for
/// Wrapper<u8>` is not, and neither is `impl<T: Error> Error for Wrapper<T>`. If `Wrapper` itself
/// demands `T: Error`, it is, but that is not recognised.
fn is_unconditional(implementation: &Impl, of_type: &ItemEnum) -> bool {
    let generics = &implementation.generics;
    let has_condition = |parameter: &GenericParamDef| match &parameter.kind {
        GenericParamDefKind::Lifetime { outlives } => !outlives.is_empty(),
        GenericParamDefKind::Type { bounds, .. } => !bounds.iter().all(is_maybe_sized),
        GenericParamDefKind::Const { .. } => false,
    };
    generics.where_predicates.is_empty()
        && !generics.params.iter().any(has_condition)
        && matches!(&implementation.for_, SourceType::ResolvedPath(path)
            if count_free_arguments(path, generics) == Some(count_types_and_constants(of_type)))
}

/// `?Sized`, which allows more instead of less.
fn is_maybe_sized(bound: &GenericBound) -> bool {
    matches!(
        bound,
        GenericBound::TraitBound {
            modifier: TraitBoundModifier::Maybe,
            ..
        }
    )
}

/// How many types and constants are written, if they can be anything: each is another parameter, and
/// no lifetime is fixed or used twice.
fn count_free_arguments(path: &Path, generics: &Generics) -> Option<usize> {
    let Some(GenericArgs::AngleBracketed { args, .. }) = path.args.as_deref() else {
        return Some(0);
    };
    let mut lifetimes = HashSet::new();
    let mut others = HashSet::new();
    let is_parameter = |name: &str| generics.params.iter().any(|other| other.name == name);
    let are_free = args.iter().all(|argument| match argument {
        GenericArg::Lifetime(name) => name == "'_" || name != "'static" && lifetimes.insert(name),
        GenericArg::Type(SourceType::Generic(name)) => others.insert(name),
        GenericArg::Const(constant) => {
            is_parameter(&constant.expr) && others.insert(&constant.expr)
        }
        _ => false,
    });
    are_free.then_some(others.len())
}

/// How many type and constant parameters a type has. Those with a default count too: `Wrapper` can
/// stand for `Wrapper<u8>`.
fn count_types_and_constants(of_type: &ItemEnum) -> usize {
    let generics = match of_type {
        ItemEnum::Struct(item) => &item.generics,
        ItemEnum::Enum(item) => &item.generics,
        ItemEnum::Union(item) => &item.generics,
        _ => return 0,
    };
    let is_lifetime =
        |kind: &GenericParamDefKind| matches!(kind, GenericParamDefKind::Lifetime { .. });
    let kinds = generics.params.iter().map(|parameter| &parameter.kind);
    kinds.filter(|kind| !is_lifetime(kind)).count()
}

/// `ParseFloatError` becomes `parse_float_error`, and `IOError` becomes `io_error`.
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
