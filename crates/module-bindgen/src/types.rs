//! Prints the offered functions of a plan as Luau types, for Luau's checker and editors.

use std::collections::BTreeMap;

use crate::plan::{Answer, Binding, CodeSource, LuauType, Offer, Parameter, Plan, is_luau_name};

/// The start of every file: the types that `luau-vm` adds to Luau's own.
const START: &str = include_str!("types.luau");
const INDENTATION: &str = "    ";

/// What scripts find under a name: a function if there are bindings, and otherwise a table.
#[derive(Default)]
struct Place<'a> {
    documentation: &'a str,
    bindings: &'a [Binding],
    inside: BTreeMap<&'a str, Place<'a>>,
}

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

    /// The table of the crate.
    fn root(&self) -> Place<'_> {
        let mut root = Place::default();
        for item in &self.items {
            let Answer::Offered(offer) = &item.answer else {
                continue;
            };
            let mut place = &mut root;
            // The first name is the one of the crate.
            for name in item.names().skip(1) {
                place = place.inside.entry(name).or_default();
            }
            place.documentation = &item.documentation;
            if let Offer::Function(bindings) = offer {
                place.bindings = bindings;
            }
        }
        root
    }
}

impl Place<'_> {
    fn has_functions(&self) -> bool {
        !self.bindings.is_empty() || self.inside.values().any(Place::has_functions)
    }

    fn write_table(&self, text: &mut String, indentation: &str) {
        *text += "{\n";
        let deeper = format!("{indentation}{INDENTATION}");
        for (name, place) in &self.inside {
            // A module or a type in which nothing is for scripts is no table in the bindings either.
            if place.has_functions() {
                place.write(text, &deeper, name);
            }
        }
        *text += &format!("{indentation}}}");
    }

    fn write(&self, text: &mut String, indentation: &str, name: &str) {
        write_documentation(text, indentation, self.documentation);
        if let Some(error) = self
            .bindings
            .iter()
            .find_map(|binding| binding.error.as_ref())
        {
            if !self.documentation.is_empty() {
                write_documentation(text, indentation, "\n");
            }
            write_documentation(text, indentation, &about_error(error));
        }
        *text += indentation;
        if is_luau_name(name) {
            *text += name;
        } else {
            *text += &format!("[\"{name}\"]");
        }
        *text += ": ";
        match self.bindings {
            [] => self.write_table(text, indentation),
            [only] => *text += &signature(only),
            all => {
                let all = all
                    .iter()
                    .map(|binding| format!("({})", signature(binding)));
                *text += &all.collect::<Vec<_>>().join(" & ");
            }
        }
        *text += ",\n";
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

/// Luau's types have no word for errors.
fn about_error(error: &CodeSource) -> String {
    match error {
        CodeSource::Fixed(code) => format!("If it fails, the `code` of the error is `{code}`."),
        CodeSource::Kind { otherwise } => format!(
            "If it fails, the `code` of the error is the name of its kind, or else `{otherwise}`."
        ),
    }
}

fn signature(binding: &Binding) -> String {
    let parameters = binding.parameters.iter().map(parameter);
    let parameters = parameters.collect::<Vec<_>>().join(", ");
    let result = match binding.result.luau {
        LuauType::Nothing => "()",
        LuauType::Number => "number",
        LuauType::Text => "string",
        LuauType::U64 => "u64",
        LuauType::I64 => "i64",
    };
    format!("({parameters}) -> {result}")
}

fn parameter(parameter: &Parameter) -> String {
    let of = match parameter.of.luau {
        LuauType::Nothing => "nil",
        LuauType::Number => "number",
        LuauType::Text => "string",
        // `luau-vm` takes whole numbers here too.
        LuauType::U64 => "number | u64",
        LuauType::I64 => "number | i64",
    };
    match &parameter.name {
        Some(name) if is_luau_name(name) => format!("{name}: {of}"),
        _ => of.to_owned(),
    }
}
