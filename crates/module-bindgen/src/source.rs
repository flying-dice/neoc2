//! Writes a binding: the Rust expression that `Vm::offer` takes.

use crate::plan::{Binding, ErrorCode};

/// The bindings for one choice of types.
pub struct Alternatives {
    pub best: Binding,
    /// If rustc refuses the best one.
    pub otherwise: Option<Binding>,
}

/// A call whose types `luau-vm` takes and gives.
pub struct Fitting<'a> {
    pub path: &'a str,
    pub parameters: Vec<String>,
    /// As people read it, with short names. Rust source needs `returns`.
    pub result: String,
    pub returns: Returns,
    /// The name of the error's type as a code, if the function can fail.
    pub code: Option<String>,
    /// Whether its caller chooses types.
    pub is_generic: bool,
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
            .map(|(name, of)| format!("{name}: {of}"));
        let typed = typed.collect::<Vec<_>>().join(", ");
        let call = format!("::{}({})", self.path, names.join(", "));
        match &self.code {
            Some(code) => self.that_can_fail(&typed, &call, code),
            None => self.that_cannot_fail(&typed, &call),
        }
    }

    fn that_cannot_fail(&self, typed: &str, call: &str) -> Alternatives {
        let closure = match &self.returns {
            Returns::Never => format!("|{typed}| -> () {{ {call} }}"),
            Returns::Text => format!("|{typed}| {call}.to_owned()"),
            Returns::Other(result) => format!("|{typed}| -> {result} {{ {call} }}"),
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

    /// Only some errors have a `kind()` that a binding can call and print.
    fn that_can_fail(&self, typed: &str, call: &str, code: &str) -> Alternatives {
        let value = match self.returns {
            Returns::Never => ".map(|never| -> () { never })",
            Returns::Text => ".map(::std::borrow::ToOwned::to_owned)",
            Returns::Other(_) => "",
        };
        let [by_kind, by_type] = [
            format!(
                "|mut error| ::luau_vm::Coded::of_kind(::std::string::ToString::to_string(&error), &error.kind(), {code:?})"
            ),
            format!("|error| ::luau_vm::Coded::new(&error, {code:?})"),
        ]
        .map(|coded| format!("|{typed}| {call}{value}.map_err({coded})"));
        let kind = ErrorCode::Kind {
            otherwise: code.to_owned(),
        };
        Alternatives {
            best: self.binding(Some(kind), by_kind),
            otherwise: Some(self.binding(Some(ErrorCode::Fixed(code.to_owned())), by_type)),
        }
    }

    fn binding(&self, error: Option<ErrorCode>, source: String) -> Binding {
        Binding {
            parameters: self.parameters.clone(),
            result: self.result.clone(),
            error,
            source,
        }
    }
}
