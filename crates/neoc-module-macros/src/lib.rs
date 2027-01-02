//! The attribute `neoc_module::module`. Use it from there, which says what it does.
//!
//! It works in two steps, because only rustc knows which `#[cfg]` holds. The attribute leaves the module as it is, and puts an enum beside it
//! with a variant for each public item. For a derive, rustc takes away the variants whose `#[cfg]` does not hold. So the derive
//! sees what is there, and makes the functions for `neoc` and the Luau types of it.

mod glue;
mod items;
mod luau;
mod offer;
mod output;
mod types;

use proc_macro::TokenStream;
use syn::{DeriveInput, Error, ItemMod, parse_macro_input};

#[proc_macro_attribute]
pub fn module(options: TokenStream, item: TokenStream) -> TokenStream {
    let item_as_it_is = proc_macro2::TokenStream::from(item.clone());
    let module = parse_macro_input!(item as ItemMod);
    let offer = items::offer(options.into(), &module).unwrap_or_else(Error::into_compile_error);
    // The module stays also after an error. Else what only it uses would seem unused, and hide the error among warnings.
    quote::quote!(#item_as_it_is #offer).into()
}

/// The second step of [`macro@module`], and not for anything else.
#[doc(hidden)]
#[proc_macro_derive(Offer, attributes(neoc))]
pub fn offer(item: TokenStream) -> TokenStream {
    let offers = parse_macro_input!(item as DeriveInput);
    let expanded = offer::read(&offers).and_then(|offered| {
        let types = luau::file(&offered);
        let id = output::write(&types)?;
        Ok(glue::library(&offered, id))
    });
    expanded.unwrap_or_else(Error::into_compile_error).into()
}
