//! The first step: what is public in the module, as variants of an enum.

use std::mem;

use proc_macro2::{Span, TokenStream, TokenTree};
use quote::{ToTokens, format_ident, quote, quote_spanned};
use syn::{
    Attribute, Error, FnArg, ForeignItem, Ident, ImplItem, Item, ItemImpl, ItemMod, Meta, Pat,
    PatWild, Token, Type, UseTree, Visibility,
    parse::{Parse, Parser},
    punctuated::Punctuated,
    spanned::Spanned,
};

use crate::{export, names};

/// That the library has a global allocator of its own.
pub const OWN_ALLOCATOR: &str = "own_allocator";

/// The enum for [`Offer`](crate::offer) with what is public in the module. If the project exports a crate, each `impl` of one of its types in the
/// module becomes one of a trait, since Rust takes no other for a type of another crate.
pub fn offer(options: TokenStream, module: &mut ItemMod) -> syn::Result<TokenStream> {
    let option = own_allocator(options)?;
    let option = option.map(|option| quote!(#[neoc(#option)]));
    let conditions = conditions(&module.attrs);
    let mut found = Found::default();
    found.add_module(module, &Place::default())?;
    let variants = found.variants.iter().enumerate();
    let variants = variants.map(|(index, variant)| {
        let name = format_ident!("Item{index}");
        quote!(#variant #name)
    });
    Ok(quote! {
        #(#conditions)*
        #[doc(hidden)]
        #[allow(warnings, clippy::all)]
        #[derive(::neoc_module::Offer)]
        #option
        enum __NeocModule { #(#variants),* }
    })
}

fn own_allocator(options: TokenStream) -> syn::Result<Option<Ident>> {
    let options = Punctuated::<Ident, Token![,]>::parse_terminated.parse2(options)?;
    let unknown = options.iter().find(|option| *option != OWN_ALLOCATOR);
    if let Some(unknown) = unknown {
        let message = format!("the only option is `{OWN_ALLOCATOR}`");
        return Err(Error::new_spanned(unknown, message));
    }
    Ok(options.into_iter().next())
}

#[derive(Default)]
struct Found {
    traits: usize,
    /// The attributes of each variant.
    variants: Vec<TokenStream>,
}

/// Where the items of a module are.
#[derive(Default)]
struct Place {
    path: Option<TokenStream>,
    /// Of the modules around them.
    conditions: Vec<Attribute>,
}

impl Found {
    fn add_module(&mut self, module: &mut ItemMod, around: &Place) -> syn::Result<()> {
        let Some((_, items)) = &mut module.content else {
            return Err(Error::new_spanned(
                module,
                "scripts can only get a module whose body is here, and not in another file",
            ));
        };
        let name = &module.ident;
        let path = around.path.as_ref();
        let path = path.map_or_else(|| quote!(#name), |path| quote!(#path::#name));
        self.add(&module.attrs, around, &quote!(module #path));
        let mut inside = Place {
            path: Some(path),
            conditions: around.conditions.clone(),
        };
        inside.conditions.extend(conditions(&module.attrs));
        if !export::is_there() {
            return items
                .iter_mut()
                .try_for_each(|item| self.add_item(item, &inside));
        }
        for item in &*items {
            if let Item::Use(item) = item {
                let (path, tree) = (&inside.path, &item.tree);
                self.add(
                    &conditions(&item.attrs),
                    &inside,
                    &quote!(names #path, #tree),
                );
            }
        }
        let owners: Vec<_> = items
            .iter()
            .map(|item| match item {
                Item::Impl(added) => owner(added, items),
                _ => Owner::Library,
            })
            .collect();
        for (mut item, owner) in mem::take(items).into_iter().zip(owners) {
            if let Item::Impl(added) = &mut item
                && !matches!(owner, Owner::Library)
            {
                if let Owner::LibraryIf(condition) = owner {
                    let mut own = added.clone();
                    own.attrs.push(syn::parse_quote!(#[cfg(#condition)]));
                    items.push(Item::Impl(own));
                    added.attrs.push(syn::parse_quote!(#[cfg(not(#condition))]));
                }
                items.push(self.add_impl(added, &inside));
            }
            self.add_item(&mut item, &inside)?;
            items.push(item);
        }
        Ok(())
    }

    /// Makes the `impl` one of a trait, which this returns. Other code of the module still finds its functions, but behind those of the type
    /// itself.
    fn add_impl(&mut self, item: &mut ItemImpl, place: &Place) -> Item {
        let name = format_ident!("__Neoc{}", self.traits);
        self.traits += 1;
        let inside = Place {
            path: place.path.clone(),
            conditions: [&place.conditions[..], &conditions(&item.attrs)].concat(),
        };
        if !item.generics.params.is_empty() {
            let message = "scripts only hold types without parameters";
            self.refuse(&[], &inside, item.generics.span(), message);
        }
        let mut declared = Vec::new();
        for inner in &mut item.items {
            match inner {
                ImplItem::Fn(function) => {
                    if is_public(&function.vis) {
                        let (path, of, signature) = (&place.path, &item.self_ty, &function.sig);
                        let what = quote!(method #path, #name, #of, #signature);
                        self.add(&function.attrs, &inside, &what);
                    }
                    function.vis = Visibility::Inherited;
                    // Those of a trait cannot be.
                    function.sig.constness = None;
                    let conditions = conditions(&function.attrs);
                    let signature = without_patterns(function.sig.clone());
                    declared.push(quote!(#(#conditions)* #signature;));
                }
                ImplItem::Const(constant) => {
                    if is_public(&constant.vis) {
                        let message =
                            "scripts cannot get a constant yet: write a function that returns it";
                        self.refuse(&constant.attrs, &inside, constant.ident.span(), message);
                    }
                    constant.vis = Visibility::Inherited;
                    let conditions = conditions(&constant.attrs);
                    let (name, of) = (&constant.ident, &constant.ty);
                    declared.push(quote!(#(#conditions)* const #name: #of;));
                }
                other => {
                    let message =
                        "this does not see what a macro makes, so scripts would not get it";
                    self.refuse(&[], &inside, other.span(), message);
                }
            }
        }
        item.trait_ = Some((None, name.clone().into(), <Token![for]>::default()));
        let conditions = conditions(&item.attrs);
        Item::Verbatim(quote! {
            #(#conditions)*
            #[doc(hidden)]
            #[allow(warnings, clippy::all, clippy::pedantic)]
            pub(crate) trait #name: ::std::marker::Sized { #(#declared)* }
        })
    }

    fn add(&mut self, attributes: &[Attribute], place: &Place, what: &TokenStream) {
        let around = &place.conditions;
        let own = attributes.iter().filter_map(kept);
        self.variants
            .push(quote!(#(#around)* #(#own)* #[neoc(#what)]));
    }

    fn refuse(&mut self, attributes: &[Attribute], place: &Place, span: Span, message: &str) {
        let refused = quote_spanned!(span=> refuse #message);
        self.add(attributes, place, &refused);
    }

    fn add_item(&mut self, item: &mut Item, place: &Place) -> syn::Result<()> {
        let refused = match item {
            Item::Fn(function) if is_public(&function.vis) => {
                let (path, signature) = (&place.path, &function.sig);
                let what = quote!(function #path, #signature);
                self.add(&function.attrs, place, &what);
                return Ok(());
            }
            Item::Mod(module) if is_public(&module.vis) => {
                return self.add_module(module, place);
            }
            Item::Const(item) => (
                &item.attrs,
                &item.vis,
                item.ident.span(),
                "a constant yet: write a function that returns it",
            ),
            Item::Static(item) => (
                &item.attrs,
                &item.vis,
                item.ident.span(),
                "a static: write a function that returns it",
            ),
            Item::Struct(item) => (&item.attrs, &item.vis, item.ident.span(), TYPE),
            Item::Enum(item) => (&item.attrs, &item.vis, item.ident.span(), TYPE),
            Item::Union(item) => (&item.attrs, &item.vis, item.ident.span(), TYPE),
            Item::Type(item) => (&item.attrs, &item.vis, item.ident.span(), TYPE),
            Item::Trait(item) => (&item.attrs, &item.vis, item.ident.span(), "a trait"),
            Item::TraitAlias(item) => (&item.attrs, &item.vis, item.ident.span(), "a trait"),
            Item::ExternCrate(item) => (&item.attrs, &item.vis, item.ident.span(), "a crate"),
            Item::Use(item) => (
                &item.attrs,
                &item.vis,
                item.span(),
                "what is named here: write a function that calls it",
            ),
            Item::ForeignMod(foreign) => {
                for item in &foreign.items {
                    self.add_foreign(item, &foreign.attrs, place);
                }
                return Ok(());
            }
            // It makes nothing where it is defined.
            Item::Macro(item) if item.ident.is_some() => return Ok(()),
            // What they become is only known after this. All know this one, which has a `pub` for what is public.
            Item::Macro(item) => {
                let path = &item.mac.path;
                let is_thread_local = path
                    .segments
                    .last()
                    .is_some_and(|last| last.ident == "thread_local");
                let is_private = find_public(item.mac.tokens.clone()).is_none();
                if !(is_thread_local && is_private) {
                    let message = "this does not see what a macro makes, so scripts would not get it. \
                                   Put it outside of this module, and write functions here that use it";
                    self.refuse(&item.attrs, place, path.span(), message);
                }
                return Ok(());
            }
            Item::Verbatim(tokens) => {
                if let Some(public) = find_public(tokens.clone()) {
                    self.refuse(&[], place, public, "scripts cannot get this");
                }
                return Ok(());
            }
            _ => return Ok(()),
        };
        let (attributes, visibility, span, what) = refused;
        if is_public(visibility) {
            let message = format!("scripts cannot get {what}, or make it `pub(crate)`");
            self.refuse(attributes, place, span, &message);
        }
        Ok(())
    }

    fn add_foreign(&mut self, item: &ForeignItem, around: &[Attribute], place: &Place) {
        let (attributes, visibility, span) = match item {
            ForeignItem::Fn(item) => (&item.attrs, &item.vis, item.sig.ident.span()),
            ForeignItem::Static(item) => (&item.attrs, &item.vis, item.ident.span()),
            ForeignItem::Type(item) => (&item.attrs, &item.vis, item.ident.span()),
            // Such as a `safe fn`, which this does not know.
            other => {
                if let Some(public) = find_public(other.to_token_stream()) {
                    self.refuse(around, place, public, FOREIGN);
                }
                return;
            }
        };
        if is_public(visibility) {
            let attributes: Vec<_> = around.iter().chain(attributes).cloned().collect();
            self.refuse(&attributes, place, span, FOREIGN);
        }
    }
}

/// Whose type an `impl` is for.
enum Owner {
    Library,
    Export,
    /// It is the library's where this holds for a `cfg`, and else one of the exported crate.
    LibraryIf(TokenStream),
}

/// What is not for the library's own can only be for a type of another crate. rustc says what is wrong with an `impl` for a type that no
/// library can add to.
fn owner(item: &ItemImpl, all: &[Item]) -> Owner {
    let Type::Path(of) = &*item.self_ty else {
        return Owner::Library;
    };
    if item.trait_.is_some() || of.qself.is_some() || names::is_own(&of.path) {
        return Owner::Library;
    }
    let mut when = Vec::new();
    for item in all {
        let attributes = match item {
            Item::Use(item) if names::leads_to_own(&of.path, &item.tree) => &item.attrs,
            item => match defined(item) {
                Some((name, attributes)) if of.path.get_ident() == Some(name) => attributes,
                _ => continue,
            },
        };
        let conditions: Vec<_> = attributes
            .iter()
            .filter_map(|one| needs(&one.meta))
            .collect();
        if conditions.is_empty() {
            return Owner::Library;
        }
        when.push(quote!(all(#(#conditions),*)));
    }
    if when.is_empty() {
        return Owner::Export;
    }
    Owner::LibraryIf(quote!(any(#(#when),*)))
}

/// The name and the attributes of a type that this defines.
fn defined(item: &Item) -> Option<(&Ident, &[Attribute])> {
    Some(match item {
        Item::Struct(item) => (&item.ident, &item.attrs),
        Item::Enum(item) => (&item.ident, &item.attrs),
        Item::Union(item) => (&item.ident, &item.attrs),
        Item::Type(item) => (&item.ident, &item.attrs),
        _ => return None,
    })
}

/// What must hold for an item with this attribute to be there, as in a `cfg`.
fn needs(meta: &Meta) -> Option<TokenStream> {
    let Meta::List(list) = meta else { return None };
    if list.path.is_ident("cfg") {
        return Some(list.tokens.clone());
    }
    if !list.path.is_ident("cfg_attr") {
        return None;
    }
    let parts = Punctuated::<Meta, Token![,]>::parse_terminated;
    let parts = list.parse_args_with(parts).ok()?;
    let mut parts = parts.iter();
    let condition = parts.next()?;
    let needed: Vec<_> = parts.filter_map(needs).collect();
    (!needed.is_empty()).then(|| quote!(any(not(#condition), all(#(#needed),*))))
}

/// A function of a trait without a body only has names for its arguments.
fn without_patterns(mut signature: syn::Signature) -> syn::Signature {
    for input in &mut signature.inputs {
        match input {
            FnArg::Receiver(receiver) if receiver.reference.is_none() => receiver.mutability = None,
            FnArg::Receiver(_) => {}
            FnArg::Typed(input) => {
                *input.pat = Pat::Wild(PatWild {
                    attrs: Vec::new(),
                    underscore_token: <Token![_]>::default(),
                })
            }
        }
    }
    signature
}

const FOREIGN: &str =
    "scripts cannot get a foreign item: write a function that calls it, or make it `pub(crate)`";
const TYPE: &str = "a type of one's own yet: write functions with the types that they have";

fn is_public(visibility: &Visibility) -> bool {
    matches!(visibility, Visibility::Public(_))
}

/// A `pub` without parentheses behind it.
fn find_public(tokens: TokenStream) -> Option<Span> {
    let mut tokens = tokens.into_iter().peekable();
    while let Some(token) = tokens.next() {
        match token {
            TokenTree::Ident(word) if word == "pub" => {
                if !matches!(tokens.peek(), Some(TokenTree::Group(_))) {
                    return Some(word.span());
                }
            }
            TokenTree::Group(group) => {
                if let Some(found) = find_public(group.stream()) {
                    return Some(found);
                }
            }
            _ => {}
        }
    }
    None
}

fn conditions(attributes: &[Attribute]) -> Vec<Attribute> {
    let kept = attributes.iter().filter_map(kept);
    kept.filter(|attribute| !attribute.path().is_ident("doc"))
        .collect()
}

/// The attribute if it is a condition or documentation, as one outside of its item. Others can be wrong for a variant.
fn kept(attribute: &Attribute) -> Option<Attribute> {
    let meta = kept_meta(&attribute.meta)?;
    Some(syn::parse_quote_spanned!(attribute.span()=> #[#meta]))
}

fn kept_meta(meta: &Meta) -> Option<TokenStream> {
    let path = meta.path();
    if path.is_ident("cfg") || path.is_ident("doc") {
        return Some(meta.to_token_stream());
    }
    if !path.is_ident("cfg_attr") {
        return None;
    }
    let Meta::List(list) = meta else { return None };
    let parts = Punctuated::<Meta, Token![,]>::parse_terminated;
    // rustc says what is wrong with one that is no list.
    let parts = list.parse_args_with(parts).ok()?;
    let mut parts = parts.iter();
    let condition = parts.next()?;
    let kept: Vec<_> = parts.filter_map(kept_meta).collect();
    (!kept.is_empty()).then(|| quote!(cfg_attr(#condition, #(#kept),*)))
}

/// What the second step finds in `#[neoc(..)]`.
pub enum What {
    Module(syn::Path),
    Function(syn::Path, Box<syn::Signature>),
    /// In an `impl` of a type, which has become one of the trait with this name.
    Method(syn::Path, Ident, Box<Type>, Box<syn::Signature>),
    /// What a `use` in the module brings.
    Names(syn::Path, UseTree),
    Refused(Error),
}

impl Parse for What {
    fn parse(input: syn::parse::ParseStream<'_>) -> syn::Result<Self> {
        let word: Ident = input.parse()?;
        if word == "module" {
            return input.call(syn::Path::parse_mod_style).map(Self::Module);
        }
        if word == "function" {
            let module = input.call(syn::Path::parse_mod_style)?;
            input.parse::<Token![,]>()?;
            return Ok(Self::Function(module, input.parse()?));
        }
        if word == "names" {
            let module = input.call(syn::Path::parse_mod_style)?;
            input.parse::<Token![,]>()?;
            return Ok(Self::Names(module, input.parse()?));
        }
        if word == "method" {
            let module = input.call(syn::Path::parse_mod_style)?;
            input.parse::<Token![,]>()?;
            let name = input.parse()?;
            input.parse::<Token![,]>()?;
            let of = input.parse()?;
            input.parse::<Token![,]>()?;
            return Ok(Self::Method(module, name, of, input.parse()?));
        }
        let message: syn::LitStr = input.parse()?;
        Ok(Self::Refused(Error::new(word.span(), message.value())))
    }
}
