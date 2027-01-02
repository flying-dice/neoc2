//! What scripts get, as the second step reads it from the variants.

use std::collections::HashMap;

use syn::{
    Attribute, Data, DeriveInput, Error, Expr, ExprLit, FnArg, GenericParam, Generics, Ident, Lit,
    Meta, Pat, Path, ReturnType, Signature, ext::IdentExt,
};

use crate::{
    items::{OWN_ALLOCATOR, What},
    types::{Argument, Outcome},
};

/// As many as [`Module::function`](../neoc_module/struct.Module.html#method.function) takes.
const MOST_PARAMETERS: usize = 8;

pub struct Offered {
    pub root: Table,
    pub has_own_allocator: bool,
}

pub struct Table {
    pub name: String,
    pub documentation: String,
    pub entries: Vec<Entry>,
}

pub enum Entry {
    Table(Table),
    Function(Box<Function>),
}

pub struct Function {
    pub name: String,
    pub documentation: String,
    /// The module that it is in.
    pub module: Path,
    pub ident: Ident,
    pub generics: Generics,
    pub parameters: Vec<Parameter>,
    pub outcome: Outcome,
}

pub struct Parameter {
    pub name: String,
    pub of: Argument,
}

impl Entry {
    fn name(&self) -> &str {
        match self {
            Self::Table(table) => &table.name,
            Self::Function(function) => &function.name,
        }
    }
}

pub fn read(offers: &DeriveInput) -> syn::Result<Offered> {
    let Data::Enum(variants) = &offers.data else {
        return Err(Error::new_spanned(
            offers,
            "this is only for the attribute `module`",
        ));
    };
    let options = offers
        .attrs
        .iter()
        .filter(|one| one.path().is_ident("neoc"));
    let mut has_own_allocator = false;
    for option in options {
        has_own_allocator |= option.parse_args::<Ident>()? == OWN_ALLOCATOR;
    }

    let mut problems = Problems::default();
    // Each is behind the module that it is in.
    let mut tables: Vec<(Path, Table)> = Vec::new();
    for variant in &variants.variants {
        let neoc = variant.attrs.iter().find(|one| one.path().is_ident("neoc"));
        let what = neoc.map(Attribute::parse_args::<What>);
        let what = what.unwrap_or_else(|| Err(Error::new_spanned(variant, "it says nothing")));
        let documentation = problems.or_default(documentation(&variant.attrs));
        match what? {
            What::Module(path) => {
                let name = path.segments.last().map(|last| luau_name(&last.ident));
                let table = Table {
                    name: name.unwrap_or_default(),
                    documentation,
                    entries: Vec::new(),
                };
                tables.push((path, table));
            }
            What::Function(module, signature) => {
                let Some(function) = problems.or_none(function(module, documentation, *signature))
                else {
                    continue;
                };
                let around = tables.iter_mut().find(|(path, _)| *path == function.module);
                if let Some((_, table)) = around {
                    table.entries.push(Entry::Function(Box::new(function)));
                }
            }
            What::Refused(problem) => problems.add(problem),
        }
    }
    let root = nest(tables, &mut problems);
    problems.into_result()?;
    let root = root.ok_or_else(|| Error::new_spanned(offers, "there is no module"))?;
    Ok(Offered {
        root,
        has_own_allocator,
    })
}

/// Puts each module into the one around it. The first has all of them.
fn nest(mut tables: Vec<(Path, Table)>, problems: &mut Problems) -> Option<Table> {
    while let Some((path, table)) = tables.pop() {
        problems.add_all(twice(&path, &table));
        let parents = path.segments.iter().take(path.segments.len() - 1);
        let parents: Vec<_> = parents.map(|segment| &segment.ident).collect();
        let around = tables.iter_mut().find(|(other, _)| {
            let other = other.segments.iter().map(|segment| &segment.ident);
            other.eq(parents.iter().copied())
        });
        let Some((_, around)) = around else {
            return Some(table);
        };
        // Behind the functions, and before the modules that came after it.
        let is_function = |entry: &Entry| matches!(entry, Entry::Function(_));
        let place = around.entries.partition_point(is_function);
        around.entries.insert(place, Entry::Table(table));
    }
    None
}

/// Rust can have a function and a module of one name.
fn twice(path: &Path, table: &Table) -> Vec<Error> {
    let mut seen = HashMap::new();
    for entry in &table.entries {
        *seen.entry(entry.name()).or_insert(0) += 1;
    }
    let twice = seen.into_iter().filter(|(_, count)| *count > 1);
    twice
        .map(|(name, _)| {
            let span = table.entries.iter().find_map(|entry| match entry {
                Entry::Function(function) if function.name == name => Some(&function.ident),
                _ => None,
            });
            let message = format!(
                "scripts have one `{name}`, so a function and a module cannot both have that name"
            );
            span.map_or_else(
                || Error::new_spanned(path, &message),
                |ident| Error::new(ident.span(), &message),
            )
        })
        .collect()
}

fn function(module: Path, documentation: String, signature: Signature) -> syn::Result<Function> {
    let refused = |at: &dyn quote::ToTokens, message: &str| Err(Error::new_spanned(at, message));
    if let Some(word) = &signature.asyncness {
        return refused(word, "scripts cannot get an `async` function yet");
    }
    if let Some(word) = &signature.unsafety {
        let message = "scripts cannot get an `unsafe` function: write one that is safe to call with any arguments";
        return refused(word, message);
    }
    // A panic cannot leave an `extern "C"` function, and would end the program.
    let is_of_rust = |abi: &syn::Abi| abi.name.as_ref().is_some_and(|name| name.value() == "Rust");
    if let Some(abi) = signature.abi.as_ref().filter(|abi| !is_of_rust(abi)) {
        let message =
            "scripts cannot get an `extern` function: write one without that, which can call it";
        return refused(abi, message);
    }
    if let Some(dots) = &signature.variadic {
        return refused(
            dots,
            "scripts cannot get a function with any number of arguments",
        );
    }
    for parameter in &signature.generics.params {
        if !matches!(parameter, GenericParam::Lifetime(_)) {
            let message = "scripts cannot get a generic function: write one for each type";
            return refused(parameter, message);
        }
    }
    if let Some(ninth) = signature.inputs.iter().nth(MOST_PARAMETERS) {
        let message = format!("a function for scripts takes up to {MOST_PARAMETERS} arguments");
        return refused(ninth, &message);
    }
    let parameters = signature.inputs.iter().map(parameter);
    let outcome = match &signature.output {
        ReturnType::Default => Ok(Outcome::nothing()),
        ReturnType::Type(_, of) => Outcome::read(of),
    };
    let mut problems = Problems::default();
    let parameters = parameters.filter_map(|one| problems.or_none(one)).collect();
    let outcome = problems.or_none(outcome);
    problems.into_result()?;
    Ok(Function {
        name: luau_name(&signature.ident),
        documentation,
        module,
        ident: signature.ident,
        generics: signature.generics,
        parameters,
        outcome: outcome.unwrap_or_else(Outcome::nothing),
    })
}

fn parameter(input: &FnArg) -> syn::Result<Parameter> {
    let FnArg::Typed(input) = input else {
        let message = "only a method has a `self`, and this is a function";
        return Err(Error::new_spanned(input, message));
    };
    let is_conditional =
        |one: &&Attribute| one.path().is_ident("cfg") || one.path().is_ident("cfg_attr");
    if let Some(condition) = input.attrs.iter().find(is_conditional) {
        let message = "put the condition on the whole function, and write one for each case";
        return Err(Error::new_spanned(condition, message));
    }
    let name = match &*input.pat {
        Pat::Ident(pattern) => luau_name(&pattern.ident),
        Pat::Wild(_) => "_".to_owned(),
        other => {
            let message =
                "scripts need a name for this argument: take it apart inside the function";
            return Err(Error::new_spanned(other, message));
        }
    };
    let of = Argument::read(&input.ty)?;
    Ok(Parameter { name, of })
}

/// Without the `r#` that only Rust needs.
fn luau_name(name: &Ident) -> String {
    name.unraw().to_string()
}

/// Without the spaces that all lines begin with, such as the one behind `///`.
fn documentation(attributes: &[Attribute]) -> syn::Result<String> {
    let mut text = String::new();
    for attribute in attributes {
        let Meta::NameValue(pair) = &attribute.meta else {
            continue;
        };
        if !pair.path.is_ident("doc") {
            continue;
        }
        let Expr::Lit(ExprLit {
            lit: Lit::Str(part),
            ..
        }) = &pair.value
        else {
            let message = "scripts only get documentation that is written here";
            return Err(Error::new_spanned(&pair.value, message));
        };
        text += &without_block_indentation(&part.value());
        text.push('\n');
    }
    let indentation = |line: &str| line.len() - line.trim_start_matches(' ').len();
    let lines = text.lines().filter(|line| !line.trim().is_empty());
    let common = lines.map(indentation).min().unwrap_or(0);
    let lines = text.lines().map(|line| line.get(common..).unwrap_or(""));
    Ok(lines.collect::<Vec<_>>().join("\n"))
}

/// The lines of a `/** */` behind its first are as far in as the code is.
fn without_block_indentation(text: &str) -> String {
    let Some((first, others)) = text.split_once('\n') else {
        return text.to_owned();
    };
    let lines = others.lines().filter(|line| !line.trim().is_empty());
    let common = lines.map(|line| line.len() - line.trim_start().len());
    let common = common.min().unwrap_or(0);
    let others = others.lines().map(|line| line.get(common..).unwrap_or(""));
    let all: Vec<_> = [first.trim_start()].into_iter().chain(others).collect();
    all.join("\n").trim_end().to_owned()
}

/// All that is wrong, so that an author sees it at once.
#[derive(Default)]
struct Problems(Option<Error>);

impl Problems {
    fn add(&mut self, problem: Error) {
        match &mut self.0 {
            Some(before) => before.combine(problem),
            None => self.0 = Some(problem),
        }
    }

    fn add_all(&mut self, problems: Vec<Error>) {
        problems.into_iter().for_each(|problem| self.add(problem));
    }

    fn or_none<T>(&mut self, result: syn::Result<T>) -> Option<T> {
        result.map_err(|problem| self.add(problem)).ok()
    }

    fn or_default<T: Default>(&mut self, result: syn::Result<T>) -> T {
        self.or_none(result).unwrap_or_default()
    }

    fn into_result(self) -> syn::Result<()> {
        self.0.map_or(Ok(()), Err)
    }
}
