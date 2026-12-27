//! Prints the offered functions of a plan as Luau types, for Luau's checker and editors.

use std::{
    collections::{BTreeMap, BTreeSet},
    iter, ptr,
    rc::Rc,
    slice,
};

use crate::{
    plan::{
        Binding, CodeSource, Definition, HeldType, LuauType, Parameter, Plan, is_luau_name,
        names_in,
    },
    systems::{Systems, restriction},
    tree::{Entry, FunctionsByName, INDENTATION},
};

/// The start of every file: the types that `luau-vm` adds to Luau's own.
const START: &str = include_str!("types.luau");
/// Behind the name of a type for the table with its functions.
const FUNCTIONS_SUFFIX: &str = "Functions";
/// What a script can choose for a type parameter.
const CHOICES: &str = "boolean | number | string | u64 | i64";

impl Plan {
    /// A file for the checker only: a script that runs gets the module itself under the same name.
    pub fn luau_types(&self) -> String {
        let held_types = self.held_types();
        let root = self.root_with(&held_types);
        let mut text = START.to_owned();
        let printer = SignaturePrinter::new(&self.crate_name, held_types.keys().copied());
        for (of, held_on) in &held_types {
            self.write_held_type(&mut text, of, held_on, &root, &printer);
        }
        write_documentation(&mut text, "", root.documentation());
        text += "return (nil :: any) :: ";
        root.write_table(&mut text, "", &self.systems, &printer);
        text + "\n"
    }

    fn write_held_type(
        &self,
        text: &mut String,
        of: &HeldType,
        held_on: &Systems,
        root: &Entry<'_>,
        printer: &SignaturePrinter<'_>,
    ) {
        let name = &printer.names[of];
        let functions = root.find(&self.crate_name, &of.path);
        // Elsewhere, something else can have the path, such as a module, whose functions are no methods.
        let public_on = of.public_on(held_on);
        let functions = functions.map(|entry| entry.only_on(&public_on));
        let functions = functions.filter(Entry::is_table);
        if !of.parameters.is_empty() {
            self.write_held_type_with_parameters(text, of, held_on, functions.as_ref(), printer);
            return;
        }
        if let Some(functions) = &functions {
            *text += &format!("type {} = ", printer.table_name(of));
            functions.write_table(text, "", held_on, printer);
            text.push('\n');
        }
        let index = self.index_field(of, functions.is_some(), printer);
        let brand = brand(of);
        // Luau has a type with a metatable only as that of a value. Its checker prints the short name of it.
        *text += &format!(
            "export type {name} = typeof(setmetatable({{}} :: {{}}, {{}} :: {{ {brand}{index} }}))\n\n"
        );
    }

    /// What such a value has inside depends on the parameters, so its methods are part of the type. The table of the crate has
    /// the same functions for all choices.
    fn write_held_type_with_parameters(
        &self,
        text: &mut String,
        of: &HeldType,
        held_on: &Systems,
        functions: Option<&Entry<'_>>,
        printer: &SignaturePrinter<'_>,
    ) {
        let name = &printer.names[of];
        let parameters = of.parameters.iter();
        let parameters: Vec<_> = parameters
            .map(|name| printer.parameter_name(name))
            .collect();
        *text += &format!(
            "export type {name}<{}> = typeof(setmetatable({{}} :: {{}}, {{}} :: {{\n",
            parameters.join(", ")
        );
        *text += &format!("{INDENTATION}{},\n", brand(of));
        for parameter in &parameters {
            // Otherwise the types for two choices would be the same without a method that has the parameter.
            *text += &format!("{INDENTATION}[\"@{parameter}\"]: {parameter},\n");
        }
        if !self.knows_all_methods_of(of) {
            *text += &format!("{INDENTATION}__index: any,\n");
        } else if let Some(functions) = functions {
            let printer = printer.at(Place::Type(of));
            let methods = functions_with(functions, |binding| as_method(of, binding));
            *text += &format!("{INDENTATION}__index: ");
            let entry = functions.with_functions(&methods);
            entry.write_table(text, INDENTATION, held_on, &printer);
            *text += ",\n";
        }
        *text += "}))\n\n";
    }

    /// What the checker takes for the methods of a value, behind another field.
    fn index_field(
        &self,
        of: &HeldType,
        has_functions: bool,
        printer: &SignaturePrinter<'_>,
    ) -> String {
        if !self.knows_all_methods_of(of) {
            // The module of the other crate gives it more methods, which this file does not know. With `any`, Luau also takes
            // the type for the one in the file of that crate. With the functions above, it does not: their first parameter is
            // another type.
            ", __index: any".to_owned()
        } else if has_functions {
            format!(", __index: {}", printer.table_name(of))
        } else {
            String::new()
        }
    }

    /// Whether no other module can give the type more methods. That of `std` also has the methods of the types that it passes on
    /// from `core` and `alloc`.
    fn knows_all_methods_of(&self, of: &HeldType) -> bool {
        let crates = match &*self.crate_name {
            "std" => &["std", "core", "alloc"][..],
            other => &[other],
        };
        let is_defined_here = |definition: &Definition| {
            // Another version of the crate has the same name, but no module here has the methods of its types.
            let is_this_version = |id| self.crate_ids.contains(&id);
            crates.contains(&&*definition.crate_name)
                && definition.crate_id.is_none_or(is_this_version)
        };
        // A type can come from this crate on one system, and from another crate on the next. This crate has the same path for
        // both, so its module has the methods on both.
        of.definitions.keys().any(is_defined_here)
    }
}

/// What makes this type another one than all that have the same functions. A script cannot read it there.
fn brand(of: &HeldType) -> String {
    format!("[\"@type\"]: \"{}\"", of.identity())
}

/// The functions in the table by name, with what `change` makes of each binding, and without those for which it gives nothing.
fn functions_with<'a>(
    table: &Entry<'a>,
    change: impl Fn(&Binding) -> Option<Binding>,
) -> FunctionsByName<'a> {
    let mut functions = BTreeMap::new();
    for (name, entry) in &table.members {
        let all = entry.functions.iter().filter_map(|(systems, bindings)| {
            let bindings: Vec<_> = bindings.iter().filter_map(&change).collect();
            (!bindings.is_empty()).then(|| (systems.clone(), bindings))
        });
        let all: Vec<_> = all.collect();
        if !all.is_empty() {
            functions.insert(*name, all);
        }
    }
    functions
}

/// What the parameters of the type are for a function that takes such a value first.
fn choices_of_method<'a>(of: &HeldType, binding: &'a Binding) -> Option<&'a [LuauType]> {
    match &binding.parameters.first()?.of.luau {
        LuauType::Held(held, choices) if held == of => Some(choices),
        _ => None,
    }
}

/// The same with `any` for each type that depends on what the script chooses, if it is a method. This is for the table of the crate.
/// The type itself has the full signature of its methods. With the type in each of them here too, Luau's checker gives up on a
/// type with many.
fn without_choices(of: &HeldType, binding: &Binding) -> Option<Binding> {
    choices_of_method(of, binding)?;
    let mut binding = binding.clone();
    for one in binding.types_mut() {
        let depends_on_choice = |luau: &LuauType| {
            matches!(luau, LuauType::Chosen(_) | LuauType::Held(..)) && !luau.chosen().is_empty()
        };
        one.luau.forget(&depends_on_choice);
    }
    Some(binding)
}

/// The same with the names that the type has for its parameters, if it is a method.
fn as_method(of: &HeldType, binding: &Binding) -> Option<Binding> {
    let choices = choices_of_method(of, binding)?;
    let of_function: Vec<_> = choices.iter().flat_map(LuauType::chosen).collect();
    let distinct: BTreeSet<_> = of_function.iter().collect();
    // As in `impl<T> Stock<T, T>`, whose methods are only there for some of the values.
    let has_all = distinct.len() == of.parameters.len();
    let mut method = binding.clone();
    if !has_all {
        let is_of_type = |luau: &LuauType| matches!(luau, LuauType::Chosen(name) if of_function.contains(&&**name));
        for one in method.types_mut() {
            one.luau.forget(&is_of_type);
        }
    }
    let of_type = has_all.then(|| iter::zip(of_function, of.parameters.clone()));
    let names = names_in_type(of, of_type.into_iter().flatten().collect(), binding);
    for name in method.types_mut().flat_map(|one| one.luau.chosen_mut()) {
        name.clone_from(&names[&**name]);
    }
    Some(method)
}

/// Adds names for the type parameters of the function itself. They must not be one of the type, or two the same.
fn names_in_type<'a>(
    of: &HeldType,
    of_type: BTreeMap<&'a str, String>,
    binding: &'a Binding,
) -> BTreeMap<&'a str, String> {
    let mut names = of_type;
    let all: BTreeSet<_> = types_in_luau(binding).flat_map(LuauType::chosen).collect();
    for &own in &all {
        if names.contains_key(own) {
            continue;
        }
        let mut name = own.to_owned();
        while of.parameters.contains(&name)
            || names.values().any(|taken| *taken == name)
            || (name != own && all.contains(&*name))
        {
            name.push('_');
        }
        names.insert(own, name);
    }
    names
}

/// Writes types and signatures.
struct SignaturePrinter<'a> {
    /// How the file calls the types of the values that scripts hold.
    names: Rc<BTreeMap<&'a HeldType, String>>,
    /// Those names without the `_` at their ends, each with the largest number of `_` that one has.
    underscores: Rc<BTreeMap<String, usize>>,
    place: Place<'a>,
}

/// Where the functions are that it writes.
#[derive(Clone, Copy)]
enum Place<'a> {
    /// In a table of the crate.
    Table,
    /// In a type with parameters, which are already there.
    Type(&'a HeldType),
}

impl<'a> SignaturePrinter<'a> {
    fn new(crate_name: &str, held_types: impl Iterator<Item = &'a HeldType>) -> Self {
        let mut names = BTreeMap::new();
        let mut taken = BTreeSet::new();
        for of in held_types {
            let mut name = luau_type_name(&of.path, crate_name);
            while !taken.insert(name.clone()) {
                name.push('_');
            }
            names.insert(of, name);
        }
        let mut underscores = BTreeMap::new();
        for name in names.values() {
            let (start, count) = without_underscores(name);
            let most = underscores.entry(start.to_owned()).or_insert(count);
            *most = count.max(*most);
        }
        Self {
            names: Rc::new(names),
            underscores: Rc::new(underscores),
            place: Place::Table,
        }
    }

    fn at<'b>(&'b self, place: Place<'b>) -> SignaturePrinter<'b> {
        SignaturePrinter {
            names: Rc::clone(&self.names),
            underscores: Rc::clone(&self.underscores),
            place,
        }
    }

    /// A type parameter gets some `_` if it could be the name of a type, of the file or of Luau. Others with `_` get as many more, so
    /// that two parameters keep different names.
    fn parameter_name(&self, name: &str) -> String {
        let (start, _) = without_underscores(name);
        let more = match self.underscores.get(start) {
            Some(most) => most + 1,
            None => usize::from(can_clash(start)),
        };
        format!("{name}{}", "_".repeat(more))
    }

    /// Whether the type has this parameter already, around the function.
    fn is_of_place(&self, name: &str) -> bool {
        matches!(self.place, Place::Type(of) if of.parameters.iter().any(|there| there == name))
    }

    /// The type parameters that the function itself brings, one entry for each place where these types have one.
    fn new_choices<'b>(&self, types: impl Iterator<Item = &'b LuauType>) -> Vec<&'b str> {
        let names = types.flat_map(LuauType::chosen);
        names.filter(|name| !self.is_of_place(name)).collect()
    }

    /// Whether a type is in itself with others for its parameters.
    fn refers_to_itself_with_others(&self, of: &HeldType, choices: &[LuauType]) -> bool {
        let Place::Type(inside) = self.place else {
            return false;
        };
        let own = inside.parameters.iter().cloned().map(LuauType::Chosen);
        of == inside && !own.eq(choices.iter().cloned())
    }

    /// That of the table with the functions of a type.
    fn table_name(&self, of: &HeldType) -> String {
        format!("{}{FUNCTIONS_SUFFIX}", self.names[of])
    }

    fn name_of(&self, luau: &LuauType) -> String {
        let name = match luau {
            LuauType::Nothing => "()",
            LuauType::Number => "number",
            LuauType::Boolean => "boolean",
            LuauType::Text => "string",
            LuauType::Texts => "{string}",
            LuauType::U64 => "u64",
            LuauType::I64 => "i64",
            // `Plan::held_types` has those of all bindings, so it is there.
            LuauType::Held(of, choices) if choices.is_empty() => &*self.names[of],
            // Luau refuses a type in itself with other parameters than its own.
            LuauType::Held(of, choices) if self.refers_to_itself_with_others(of, choices) => "any",
            LuauType::Held(of, choices) => {
                let choices: Vec<_> = choices.iter().map(|one| self.name_of(one)).collect();
                return format!("{}<{}>", self.names[of], choices.join(", "));
            }
            LuauType::Chosen(name) => return self.parameter_name(name),
            LuauType::Any => "any",
            LuauType::Optional(inside) => return format!("{}?", self.name_of(inside)),
            LuauType::Several(all) => {
                let all: Vec<_> = all.iter().map(|one| self.name_of(one)).collect();
                return format!("({})", all.join(", "));
            }
        };
        name.to_owned()
    }

    fn name_of_argument(&self, luau: &LuauType) -> String {
        match luau {
            // `luau-vm` takes whole numbers here too.
            LuauType::U64 | LuauType::I64 => format!("number | {}", self.name_of(luau)),
            LuauType::Optional(inside) if matches!(**inside, LuauType::U64 | LuauType::I64) => {
                format!("({})?", self.name_of_argument(inside))
            }
            _ => self.name_of(luau),
        }
    }

    /// Luau checks a script for all systems at once. So if they only differ in what a call gives, it gives one of
    /// several types, or `...any` if the number of results differs too. And if some take 64-bit integers where others take
    /// numbers, it takes what all of them do. For any other difference there are several signatures. Luau takes the first one that
    /// fits, so where several fit the same call, each gives what any of them does.
    fn signatures_by_kinds(&self, signatures: &[(&Binding, Systems)]) -> Vec<String> {
        let mut calls: Vec<(Vec<LuauType>, Vec<&Binding>)> = Vec::new();
        for (binding, _) in signatures {
            let types = binding.parameters.iter();
            let kinds: Vec<_> = types.map(|parameter| kind(&parameter.of.luau)).collect();
            match calls.iter_mut().find(|(others, _)| *others == kinds) {
                Some((_, bindings)) => bindings.push(binding),
                None => calls.push((kinds, vec![binding])),
            }
        }
        let calls = calls.iter();
        calls
            .map(|(kinds, bindings)| {
                let others = signatures.iter().map(|(other, _)| *other);
                let with_same_calls = others.filter(|other| {
                    let mut own = bindings.iter();
                    own.any(|one| one.shares_a_call_with(other))
                });
                self.merged_signature(kinds, bindings, &with_same_calls.collect::<Vec<_>>())
            })
            .collect()
    }

    /// One signature for all of these bindings. A parameter whose types differ gets its kind, and results that differ, also from those
    /// of `with_same_calls`, become a union. `bindings` is not empty, and each binding has one parameter for each of `kinds`.
    /// `with_same_calls` has all of `bindings` too.
    fn merged_signature(
        &self,
        kinds: &[LuauType],
        bindings: &[&Binding],
        with_same_calls: &[&Binding],
    ) -> String {
        let mut merged = bindings[0].clone();
        for (place, parameter) in merged.parameters.iter_mut().enumerate() {
            let of = &parameter.of.luau;
            if bindings
                .iter()
                .any(|one| one.parameters[place].of.luau != *of)
            {
                parameter.of.luau = kinds[place].clone();
            }
        }
        if with_same_calls
            .iter()
            .all(|one| one.result.luau == merged.result.luau)
        {
            return self.signature(&merged);
        }
        let results: Vec<_> = with_same_calls
            .iter()
            .map(|one| {
                let mut result = one.result.luau.clone();
                // Where the arguments are others, so are the types that a name stands for.
                let is_unknown = |luau: &LuauType| {
                    matches!(luau, LuauType::Chosen(name) if !self.is_of_place(name))
                };
                if !bindings.iter().any(|binding| ptr::eq(*binding, *one)) {
                    result.forget(&is_unknown);
                }
                result
            })
            .collect();
        format!(
            "{} -> {}",
            self.parameters(&merged, &results),
            self.merged_result(&results)
        )
    }

    /// `results` is not empty.
    fn merged_result(&self, results: &[LuauType]) -> String {
        let results = results.iter().map(|one| match one {
            LuauType::Several(all) => &all[..],
            one => slice::from_ref(one),
        });
        let results: Vec<_> = results.collect();
        let count = results[0].len();
        if results.iter().any(|one| one.len() != count) {
            // Luau has no choice between different numbers of results.
            return "...any".to_owned();
        }
        let places = (0..count).map(|place| self.any_of(results.iter().map(|one| &one[place])));
        format!("({})", places.collect::<Vec<_>>().join(", "))
    }

    fn any_of<'b>(&self, all: impl Iterator<Item = &'b LuauType>) -> String {
        let mut names = Vec::new();
        for one in all {
            let name = match one {
                // The only word for nothing beside another type.
                LuauType::Nothing => "nil".to_owned(),
                other => self.name_of(other),
            };
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names.join(" | ")
    }

    fn signature(&self, binding: &Binding) -> String {
        format!(
            "{} -> {}",
            self.parameters(binding, slice::from_ref(&binding.result.luau)),
            self.name_of(&binding.result.luau)
        )
    }

    /// The type parameters, if any, and then the parameters in parentheses.
    fn parameters(&self, binding: &Binding, results: &[LuauType]) -> String {
        let types = binding.parameters.iter().map(|one| &one.of.luau);
        let choices = self.new_choices(types.chain(results));
        let mut names = Vec::new();
        let mut parameters = Vec::new();
        for parameter in &binding.parameters {
            let luau = &parameter.of.luau;
            let of = choice_that_is_alone(luau, &choices).unwrap_or_else(|| {
                names.extend(self.new_choices(iter::once(luau)));
                self.name_of_argument(luau)
            });
            parameters.push(name_and_type(parameter, of));
        }
        let mut before = BTreeSet::new();
        names.retain(|name| before.insert(*name));
        let names: Vec<_> = names
            .into_iter()
            .map(|name| self.parameter_name(name))
            .collect();
        let type_parameters = if names.is_empty() {
            String::new()
        } else {
            format!("<{}>", names.join(", "))
        };
        format!("{type_parameters}({})", parameters.join(", "))
    }
}

/// Luau has no bounds for a type parameter. But one that is only in one place tells the checker nothing, so there the type can be all
/// that a script can choose. `choices` has one entry for each place.
fn choice_that_is_alone(luau: &LuauType, choices: &[&str]) -> Option<String> {
    match luau {
        LuauType::Chosen(name) => {
            let mut places = choices.iter().filter(|other| *other == name);
            (places.next().is_some() && places.next().is_none()).then(|| CHOICES.to_owned())
        }
        LuauType::Optional(inside) => {
            let inside = choice_that_is_alone(inside, choices)?;
            Some(format!("({inside})?"))
        }
        _ => None,
    }
}

fn name_and_type(parameter: &Parameter, of: String) -> String {
    match &parameter.name {
        Some(name) if is_luau_name(name) => format!("{name}: {of}"),
        _ => of,
    }
}

fn without_underscores(name: &str) -> (&str, usize) {
    let start = name.trim_end_matches('_');
    (start, name.len() - start.len())
}

/// Whether it could be a name of Luau, or that of a table with functions. Luau's own types and keywords have no capital letter, and
/// neither have `u64` and `i64`.
fn can_clash(name: &str) -> bool {
    !name.contains(|one: char| one.is_ascii_uppercase()) || name.ends_with(FUNCTIONS_SUFFIX)
}

/// The type itself, or that of ordinary numbers for a 64-bit integer.
fn kind(luau: &LuauType) -> LuauType {
    match luau {
        LuauType::U64 | LuauType::I64 => LuauType::Number,
        LuauType::Optional(inside) => LuauType::Optional(Box::new(kind(inside))),
        other => other.clone(),
    }
}

/// As in `time_Duration` for `std::time::Duration`, or `std_time_Duration` in the file of another crate. It gets a
/// `_` behind it where it could be another name of Luau or of the file.
fn luau_type_name(path: &str, crate_name: &str) -> String {
    let mut in_path: Vec<_> = names_in(path).collect();
    if in_path[0] == crate_name {
        in_path.remove(0);
    }
    let is_in_luau = |character: char| character.is_ascii_alphanumeric();
    let mut name = in_path.join("_").replace(|one| !is_in_luau(one), "_");
    if can_clash(&name) {
        name.push('_');
    }
    name
}

impl Entry<'_> {
    /// `all` are the systems where a script has this table, or a value with its functions as methods. What is not there on each
    /// of them says so.
    fn write_table(
        &self,
        text: &mut String,
        indentation: &str,
        all: &Systems,
        printer: &SignaturePrinter<'_>,
    ) {
        *text += "{\n";
        let deeper = format!("{indentation}{INDENTATION}");
        for (name, entry) in self.offered() {
            entry.write(text, &deeper, name, all, printer);
        }
        *text += &format!("{indentation}}}");
    }

    fn write(
        &self,
        text: &mut String,
        indentation: &str,
        name: &str,
        all: &Systems,
        printer: &SignaturePrinter<'_>,
    ) {
        let signatures = self.signatures();
        let paragraphs = [
            self.documentation().trim_end().to_owned(),
            self.about_errors(&signatures, all, printer),
            self.about_systems(&signatures, all, printer),
        ];
        let paragraphs = paragraphs.into_iter().filter(|text| !text.is_empty());
        let documentation = paragraphs.collect::<Vec<_>>().join("\n\n");
        write_documentation(text, indentation, &documentation);
        *text += indentation;
        if is_luau_name(name) {
            *text += name;
        } else {
            *text += &format!("[\"{name}\"]");
        }
        *text += ": ";
        let mut signatures = printer.signatures_by_kinds(&signatures);
        // Luau takes no other type beside one without parentheses.
        if signatures.len() > 1 || self.is_table() {
            for signature in &mut signatures {
                *signature = format!("({signature})");
            }
        }
        *text += &signatures.join(" & ");
        if self.is_table() {
            if !signatures.is_empty() {
                *text += " & ";
            }
            match &self.held_types[..] {
                // Elsewhere it can be a module, or the table of a type that no function there takes or gives.
                [(of, held_on)] if of.parameters.is_empty() && self.table_on.is_subset(held_on) => {
                    *text += &printer.table_name(of);
                }
                all if all.iter().any(|(of, _)| !of.parameters.is_empty()) => {
                    let functions = functions_with(self, |binding| {
                        let mut types = all.iter();
                        types
                            .find_map(|(of, _)| without_choices(of, binding))
                            .or_else(|| Some(binding.clone()))
                    });
                    let table = self.with_functions_and_tables(&functions);
                    table.write_table(text, indentation, &self.table_on, printer);
                }
                _ => self.write_table(text, indentation, &self.table_on, printer),
            }
        }
        *text += ",\n";
    }

    /// Luau's types are the same on all systems, so words say what only some of them have.
    fn about_systems(
        &self,
        signatures: &[(&Binding, Systems)],
        all: &Systems,
        printer: &SignaturePrinter<'_>,
    ) -> String {
        let whole =
            restriction(&self.offered_on, all).map(|on| format!("Scripts only get it {on}."));
        let differs = |systems: &Systems| !systems.is_empty() && *systems != self.offered_on;
        let calls = signatures
            .iter()
            .filter(|(_, systems)| differs(systems))
            .filter_map(|(binding, systems)| {
                let on = restriction(systems, all)?;
                Some(format!(
                    "`{}` is only there {on}.",
                    printer.signature(binding)
                ))
            });
        let table = Some(&self.table_on).filter(|systems| differs(systems));
        let table = table.and_then(|systems| restriction(systems, all));
        let table = table.map(|on| format!("It is only a table {on}."));
        let sentences = whole.into_iter().chain(calls).chain(table);
        sentences.collect::<Vec<_>>().join("\n")
    }

    /// Luau's types have no word for errors. Each choice of types can have an error of its own, or none, and so can
    /// each system.
    fn about_errors(
        &self,
        signatures: &[(&Binding, Systems)],
        all: &Systems,
        printer: &SignaturePrinter<'_>,
    ) -> String {
        let bindings =
            self.distinct(|one, other| has_same_types(one, other) && one.error == other.error);
        let [(first, _), others @ ..] = &bindings[..] else {
            return String::new();
        };
        if others.iter().all(|(other, _)| other.error == first.error) {
            let error = first.error.as_ref().map(about_error);
            return error.map_or(String::new(), |about| format!("If it fails, {about}"));
        }
        let failing = bindings.iter().filter_map(|(binding, systems)| {
            let about = about_error(binding.error.as_ref()?);
            let fails_wherever_it_is = signatures
                .iter()
                .any(|(other, on)| has_same_types(binding, other) && on == systems);
            let on = restriction(systems, all).filter(|_| !fails_wherever_it_is);
            let on = on.map_or(String::new(), |on| format!(" {on}"));
            Some(format!(
                "If `{}` fails{on}, {about}",
                printer.signature(binding)
            ))
        });
        failing.collect::<Vec<_>>().join("\n")
    }

    /// One binding for each signature that any system has, with all systems that have it.
    fn signatures(&self) -> Vec<(&Binding, Systems)> {
        self.distinct(has_same_types)
    }

    fn distinct(&self, is_same: impl Fn(&Binding, &Binding) -> bool) -> Vec<(&Binding, Systems)> {
        let mut distinct: Vec<(&Binding, Systems)> = Vec::new();
        for (systems, bindings) in &self.functions {
            for binding in *bindings {
                let mut before = distinct.iter_mut();
                match before.find(|(other, _)| is_same(other, binding)) {
                    Some((_, already)) => already.extend(systems.iter().cloned()),
                    None => distinct.push((binding, (*systems).clone())),
                }
            }
        }
        distinct
    }
}

/// For Luau, whatever the errors are and how the parameters are called.
fn has_same_types(one: &Binding, other: &Binding) -> bool {
    types_in_luau(one).eq(types_in_luau(other))
}

fn types_in_luau(binding: &Binding) -> impl Iterator<Item = &LuauType> {
    binding.types().map(|of| &of.luau)
}

/// Luau ends a comment at a carriage return or a zero too, and what follows would be source.
fn write_documentation(text: &mut String, indentation: &str, documentation: &str) {
    for line in documentation.lines() {
        let line = line.replace(['\r', '\0'], " ");
        // Two spaces at the end of a line are a line break in Markdown, so only an empty line loses its space.
        if line.trim().is_empty() {
            *text += &format!("{indentation}---\n");
        } else {
            *text += &format!("{indentation}--- {line}\n");
        }
    }
}

fn about_error(error: &CodeSource) -> String {
    match error {
        CodeSource::Fixed(code) => format!("the `code` of the error is `{code}`."),
        CodeSource::Kind { otherwise } => {
            format!("the `code` of the error is the name of its kind, or else `{otherwise}`.")
        }
    }
}
