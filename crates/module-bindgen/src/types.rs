//! Types as the rules see them: every name replaced by what it stands for.

use std::collections::HashMap;

use rustdoc_types::{
    GenericArg, GenericArgs, GenericBound, GenericParamDefKind, ItemEnum, ItemKind, Path,
    Type as SourceType, TypeAlias, Visibility,
};

use crate::crates::{Crates, Place};

#[derive(Clone)]
pub enum Type {
    Primitive(String),
    /// A struct, an enum or a union.
    Named(Named),
    /// A type parameter.
    Parameter(String),
    Reference {
        lifetime: Option<String>,
        is_mutable: bool,
        to: Box<Type>,
    },
    List(Box<Type>),
    Tuple(Vec<Type>),
    RawPointer,
    Function,
    /// `impl Trait`
    Implementor,
    /// `dyn Trait`
    TraitObject,
    /// Such as `I::Item`, or `_`: something else decides the type.
    Associated,
    /// The `3` in `Grid<3>`.
    Constant,
    /// Another name for a type that only a file that was not given knows.
    Undescribed,
}

#[derive(Clone)]
pub struct Named {
    /// Where the type is defined, which tells it from every other type.
    pub path: String,
    pub place: Option<Place>,
    pub arguments: Vec<Type>,
}

impl Type {
    pub fn is_borrowed_text(&self) -> bool {
        matches!(self, Self::Reference { is_mutable: false, to, .. }
            if matches!(&**to, Self::Primitive(name) if name == "str"))
    }
}

impl Named {
    pub fn is_text(&self) -> bool {
        matches!(OwnValue::of(self), Some(OwnValue::Text))
    }
}

/// A type that becomes a Luau value of its own, besides the primitive ones. Every other type is an
/// object.
pub enum OwnValue {
    Text,
    Path,
    Option,
    Result,
}

impl OwnValue {
    pub fn of(named: &Named) -> Option<Self> {
        // Where the types are defined, which no other type can have as its path.
        match named.path.as_str() {
            "alloc::string::String" => Some(Self::Text),
            "std::path::Path"
            | "std::path::PathBuf"
            | "std::ffi::os_str::OsStr"
            | "std::ffi::os_str::OsString" => Some(Self::Path),
            "core::option::Option" => Some(Self::Option),
            "core::result::Result" => Some(Self::Result),
            _ => None,
        }
    }
}

/// What names in a signature or an alias stand for.
#[derive(Default)]
pub struct Meanings {
    /// What `Self`, a type parameter of an alias, and a type parameter of a function that stands for a
    /// callback mean.
    pub types: HashMap<String, Type>,
    /// What the lifetime parameters of an alias mean. `None` for one that is not written where the
    /// alias is used.
    lifetimes: HashMap<String, Option<String>>,
}

pub fn read(crates: &Crates, krate: usize, meanings: &Meanings, source: &SourceType) -> Type {
    let read = |inner: &SourceType| read(crates, krate, meanings, inner);
    match source {
        SourceType::ResolvedPath(path) => read_path(crates, krate, meanings, path),
        SourceType::Generic(name) => match meanings.types.get(name) {
            Some(meaning) => meaning.clone(),
            None => Type::Parameter(name.clone()),
        },
        SourceType::Primitive(name) => Type::Primitive(name.clone()),
        SourceType::BorrowedRef {
            lifetime,
            is_mutable,
            type_,
        } => Type::Reference {
            lifetime: lifetime
                .as_ref()
                .and_then(|lifetime| meaning_of_lifetime(meanings, lifetime)),
            is_mutable: *is_mutable,
            to: Box::new(read(type_)),
        },
        SourceType::Tuple(inner) => Type::Tuple(inner.iter().map(read).collect()),
        SourceType::Slice(inner) | SourceType::Array { type_: inner, .. } => {
            Type::List(Box::new(read(inner)))
        }
        SourceType::Pat { type_, .. } => read(type_),
        SourceType::RawPointer { .. } => Type::RawPointer,
        SourceType::FunctionPointer(_) => Type::Function,
        SourceType::ImplTrait(bounds) if is_callable(bounds) => Type::Function,
        SourceType::ImplTrait(_) => Type::Implementor,
        SourceType::DynTrait(object)
            if object.traits.iter().any(|t| is_callable_trait(&t.trait_)) =>
        {
            Type::Function
        }
        SourceType::DynTrait(_) => Type::TraitObject,
        SourceType::QualifiedPath { .. } | SourceType::Infer => Type::Associated,
    }
}

/// Whether a type is private, or made from one that is. Other crates cannot have a value of it, even
/// if they never write its name.
pub fn is_private(crates: &Crates, of: &Type) -> bool {
    let is_private = |inner: &Type| is_private(crates, inner);
    match of {
        Type::Named(named) => {
            let is_hidden = |place| crates.item(place).visibility != Visibility::Public;
            named.place.is_some_and(is_hidden) || named.arguments.iter().any(is_private)
        }
        Type::Reference { to: inner, .. } | Type::List(inner) => is_private(inner),
        Type::Tuple(inner) => inner.iter().any(is_private),
        _ => false,
    }
}

fn read_path(crates: &Crates, krate: usize, meanings: &Meanings, path: &Path) -> Type {
    let mut arguments = Vec::new();
    let mut lifetimes = Vec::new();
    if let Some(GenericArgs::AngleBracketed { args, .. }) = path.args.as_deref() {
        for argument in args {
            match argument {
                GenericArg::Type(argument) => {
                    arguments.push(read(crates, krate, meanings, argument));
                }
                GenericArg::Const(_) => arguments.push(Type::Constant),
                GenericArg::Infer => arguments.push(Type::Associated),
                GenericArg::Lifetime(lifetime) => {
                    lifetimes.push(meaning_of_lifetime(meanings, lifetime));
                }
            }
        }
    }
    let place = crates.resolve(krate, path.id);
    if let Some(place) = place
        && let ItemEnum::TypeAlias(alias) = &crates.item(place).inner
    {
        return read_alias(crates, place.krate, alias, arguments, lifetimes);
    }
    match crates.summary(krate, path.id) {
        Some(summary) if summary.kind != ItemKind::TypeAlias => Type::Named(Named {
            path: summary.path.join("::"),
            place,
            arguments,
        }),
        _ => Type::Undescribed,
    }
}

fn read_alias(
    crates: &Crates,
    krate: usize,
    alias: &TypeAlias,
    arguments: Vec<Type>,
    lifetimes: Vec<Option<String>>,
) -> Type {
    let mut arguments = arguments.into_iter();
    let mut lifetimes = lifetimes.into_iter();
    let mut meanings = Meanings::default();
    for parameter in &alias.generics.params {
        let name = parameter.name.clone();
        match &parameter.kind {
            GenericParamDefKind::Lifetime { .. } => {
                let meaning = lifetimes.next().flatten();
                meanings.lifetimes.insert(name, meaning);
            }
            GenericParamDefKind::Type { default, .. } => {
                let default = || Some(read(crates, krate, &meanings, default.as_ref()?));
                if let Some(meaning) = arguments.next().or_else(default) {
                    meanings.types.insert(name, meaning);
                }
            }
            GenericParamDefKind::Const { .. } => {
                arguments.next();
            }
        }
    }
    read(crates, krate, &meanings, &alias.type_)
}

fn meaning_of_lifetime(meanings: &Meanings, lifetime: &str) -> Option<String> {
    match meanings.lifetimes.get(lifetime) {
        Some(meaning) => meaning.clone(),
        None => Some(lifetime.to_owned()),
    }
}

/// Whether what has these bounds is a function.
pub fn is_callable(bounds: &[GenericBound]) -> bool {
    bounds.iter().any(|bound| {
        matches!(bound, GenericBound::TraitBound { trait_, .. } if is_callable_trait(trait_))
    })
}

/// Only the traits of functions are written with parentheses.
fn is_callable_trait(path: &Path) -> bool {
    matches!(
        path.args.as_deref(),
        Some(GenericArgs::Parenthesized { .. })
    )
}
