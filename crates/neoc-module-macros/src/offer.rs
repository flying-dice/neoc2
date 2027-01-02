//! What scripts get, as the second step reads it from the variants.

use std::{collections::HashMap, rc::Rc};

use quote::format_ident;
use syn::{
    Attribute, Data, DeriveInput, Error, Expr, ExprLit, FnArg, GenericParam, Generics, Ident, Lit,
    Meta, Pat, Path, ReturnType, Signature, Type, ext::IdentExt,
};

use crate::{
    export::{Export, HeldType},
    items::{OWN_ALLOCATOR, What},
    names::{Names, Scope},
    types::{Argument, Outcome},
};

/// As many as [`Module::function`](../neoc_module/struct.Module.html#method.function) takes.
const MOST_PARAMETERS: usize = 8;
const BESIDE_TAKEN: &str = "a function that takes an object away from scripts cannot have such an argument too: take the object as `&T`";

#[derive(Default)]
pub struct Offered {
    /// Also has the functions of each type that has a table.
    pub root: Table,
    /// Those that the author adds to types of the exported crate.
    pub types: Vec<Additions>,
    /// Each of them once.
    pub functions: Vec<Rc<Function>>,
    pub has_own_allocator: bool,
}

/// What an author writes for one type.
pub struct Additions {
    pub of: HeldType,
    pub functions: Vec<Rc<Function>>,
}

#[derive(Default)]
pub struct Table {
    pub name: String,
    pub documentation: String,
    pub entries: Vec<Entry>,
}

pub enum Entry {
    Table(Table),
    Function(Rc<Function>),
}

pub struct Function {
    pub name: String,
    /// That of ours for `neoc`, which calls it.
    pub glue: Ident,
    /// The type whose function it is, and the trait that has it.
    pub of: Option<(HeldType, Ident, Type)>,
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
    pub is_self: bool,
    pub of: Argument,
}

impl Function {
    /// Whether scripts call it on an object.
    pub fn is_method(&self) -> bool {
        self.parameters.first().is_some_and(|first| first.is_self)
    }
}

impl Offered {
    /// What scripts can call on an object of the type with this name in Luau.
    pub fn methods_of(&self, in_luau: &str) -> impl Iterator<Item = Rc<Function>> {
        let of_type = self
            .types
            .iter()
            .filter(move |one| one.of.in_luau == in_luau);
        let functions = of_type.flat_map(|one| &one.functions);
        functions.filter(|function| function.is_method()).cloned()
    }

    fn add_to_type(&mut self, function: Rc<Function>) -> syn::Result<()> {
        let Some((of, ..)) = &function.of else {
            return Ok(());
        };
        let place = self.types.iter().position(|one| one.of == *of);
        let place = place.unwrap_or_else(|| {
            self.types.push(Additions {
                of: of.clone(),
                functions: Vec::new(),
            });
            self.types.len() - 1
        });
        let functions = &mut self.types[place].functions;
        if functions.iter().any(|other| other.name == function.name) {
            let message = format!("scripts have one `{}` of this type", function.name);
            return Err(Error::new(function.ident.span(), message));
        }
        functions.push(Rc::clone(&function));
        let Some(names) = &of.table else {
            if function.is_method() {
                return Ok(());
            }
            let message = "the exported crate has no table for a type of another crate: write this outside of the `impl`, or with a `self`";
            return Err(Error::new(function.ident.span(), message));
        };
        let table = names
            .iter()
            .try_fold(&mut self.root, |table, name| table.inside(name));
        let Some(table) = table else {
            let message = "a function has the name of a table that this is for";
            return Err(Error::new(function.ident.span(), message));
        };
        if table
            .entries
            .iter()
            .any(|entry| entry.name() == function.name)
        {
            let message = format!(
                "the type already has a `{}` from a module with its name",
                function.name
            );
            return Err(Error::new(function.ident.span(), message));
        }
        table.entries.push(Entry::Function(function));
        Ok(())
    }
}

impl Table {
    /// The table with this name inside, which is a new one if there is none. `None` if that is a function.
    fn inside(&mut self, name: &str) -> Option<&mut Self> {
        let place = self.entries.iter().position(|entry| entry.name() == name);
        let place = place.unwrap_or_else(|| {
            self.entries.push(Entry::Table(Self {
                name: name.to_owned(),
                ..Self::default()
            }));
            self.entries.len() - 1
        });
        match &mut self.entries[place] {
            Entry::Table(inside) => Some(inside),
            Entry::Function(_) => None,
        }
    }
}

impl Entry {
    pub fn name(&self) -> &str {
        match self {
            Self::Table(table) => &table.name,
            Self::Function(function) => &function.name,
        }
    }
}

/// Gives the exported crate back.
pub fn read(
    offers: &DeriveInput,
    export: Option<Export>,
) -> syn::Result<(Offered, Option<Export>)> {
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
    let mut names = Names::new(export);
    let mut offers = Vec::new();
    for variant in &variants.variants {
        let neoc = variant.attrs.iter().find(|one| one.path().is_ident("neoc"));
        let what = neoc.map(Attribute::parse_args::<What>);
        match what.unwrap_or_else(|| Err(Error::new_spanned(variant, "it says nothing")))? {
            What::Names(module, tree) => names.add(&module, &tree),
            what => offers.push((variant, what)),
        }
    }

    // Each is behind the module that it is in.
    let mut tables: Vec<(Path, Table)> = Vec::new();
    let mut functions: Vec<Rc<Function>> = Vec::new();
    for (variant, what) in offers {
        let documentation = problems.or_default(documentation(&variant.attrs));
        let glue = format_ident!("function{}", functions.len());
        match what {
            What::Names(..) => {}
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
                let scope = Scope {
                    names: &names,
                    module: &module,
                    itself: None,
                };
                let read = function(&scope, glue, documentation, *signature);
                let Some(function) = problems.or_none(read) else {
                    continue;
                };
                let function = Rc::new(function);
                functions.push(Rc::clone(&function));
                let around = tables.iter_mut().find(|(path, _)| *path == function.module);
                if let Some((_, table)) = around {
                    table.entries.push(Entry::Function(function));
                }
            }
            What::Method(module, of_trait, of, signature) => {
                let mut scope = Scope {
                    names: &names,
                    module: &module,
                    itself: None,
                };
                let held = scope.held_by_impl(&of);
                let Some(held) = problems.or_none(held) else {
                    continue;
                };
                scope.itself = Some(held);
                let read = function(&scope, glue, documentation, *signature);
                if let Some(mut function) = problems.or_none(read) {
                    function.of = Some((held.clone(), of_trait, *of));
                    functions.push(Rc::new(function));
                }
            }
            What::Refused(problem) => problems.add(problem),
        }
    }
    let root = nest(tables, &mut problems);
    let mut offered = Offered {
        root: root.unwrap_or_default(),
        types: Vec::new(),
        functions,
        has_own_allocator,
    };
    for function in offered.functions.clone() {
        problems.or_none(offered.add_to_type(function));
    }
    problems.into_result()?;
    Ok((offered, names.into_export()))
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

fn function(
    scope: &Scope<'_>,
    glue: Ident,
    documentation: String,
    signature: Signature,
) -> syn::Result<Function> {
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
    let parameters = signature.inputs.iter().map(|input| parameter(input, scope));
    let outcome = match &signature.output {
        ReturnType::Default => Ok(Outcome::nothing()),
        ReturnType::Type(_, of) => Outcome::read(of, scope),
    };
    let mut problems = Problems::default();
    let parameters: Vec<_> = parameters.filter_map(|one| problems.or_none(one)).collect();
    if parameters.iter().any(|one| one.of.kind.is_taken_away()) {
        // So that no object is gone after a call that fails for another argument.
        let others = parameters
            .iter()
            .filter(|one| !one.of.kind.is_beside_taken());
        problems.add_all(
            others
                .map(|one| Error::new_spanned(&one.of.at, BESIDE_TAKEN))
                .collect(),
        );
    }
    let outcome = problems.or_none(outcome);
    problems.into_result()?;
    Ok(Function {
        name: luau_name(&signature.ident),
        glue,
        of: None,
        documentation,
        module: scope.module.clone(),
        ident: signature.ident,
        generics: signature.generics,
        parameters,
        outcome: outcome.unwrap_or_else(Outcome::nothing),
    })
}

fn parameter(input: &FnArg, scope: &Scope<'_>) -> syn::Result<Parameter> {
    let input = match input {
        FnArg::Typed(input) => input,
        FnArg::Receiver(receiver) => {
            let refused = |message: &str| Err(Error::new_spanned(receiver, message));
            if scope.itself.is_none() {
                return refused("only a method has a `self`, and this is a function");
            }
            if receiver.colon_token.is_some() {
                return refused("scripts have objects for `&self`, `&mut self` and `self`");
            }
            return Ok(Parameter {
                name: "self".to_owned(),
                is_self: true,
                of: Argument::read(&receiver.ty, scope)?,
            });
        }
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
    let of = Argument::read(&input.ty, scope)?;
    let is_self = false;
    Ok(Parameter { name, is_self, of })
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
