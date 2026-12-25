//! Writes a binding: the Rust expression that `Vm::offer` takes.

use crate::plan::{Binding, CodeSource, Parameter, Type};

/// The bindings for one choice of types.
pub struct Alternatives {
    pub best: Binding,
    /// If rustc refuses the best one.
    pub otherwise: Option<Binding>,
}

/// A call whose types `luau-vm` takes and gives.
pub struct Fitting<'a> {
    pub path: &'a str,
    pub parameters: Vec<Parameter>,
    pub result: Type,
    pub result_in_source: Returns,
    /// The name of the error's type as a code, if the function can fail.
    pub code: Option<String>,
    /// Whether its caller chooses types.
    pub is_generic: bool,
    pub is_async: bool,
}

pub enum Returns {
    Never,
    /// It can be a `&'static str`, but `luau-vm` only takes a text that was an argument.
    Text,
    /// Another type, as Rust source finds it everywhere.
    Other(String),
}

impl Fitting<'_> {
    /// `luau-vm` takes most functions as they are. The others need a closure around the call.
    pub fn bindings(&self) -> Alternatives {
        let names: Vec<_> = (0..self.parameters.len())
            .map(|place| format!("a{place}"))
            .collect();
        let typed = names
            .iter()
            .zip(&self.parameters)
            .map(|(name, parameter)| format!("{name}: {}", parameter.of.rust));
        let typed = typed.collect::<Vec<_>>().join(", ");
        let call = format!("::{}({})", self.path, names.join(", "));
        let (parameters, call) = if self.is_async {
            (format!("async |{typed}|"), format!("{call}.await"))
        } else {
            (format!("|{typed}|"), call)
        };
        match &self.code {
            Some(code) => self.for_fallible_result(&parameters, &call, code),
            None => self.for_plain_result(&parameters, &call),
        }
    }

    fn for_plain_result(&self, parameters: &str, call: &str) -> Alternatives {
        let closure = match &self.result_in_source {
            Returns::Never => format!("{parameters} -> () {{ {call} }}"),
            Returns::Text => format!("{parameters} ::std::borrow::ToOwned::to_owned({call})"),
            Returns::Other(result) => format!("{parameters} -> {result} {{ {call} }}"),
        };
        let closure = self.binding(None, closure);
        if self.is_generic {
            return Alternatives {
                best: closure,
                otherwise: None,
            };
        }
        Alternatives {
            best: self.binding(None, format!("::{}", self.path)),
            otherwise: Some(closure),
        }
    }

    /// Only some errors have a `kind()` that a binding can call and print. The binding names `Result`, so that
    /// rustc refuses it if the path leads to something else, such as a variant that hides the function.
    fn for_fallible_result(&self, parameters: &str, call: &str, code: &str) -> Alternatives {
        let with_value = |of_value: &str| format!("::std::result::Result::map({call}, {of_value})");
        let call = match self.result_in_source {
            Returns::Never => with_value("|never| -> () { never }"),
            Returns::Text => with_value("::std::borrow::ToOwned::to_owned"),
            Returns::Other(_) => call.to_owned(),
        };
        let [by_kind, by_type] = [
            format!(
                "|mut error| ::luau_vm::Coded::of_kind(::std::string::ToString::to_string(&error), &error.kind(), {code:?})"
            ),
            format!("|error| ::luau_vm::Coded::new(&error, {code:?})"),
        ]
        .map(|coded| format!("{parameters} ::std::result::Result::map_err({call}, {coded})"));
        let kind = CodeSource::Kind {
            otherwise: code.to_owned(),
        };
        Alternatives {
            best: self.binding(Some(kind), by_kind),
            otherwise: Some(self.binding(Some(CodeSource::Fixed(code.to_owned())), by_type)),
        }
    }

    fn binding(&self, error: Option<CodeSource>, source: String) -> Binding {
        Binding {
            parameters: self.parameters.clone(),
            result: self.result.clone(),
            error,
            is_async: self.is_async,
            source,
        }
    }
}
