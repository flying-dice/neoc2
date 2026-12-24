//! Types as the rules see them: every name replaced by what it stands for.

use std::collections::HashMap;

use rustdoc_types::{
    GenericArg, GenericArgs, GenericBound, GenericParamDefKind, ItemEnum, ItemKind, Path,
    Type as SourceType, TypeAlias,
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
    /// Another name for a type that no given file explains.
    Undescribed,
}

#[derive(Clone)]
pub struct Named {
    /// Where the type is defined.
    pub path: String,
    /// Without those that have a default and are not written.
    pub arguments: Vec<Type>,
}

impl Type {
    /// `&str`
    pub fn borrowed_text() -> Self {
        Self::Reference {
            is_mutable: false,
            to: Box::new(Self::Primitive("str".to_owned())),
        }
    }

    /// The same with other types where `replace` gives one, at every depth but inside of an object. One
    /// Rust type will stand for all that a script puts in there:
    /// `decisions/2026-12-23-compile-containers-for-one-type-of-value.md`.
    pub fn with(&self, replace: &impl Fn(&Self) -> Option<Self>) -> Self {
        let with = |inner: &Self| inner.with(replace);
        if let Some(other) = replace(self) {
            return other;
        }
        match self {
            Self::Named(named) if OwnValue::of(named).is_some() => Self::Named(Named {
                path: named.path.clone(),
                arguments: named.arguments.iter().map(with).collect(),
            }),
            Self::Reference { is_mutable, to } => Self::Reference {
                is_mutable: *is_mutable,
                to: Box::new(with(to)),
            },
            Self::List(inner) => Self::List(Box::new(with(inner))),
            Self::Tuple(inner) => Self::Tuple(inner.iter().map(with).collect()),
            other => other.clone(),
        }
    }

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
    /// By the path only. If a crate that is not Rust's own has the same one, rustc notices.
    pub fn of(named: &Named) -> Option<Self> {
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

/// What the type parameters in a signature or an alias stand for, and `Self`.
pub type Meanings = HashMap<String, Type>;

/// Reads the types that one crate writes.
pub struct Reader<'a> {
    crates: &'a Crates,
    krate: usize,
    meanings: Meanings,
    /// The aliases that led here. Rust has none that leads to itself, but a damaged file can.
    aliases: Vec<Place>,
}

impl<'a> Reader<'a> {
    pub fn new(crates: &'a Crates, krate: usize, meanings: Meanings) -> Self {
        Self {
            crates,
            krate,
            meanings,
            aliases: Vec::new(),
        }
    }

    pub fn read(&self, source: &SourceType) -> Type {
        match source {
            SourceType::ResolvedPath(path) => self.read_path(path),
            SourceType::Generic(name) => match self.meanings.get(name) {
                Some(meaning) => meaning.clone(),
                None => Type::Parameter(name.clone()),
            },
            SourceType::Primitive(name) => Type::Primitive(name.clone()),
            SourceType::BorrowedRef {
                is_mutable, type_, ..
            } => Type::Reference {
                is_mutable: *is_mutable,
                to: Box::new(self.read(type_)),
            },
            SourceType::Tuple(inner) => {
                Type::Tuple(inner.iter().map(|inner| self.read(inner)).collect())
            }
            SourceType::Slice(inner) | SourceType::Array { type_: inner, .. } => {
                Type::List(Box::new(self.read(inner)))
            }
            // The pattern is lost here. It makes another type, so rustc refuses a plain number.
            SourceType::Pat { type_, .. } => self.read(type_),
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

    fn read_path(&self, path: &Path) -> Type {
        let written = match path.args.as_deref() {
            Some(GenericArgs::AngleBracketed { args, .. }) => &args[..],
            _ => &[],
        };
        let arguments = written.iter().filter_map(|argument| match argument {
            GenericArg::Type(argument) => Some(self.read(argument)),
            GenericArg::Const(_) => Some(Type::Constant),
            GenericArg::Infer => Some(Type::Associated),
            GenericArg::Lifetime(_) => None,
        });
        let arguments = arguments.collect();
        if let Some(place) = self.crates.resolve(self.krate, path.id)
            && let ItemEnum::TypeAlias(alias) = &self.crates.item(place).inner
        {
            return self.read_alias(place, alias, arguments);
        }
        match self.crates.summary(self.krate, path.id) {
            Some(summary) if summary.kind != ItemKind::TypeAlias => Type::Named(Named {
                path: summary.path.join("::"),
                arguments,
            }),
            _ => Type::Undescribed,
        }
    }

    fn read_alias(&self, place: Place, alias: &TypeAlias, arguments: Vec<Type>) -> Type {
        if self.aliases.contains(&place) {
            return Type::Undescribed;
        }
        let mut inside = Self::new(self.crates, place.krate, Meanings::new());
        inside.aliases = [&self.aliases[..], &[place]].concat();
        let mut arguments = arguments.into_iter();
        for parameter in &alias.generics.params {
            let default = match &parameter.kind {
                GenericParamDefKind::Lifetime { .. } => continue,
                GenericParamDefKind::Type { default, .. } => default.as_ref(),
                GenericParamDefKind::Const { .. } => None,
            };
            // A default can name the parameters before it.
            let default = || default.map(|default| inside.read(default));
            if let Some(meaning) = arguments.next().or_else(default) {
                inside.meanings.insert(parameter.name.clone(), meaning);
            }
        }
        inside.read(&alias.type_)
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
