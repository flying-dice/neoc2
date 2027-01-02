//! Adds what the author wrote to the module that was generated from a whole crate: to its source and to its Luau types.
use crate::{docs, first_type, luau as plain_luau};
use proc_macro2::{Group, TokenStream, TokenTree};
use quote::{ToTokens, format_ident, quote};
use std::{env, fs, path::Path};
use syn::{Error, FnArg, ImplItem, Item, ItemMod, Pat, ReturnType, Signature, Type, Visibility};

const PATH: &str = "::neoc_rs::neoc_module::";

struct Generated {
    /// The name of the crate.
    crate_name: String,
    source: Vec<String>,
    types: Vec<String>,
}

/// A type of the crate whose values scripts hold.
struct Object {
    /// Its path inside of the crate.
    path: Vec<String>,
    luau: String,
    rust: String,
}

pub fn expand(crate_name: String, mut module: ItemMod) -> syn::Result<TokenStream> {
    let span = module.ident.span();
    let failed = |error: std::io::Error| {
        Error::new(span, format!("cannot read what was generated: {error}"))
    };
    let out = env::var("OUT_DIR")
        .map_err(|_| Error::new(span, "this needs a `build.rs` with `neoc_build::setup()`"))?;
    let out = Path::new(&out);
    let lines = |name: &str| {
        fs::read_to_string(out.join(name)).map(|text| text.lines().map(str::to_owned).collect())
    };
    let mut generated = Generated {
        crate_name,
        source: lines("native.rs").map_err(failed)?,
        types: lines("native.luau").map_err(failed)?,
    };
    let name = module.ident.clone();
    let (_, items) = module
        .content
        .as_mut()
        .ok_or_else(|| Error::new(name.span(), "the module needs a body"))?;
    for (index, item) in items.iter_mut().enumerate() {
        match item {
            Item::Fn(function) if matches!(function.vis, Visibility::Public(_)) => {
                let call = format!("super::{name}::{}", function.sig.ident);
                generated.add(None, &function.sig, &docs(&function.attrs), &call)?;
            }
            // Rust has no `impl` for a type of another crate, so it becomes one of a trait.
            Item::Impl(block) if block.trait_.is_none() => {
                let object = generated.object(&block.self_ty).ok_or_else(|| {
                    Error::new_spanned(
                        &block.self_ty,
                        "the exported crate has no type with this path that scripts hold",
                    )
                })?;
                let of_trait = format_ident!("NeocAdded{index}");
                let (mut signatures, mut bodies) = (vec![], vec![]);
                for item in &block.items {
                    let ImplItem::Fn(method) = item else {
                        return Err(Error::new_spanned(item, "only functions can be here"));
                    };
                    let (signature, body, attributes) = (&method.sig, &method.block, &method.attrs);
                    if matches!(method.vis, Visibility::Public(_)) {
                        let call = format!(
                            "<{} as super::{name}::{of_trait}>::{}",
                            object.rust, signature.ident
                        );
                        generated.add(Some(&object), signature, &docs(attributes), &call)?;
                    }
                    signatures.push(quote!(#signature;));
                    bodies.push(quote!(#(#attributes)* #signature #body));
                }
                let ty = &block.self_ty;
                *item = Item::Verbatim(quote! {
                    #[allow(dead_code)]
                    pub trait #of_trait: Sized { #(#signatures)* }
                    impl #of_trait for #ty { #(#bodies)* }
                });
            }
            _ => {}
        }
    }
    let source = out.join("extended.rs");
    fs::write(&source, generated.source.join("\n")).map_err(failed)?;
    if let Some(file) = env::var_os("NEOC_TYPES") {
        fs::write(file, generated.types.join("\n") + "\n").map_err(failed)?;
    }
    let source = source.to_string_lossy().into_owned();
    Ok(quote! {
        #module
        #[allow(warnings, clippy::all)]
        mod neoc_generated {
            use ::neoc_rs::{WithCode as _, WithoutCode as _};
            include!(#source);
        }
    })
}

impl Generated {
    /// `regex::bytes::Regex` by its path, and `Regex` as the one at the root of the crate.
    fn object(&self, ty: &Type) -> Option<Object> {
        let Type::Path(ty) = ty else { return None };
        let mut path: Vec<_> = ty
            .path
            .segments
            .iter()
            .map(|one| one.ident.to_string())
            .collect();
        if path.len() > 1 {
            if path[0] != self.crate_name {
                return None;
            }
            path.remove(0);
        }
        // The table that the Luau types return has each type at its path.
        let mut at = self
            .types
            .iter()
            .position(|line| line.starts_with("return "))?;
        let mut luau = None;
        for (depth, part) in path.iter().enumerate() {
            let start = format!("{}{part}: ", "    ".repeat(depth + 1));
            at += 1 + self.types[at + 1..]
                .iter()
                .position(|line| line.starts_with(&start))?;
            luau = self.types[at]
                .trim_end_matches(',')
                .strip_prefix(&start)?
                .strip_suffix("Functions");
        }
        let rust = format!("::{}::{}", self.crate_name, path.join("::"));
        Some(Object {
            luau: luau?.to_owned(),
            rust,
            path,
        })
    }

    fn add(
        &mut self,
        of: Option<&Object>,
        signature: &Signature,
        docs: &str,
        call: &str,
    ) -> syn::Result<()> {
        if signature.asyncness.is_some() || signature.generics.type_params().next().is_some() {
            return Err(Error::new_spanned(
                signature,
                "scripts cannot get an async or generic function yet",
            ));
        }
        let (mut parameters, mut arguments, mut types, mut is_method) =
            (vec![], vec![], vec![], false);
        for (index, input) in signature.inputs.iter().enumerate() {
            let (ty, name) = match input {
                FnArg::Receiver(receiver) => {
                    is_method = true;
                    ((*receiver.ty).clone(), "self".to_owned())
                }
                FnArg::Typed(input) => {
                    let Pat::Ident(name) = &*input.pat else {
                        return Err(Error::new_spanned(&input.pat, "needs a name"));
                    };
                    ((*input.ty).clone(), name.ident.to_string())
                }
            };
            let (reference, inner) = match &ty {
                Type::Reference(one) => (
                    if one.mutability.is_some() {
                        "&mut "
                    } else {
                        "&"
                    },
                    &*one.elem,
                ),
                other => ("", other),
            };
            let (parameter, argument, luau) = match self.held(of, inner) {
                Some((rust, luau)) if reference.is_empty() => (
                    format!("{PATH}Object<Held<{rust}>>"),
                    format!("a{index}.into_inner().0"),
                    luau,
                ),
                Some((rust, luau)) => (
                    format!("{reference}Held<{rust}>"),
                    format!("{reference}a{index}.0"),
                    luau,
                ),
                None => (
                    without_lifetimes(ty.to_token_stream()).to_string(),
                    format!("a{index}"),
                    plain_luau(&ty)?,
                ),
            };
            parameters.push(format!("a{index}: {parameter}"));
            arguments.push(argument);
            types.push(format!("{name}: {luau}"));
        }
        let result: Type = match &signature.output {
            ReturnType::Default => syn::parse_quote!(()),
            ReturnType::Type(_, ty) => (**ty).clone(),
        };
        let (given, luau) = self.give(of, &result, &format!("{call}({})", arguments.join(", ")))?;
        let name = signature.ident.to_string();
        let closure = format!("|{}| {{ {given} }}", parameters.join(", "));
        let types = format!("{name}: ({}) -> {luau},", types.join(", "));
        self.add_to_source(of, &name, &closure, is_method)
            .ok_or_else(|| {
                Error::new_spanned(signature, "the generated source has no place for this")
            })?;
        self.add_to_types(of, &name, docs, &types, is_method)
            .ok_or_else(|| {
                Error::new_spanned(signature, "the generated types have no place for this")
            })
    }

    fn held(&self, of: Option<&Object>, ty: &Type) -> Option<(String, String)> {
        if let (Some(of), Type::Path(path)) = (of, ty)
            && path.path.is_ident("Self")
        {
            return Some((of.rust.clone(), of.luau.clone()));
        }
        self.object(ty).map(|object| (object.rust, object.luau))
    }

    /// Makes of the value what a script can get, and says its Luau type.
    fn give(&self, of: Option<&Object>, ty: &Type, value: &str) -> syn::Result<(String, String)> {
        if let Some((rust, luau)) = self.held(of, ty) {
            return Ok((
                format!("{PATH}Object::<Held<{rust}>>::new(Held({value}))"),
                luau,
            ));
        }
        Ok(match ty {
            Type::Reference(_) => (format!("{PATH}copied({value})"), plain_luau(ty)?),
            Type::Tuple(tuple) if !tuple.elems.is_empty() => {
                let names: Vec<_> = (0..tuple.elems.len())
                    .map(|index| format!("r{index}"))
                    .collect();
                let parts = tuple
                    .elems
                    .iter()
                    .zip(&names)
                    .map(|(ty, name)| self.give(of, ty, name))
                    .collect::<syn::Result<Vec<_>>>()?;
                let (values, types): (Vec<_>, Vec<_>) = parts.into_iter().unzip();
                (
                    format!(
                        "{{ let ({}) = {value}; ({}) }}",
                        names.join(", "),
                        values.join(", ")
                    ),
                    format!("({})", types.join(", ")),
                )
            }
            Type::Path(path) => {
                let last = path
                    .path
                    .segments
                    .last()
                    .ok_or_else(|| Error::new_spanned(ty, "needs a name"))?;
                match (&*last.ident.to_string(), first_type(last)) {
                    ("Cow", _) => (format!("{value}.into_owned()"), "string".into()),
                    ("Option", Some(inner)) => {
                        let (given, luau) = self.give(of, inner, "one")?;
                        // Each of several results is missing then.
                        let luau = match luau
                            .strip_prefix('(')
                            .and_then(|luau| luau.strip_suffix(')'))
                        {
                            Some(several) => format!(
                                "({})",
                                several
                                    .split(", ")
                                    .map(|one| format!("{}?", one.trim_end_matches('?')))
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            ),
                            None => format!("{luau}?"),
                        };
                        (format!("{value}.map(|one| {given})"), luau)
                    }
                    ("Result", Some(inner)) => {
                        let (given, luau) = self.give(of, inner, "one")?;
                        (
                            format!(
                                "{value}.map(|one| {given}).map_err(|error| {})",
                                crate::coded(ty)
                            ),
                            luau,
                        )
                    }
                    _ => (value.to_owned(), plain_luau(ty)?),
                }
            }
            _ => (value.to_owned(), plain_luau(ty)?),
        })
    }

    fn add_to_source(
        &mut self,
        of: Option<&Object>,
        name: &str,
        closure: &str,
        is_method: bool,
    ) -> Option<()> {
        let source = &mut self.source;
        let mut at = source
            .iter()
            .position(|line| line.contains("neoc_module::export!("))?;
        let path = of.map_or(&[][..], |of| &of.path);
        for (depth, part) in path.iter().enumerate() {
            let (indent, module) = ("    ".repeat(depth + 1), format!(".module(\"{part}\", "));
            at += 1 + source[at + 1..]
                .iter()
                .position(|line| indentation(line) == indent.len() && line.contains(&module))?;
        }
        let new = "Module::new()";
        let start = at + source[at..].iter().position(|line| line.contains(new))?;
        // What the author writes takes the place of what was generated.
        let depth = 4 * (path.len() + 1);
        let end = start
            + 1
            + source[start + 1..]
                .iter()
                .position(|line| !line.trim().is_empty() && indentation(line) < depth)
                .unwrap_or(0);
        remove(source, start + 1, end, depth, &format!("(\"{name}\", "));
        source[start] =
            source[start].replacen(new, &format!("{new}.function(\"{name}\", {closure})"), 1);
        let Some(of) = of.filter(|_| is_method) else {
            return Some(());
        };

        let start = source.iter().position(|line| {
            line.starts_with("impl")
                && line.contains("ScriptObject for")
                && line.contains(&format!("Held<{}>", of.rust))
        })?;
        let end = start + source[start..].iter().position(|line| line == "}")?;
        let methods = source[start..end]
            .iter()
            .position(|line| line.contains("fn methods("));
        let add = format!("        let methods = methods.add(\"{name}\", {closure});");
        match methods {
            Some(methods) => {
                let removed = source.len();
                remove(source, start + methods + 1, end, 12, &format!("(\"{name}\", "));
                remove(source, start + methods + 1, end - (removed - source.len()), 8, &format!("(\"{name}\", "));
                source.insert(start + methods + 1, add);
            }
            None => source.insert(end, format!("    fn methods(methods: {PATH}Methods<Self>) -> {PATH}Methods<Self> {{\n{add}\n        methods\n    }}")),
        }
        Some(())
    }

    fn add_to_types(
        &mut self,
        of: Option<&Object>,
        name: &str,
        docs: &str,
        entry: &str,
        is_method: bool,
    ) -> Option<()> {
        let Some(of) = of else {
            return self.add_entry("return (nil :: any) :: {", 4, name, docs, entry);
        };
        self.add_entry(
            &format!("type {}Functions = {{", of.luau),
            4,
            name,
            docs,
            entry,
        )?;
        if !is_method {
            return Some(());
        }
        let start = self
            .types
            .iter()
            .position(|line| line.starts_with(&format!("export type {} = ", of.luau)))?;
        let end = start + self.types[start..].iter().position(|line| line == "}))")?;
        let index = match self.types[start..end]
            .iter()
            .position(|line| line == "    __index: {")
        {
            Some(index) => start + index,
            None => {
                self.types
                    .splice(end..end, ["    __index: {".to_owned(), "    },".to_owned()]);
                end
            }
        };
        self.add_entry_at(index, 8, name, docs, entry)
    }

    fn add_entry(
        &mut self,
        table: &str,
        depth: usize,
        name: &str,
        docs: &str,
        entry: &str,
    ) -> Option<()> {
        let at = self.types.iter().position(|line| line == table)?;
        self.add_entry_at(at, depth, name, docs, entry)
    }

    fn add_entry_at(
        &mut self,
        at: usize,
        depth: usize,
        name: &str,
        docs: &str,
        entry: &str,
    ) -> Option<()> {
        let end = at
            + 1
            + self.types[at + 1..]
                .iter()
                .position(|line| indentation(line) < depth && line.trim_start().starts_with('}'))?;
        let start = format!("{}{name}: ", " ".repeat(depth));
        if let Some(old) = self.types[at + 1..end]
            .iter()
            .position(|line| line.starts_with(&start))
        {
            let old = at + 1 + old;
            let first = self.types[..old]
                .iter()
                .rposition(|line| !line.trim_start().starts_with("---"))
                .map_or(old, |before| before + 1);
            self.types.drain(first..=old);
        }
        let indent = " ".repeat(depth);
        let lines: Vec<_> = docs
            .lines()
            .map(|line| format!("{indent}{}", line.trim_start()))
            .chain([format!("{indent}{entry}")])
            .collect();
        self.types.splice(at + 1..at + 1, lines);
        Some(())
    }
}

/// The closure around a call has no names for them.
fn without_lifetimes(tokens: TokenStream) -> TokenStream {
    let mut result = TokenStream::new();
    let mut tokens = tokens.into_iter();
    while let Some(token) = tokens.next() {
        match token {
            TokenTree::Punct(mark) if mark.as_char() == '\'' => drop(tokens.next()),
            TokenTree::Group(group) => result.extend([TokenTree::from(Group::new(
                group.delimiter(),
                without_lifetimes(group.stream()),
            ))]),
            token => result.extend([token]),
        }
    }
    result
}

fn indentation(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// The lines that offer this name. Each has its whole entry, and the last one of a table also closes that.
fn remove(source: &mut Vec<String>, start: usize, end: usize, depth: usize, name: &str) {
    for index in (start..end.min(source.len())).rev() {
        let line = &source[index];
        let is_entry = indentation(line) == depth
            && [".function", ".function_that_can_ask", ".add"]
                .iter()
                .any(|add| line.contains(&format!("{add}{name}")));
        if !is_entry {
            continue;
        }
        let open = line.matches('(').count();
        let closed = line.matches(')').count();
        if closed > open {
            let end = if line.trim_end().ends_with(';') {
                ";"
            } else {
                ""
            };
            source[index] = ")".repeat(closed - open) + end;
        } else {
            source.remove(index);
        }
    }
}
