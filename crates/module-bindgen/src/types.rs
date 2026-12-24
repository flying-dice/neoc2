//! Types as the rules see them: every name replaced by what it stands for.

use std::{collections::HashMap, slice};

use rustdoc_types::{
    GenericArg, GenericArgs, GenericBound, GenericParamDefKind, ItemEnum, ItemKind, Path,
    Type as SourceType, TypeAlias,
};

use crate::crates::{Crates, Place};

#[derive(Clone, PartialEq)]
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

#[derive(Clone, PartialEq)]
pub struct Named {
    /// Where the type is defined.
    pub path: String,
    /// As they are written. A default that is left out is not here, and so does not count, even if it is no
    /// fixed type, such as the `fn() -> T` of `LazyLock<T>`.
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

    /// The same with one type in place of another, at every depth but inside of an object. One Rust type
    /// will stand for all that a script puts in there:
    /// `decisions/2026-12-23-compile-containers-for-one-type-of-value.md`.
    pub fn replace_outside_objects(&self, old: &Self, new: &Self) -> Self {
        let replace = |inner: &Self| inner.replace_outside_objects(old, new);
        if self == old {
            return new.clone();
        }
        match self {
            Self::Named(named) if OwnValue::of(named).is_some() => Self::Named(Named {
                path: named.path.clone(),
                arguments: named.arguments.iter().map(replace).collect(),
            }),
            Self::Reference { is_mutable, to } => Self::Reference {
                is_mutable: *is_mutable,
                to: Box::new(replace(to)),
            },
            Self::List(inner) => Self::List(Box::new(replace(inner))),
            Self::Tuple(inner) => Self::Tuple(inner.iter().map(replace).collect()),
            unchanged => unchanged.clone(),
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

    /// Whether it is this type, or has it in it, at any depth.
    pub fn has(&self, part: &Self) -> bool {
        self == part || self.parts().iter().any(|inner| inner.has(part))
    }

    /// How many types it is, with itself and all that are in it.
    fn size(&self) -> usize {
        1 + self.parts().iter().map(Self::size).sum::<usize>()
    }

    pub fn is_borrowed_text(&self) -> bool {
        *self == Self::borrowed_text()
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

/// The most parts that a type can have. Each alias counts as one, besides what it stands for. The largest
/// type of `typenum` has 130. This ends aliases that lead to themselves or double, and no type can use up
/// the stack.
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
        let read = self.read_part(source, &mut { MOST_PARTS });
        read.unwrap_or(Type::Undescribed)
    }

    /// `left` is how many parts the whole type can still have. `None` if that is not enough.
    fn read_part(&self, source: &SourceType, left: &mut usize) -> Option<Type> {
        if let SourceType::Generic(name) = source
            && let Some(meaning) = self.meanings.get(name)
        {
            return spend(left, meaning.clone());
        }
        *left = left.checked_sub(1)?;
        let part = match source {
            SourceType::ResolvedPath(path) => self.read_path(path, left)?,
            SourceType::Generic(name) => Type::Parameter(name.clone()),
            SourceType::Primitive(name) => Type::Primitive(name.clone()),
            SourceType::BorrowedRef {
                is_mutable, type_, ..
            } => Type::Reference {
                is_mutable: *is_mutable,
                to: Box::new(self.read_part(type_, left)?),
            },
            SourceType::Tuple(inner) => {
                let inner = inner.iter().map(|inner| self.read_part(inner, left));
                Type::Tuple(inner.collect::<Option<_>>()?)
            }
            SourceType::Slice(inner) | SourceType::Array { type_: inner, .. } => {
                Type::List(Box::new(self.read_part(inner, left)?))
            }
            // The pattern is lost here. It makes another type, so rustc refuses a plain number.
            SourceType::Pat { type_, .. } => self.read_part(type_, left)?,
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
        };
        Some(part)
    }

    fn read_path(&self, path: &Path, left: &mut usize) -> Option<Type> {
        let written = match path.args.as_deref() {
            Some(GenericArgs::AngleBracketed { args, .. }) => &args[..],
            _ => &[],
        };
        let mut arguments = Vec::new();
        for argument in written {
            arguments.push(match argument {
                GenericArg::Type(argument) => self.read_part(argument, left)?,
                GenericArg::Const(_) => spend(left, Type::Constant)?,
                GenericArg::Infer => spend(left, Type::Associated)?,
                GenericArg::Lifetime(_) => continue,
            });
        }
        if let Some(place) = self.crates.resolve(self.krate, path.id)
            && let ItemEnum::TypeAlias(alias) = &self.crates.item(place).inner
        {
            return self.read_alias(place, alias, arguments, left);
        }
        Some(match self.crates.summary(self.krate, path.id) {
            Some(summary) if summary.kind != ItemKind::TypeAlias => Type::Named(Named {
                path: summary.path.join("::"),
                arguments,
            }),
            _ => Type::Undescribed,
        })
    }

    fn read_alias(
        &self,
        place: Place,
        alias: &TypeAlias,
        arguments: Vec<Type>,
        left: &mut usize,
    ) -> Option<Type> {
        let mut inside = Self::new(self.crates, place.krate, Meanings::new());
        let mut arguments = arguments.into_iter();
        for parameter in &alias.generics.params {
            let default = match &parameter.kind {
                GenericParamDefKind::Lifetime { .. } => continue,
                GenericParamDefKind::Type { default, .. } => default.as_ref(),
                GenericParamDefKind::Const { .. } => None,
            };
            let meaning = match (arguments.next(), default) {
                (Some(argument), _) => argument,
                // A default can name the parameters before it.
                (None, Some(default)) => inside.read_part(default, left)?,
                (None, None) => continue,
            };
            inside.meanings.insert(parameter.name.clone(), meaning);
        }
        // Their parts count where the alias uses them, however often. The alias itself stays counted, so there is
        // an end to those that lead to themselves.
        *left += inside.meanings.values().map(Type::size).sum::<usize>();
        inside.read_part(&alias.type_, left)
    }
}

/// Takes the parts of this type from what is left. `None` if there are not enough.
fn spend(left: &mut usize, of: Type) -> Option<Type> {
    *left = left.checked_sub(of.size())?;
    Some(of)
}

/// Whether what has these bounds is a function.
pub fn is_callable(bounds: &[GenericBound]) -> bool {
    bounds.iter().any(|bound| {
        matches!(bound, GenericBound::TraitBound { trait_, .. } if is_callable_trait(trait_))
    })
}

/// Only the traits of functions are written with parentheses.
fn is_callable_trait(path: &Path) -> bool {
    let arguments = path.args.as_deref();
    matches!(arguments, Some(GenericArgs::Parenthesized { .. }))
}
