//! Prints the offered functions of a plan as Luau types, for Luau's checker and editors.

use crate::{
    plan::{Binding, CodeSource, LuauType, Parameter, Plan, is_luau_name},
    systems::restriction,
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
            let restriction = restriction(&place.offered_on, &self.table_on);
            place.write(text, &deeper, name, restriction);
        }
        *text += &format!("{indentation}}}");
    }

    fn write(&self, text: &mut String, indentation: &str, name: &str, restriction: Option<String>) {
        let signatures = self.signatures();
        let own = self.documentation.trim_end().to_owned();
        let restriction =
            restriction.map_or(String::new(), |on| format!("Scripts only get it {on}."));
        let errors = about_errors(&signatures).trim_end().to_owned();
        let paragraphs = [own, errors, restriction];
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
        let mut signatures: Vec<_> = signatures.into_iter().map(signature).collect();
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

    /// One binding for each signature that any system has.
    fn signatures(&self) -> Vec<&Binding> {
        let mut signatures: Vec<&Binding> = Vec::new();
        for binding in self.functions.iter().flat_map(|(_, bindings)| *bindings) {
            let is_same = |other: &&Binding| {
                let types = |binding: &Binding| {
                    let parameters = binding.parameters.iter();
                    let parameters = parameters.map(|parameter| parameter.of.luau);
                    (parameters.collect::<Vec<_>>(), binding.result.luau)
                };
                types(other) == types(binding) && other.error == binding.error
            };
            if !signatures.iter().any(is_same) {
                signatures.push(binding);
            }
        }
        signatures
    }
}

/// Luau ends a comment at a carriage return or a zero too, and what follows would be source.
fn write_documentation(text: &mut String, indentation: &str, documentation: &str) {
    for line in documentation.lines() {
        let line = line.replace(['\r', '\0'], " ");
        *text += format!("{indentation}--- {line}").trim_end();
        text.push('\n');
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
        LuauType::Number | LuauType::Text => of.to_owned(),
        // `luau-vm` only gives it, and takes no argument of this type.
        LuauType::Nothing => of.to_owned(),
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
        LuauType::Text => "string",
        LuauType::U64 => "u64",
        LuauType::I64 => "i64",
    }
}
