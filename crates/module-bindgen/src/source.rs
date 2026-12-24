//! Writes a binding: the Rust expression that `Vm::offer` takes.

use crate::plan::{Binding, ErrorCode};

/// The bindings for one choice of types. The first one that rustc accepts is the one to use.
pub type Alternatives = Vec<Binding>;

/// A call whose types `luau-vm` takes and gives.
pub struct Fitting<'a> {
    pub path: &'a str,
    pub parameters: Vec<String>,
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
    Other,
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
            Some(code) => self.that_fail(&typed, &call, code),
            None => self.that_succeed(&typed, &call),
        }
    }

    fn that_succeed(&self, typed: &str, call: &str) -> Alternatives {
        let closure = match self.returns {
            Returns::Never => format!("|{typed}| -> () {{ {call} }}"),
            Returns::Text => format!("|{typed}| {call}.to_owned()"),
            Returns::Other => format!("|{typed}| {call}"),
        };
        let itself = (!self.is_generic).then(|| format!("::{}", self.path));
        let sources = itself.into_iter().chain([closure]);
        sources.map(|source| self.binding(None, source)).collect()
    }

    /// Only some errors have a `kind()` that a binding can call and print.
    fn that_fail(&self, typed: &str, call: &str, code: &str) -> Alternatives {
        let value = match self.returns {
            Returns::Never => ".map(|never| -> () { never })",
            Returns::Text => ".map(str::to_owned)",
            Returns::Other => "",
        };
        let by_kind = format!(
            "|{typed}| {call}{value}.map_err(|mut error| Coded::of_kind(error.to_string(), &error.kind(), {code:?}))"
        );
        let by_type =
            format!("|{typed}| {call}{value}.map_err(|error| Coded::new(&error, {code:?}))");
        vec![
            self.binding(
                Some(ErrorCode::Kind {
                    otherwise: code.to_owned(),
                }),
                by_kind,
            ),
            self.binding(Some(ErrorCode::Fixed(code.to_owned())), by_type),
        ]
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
