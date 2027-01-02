//! The functions that `neoc` calls, and the symbols of the library.

use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote};
use syn::Lifetime;

use crate::{
    export::Export,
    offer::{Entry, Function, Offered, Table},
    types::{Wrapper, at},
};

pub fn library(export: Option<&Export>, offered: &Offered, types: u64) -> TokenStream {
    let wrapper = Wrapper(export.map_or("", |export| &export.wrapper));
    let functions = offered.functions.iter();
    let functions = functions.map(|offered| function(offered, wrapper));
    let mut module = module(&offered.root);
    if export.is_some() {
        module = quote!(super::__neoc_exported::module().with_additions(#module));
    }
    let additions = offered.types.iter().map(|one| {
        let of = wrapper.around(&one.of);
        let names = one.functions.iter().map(|function| &function.name);
        let methods = one.functions.iter().filter(|function| function.is_method());
        let methods = methods.map(|function| {
            let (name, glue) = (&function.name, &function.glue);
            quote!(.add(#name, #glue))
        });
        quote! {
            impl #of {
                // The source of the crate calls it.
                pub(crate) fn neoc_additions(methods: ::neoc_module::Methods<Self>) -> ::neoc_module::Methods<Self> {
                    methods #(.without(#names))* #(#methods)*
                }
            }
        }
    });
    let has_allocator =
        offered.has_own_allocator || export.is_some_and(|export| export.has_allocator);
    let allocator = (!has_allocator).then(|| {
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

            #(#additions)*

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

/// The expression for the module.
fn module(table: &Table) -> TokenStream {
    let mut module = quote!(::neoc_module::Module::new());
    for entry in &table.entries {
        match entry {
            Entry::Function(offered) => {
                let (name, glue) = (&offered.name, &offered.glue);
                module.extend(quote!(.function(#name, #glue)));
            }
            Entry::Table(inside) => {
                let name = &inside.name;
                let inside = self::module(inside);
                module.extend(quote!(.module(#name, #inside)));
            }
        }
    }
    module
}

/// One with only the types of `std` that the author's names stand for. So rustc finds it if they do not.
fn function(offered: &Function, wrapper: Wrapper<'_>) -> TokenStream {
    let Function {
        module,
        ident,
        glue: name,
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
            let taken = of.kind.as_argument(elided.added.as_ref(), wrapper);
            let taken = at(&of.at, &taken);
            let given = at(&of.at, &of.kind.given_from(quote!(#value)));
            (quote!(#value: #taken), given)
        })
        .unzip();
    let called = match &offered.of {
        None => quote!(super::#module::#ident),
        Some((of, of_trait, place)) => {
            // If the name is that of another type, this one does not have the trait.
            let of = at(place, &of.in_rust(Span::call_site()));
            quote!(<#of as super::#module::#of_trait>::#ident)
        }
    };
    let call = quote!(#called(#(#arguments),*));
    let mut result = outcome.kind.as_result(lifetime, wrapper);
    let mut body = if outcome.can_fail {
        result = quote!(::std::result::Result<#result, ::neoc_module::Coded>);
        let value = outcome.kind.returned_from(quote!(value), wrapper);
        quote! {
            match #call {
                ::std::result::Result::Ok(value) => ::std::result::Result::Ok(#value),
                ::std::result::Result::Err(error) => ::std::result::Result::Err(::neoc_module::__coded!(error)),
            }
        }
    } else {
        outcome.kind.returned_from(call, wrapper)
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
        // Of a method, Rust takes that of `self`.
        let first = offered.parameters.first();
        let is_of_self =
            first.is_some_and(|first| first.is_self && !first.of.kind.lifetimes().is_empty());
        let counted = if is_of_self {
            1
        } else {
            offered.parameters.len()
        };
        let arguments = offered.parameters.iter().take(counted);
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
