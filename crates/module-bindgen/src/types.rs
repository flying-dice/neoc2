//! Types as the rules see them: every name replaced by what it stands for.

use std::{collections::HashMap, slice};

use rustdoc_types::{
    Enum, GenericArg, GenericArgs, GenericBound, GenericParamDef, GenericParamDefKind, Id,
    ItemEnum, ItemKind, Path, Struct, Type as SourceType, TypeAlias, Union,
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
    /// `impl Trait` in a result: the function decides what it is.
    Implementor,
    /// `dyn Trait`
    TraitObject,
    /// Such as `I::Item`, or `_`: something else decides the type.
    Associated,
    /// The `3` in `Grid<3>`.
    Constant,
    /// Another name for a type that no given file explains, or a type of more parts than anybody writes.
    Undescribed,
}

#[derive(Clone)]
pub struct Named {
    /// Where the type is defined.
    pub path: String,
    /// Without the defaults: `Vec<T>` is `Vec<T, Global>`, and with `Global` every `Vec<T>` would be one for
    /// a single type of value. One that is written out is only noticed in the crate that defines the type.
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

    /// The types that it is made of.
    pub fn parts(&self) -> &[Self] {
        match self {
            Self::Reference { to: inner, .. } | Self::List(inner) => slice::from_ref(&**inner),
            Self::Tuple(inner) => inner,
            Self::Named(named) => &named.arguments,
            _ => &[],
        }
    }

    /// How many types it is, with itself and all that are in it.
    fn size(&self) -> usize {
        1 + self.parts().iter().map(Self::size).sum::<usize>()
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

/// What the type parameters in a signature or an alias stand for, `Self`, and [`IMPL_TRAIT`].
pub type Meanings = HashMap<String, Type>;

/// Stands for every `impl Trait` in a parameter. No type parameter can have this name.
const IMPL_TRAIT: &str = "impl Trait";

/// The most parts that a type can have, with those that its aliases stand for. The largest of `typenum`
/// has 130. This ends aliases that lead to themselves or double, and no type can use up the stack.
const MOST_PARTS: usize = 256;

/// Reads the types that one crate writes.
pub struct Reader<'a> {
    crates: &'a Crates,
    krate: usize,
    meanings: Meanings,
}

impl<'a> Reader<'a> {
    pub fn new(crates: &'a Crates, krate: usize, meanings: Meanings) -> Self {
        Self {
            crates,
            krate,
            meanings,
        }
    }

    /// Reads the type of a function's parameter at this position. The caller chooses what `impl Trait` is
    /// there, at any depth, as with a type parameter.
    pub fn read_parameter(&self, position: usize, source: &SourceType) -> Type {
        let chosen = Type::Parameter(format!("impl {position}"));
        let mut meanings = self.meanings.clone();
        meanings.insert(IMPL_TRAIT.to_owned(), chosen);
        Self::new(self.crates, self.krate, meanings).read(source)
    }

    pub fn read(&self, source: &SourceType) -> Type {
        let mut left = MOST_PARTS;
        self.read_part(source, &mut left)
    }

    /// `left` is how many parts the whole type can still have.
    fn read_part(&self, source: &SourceType, left: &mut usize) -> Type {
        if !spend(left, 1) {
            return Type::Undescribed;
        }
        match source {
            SourceType::ResolvedPath(path) => self.read_path(path, left),
            SourceType::Generic(name) => match self.meanings.get(name) {
                Some(meaning) if spend(left, meaning.size()) => meaning.clone(),
                Some(_) => Type::Undescribed,
                None => Type::Parameter(name.clone()),
            },
            SourceType::Primitive(name) => Type::Primitive(name.clone()),
            SourceType::BorrowedRef {
                is_mutable, type_, ..
            } => Type::Reference {
                is_mutable: *is_mutable,
                to: Box::new(self.read_part(type_, left)),
            },
            SourceType::Tuple(inner) => {
                let inner = inner.iter().map(|inner| self.read_part(inner, left));
                Type::Tuple(inner.collect())
            }
            SourceType::Slice(inner) | SourceType::Array { type_: inner, .. } => {
                Type::List(Box::new(self.read_part(inner, left)))
            }
            // The pattern is lost here. It makes another type, so rustc refuses a plain number.
            SourceType::Pat { type_, .. } => self.read_part(type_, left),
            SourceType::RawPointer { .. } => Type::RawPointer,
            SourceType::FunctionPointer(_) => Type::Function,
            SourceType::ImplTrait(bounds) if is_callable(bounds) => Type::Function,
            SourceType::ImplTrait(_) => {
                let meaning = self.meanings.get(IMPL_TRAIT);
                meaning.cloned().unwrap_or(Type::Implementor)
            }
            SourceType::DynTrait(object)
                if object.traits.iter().any(|t| is_callable_trait(&t.trait_)) =>
            {
                Type::Function
            }
            SourceType::DynTrait(_) => Type::TraitObject,
            SourceType::QualifiedPath { .. } | SourceType::Infer => Type::Associated,
        }
    }

    fn read_path(&self, path: &Path, left: &mut usize) -> Type {
        let arguments = self.read_arguments(path, left);
        if let Some(place) = self.crates.resolve(self.krate, path.id)
            && let ItemEnum::TypeAlias(alias) = &self.crates.item(place).inner
        {
            return self.read_alias(place, alias, arguments, left);
        }
        match self.crates.summary(self.krate, path.id) {
            Some(summary) if summary.kind != ItemKind::TypeAlias => Type::Named(Named {
                path: summary.path.join("::"),
                arguments,
            }),
            _ => Type::Undescribed,
        }
    }

    /// What is written for the parameters of a type or an alias. See [`Named::arguments`].
    fn read_arguments(&self, path: &Path, left: &mut usize) -> Vec<Type> {
        let Some(GenericArgs::AngleBracketed { args, .. }) = path.args.as_deref() else {
            return Vec::new();
        };
        let mut parameters = self
            .parameters(path.id)
            .iter()
            .filter(|parameter| !matches!(parameter.kind, GenericParamDefKind::Lifetime { .. }));
        let arguments = args.iter().filter_map(|argument| {
            let read = match argument {
                GenericArg::Lifetime(_) => return None,
                GenericArg::Type(argument) => self.read_part(argument, left),
                GenericArg::Const(_) => Type::Constant,
                GenericArg::Infer => Type::Associated,
            };
            let parameter = parameters.next();
            let is_default = parameter.is_some_and(|parameter| is_default(parameter, argument));
            (!is_default).then_some(read)
        });
        arguments.collect()
    }

    /// The parameters of a type, if the same file defines it. Ids count within one file, so the defaults in
    /// another one cannot be compared with what is written here.
    fn parameters(&self, id: Id) -> &'a [GenericParamDef] {
        let place = self.crates.resolve(self.krate, id);
        let here = place.filter(|place| place.krate == self.krate);
        match here.map(|place| &self.crates.item(place).inner) {
            Some(
                ItemEnum::Struct(Struct { generics, .. })
                | ItemEnum::Enum(Enum { generics, .. })
                | ItemEnum::Union(Union { generics, .. }),
            ) => &generics.params,
            _ => &[],
        }
    }

    fn read_alias(
        &self,
        place: Place,
        alias: &TypeAlias,
        arguments: Vec<Type>,
        left: &mut usize,
    ) -> Type {
        let mut inside = Self::new(self.crates, place.krate, Meanings::new());
        let mut arguments = arguments.into_iter();
        for parameter in &alias.generics.params {
            let default = match &parameter.kind {
                GenericParamDefKind::Lifetime { .. } => continue,
                GenericParamDefKind::Type { default, .. } => default.as_ref(),
                GenericParamDefKind::Const { .. } => None,
            };
            // A default can name the parameters before it.
            let default = || default.map(|default| inside.read_part(default, left));
            if let Some(meaning) = arguments.next().or_else(default) {
                inside.meanings.insert(parameter.name.clone(), meaning);
            }
        }
        inside.read_part(&alias.type_, left)
    }
}

/// Whether the argument is what the parameter is without one.
fn is_default(parameter: &GenericParamDef, argument: &GenericArg) -> bool {
    match (&parameter.kind, argument) {
        (GenericParamDefKind::Type { default, .. }, GenericArg::Type(argument)) => {
            match (default, argument) {
                // The name of a parameter can mean something else where the type is used.
                (_, SourceType::Generic(_)) => false,
                // One type can be written with several paths.
                (Some(SourceType::ResolvedPath(default)), SourceType::ResolvedPath(argument)) => {
                    default.id == argument.id && default.args == argument.args
                }
                (default, argument) => default.as_ref() == Some(argument),
            }
        }
        (GenericParamDefKind::Const { default, .. }, GenericArg::Const(argument)) => {
            argument.is_literal && default.as_ref() == Some(&argument.expr)
        }
        _ => false,
    }
}

/// Takes this many from what is left. Returns whether there were enough.
fn spend(left: &mut usize, parts: usize) -> bool {
    let rest = left.checked_sub(parts);
    *left = rest.unwrap_or(0);
    rest.is_some()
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
