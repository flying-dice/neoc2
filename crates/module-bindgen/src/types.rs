//! Prints the offered functions of a plan as Luau types, for Luau's checker and editors.

use crate::{
    plan::{Binding, CodeSource, LuauType, Parameter, Plan, is_luau_name},
    systems::{Systems, restriction},
    tree::{Entry, INDENTATION},
};

/// The start of every file: the types that `luau-vm` adds to Luau's own.
const START: &str = include_str!("types.luau");

impl Plan {
    /// A file for the checker only: a script that runs gets the module itself under the same name.
    pub fn luau_types(&self) -> String {
        let root = self.root();
        let mut text = START.to_owned();
        write_documentation(&mut text, "", root.documentation);
        text += "return (nil :: any) :: ";
        root.write_table(&mut text, "");
        text + "\n"
    }
}

impl Entry<'_> {
    fn write_table(&self, text: &mut String, indentation: &str) {
        *text += "{\n";
        let deeper = format!("{indentation}{INDENTATION}");
        for (name, entry) in self.offered() {
            entry.write(text, &deeper, name, &self.table_on);
        }
        *text += &format!("{indentation}}}");
    }

    fn write(&self, text: &mut String, indentation: &str, name: &str, all: &Systems) {
        let signatures = self.signatures();
        let paragraphs = [
            self.documentation.trim_end().to_owned(),
            self.about_errors(&signatures, all),
            self.about_systems(&signatures, all),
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
        let mut signatures = signatures_by_kinds(&signatures);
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
            self.write_table(text, indentation);
        }
        *text += ",\n";
    }

    /// Luau's types are the same on all systems, so words say what only some of them have.
    fn about_systems(&self, signatures: &[(&Binding, Systems)], all: &Systems) -> String {
        let whole =
            restriction(&self.offered_on, all).map(|on| format!("Scripts only get it {on}."));
        let differs = |systems: &Systems| !systems.is_empty() && *systems != self.offered_on;
        let calls = signatures
            .iter()
            .filter(|(_, systems)| differs(systems))
            .filter_map(|(binding, systems)| {
                let on = restriction(systems, all)?;
                Some(format!("`{}` is only there {on}.", signature(binding)))
            });
        let table = Some(&self.table_on).filter(|systems| differs(systems));
        let table = table.and_then(|systems| restriction(systems, all));
        let table = table.map(|on| format!("It is only a table {on}."));
        let sentences = whole.into_iter().chain(calls).chain(table);
        sentences.collect::<Vec<_>>().join("\n")
    }

    /// Luau's types have no word for errors. Each choice of types can have an error of its own, or none, and so can
    /// each system.
    fn about_errors(&self, signatures: &[(&Binding, Systems)], all: &Systems) -> String {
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
            Some(format!("If `{}` fails{on}, {about}", signature(binding)))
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
    types_of(one).eq(types_of(other))
}

fn types_of(binding: &Binding) -> impl Iterator<Item = &LuauType> {
    let all = binding.parameters.iter().map(|parameter| &parameter.of);
    all.chain([&binding.result]).map(|of| &of.luau)
}

/// Luau checks a script for all systems at once. So if they only differ in what a call gives, it gives one of
/// several types, and if some take 64-bit integers where others take numbers, it takes what all of them do.
fn signatures_by_kinds(signatures: &[(&Binding, Systems)]) -> Vec<String> {
    let kind = |parameter: &Parameter| match required(&parameter.of.luau) {
        LuauType::U64 | LuauType::I64 => LuauType::Number,
        other => other.clone(),
    };
    let kinds = |binding: &Binding| binding.parameters.iter().map(kind).collect::<Vec<_>>();
    let mut calls: Vec<(Vec<LuauType>, Vec<&Binding>)> = Vec::new();
    for (binding, _) in signatures {
        let kinds = kinds(binding);
        match calls.iter_mut().find(|(others, _)| *others == kinds) {
            Some((_, bindings)) => bindings.push(binding),
            None => calls.push((kinds, vec![binding])),
        }
    }
    let systems: Systems = signatures.iter().flat_map(|(_, on)| on).cloned().collect();
    // Whether there is a signature on each system, not always the same, that takes a call without the parameter at this place, and
    // perhaps without all behind it.
    let every_system_can_do_without = |place: usize, has_those_behind: bool| {
        let can_do_without = |binding: &Binding| {
            let mut left_out = binding.parameters.iter().skip(place);
            if has_those_behind {
                left_out.next().is_none_or(is_optional)
            } else {
                left_out.all(is_optional)
            }
        };
        systems.iter().all(|system| {
            let mut there = signatures.iter().filter(|(_, on)| on.contains(system));
            there.any(|(binding, _)| can_do_without(binding))
        })
    };
    // On another system, a call can need more. The signature with the most parameters is always left.
    let calls = calls
        .iter()
        .filter(|(kinds, _)| every_system_can_do_without(kinds.len(), false));
    calls
        .map(|(kinds, bindings)| merged_signature(kinds, bindings, every_system_can_do_without))
        .collect()
}

/// One signature for all of these bindings. A parameter whose types differ gets its kind, and results that differ become a
/// union. There is at least one. `kinds` are those of the parameters, of which each has as many. A parameter is only
/// optional if every system can do without it.
fn merged_signature(
    kinds: &[LuauType],
    bindings: &[&Binding],
    every_system_can_do_without: impl Fn(usize, bool) -> bool,
) -> String {
    let mut merged = bindings[0].clone();
    let mut are_all_behind_optional = true;
    for (place, parameter) in merged.parameters.iter_mut().enumerate().rev() {
        let mut others = bindings.iter().map(|one| &one.parameters[place]);
        let first = required(&parameter.of.luau);
        let is_same = others
            .clone()
            .all(|other| required(&other.of.luau) == first);
        let of = if is_same { first } else { &kinds[place] }.clone();
        let can_be_left_out =
            others.all(is_optional) && every_system_can_do_without(place, !are_all_behind_optional);
        are_all_behind_optional &= can_be_left_out;
        parameter.of.luau = if can_be_left_out {
            LuauType::Optional(Box::new(of))
        } else {
            of
        };
    }
    let mut results = Vec::new();
    for binding in bindings {
        let result = match &binding.result.luau {
            // The only word for nothing beside another type.
            LuauType::Nothing => "nil".to_owned(),
            other => name_of(other),
        };
        if !results.contains(&result) {
            results.push(result);
        }
    }
    let has_several = |binding: &&Binding| matches!(binding.result.luau, LuauType::Several(_));
    match &results[..] {
        [_] => signature(&merged),
        // Luau has no type for a choice between several results and others.
        _ if bindings.iter().any(has_several) => format!("{} -> ...any", parameters(&merged)),
        _ => format!("{} -> ({})", parameters(&merged), results.join(" | ")),
    }
}

fn is_optional(parameter: &Parameter) -> bool {
    matches!(parameter.of.luau, LuauType::Optional(_))
}

/// The type without the choice to leave it out.
fn required(luau: &LuauType) -> &LuauType {
    match luau {
        LuauType::Optional(of) => required(of),
        other => other,
    }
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

fn signature(binding: &Binding) -> String {
    format!(
        "{} -> {}",
        parameters(binding),
        name_of(&binding.result.luau)
    )
}

fn parameters(binding: &Binding) -> String {
    let parameters = binding.parameters.iter().map(parameter);
    format!("({})", parameters.collect::<Vec<_>>().join(", "))
}

fn parameter(parameter: &Parameter) -> String {
    let of = name_of_argument(&parameter.of.luau);
    match &parameter.name {
        Some(name) if is_luau_name(name) => format!("{name}: {of}"),
        _ => of,
    }
}

fn name_of_argument(luau: &LuauType) -> String {
    match luau {
        // `luau-vm` takes whole numbers here too.
        LuauType::U64 | LuauType::I64 => format!("number | {}", name_of(luau)),
        LuauType::Optional(of) => match **of {
            LuauType::U64 | LuauType::I64 => format!("({})?", name_of_argument(of)),
            _ => format!("{}?", name_of_argument(of)),
        },
        // `luau-vm` only gives the last two, and takes no argument of such a type.
        LuauType::Number
        | LuauType::Boolean
        | LuauType::Text
        | LuauType::Texts
        | LuauType::Nothing
        | LuauType::Several(_) => name_of(luau),
    }
}

fn name_of(luau: &LuauType) -> String {
    let name = match luau {
        LuauType::Nothing => "()",
        LuauType::Number => "number",
        LuauType::Boolean => "boolean",
        LuauType::Text => "string",
        LuauType::Texts => "{string}",
        LuauType::U64 => "u64",
        LuauType::I64 => "i64",
        LuauType::Optional(of) => return format!("{}?", name_of(of)),
        LuauType::Several(of) => {
            let of = of.iter().map(name_of).collect::<Vec<_>>();
            return format!("({})", of.join(", "));
        }
    };
    name.to_owned()
}
