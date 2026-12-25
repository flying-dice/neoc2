//! Prints the offered functions of a plan as Luau types, for Luau's checker and editors.

use crate::{
    plan::{Binding, CodeSource, LuauType, Parameter, Plan, is_luau_name},
    systems::{Systems, restriction},
    tree::Place,
};

/// The start of every file: the types that `luau-vm` adds to Luau's own.
const START: &str = include_str!("types.luau");
const INDENTATION: &str = "    ";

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

impl Place<'_> {
    fn write_table(&self, text: &mut String, indentation: &str) {
        *text += "{\n";
        let deeper = format!("{indentation}{INDENTATION}");
        for (name, place) in self.offered() {
            place.write(text, &deeper, name, &self.table_on);
        }
        *text += &format!("{indentation}}}");
    }

    fn write(&self, text: &mut String, indentation: &str, name: &str, all: &Systems) {
        let signatures = self.signatures();
        let bindings: Vec<_> = signatures.iter().map(|(binding, _)| *binding).collect();
        let own = self.documentation.trim_end().to_owned();
        let errors = about_errors(&bindings).trim_end().to_owned();
        let paragraphs = [own, errors, self.about_systems(&signatures, all)];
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
        let mut signatures: Vec<_> = bindings.into_iter().map(signature).collect();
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

    /// One binding for each signature that any system has, with all systems that have it.
    fn signatures(&self) -> Vec<(&Binding, Systems)> {
        let mut signatures: Vec<(&Binding, Systems)> = Vec::new();
        let all = self.functions.iter();
        let all =
            all.flat_map(|(systems, bindings)| bindings.iter().map(move |one| (*systems, one)));
        for (systems, binding) in all {
            let is_same = |other: &Binding| {
                let types = |binding: &Binding| {
                    let parameters = binding.parameters.iter();
                    let parameters = parameters.map(|parameter| parameter.of.luau);
                    (parameters.collect::<Vec<_>>(), binding.result.luau)
                };
                types(other) == types(binding) && other.error == binding.error
            };
            match signatures.iter_mut().find(|(other, _)| is_same(other)) {
                Some((_, already)) => already.extend(systems.iter().cloned()),
                None => signatures.push((binding, systems.clone())),
            }
        }
        signatures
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

/// Luau's types have no word for errors. Each choice of types can have an error of its own, or none.
fn about_errors(bindings: &[&Binding]) -> String {
    let [first, others @ ..] = bindings else {
        return String::new();
    };
    if others.iter().all(|other| other.error == first.error) {
        let error = first.error.as_ref().map(about_error);
        return error.map_or(String::new(), |about| format!("If it fails, {about}"));
    }
    let failing = bindings.iter().filter_map(|binding| {
        let about = about_error(binding.error.as_ref()?);
        Some(format!("If `{}` fails, {about}\n", signature(binding)))
    });
    failing.collect()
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
    let parameters = binding.parameters.iter().map(parameter);
    let parameters = parameters.collect::<Vec<_>>().join(", ");
    format!("({parameters}) -> {}", name_of(binding.result.luau))
}

fn parameter(parameter: &Parameter) -> String {
    let of = name_of(parameter.of.luau);
    let of = match parameter.of.luau {
        // `luau-vm` takes whole numbers here too.
        LuauType::U64 | LuauType::I64 => format!("number | {of}"),
        // `luau-vm` only gives the last two, and takes no argument of such a type.
        LuauType::Number
        | LuauType::Boolean
        | LuauType::Text
        | LuauType::Nothing
        | LuauType::Texts => of.to_owned(),
    };
    match &parameter.name {
        Some(name) if is_luau_name(name) => format!("{name}: {of}"),
        _ => of,
    }
}

fn name_of(luau: LuauType) -> &'static str {
    match luau {
        LuauType::Nothing => "()",
        LuauType::Number => "number",
        LuauType::Boolean => "boolean",
        LuauType::Text => "string",
        LuauType::Texts => "{string}",
        LuauType::U64 => "u64",
        LuauType::I64 => "i64",
    }
}
