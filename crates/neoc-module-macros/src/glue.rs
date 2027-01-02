//! The functions that `neoc` calls, and the symbols of the library.

use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote};
use syn::{Ident, Lifetime};

use crate::{
    offer::{Entry, Function, Offered, Table},
    types::at,
};

pub fn library(offered: &Offered, types: u64) -> TokenStream {
    let mut functions = Vec::new();
    let module = module(&offered.root, &mut functions);
    let allocator = (!offered.has_own_allocator).then(|| {
        quote! {
            #[global_allocator]
            static ALLOCATOR: ::neoc_module::CountingAllocator = ::neoc_module::CountingAllocator;
        }
    });
    quote! {
        #[doc(hidden)]
        #[allow(warnings, clippy::all, clippy::pedantic)]
        mod __neoc_module {
            #(#functions)*

            ::neoc_module::export!(|| #module);

            // The name is `neoc_module::interface::TYPES_ENTRY`.
            #[unsafe(no_mangle)]
            pub extern "C" fn neoc_module_types_v1() -> ::std::primitive::u64 {
                #types
            }

            #allocator
        }
    }
}

/// The expression for the module, and the functions that it names.
fn module(table: &Table, functions: &mut Vec<TokenStream>) -> TokenStream {
    let mut module = quote!(::neoc_module::Module::new());
    for entry in &table.entries {
        match entry {
            Entry::Function(offered) => {
                let (name, glue) = (&offered.name, format_ident!("function{}", functions.len()));
                functions.push(function(offered, &glue));
                module.extend(quote!(.function(#name, #glue)));
            }
            Entry::Table(inside) => {
                let name = &inside.name;
                let inside = self::module(inside, functions);
                module.extend(quote!(.module(#name, #inside)));
            }
        }
    }
    module
}

/// One with only the types of `std` that the author's names stand for. So rustc finds it if they do not.
fn function(offered: &Function, name: &Ident) -> TokenStream {
    let Function {
        module,
        ident,
        outcome,
        ..
    } = offered;
    let elided = ElidedLifetime::of(offered);
    let mut generics = offered.generics.clone();
    if let Some(added) = &elided.added {
        generics.params.insert(0, syn::parse_quote!(#added));
    }
    let condition = generics.where_clause.take();
    let lifetime = elided.lifetime.as_ref();

    let parameters = offered.parameters.iter().enumerate();
    let (parameters, arguments): (Vec<_>, Vec<_>) = parameters
        .map(|(index, parameter)| {
            let value = format_ident!("argument{index}");
            let of = &parameter.of;
            let taken = of.kind.as_argument(elided.added.as_ref());
            let taken = at(&of.at, &taken);
            let given = at(&of.at, &of.kind.given_from(quote!(#value)));
            (quote!(#value: #taken), given)
        })
        .unzip();
    let call = quote!(super::#module::#ident(#(#arguments),*));
    let mut result = outcome.kind.as_result(lifetime);
    let mut body = if outcome.can_fail {
        result = quote!(::std::result::Result<#result, ::neoc_module::Coded>);
        let value = outcome.kind.returned_from(quote!(value));
        quote! {
            match #call {
                ::std::result::Result::Ok(value) => ::std::result::Result::Ok(#value),
                ::std::result::Result::Err(error) => ::std::result::Result::Err(::neoc_module::__coded!(error)),
            }
        }
    } else {
        outcome.kind.returned_from(call)
    };
    if let Some(place) = &outcome.at {
        (result, body) = (at(place, &result), at(place, &body));
    }
    quote! {
        fn #name #generics(#(#parameters),*) -> #result #condition { #body }
    }
}

/// A text that is copied for the author's function is one more reference in ours, so Rust's own rule for a result without a lifetime
/// could fail. Then the one that Rust takes for the author's function has a name here.
#[derive(Default)]
struct ElidedLifetime {
    /// Of the results that have none.
    lifetime: Option<Lifetime>,
    /// If it has no name from the author: for the arguments that have none.
    added: Option<Lifetime>,
}

impl ElidedLifetime {
    fn of(offered: &Function) -> Self {
        let results = offered.outcome.kind.lifetimes();
        if results.iter().all(Option::is_some) {
            return Self::default();
        }
        let arguments = offered.parameters.iter();
        let arguments = arguments.flat_map(|parameter| parameter.of.kind.lifetimes());
        // With none or several, rustc has refused the author's function.
        let [only] = arguments.collect::<Vec<_>>()[..] else {
            return Self::default();
        };
        let ours = || Lifetime::new("'neoc", Span::call_site());
        Self {
            lifetime: Some(only.cloned().unwrap_or_else(ours)),
            added: only.is_none().then(ours),
        }
    }
}
