//! Prints the offered functions of a plan as Luau types, for Luau's checker and editors.

use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
    slice,
};

use crate::{
    places,
    plan::{
        Binding, CodeSource, Definition, HeldType, LuauType, Parameter, Plan, is_luau_name,
        names_in,
    },
    source::Host,
    systems::{Systems, restriction},
    tree::{Entry, FunctionsByName, INDENTATION},
};

/// The start of every file: the types that `luau-vm` adds to Luau's own.
const START: &str = include_str!("types.luau");
/// Behind the name of a type for the table with its functions.
const FUNCTIONS_SUFFIX: &str = "Functions";
/// Luau's own types that the file uses.
const TYPES_OF_LUAU: [&str; 4] = ["any", "boolean", "number", "string"];

impl Plan {
    /// A file for the checker only: a script that runs gets the module itself under the same name.
    pub fn luau_types(&self) -> String {
        self.types_for(Host::Embedded)
    }

    /// The types of the module that a script gets from this host. The plan of a native module must be a
    /// [`NativePlan`](crate::NativePlan)'s.
    pub(crate) fn types_for(&self, host: Host) -> String {
        places::without(&self.types_with_places(host))
    }

    /// The same types, with [`places`] for the functions that an author adds.
    pub(crate) fn types_with_places(&self, host: Host) -> String {
        let (root, held_types) = self.root_and_held_types();
        let mut text = START.to_owned();
        let needs = self.needs(&root, &held_types);
        let mut in_order = Vec::new();
        for of in held_types.keys() {
            add_after_needs(of, &needs, &mut in_order);
        }
        let printer = SignaturePrinter::new(&self.crate_name, needs);
        for of in in_order {
            self.write_held_type(&mut text, of, &held_types[of], &root, &printer, host);
        }
        write_documentation(&mut text, "", root.documentation());
        text += "return (nil :: any) :: ";
        root.write_table(&mut text, "", &self.systems, &printer, Some(places::TABLE));
        text + "\n"
    }

    /// The table with the functions of a type, if scripts can have it.
    pub(crate) fn functions_of<'a>(
        &self,
        of: &HeldType,
        held_on: &Systems,
        root: &Entry<'a>,
    ) -> Option<Entry<'a>> {
        let functions = root.find(&self.crate_name, &of.path)?;
        // Elsewhere, something else can have the path, such as a module, whose functions are no methods.
        let functions = functions.only_on(&of.public_on(held_on));
        functions.is_table().then_some(functions)
    }

    fn needs<'a>(
        &self,
        root: &Entry<'a>,
        held_types: &BTreeMap<&'a HeldType, Systems>,
    ) -> Needs<'a> {
        let direct = held_types.iter().map(|(of, held_on)| {
            let mut held = BTreeSet::new();
            if let Some(functions) = self.functions_of(of, held_on, root) {
                // Its declaration has no other functions of the table then.
                let has_only_methods = !of.parameters.is_empty();
                functions.add_held_types(&mut held, &|binding| {
                    !has_only_methods || choices_of_method(of, binding).is_some()
                });
            }
            (*of, held)
        });
        let direct: BTreeMap<_, _> = direct.collect();
        let all = direct.keys().map(|of| {
            let mut found = BTreeSet::new();
            let mut pending = vec![*of];
            while let Some(next) = pending.pop() {
                if found.insert(next) {
                    pending.extend(direct.get(next).into_iter().flatten());
                }
            }
            (*of, found)
        });
        all.collect()
    }

    fn write_held_type(
        &self,
        text: &mut String,
        of: &HeldType,
        held_on: &Systems,
        root: &Entry<'_>,
        printer: &SignaturePrinter<'_>,
        host: Host,
    ) {
        let name = &printer.names[of];
        let functions = self.functions_of(of, held_on, root);
        let printer = &printer.at(of);
        if !of.parameters.is_empty() {
            self.write_held_type_with_parameters(
                text,
                of,
                held_on,
                functions.as_ref(),
                printer,
                host,
            );
            return;
        }
        if let Some(functions) = &functions {
            *text += &format!("type {} = ", printer.table_name(of));
            let place = places::table_of(&self.crate_name, of);
            functions.write_table(text, "", held_on, printer, place.as_deref());
            text.push('\n');
        }
        if let Host::Native { .. } = host {
            self.write_object_of_library(text, of, held_on, functions.as_ref(), printer, host);
            return;
        }
        let index = self.index_field(of, functions.is_some(), printer);
        let loops = self.loop_field(of, name, functions.as_ref(), printer, host);
        let loops = loops.map_or(String::new(), |field| format!(", {field}"));
        let brand = self.brand_in(of, host);
        // Luau has a type with a metatable only as that of a value. Its checker prints the short name of it.
        *text += &format!(
            "export type {name} = typeof(setmetatable({{}} :: {{}}, {{}} :: {{ {brand}{index}{loops} }}))\n\n"
        );
    }

    /// What tells the type from others. An object of a native module is another type than a value of the same type in bindings, or in
    /// the library of another crate, since neither takes it. Two packages that are made from one crate give the same types, although
    /// their libraries do not take each other's objects: the checker cannot tell them apart.
    fn brand_in(&self, of: &HeldType, host: Host) -> String {
        match host {
            Host::Embedded => brand(&of.identity()),
            Host::Native { .. } => brand(&format!(
                "{} in the native module of {}",
                of.identity(),
                self.crate_name
            )),
        }
    }

    /// An object of a native module has only its methods and its loop.
    fn write_object_of_library(
        &self,
        text: &mut String,
        of: &HeldType,
        held_on: &Systems,
        functions: Option<&Entry<'_>>,
        printer: &SignaturePrinter<'_>,
        host: Host,
    ) {
        let name = &printer.names[of];
        *text += &format!(
            "export type {name} = typeof(setmetatable({{}} :: {{}}, {{}} :: {{\n{INDENTATION}{},\n",
            self.brand_in(of, host)
        );
        // The loop of the library only, so no other module can give the type one.
        if let Some(field) = functions.and_then(|functions| entries_field(name, functions, printer))
        {
            *text += &format!("{INDENTATION}{field},\n");
        }
        let mut has_methods = false;
        if let Some(functions) = functions {
            let methods = methods_in(functions, of);
            if !methods.is_empty() {
                *text += &format!("{INDENTATION}__index: ");
                let entry = functions.with_functions(&methods);
                let place = format!("{} {name}", places::METHODS);
                entry.write_table(text, INDENTATION, held_on, printer, Some(&place));
                *text += ",\n";
                has_methods = true;
            }
        }
        if !has_methods {
            places::write(text, &format!("{} {name}", places::NO_METHODS));
        }
        *text += "}))\n\n";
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
        host: Host,
    ) {
        let name = &printer.names[of];
        let parameters: Vec<_> = of
            .parameters
            .iter()
            .map(|parameter| printer.parameter_name(parameter))
            .collect();
        *text += &format!(
            "export type {name}<{}> = typeof(setmetatable({{}} :: {{}}, {{}} :: {{\n",
            parameters.join(", ")
        );
        *text += &format!("{INDENTATION}{},\n", self.brand_in(of, host));
        for (in_rust, parameter) in of.parameters.iter().zip(&parameters) {
            // Otherwise the types for two choices would be the same without a method that has the parameter. The field has the
            // name of Rust, which is the same in the files of all crates.
            *text += &format!("{INDENTATION}[\"@{in_rust}\"]: {parameter},\n");
        }
        let itself = format!("{name}<{}>", parameters.join(", "));
        if let Some(field) = self.loop_field(of, &itself, functions, printer, host) {
            *text += &format!("{INDENTATION}{field},\n");
        }
        if !self.knows_all_methods_of(of, host) {
            *text += &format!("{INDENTATION}__index: any,\n");
        } else if let Some(functions) = functions {
            let methods = functions_with(functions, |binding| as_method(of, binding));
            *text += &format!("{INDENTATION}__index: ");
            let entry = functions.with_functions(&methods);
            entry.write_table(text, INDENTATION, held_on, printer, None);
            *text += ",\n";
        }
        *text += "}))\n\n";
    }

    /// What the checker takes for a loop over a value, whose type is `itself`.
    fn loop_field(
        &self,
        of: &HeldType,
        itself: &str,
        functions: Option<&Entry<'_>>,
        printer: &SignaturePrinter<'_>,
        host: Host,
    ) -> Option<String> {
        if !self.knows_all_methods_of(of, host) {
            return Some("__iter: any".to_owned());
        }
        entries_field(itself, functions?, printer)
    }

    /// What the checker takes for the methods of a value, behind another field.
    fn index_field(
        &self,
        of: &HeldType,
        has_functions: bool,
        printer: &SignaturePrinter<'_>,
    ) -> String {
        if !self.knows_all_methods_of(of, Host::Embedded) {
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

    /// Whether no other module can give the type more methods, as none can for an object of a native module. That of `std` also has the methods of the types that it passes on
    /// from `core` and `alloc`.
    fn knows_all_methods_of(&self, of: &HeldType, host: Host) -> bool {
        if let Host::Native { .. } = host {
            return true;
        }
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

/// Every type that the file has or uses, with its name there.
pub(crate) fn names_of_types(plan: &Plan) -> BTreeMap<&HeldType, String> {
    let (root, held_types) = plan.root_and_held_types();
    let printer = SignaturePrinter::new(&plan.crate_name, plan.needs(&root, &held_types));
    (*printer.names).clone()
}

/// The field for the loops of the table of a type, whose values are `itself`.
fn entries_field(
    itself: &str,
    table: &Entry<'_>,
    printer: &SignaturePrinter<'_>,
) -> Option<String> {
    let entries = table.loops.iter().map(|(_, entries)| {
        let mut entries = (*entries).clone();
        // Luau ends the loop at the first `nil`, and its checker takes that out for the script.
        entries.result.luau.make_first_optional();
        entries
    });
    let entries: Vec<_> = entries.collect();
    let entries = match &entries[..] {
        [] => return None,
        [entry] => printer.name_of(&entry.result.luau),
        several => printer.merged_result(several),
    };
    Some(format!("__iter: ({itself}) -> () -> {entries}"))
}

/// What makes this type another one than all that have the same functions. A script cannot read it there.
fn brand(identity: &str) -> String {
    format!("[\"@type\"]: \"{identity}\"")
}

/// The functions in the table of a type that take such a value first, so that a script can call them on it.
pub(crate) fn methods_in<'a>(table: &Entry<'a>, of: &HeldType) -> FunctionsByName<'a> {
    functions_with(table, |binding| {
        choices_of_method(of, binding).map(|_| binding.clone())
    })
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

/// For the table of the crate. The type itself has the full signature of its methods. With the type in each of them here too,
/// Luau's checker gives up on a type with many.
fn without_choices(of: &HeldType, binding: &Binding) -> Binding {
    let mut binding = binding.clone();
    if choices_of_method(of, &binding).is_some() {
        for one in binding.types_mut() {
            let depends_on_choice = |luau: &LuauType| {
                matches!(luau, LuauType::Chosen(_) | LuauType::Held(..))
                    && !luau.chosen().is_empty()
            };
            one.luau.forget(&depends_on_choice);
        }
    }
    binding
}

/// The same with the names that the type has for its parameters, if it is a method.
fn as_method(of: &HeldType, binding: &Binding) -> Option<Binding> {
    let choices = choices_of_method(of, binding)?;
    let of_function: Vec<_> = choices.iter().flat_map(LuauType::chosen).collect();
    let all_of_function: BTreeSet<_> = types_in_luau(binding).flat_map(LuauType::chosen).collect();
    let distinct: BTreeSet<_> = of_function.iter().collect();
    // As in `impl<T> Stock<T, T>`, whose methods are only there for some of the values.
    if distinct.len() != of.parameters.len() {
        return Some(binding.clone());
    }
    let mut method = binding.clone();
    for name in method.types_mut().flat_map(|of| of.luau.chosen_mut()) {
        if let Some(place) = of_function.iter().position(|other| other == name) {
            name.clone_from(&of.parameters[place]);
        } else if of.parameters.contains(name) {
            while of.parameters.contains(name) || all_of_function.contains(name.as_str()) {
                name.push('_');
            }
        }
    }
    Some(method)
}

/// The same binding with the names that `other` has for what a script chooses in the same place. Each system can have a function of its
/// own, and what is `T` in one of them can be `U` in the next. What no parameter of both says is `any`.
fn with_names_of(other: &Binding, binding: &Binding) -> Binding {
    let mut names: BTreeMap<&str, Option<&str>> = BTreeMap::new();
    for (one, other) in binding.parameters.iter().zip(&other.parameters) {
        let (one, other) = (&one.of.luau, &other.of.luau);
        if !one.has_shape_of(other) {
            continue;
        }
        for (name, other) in one.chosen().into_iter().zip(other.chosen()) {
            let known = names.entry(name).or_insert(Some(other));
            // Two of the other function are one in this.
            *known = known.filter(|known| *known == other);
        }
    }
    let new_name = |name: &str| names.get(name).copied().flatten();
    let mut renamed = binding.clone();
    for of in renamed.types_mut() {
        let is_unknown =
            |one: &LuauType| matches!(one, LuauType::Chosen(name) if new_name(name).is_none());
        of.luau.forget(&is_unknown);
        for name in of.luau.chosen_mut() {
            if let Some(new) = new_name(name) {
                *name = new.to_owned();
            }
        }
    }
    renamed
}

/// Luau's old checker only takes a type with other parameters once its declaration is complete. So those with parameters come first,
/// unless they need this one too.
fn add_after_needs<'a>(of: &'a HeldType, needs: &Needs<'a>, in_order: &mut Vec<&'a HeldType>) {
    if in_order.contains(&of) {
        return;
    }
    for &other in &needs[of] {
        if !other.parameters.is_empty() && !needs[other].contains(of) {
            add_after_needs(other, needs, in_order);
        }
    }
    in_order.push(of);
}

/// For each type all others that its declaration leads to, and the type itself.
type Needs<'a> = BTreeMap<&'a HeldType, BTreeSet<&'a HeldType>>;

/// Writes types and signatures.
struct SignaturePrinter<'a> {
    /// How the file calls the types of the values that scripts hold.
    names: Rc<BTreeMap<&'a HeldType, String>>,
    /// The names of all types that the file has or uses.
    taken: Rc<BTreeSet<String>>,
    needs: Rc<Needs<'a>>,
    /// The type that it declares, whose parameters are already there. If there is none, it writes a table of the crate.
    inside: Option<&'a HeldType>,
}

impl<'a> SignaturePrinter<'a> {
    fn new(crate_name: &str, needs: Needs<'a>) -> Self {
        let mut names = BTreeMap::new();
        let mut taken = BTreeSet::new();
        for &of in needs.keys() {
            let mut name = luau_type_name(&of.path, crate_name);
            while !taken.insert(name.clone()) {
                name.push('_');
            }
            names.insert(of, name);
        }
        let tables = names.values().map(|name| table_name(name));
        let others = types_at_start().chain(TYPES_OF_LUAU).map(str::to_owned);
        taken.extend(tables.chain(others));
        Self {
            names: Rc::new(names),
            taken: Rc::new(taken),
            needs: Rc::new(needs),
            inside: None,
        }
    }

    fn at(&self, inside: &'a HeldType) -> Self {
        Self {
            names: Rc::clone(&self.names),
            taken: Rc::clone(&self.taken),
            needs: Rc::clone(&self.needs),
            inside: Some(inside),
        }
    }

    /// The type parameters that a function brings, in front of its signature.
    fn type_parameters(&self, binding: &Binding) -> String {
        let mut names = Vec::new();
        for name in types_in_luau(binding).flat_map(LuauType::chosen) {
            if !names.contains(&name) && self.brings(name) {
                names.push(name);
            }
        }
        if names.is_empty() {
            return String::new();
        }
        let names = names.into_iter().map(|name| self.parameter_name(name));
        format!("<{}>", names.collect::<Vec<_>>().join(", "))
    }

    /// How the file calls a type parameter. Under the name of a type, Luau would read that type as the parameter. No two
    /// parameters get one name: of the free ones among `T`, `T_`, `T__` and so on, `T` gets the first, `T_` the second.
    fn parameter_name(&self, name: &str) -> String {
        let base = name.trim_end_matches('_');
        let all = (0..).map(|count| format!("{base}{}", "_".repeat(count)));
        let mut free = all.filter(|one| !self.taken.contains(one));
        free.nth(name.len() - base.len())
            .expect("there is no end of names")
    }

    /// Whether a type parameter is one of the function, and not of the type whose method it is.
    fn brings(&self, name: &str) -> bool {
        self.inside
            .is_none_or(|of| of.parameters.iter().all(|there| there != name))
    }

    /// Whether this is in the declaration of a type that `of` leads back to, and is not `of` with the parameters of both.
    fn is_circular_with_others(&self, of: &HeldType, choices: &[LuauType]) -> bool {
        let Some(inside) = self.inside else {
            return false;
        };
        let own = of.parameters.iter().cloned().map(LuauType::Chosen);
        let is_same = own.eq(choices.iter().cloned())
            && of
                .parameters
                .iter()
                .all(|one| inside.parameters.contains(one));
        !is_same && self.needs[of].contains(inside)
    }

    /// That of the table with the functions of a type.
    fn table_name(&self, of: &HeldType) -> String {
        table_name(&self.names[of])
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
            // Luau's old solver refuses that.
            LuauType::Held(of, choices) if self.is_circular_with_others(of, choices) => "any",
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
            // For those of the type, its value says what they are. With this, one with `any` would not fit where another choice is needed.
            LuauType::Chosen(name) if self.brings(name) => {
                format!("{} & item", self.parameter_name(name))
            }
            LuauType::Optional(inside) if matches!(**inside, LuauType::Chosen(_)) => {
                let of = self.name_of_argument(inside);
                if of.contains(' ') {
                    format!("({of})?")
                } else {
                    format!("{of}?")
                }
            }
            _ => self.name_of(luau),
        }
    }

    /// Luau checks a script for all systems at once. So if they only differ in what a call gives, it gives one of
    /// several types, or `...any` if the number of results differs too. And if some take 64-bit integers where others take
    /// numbers, it takes what all of them do. For any other difference there are several signatures. Luau takes the first one that
    /// fits, so where several fit the same call, each gives what any of them does.
    fn signatures_by_kinds(&self, signatures: &[(&Binding, Systems)]) -> Vec<String> {
        let mut calls: Vec<(Vec<LuauType>, Vec<Binding>)> = Vec::new();
        for (binding, _) in signatures {
            let same = calls.iter_mut().find_map(|(kinds, bindings)| {
                let renamed = with_names_of(&bindings[0], binding);
                (kinds_of(&renamed) == *kinds).then_some((bindings, renamed))
            });
            match same {
                Some((bindings, renamed)) => bindings.push(renamed),
                None => calls.push((kinds_of(binding), vec![(*binding).clone()])),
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
                let renamed = with_same_calls.map(|other| {
                    let has_these_names = has_same_types(&bindings[0], other);
                    if has_these_names {
                        other.clone()
                    } else {
                        with_names_of(&bindings[0], other)
                    }
                });
                self.merged_signature(kinds, bindings, &renamed.collect::<Vec<_>>())
            })
            .collect()
    }

    /// One signature for all of these bindings. A parameter whose types differ gets its kind, and results that differ, also from those
    /// of `with_same_calls`, become a union. `bindings` is not empty, and each binding has one parameter for each of `kinds`.
    /// `with_same_calls` has all of `bindings` too.
    fn merged_signature(
        &self,
        kinds: &[LuauType],
        bindings: &[Binding],
        with_same_calls: &[Binding],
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
        format!(
            "{} -> {}",
            self.parameters(&merged),
            self.merged_result(with_same_calls)
        )
    }

    /// `bindings` is not empty, as in `merged_signature`.
    fn merged_result(&self, bindings: &[Binding]) -> String {
        let results = bindings.iter().map(|one| match &one.result.luau {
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
            self.parameters(binding),
            self.name_of(&binding.result.luau)
        )
    }

    /// The type parameters, if any, and then the parameters in parentheses.
    fn parameters(&self, binding: &Binding) -> String {
        let parameters = binding.parameters.iter();
        let parameters = parameters.map(|parameter| self.parameter(parameter));
        let of_types = self.type_parameters(binding);
        format!("{of_types}({})", parameters.collect::<Vec<_>>().join(", "))
    }

    fn parameter(&self, parameter: &Parameter) -> String {
        let of = self.name_of_argument(&parameter.of.luau);
        match &parameter.name {
            Some(name) if is_luau_name(name) => format!("{name}: {of}"),
            _ => of,
        }
    }
}

fn table_name(type_name: &str) -> String {
    format!("{type_name}{FUNCTIONS_SUFFIX}")
}

/// Those that `types.luau` declares.
fn types_at_start() -> impl Iterator<Item = &'static str> {
    START.lines().filter_map(|line| {
        let declared = line.strip_prefix("export ").unwrap_or(line);
        declared.strip_prefix("type ")?.split([' ', '<']).next()
    })
}

fn kinds_of(binding: &Binding) -> Vec<LuauType> {
    let parameters = binding.parameters.iter();
    parameters
        .map(|parameter| kind(&parameter.of.luau))
        .collect()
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
    // Luau's own types and keywords have no capital letter, and neither have `u64` and `i64`.
    let can_clash_with_luau = !name.contains(|one: char| one.is_ascii_uppercase());
    if can_clash_with_luau || name.ends_with(FUNCTIONS_SUFFIX) {
        name.push('_');
    }
    name
}

impl<'a> Entry<'a> {
    /// Those in the loops of the table, and in its functions for which `is_there` holds.
    fn add_held_types(
        &self,
        all: &mut BTreeSet<&'a HeldType>,
        is_there: &impl Fn(&Binding) -> bool,
    ) {
        for (_, entries) in &self.loops {
            all.extend(entries.types().flat_map(|of| of.luau.held()));
        }
        for entry in self.members.values() {
            let bindings = entry.functions.iter().flat_map(|(_, bindings)| *bindings);
            for binding in bindings.filter(|binding| is_there(binding)) {
                all.extend(binding.types().flat_map(|of| of.luau.held()));
            }
            entry.add_held_types(all, is_there);
        }
    }
}

impl Entry<'_> {
    /// `all` are the systems where a script has this table, or a value with its functions as methods. What is not there on each
    /// of them says so. `place` is what an author can add to it by, if they can.
    fn write_table(
        &self,
        text: &mut String,
        indentation: &str,
        all: &Systems,
        printer: &SignaturePrinter<'_>,
        place: Option<&str>,
    ) {
        *text += "{\n";
        if let Some(place) = place {
            places::write(text, place);
        }
        let deeper = format!("{indentation}{INDENTATION}");
        for (name, entry) in self.offered() {
            if place.is_some() {
                places::write(text, &format!("{} {name}", places::ENTRY));
            }
            // A value has methods only, and they have nothing inside.
            let inside = place.filter(|place| place.starts_with(places::TABLE));
            let inside = inside.map(|place| format!("{place} {name}"));
            entry.write(text, &deeper, name, all, printer, inside.as_deref());
        }
        if place.is_some() {
            places::write(text, places::END);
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
        place: Option<&str>,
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
            match &self.held_type {
                // Elsewhere it can be a module, or the table of a type that no function there takes or gives.
                Some((of, held_on))
                    if of.parameters.is_empty() && self.table_on.is_subset(held_on) =>
                {
                    *text += &printer.table_name(of);
                }
                Some((of, _)) if !of.parameters.is_empty() => {
                    let functions =
                        functions_with(self, |binding| Some(without_choices(of, binding)));
                    let table = self.with_functions(&functions);
                    table.write_table(text, indentation, &self.table_on, printer, place);
                }
                _ => self.write_table(text, indentation, &self.table_on, printer, place),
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
