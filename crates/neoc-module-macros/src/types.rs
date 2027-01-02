//! What a type in a signature is for scripts, by its name. A macro knows no more of it.
//!
//! So the functions for `neoc` name the type of `std` that is meant, and rustc refuses one that only is called like it.

use proc_macro2::{Group, Span, TokenStream, TokenTree};
use quote::{format_ident, quote};
use syn::{Error, GenericArgument, Lifetime, PathArguments, PathSegment, Type, spanned::Spanned};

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

const NUMBERS: [&str; 9] = [
    "f64", "u8", "u16", "u32", "usize", "i8", "i16", "i32", "isize",
];
const WHOLE: [&str; 2] = ["u64", "i64"];

impl Argument {
    pub fn read(at: &Type) -> syn::Result<Self> {
        let kind = Kind::read(at)?;
        let refused = |message: &str| Err(Error::new_spanned(at, message));
        match &kind {
            Kind::Nothing | Kind::Several(_) => {
                refused("scripts cannot pass this: write an argument for each value")
            }
            Kind::Optional(inside) if matches!(**inside, Kind::Several(_)) => {
                refused("scripts cannot pass this: write an argument for each value")
            }
            _ if kind.has_static() => refused(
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

    pub fn read(at: &Type) -> syn::Result<Self> {
        let ok = last_segment(at).filter(|last| last.ident == "Result");
        // An alias such as `std::io::Result` names only the type of the value.
        let ok = ok.and_then(first_type);
        Ok(Self {
            kind: Kind::read(ok.unwrap_or(at))?,
            at: Some(at.clone()),
            can_fail: ok.is_some(),
        })
    }
}

impl Kind {
    fn read(at: &Type) -> syn::Result<Self> {
        let unknown = || Error::new_spanned(at, unknown_type(at));
        match at {
            Type::Paren(inside) => Self::read(&inside.elem),
            Type::Group(inside) => Self::read(&inside.elem),
            Type::Tuple(tuple) if tuple.elems.is_empty() => Ok(Self::Nothing),
            Type::Tuple(tuple) => {
                let count = tuple.elems.len();
                if !(2..=MOST_RESULTS).contains(&count) {
                    let message = format!(
                        "a function for scripts has up to {MOST_RESULTS} results, and a tuple is for 2 or more"
                    );
                    return Err(Error::new_spanned(at, message));
                }
                let single = |one: &Type| match Self::read(one)? {
                    Self::Nothing | Self::Several(_) => Err(not_inside(one)),
                    Self::Optional(inside) if matches!(*inside, Self::Several(_)) => {
                        Err(not_inside(one))
                    }
                    kind => Ok(kind),
                };
                let all = tuple.elems.iter().map(single);
                Ok(Self::Several(all.collect::<syn::Result<_>>()?))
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
                    _ => return Err(unknown()),
                };
                Ok(Self::Text(Text { is_bytes, held }))
            }
            Type::Path(_) => {
                let last = last_segment(at).ok_or_else(unknown)?;
                Self::read_named(last, at)?.ok_or_else(unknown)
            }
            _ => Err(unknown()),
        }
    }

    fn read_named(last: &PathSegment, at: &Type) -> syn::Result<Option<Self>> {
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
        match (&*name, Self::read(inside)) {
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

    fn texts(&self) -> Vec<&Text> {
        match self {
            Self::Text(text) | Self::List(text) => vec![text],
            Self::Optional(inside) => inside.texts(),
            Self::Several(all) => all.iter().flat_map(Self::texts).collect(),
            _ => Vec::new(),
        }
    }

    fn has_static(&self) -> bool {
        let mut texts = self.texts().into_iter();
        texts.any(|text| matches!(text.held, Held::Static))
    }

    /// The lifetime of each text that is borrowed, if it has a name.
    pub fn lifetimes(&self) -> Vec<Option<&Lifetime>> {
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
    pub fn as_argument(&self, lifetime: Option<&Lifetime>) -> TokenStream {
        self.written(&|text| {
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
    pub fn as_result(&self, lifetime: Option<&Lifetime>) -> TokenStream {
        if let Self::List(text) = self {
            let owned = owned(text);
            return quote!(::std::vec::Vec<#owned>);
        }
        match self {
            Self::Optional(inside) => {
                let inside = inside.as_result(lifetime);
                quote!(::std::option::Option<#inside>)
            }
            Self::Several(all) => {
                let all = all.iter().map(|one| one.as_result(lifetime));
                quote!((#(#all),*))
            }
            _ => self.written(&|text| match &text.held {
                Held::Borrowed(named) => {
                    let named = named.as_ref().or(lifetime);
                    let borrowed = borrowed(text);
                    quote!(& #named #borrowed)
                }
                _ => owned(text),
            }),
        }
    }

    fn written(&self, of_text: &dyn Fn(&Text) -> TokenStream) -> TokenStream {
        match self {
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
                let inside = inside.written(of_text);
                quote!(::std::option::Option<#inside>)
            }
            Self::Several(all) => {
                let all = all.iter().map(|one| one.written(of_text));
                quote!((#(#all),*))
            }
        }
    }

    /// Makes what the author's function takes of what [`Self::as_argument`] says.
    pub fn given_from(&self, value: TokenStream) -> TokenStream {
        self.converted(value, &|text, _| matches!(text.held, Held::Owned))
    }

    /// Makes what [`Self::as_result`] says of what the author's function returns.
    pub fn returned_from(&self, value: TokenStream) -> TokenStream {
        self.converted(value, &|text, is_in_list| match text.held {
            Held::Owned => false,
            Held::Static => true,
            Held::Borrowed(_) => is_in_list,
        })
    }

    /// Copies each text for which `is_copied` holds, which also gets whether it is in a list.
    fn converted(
        &self,
        value: TokenStream,
        is_copied: &dyn Fn(&Text, bool) -> bool,
    ) -> TokenStream {
        match self {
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
                let inside = inside.converted(quote!(value), is_copied);
                quote!(::std::option::Option::map(#value, |value| #inside))
            }
            Self::Several(all) if self.is_converted(is_copied) => {
                let names = (0..all.len()).map(|index| format_ident!("value{index}"));
                let names: Vec<_> = names.collect();
                let all = all.iter().zip(&names);
                let all = all.map(|(one, name)| one.converted(quote!(#name), is_copied));
                quote!({ let (#(#names),*) = #value; (#(#all),*) })
            }
            _ => value,
        }
    }

    fn is_converted(&self, is_copied: &dyn Fn(&Text, bool) -> bool) -> bool {
        match self {
            Self::Text(text) => is_copied(text, false),
            Self::List(text) => is_copied(text, true),
            Self::Optional(inside) => inside.is_converted(is_copied),
            Self::Several(all) => all.iter().any(|one| one.is_converted(is_copied)),
            _ => false,
        }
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
