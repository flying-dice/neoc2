//! What a type in a signature is for scripts, by its name. A macro knows no more of it.
//!
//! So the functions for `neoc` name the type of `std` that is meant, and rustc refuses one that only is called like it.

use proc_macro2::{Group, Span, TokenStream, TokenTree};
use quote::{format_ident, quote};
use syn::{Error, GenericArgument, Lifetime, PathArguments, PathSegment, Type, spanned::Spanned};

use crate::{export::HeldType, names::Scope};

/// As many as one result can have.
const MOST_RESULTS: usize = 8;

/// The type of an argument, or of a result that is there.
#[derive(Clone)]
pub enum Kind {
    Nothing,
    Bool,
    /// Every number that is one in Luau, by its name in Rust.
    Number(&'static str),
    /// `u64` or `i64`.
    Whole(&'static str),
    Text(Text),
    List(Text),
    Optional(Box<Kind>),
    Several(Vec<Kind>),
    /// A value of the exported crate's type.
    Object(Object),
}

#[derive(Clone)]
pub struct Object {
    pub of: HeldType,
    pub passed: Passed,
}

#[derive(Clone)]
pub enum Passed {
    Owned,
    /// With the lifetime, if it has a name, and whether it can be changed.
    Borrowed(Option<Lifetime>, bool),
}

#[derive(Clone)]
pub struct Text {
    /// As `[u8]`, and not as `str`.
    pub is_bytes: bool,
    pub held: Held,
}

#[derive(Clone)]
pub enum Held {
    Owned,
    /// With the lifetime, if it has a name.
    Borrowed(Option<Lifetime>),
    Static,
    /// A `Cow`. A script gets a copy in any case, so its lifetime does not matter.
    Shared,
}

pub struct Argument {
    pub kind: Kind,
    pub at: Type,
}

pub struct Outcome {
    pub kind: Kind,
    pub at: Option<Type>,
    pub can_fail: bool,
}

/// The types of the exported crate's source, and what it calls the one around a value of them.
#[derive(Clone, Copy)]
pub struct Wrapper<'a>(pub &'a str);

const NUMBERS: [&str; 9] = [
    "f64", "u8", "u16", "u32", "usize", "i8", "i16", "i32", "isize",
];
const WHOLE: [&str; 2] = ["u64", "i64"];

impl Argument {
    pub fn read(at: &Type, scope: &Scope<'_>) -> syn::Result<Self> {
        let kind = Kind::read(at, scope)?;
        let refused = |message: &str| Err(Error::new_spanned(at, message));
        match &kind {
            Kind::Nothing | Kind::Several(_) => {
                refused("scripts cannot pass this: write an argument for each value")
            }
            Kind::Optional(inside) if matches!(**inside, Kind::Several(_)) => {
                refused("scripts cannot pass this: write an argument for each value")
            }
            Kind::Optional(inside) if matches!(**inside, Kind::Object(_)) => {
                refused("scripts cannot leave out an object: write a function without it")
            }
            _ if kind.has_only_results() => refused(
                "the text of a script is only there during the call: take a `&str` or a `String`",
            ),
            _ => Ok(Self {
                kind,
                at: at.clone(),
            }),
        }
    }
}

impl Outcome {
    pub fn nothing() -> Self {
        Self {
            kind: Kind::Nothing,
            at: None,
            can_fail: false,
        }
    }

    pub fn read(at: &Type, scope: &Scope<'_>) -> syn::Result<Self> {
        let ok = last_segment(at).filter(|last| last.ident == "Result");
        // An alias such as `std::io::Result` names only the type of the value.
        let ok = ok.and_then(first_type);
        let kind = Kind::read(ok.unwrap_or(at), scope)?;
        if kind.has_borrowed_object() {
            let message = "a script keeps an object for as long as it wants, so return one that is its own, such as a clone";
            return Err(Error::new_spanned(at, message));
        }
        Ok(Self {
            kind,
            at: Some(at.clone()),
            can_fail: ok.is_some(),
        })
    }
}

impl Kind {
    fn read(at: &Type, scope: &Scope<'_>) -> syn::Result<Self> {
        let unknown = || {
            let refusal = scope.refusal(at);
            Error::new_spanned(at, refusal.as_deref().unwrap_or(unknown_type(at)))
        };
        if let Some(of) = scope.held(at) {
            return Ok(Self::object(of, Passed::Owned));
        }
        match at {
            Type::Paren(inside) => Self::read(&inside.elem, scope),
            Type::Group(inside) => Self::read(&inside.elem, scope),
            Type::Tuple(tuple) if tuple.elems.is_empty() => Ok(Self::Nothing),
            Type::Tuple(tuple) => {
                let count = tuple.elems.len();
                if !(2..=MOST_RESULTS).contains(&count) {
                    let message = format!(
                        "a function for scripts has up to {MOST_RESULTS} results, and a tuple is for 2 or more"
                    );
                    return Err(Error::new_spanned(at, message));
                }
                let single = |one: &Type| match Self::read(one, scope)? {
                    Self::Nothing | Self::Several(_) => Err(not_inside(one)),
                    Self::Optional(inside) if matches!(*inside, Self::Several(_)) => {
                        Err(not_inside(one))
                    }
                    kind => Ok(kind),
                };
                let all = tuple.elems.iter().map(single);
                Ok(Self::Several(all.collect::<syn::Result<_>>()?))
            }
            Type::Reference(reference) if let Some(of) = scope.held(&reference.elem) => {
                let named = reference.lifetime.clone().filter(|one| one.ident != "_");
                if named.as_ref().is_some_and(|one| one.ident == "static") {
                    let message = "an object is only there during the call: take a `&T`";
                    return Err(Error::new_spanned(at, message));
                }
                let passed = Passed::Borrowed(named, reference.mutability.is_some());
                Ok(Self::object(of, passed))
            }
            Type::Reference(reference) if reference.mutability.is_none() => {
                let held = match &reference.lifetime {
                    Some(lifetime) if lifetime.ident == "static" => Held::Static,
                    Some(lifetime) if lifetime.ident == "_" => Held::Borrowed(None),
                    lifetime => Held::Borrowed(lifetime.clone()),
                };
                let is_bytes = match &*reference.elem {
                    Type::Slice(slice) if is_named(&slice.elem, "u8") => true,
                    other if is_named(other, "str") => false,
                    other => {
                        let refusal = scope.refusal(other);
                        return Err(refusal.map_or_else(unknown, |why| Error::new_spanned(at, why)));
                    }
                };
                Ok(Self::Text(Text { is_bytes, held }))
            }
            Type::Path(_) => {
                let last = last_segment(at).ok_or_else(unknown)?;
                Self::read_named(last, at, scope)?.ok_or_else(unknown)
            }
            _ => Err(unknown()),
        }
    }

    fn read_named(last: &PathSegment, at: &Type, scope: &Scope<'_>) -> syn::Result<Option<Self>> {
        let name = last.ident.to_string();
        let Some(inside) = first_type(last) else {
            if !matches!(last.arguments, PathArguments::None) {
                return Ok(None);
            }
            let number = NUMBERS.into_iter().find(|number| *number == name);
            let whole = WHOLE.into_iter().find(|whole| *whole == name);
            let owned = Text {
                is_bytes: false,
                held: Held::Owned,
            };
            let text = (name == "String").then_some(Self::Text(owned));
            let boolean = (name == "bool").then_some(Self::Bool);
            let number = number.map(Self::Number).or(whole.map(Self::Whole));
            return Ok(number.or(text).or(boolean));
        };
        if name == "Vec" && is_named(inside, "u8") {
            return Ok(Some(Self::Text(Text {
                is_bytes: true,
                held: Held::Owned,
            })));
        }
        if name == "Cow" {
            let is_bytes = matches!(inside, Type::Slice(slice) if is_named(&slice.elem, "u8"));
            let text = (is_bytes || is_named(inside, "str")).then_some(Self::Text(Text {
                is_bytes,
                held: Held::Shared,
            }));
            return Ok(text);
        }
        match (&*name, Self::read(inside, scope)) {
            ("Vec", Ok(Self::Text(text))) => Ok(Some(Self::List(text))),
            ("Option", Ok(Self::Nothing | Self::Optional(_))) => Err(not_inside(inside)),
            ("Option", Ok(kind)) => Ok(Some(Self::Optional(Box::new(kind)))),
            ("Option", Err(problem)) => Err(problem),
            ("Result", _) => {
                let message = "a `Result` can only be around all that a function returns";
                Err(Error::new_spanned(at, message))
            }
            _ => Ok(None),
        }
    }

    fn object(of: &HeldType, passed: Passed) -> Self {
        let of = of.clone();
        Self::Object(Object { of, passed })
    }

    fn has_borrowed_object(&self) -> bool {
        match self {
            Self::Object(object) => matches!(object.passed, Passed::Borrowed(..)),
            Self::Optional(inside) => inside.has_borrowed_object(),
            Self::Several(all) => all.iter().any(Self::has_borrowed_object),
            _ => false,
        }
    }

    /// Whether scripts have the object no longer after the call.
    pub fn is_taken_away(&self) -> bool {
        matches!(self, Self::Object(object) if object.is_taken_away())
    }

    /// Whether `neoc-module` takes it as an argument beside such an object.
    pub fn is_beside_taken(&self) -> bool {
        match self {
            Self::List(_) => false,
            Self::Optional(inside) => matches!(**inside, Self::Whole(_)),
            _ => true,
        }
    }

    fn texts(&self) -> Vec<&Text> {
        match self {
            Self::Text(text) | Self::List(text) => vec![text],
            Self::Optional(inside) => inside.texts(),
            Self::Several(all) => all.iter().flat_map(Self::texts).collect(),
            _ => Vec::new(),
        }
    }

    /// Whether it has a text that no argument can be.
    fn has_only_results(&self) -> bool {
        let mut texts = self.texts().into_iter();
        texts.any(|text| matches!(text.held, Held::Static | Held::Shared))
    }

    /// The lifetime of each text or object that is borrowed, if it has a name.
    pub fn lifetimes(&self) -> Vec<Option<&Lifetime>> {
        if let Self::Object(object) = self {
            return match &object.passed {
                Passed::Borrowed(lifetime, _) => vec![lifetime.as_ref()],
                Passed::Owned => Vec::new(),
            };
        }
        let borrowed = |text: &'_ Text| matches!(text.held, Held::Borrowed(_));
        let texts = self.texts().into_iter().filter(|text| borrowed(text));
        texts
            .map(|text| match &text.held {
                Held::Borrowed(lifetime) => lifetime.as_ref(),
                _ => None,
            })
            .collect()
    }

    /// How `neoc-module` passes it: a text and each text of a list is borrowed for the call, with `lifetime` where it has no name.
    pub fn as_argument(&self, lifetime: Option<&Lifetime>, wrapper: Wrapper<'_>) -> TokenStream {
        if let Self::Object(object) = self {
            return object.as_argument(lifetime, wrapper);
        }
        self.written(wrapper, &|text| {
            let named = match &text.held {
                Held::Borrowed(Some(named)) => Some(named),
                Held::Borrowed(None) => lifetime,
                _ => None,
            };
            let borrowed = borrowed(text);
            quote!(& #named #borrowed)
        })
    }

    /// How `neoc-module` takes it back: only a text that is borrowed from an argument stays so, and that in no list.
    pub fn as_result(&self, lifetime: Option<&Lifetime>, wrapper: Wrapper<'_>) -> TokenStream {
        if let Self::List(text) = self {
            let owned = owned(text);
            return quote!(::std::vec::Vec<#owned>);
        }
        match self {
            Self::Optional(inside) => {
                let inside = inside.as_result(lifetime, wrapper);
                quote!(::std::option::Option<#inside>)
            }
            Self::Several(all) => {
                let all = all.iter().map(|one| one.as_result(lifetime, wrapper));
                quote!((#(#all),*))
            }
            _ => self.written(wrapper, &|text| match &text.held {
                Held::Borrowed(named) => {
                    let named = named.as_ref().or(lifetime);
                    let borrowed = borrowed(text);
                    quote!(& #named #borrowed)
                }
                _ => owned(text),
            }),
        }
    }

    fn written(&self, wrapper: Wrapper<'_>, of_text: &dyn Fn(&Text) -> TokenStream) -> TokenStream {
        match self {
            Self::Object(object) => {
                let of = wrapper.around(&object.of);
                quote!(::neoc_module::Object<#of>)
            }
            Self::Nothing => quote!(()),
            Self::Bool => quote!(::std::primitive::bool),
            Self::Number(name) | Self::Whole(name) => {
                let name = format_ident!("{name}");
                quote!(::std::primitive::#name)
            }
            Self::Text(text) => of_text(text),
            Self::List(text) => {
                let text = of_text(text);
                quote!(::std::vec::Vec<#text>)
            }
            Self::Optional(inside) => {
                let inside = inside.written(wrapper, of_text);
                quote!(::std::option::Option<#inside>)
            }
            Self::Several(all) => {
                let all = all.iter().map(|one| one.written(wrapper, of_text));
                quote!((#(#all),*))
            }
        }
    }

    /// Makes what the author's function takes of what [`Self::as_argument`] says.
    pub fn given_from(&self, value: TokenStream) -> TokenStream {
        if let Self::Object(object) = self {
            return match &object.passed {
                Passed::Owned if object.of.is_copied => quote!(#value.0),
                Passed::Owned => quote!(::neoc_module::Object::into_inner(#value).0),
                Passed::Borrowed(_, true) => quote!(&mut #value.0),
                Passed::Borrowed(_, false) => quote!(&#value.0),
            };
        }
        // Arguments have no other objects.
        self.converted(value, Wrapper(""), &|text, _| {
            matches!(text.held, Held::Owned)
        })
    }

    /// Makes what [`Self::as_result`] says of what the author's function returns.
    pub fn returned_from(&self, value: TokenStream, wrapper: Wrapper<'_>) -> TokenStream {
        self.converted(value, wrapper, &|text, is_in_list| match text.held {
            Held::Owned => false,
            Held::Static | Held::Shared => true,
            Held::Borrowed(_) => is_in_list,
        })
    }

    /// Copies each text for which `is_copied` holds, which also gets whether it is in a list. Makes objects of what is none yet.
    fn converted(
        &self,
        value: TokenStream,
        wrapper: Wrapper<'_>,
        is_copied: &dyn Fn(&Text, bool) -> bool,
    ) -> TokenStream {
        match self {
            Self::Object(_) => {
                let wrapper = wrapper.path();
                quote!(::neoc_module::Object::new(#wrapper(#value)))
            }
            Self::Text(text) if is_copied(text, false) => {
                let owned = owned(text);
                quote!(<#owned as ::std::convert::From<_>>::from(#value))
            }
            Self::List(text) if is_copied(text, true) => {
                let owned = owned(text);
                quote! {
                    ::std::iter::Iterator::collect::<::std::vec::Vec<#owned>>(::std::iter::Iterator::map(
                        ::std::iter::IntoIterator::into_iter(#value),
                        <#owned as ::std::convert::From<_>>::from,
                    ))
                }
            }
            Self::Optional(inside) if inside.is_converted(is_copied) => {
                let inside = inside.converted(quote!(value), wrapper, is_copied);
                quote!(::std::option::Option::map(#value, |value| #inside))
            }
            Self::Several(all) if self.is_converted(is_copied) => {
                let names = (0..all.len()).map(|index| format_ident!("value{index}"));
                let names: Vec<_> = names.collect();
                let all = all.iter().zip(&names);
                let all = all.map(|(one, name)| one.converted(quote!(#name), wrapper, is_copied));
                quote!({ let (#(#names),*) = #value; (#(#all),*) })
            }
            _ => value,
        }
    }

    fn is_converted(&self, is_copied: &dyn Fn(&Text, bool) -> bool) -> bool {
        match self {
            Self::Object(_) => true,
            Self::Text(text) => is_copied(text, false),
            Self::List(text) => is_copied(text, true),
            Self::Optional(inside) => inside.is_converted(is_copied),
            Self::Several(all) => all.iter().any(|one| one.is_converted(is_copied)),
            _ => false,
        }
    }
}

impl Object {
    fn is_taken_away(&self) -> bool {
        matches!(self.passed, Passed::Owned) && !self.of.is_copied
    }

    fn as_argument(&self, lifetime: Option<&Lifetime>, wrapper: Wrapper<'_>) -> TokenStream {
        let of = wrapper.around(&self.of);
        match &self.passed {
            // The script keeps its own.
            Passed::Owned if self.of.is_copied => quote!(&#of),
            Passed::Owned => quote!(::neoc_module::Object<#of>),
            Passed::Borrowed(named, is_mutable) => {
                let named = named.as_ref().or(lifetime);
                let mutability = is_mutable.then(|| quote!(mut));
                quote!(& #named #mutability #of)
            }
        }
    }
}

impl Wrapper<'_> {
    /// From the module with our functions.
    pub fn path(self) -> TokenStream {
        let name = format_ident!("{}", self.0);
        quote!(super::__neoc_exported::#name)
    }

    /// The type of the library around a value of this one.
    pub fn around(self, of: &HeldType) -> TokenStream {
        let (wrapper, of) = (self.path(), of.in_rust(Span::call_site()));
        quote!(#wrapper<#of>)
    }
}

/// The same tokens, for which the compiler shows this place if something is wrong with them.
pub fn at(place: &impl Spanned, tokens: &TokenStream) -> TokenStream {
    // Names still mean what they do in the rest of our functions.
    let span = place.span().resolved_at(Span::call_site());
    let tokens = tokens.clone().into_iter();
    tokens.map(|token| respanned(token, span)).collect()
}

fn respanned(token: TokenTree, span: Span) -> TokenTree {
    let mut token = match token {
        TokenTree::Group(group) => {
            let inside = group.stream().into_iter();
            let inside = inside.map(|token| respanned(token, span)).collect();
            TokenTree::Group(Group::new(group.delimiter(), inside))
        }
        other => other,
    };
    token.set_span(span);
    token
}

fn borrowed(text: &Text) -> TokenStream {
    if text.is_bytes {
        quote!([::std::primitive::u8])
    } else {
        quote!(::std::primitive::str)
    }
}

fn owned(text: &Text) -> TokenStream {
    if text.is_bytes {
        quote!(::std::vec::Vec<::std::primitive::u8>)
    } else {
        quote!(::std::string::String)
    }
}

fn last_segment(of: &Type) -> Option<&PathSegment> {
    match of {
        Type::Path(path) if path.qself.is_none() => path.path.segments.last(),
        Type::Paren(inside) => last_segment(&inside.elem),
        Type::Group(inside) => last_segment(&inside.elem),
        _ => None,
    }
}

fn first_type(segment: &PathSegment) -> Option<&Type> {
    let PathArguments::AngleBracketed(all) = &segment.arguments else {
        return None;
    };
    all.args.iter().find_map(|one| match one {
        GenericArgument::Type(of) => Some(of),
        _ => None,
    })
}

fn is_named(of: &Type, name: &str) -> bool {
    last_segment(of).is_some_and(|last| last.ident == name && last.arguments.is_none())
}

fn not_inside(at: &Type) -> Error {
    Error::new_spanned(
        at,
        "scripts cannot tell this from what is around it: return it on its own",
    )
}

fn unknown_type(at: &Type) -> &'static str {
    let name = last_segment(at).map(|last| last.ident.to_string());
    match name.as_deref() {
        Some("f32") => "scripts have `f64` for this",
        Some("u128" | "i128") => "scripts have `u64` and `i64` at most",
        Some("char") => "scripts have `&str` or `String` for this",
        Some("Result") => {
            "the type in this `Result` is not written here, and only its name can be seen: write `Result<T, E>`"
        }
        Some("Vec") => "scripts only get a list of texts, such as `Vec<String>`",
        _ => {
            "scripts have no type for this. If it is another name for one that they have, write that one"
        }
    }
}
