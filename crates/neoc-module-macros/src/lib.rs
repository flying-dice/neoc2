//! The attribute `neoc_module::module`. Use it from there, which says what it does.
//!
//! It works in two steps, because only rustc knows which `#[cfg]` holds. The attribute leaves the module as it is, and puts an enum beside it
//! with a variant for each public item. For a derive, rustc takes away the variants whose `#[cfg]` does not hold. So the derive
//! sees what is there, and makes the functions for `neoc` and the Luau types of it.
//!
//! For an exported crate, `neoc-build` has had `module-bindgen` write both already, and the derive adds the author's to them.

mod export;
mod glue;
mod items;
mod luau;
mod names;
mod offer;
mod output;
mod types;

use proc_macro::TokenStream;
use syn::{DeriveInput, Error, ItemMod, parse_macro_input};

use export::Export;
use offer::Offered;

#[proc_macro_attribute]
pub fn module(options: TokenStream, item: TokenStream) -> TokenStream {
    let mut module = parse_macro_input!(item as ItemMod);
    let offer = items::offer(options.into(), &mut module);
    let exported = export::is_there().then(export::source).transpose();
    let [offer, exported] = [offer, exported.map(Option::unwrap_or_default)]
        .map(|result| result.unwrap_or_else(Error::into_compile_error));
    // The module stays also after an error. Else what only it uses would seem unused, and hide the error among warnings.
    quote::quote!(#module #offer #exported).into()
}

/// The library of an exported crate to which the author adds nothing.
#[proc_macro]
pub fn export_crate(nothing: TokenStream) -> TokenStream {
    let _: syn::parse::Nothing = parse_macro_input!(nothing);
    let expanded = export::source().and_then(|source| {
        let library = library(Export::read()?, Offered::default())?;
        Ok(quote::quote!(#source #library))
    });
    expanded.unwrap_or_else(Error::into_compile_error).into()
}

fn library(export: Option<Export>, offered: Offered) -> syn::Result<proc_macro2::TokenStream> {
    let types = match &export {
        Some(export) => export.types_with(&offered),
        None => luau::file(&offered),
    };
    let id = output::write(&types)?;
    Ok(glue::library(export.as_ref(), &offered, id))
}

/// The second step of [`macro@module`], and not for anything else.
#[doc(hidden)]
#[proc_macro_derive(Offer, attributes(neoc))]
pub fn offer(item: TokenStream) -> TokenStream {
    let offers = parse_macro_input!(item as DeriveInput);
    let expanded = Export::read().and_then(|export| {
        let (offered, export) = offer::read(&offers, export)?;
        library(export, offered)
    });
    expanded.unwrap_or_else(Error::into_compile_error).into()
}
