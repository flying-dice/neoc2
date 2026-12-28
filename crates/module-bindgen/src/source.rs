//! Writes a binding: the Rust expression that `Vm::offer` takes.

use rustc_hir::def_id::DefPathHash;

use crate::plan::{Binding, CodeSource, Parameter, Type};

/// The bindings for one choice of types.
pub struct Alternatives {
    /// What the path in the bindings must lead to.
    pub function: DefPathHash,
    pub best: Binding,
    /// If rustc refuses the best one.
    pub otherwise: Option<Binding>,
}

/// A call whose types `luau-vm` takes and gives.
pub struct Fitting<'a> {
    pub function: DefPathHash,
    pub path: &'a str,
    pub parameters: Vec<(Parameter, Passed)>,
    pub result: Type,
    pub result_in_source: Returns,
    /// The name of the error's type as a code, if the function can fail.
    pub code: Option<String>,
    /// Whether its caller chooses types.
    pub is_generic: bool,
    pub is_async: bool,
}

/// How the binding gets an argument for the function.
pub enum Passed {
    /// `luau-vm` gives this type, as Rust source finds it everywhere.
    AsItIs(String),
    /// Rust copies this type, so the script keeps its value.
    Copied(String),
    /// The function has the value of this type for itself.
    Taken(String),
}

impl Passed {
    /// The type of the parameter that the closure has for it.
    fn parameter_type(&self) -> String {
        match self {
            Self::AsItIs(of) => of.clone(),
            Self::Copied(of) => format!("&{of}"),
            Self::Taken(of) => format!("::luau_vm::Object<{of}>"),
        }
    }

    /// What it passes on, if the parameter has this name.
    fn argument(&self, name: &str) -> String {
        match self {
            Self::AsItIs(_) => name.to_owned(),
            Self::Copied(_) => format!("*{name}"),
            Self::Taken(_) => format!("{name}.into_inner()"),
        }
    }
}

pub enum Returns {
    Never,
    /// It can be a `&'static str`, but `luau-vm` only takes a text that was an argument.
    Text,
    /// A value that the script holds from now on.
    Object,
    /// An `Option`.
    Optional(Box<Self>),
    Pair(Box<[Self; 2]>),
    /// Another type, as Rust source finds it everywhere.
    AsItIs(String),
}

impl Returns {
    /// Whether a call can give fewer results than there are types: for a `None`, `luau-vm` gives one `nil`, whatever is inside.
    pub fn can_be_shorter(&self) -> bool {
        match self {
            Self::Optional(inside) => matches!(**inside, Self::Pair(_)),
            // The first part never can: `Call::given` refuses such a pair.
            Self::Pair(both) => both[1].can_be_shorter(),
            Self::Never | Self::Text | Self::Object | Self::AsItIs(_) => false,
        }
    }

    /// The type, if `luau-vm` takes it as the function gives it.
    pub fn as_it_is(&self) -> Option<String> {
        match self {
            Self::AsItIs(of) => Some(of.clone()),
            Self::Never | Self::Text | Self::Object => None,
            Self::Optional(inside) => {
                Some(format!("::std::option::Option<{}>", inside.as_it_is()?))
            }
            Self::Pair(both) => {
                let [one, other] = &**both;
                Some(format!("({}, {})", one.as_it_is()?, other.as_it_is()?))
            }
        }
    }

    fn has_object(&self) -> bool {
        match self {
            Self::Object => true,
            Self::Never | Self::Text | Self::AsItIs(_) => false,
            Self::Optional(inside) => inside.has_object(),
            Self::Pair(both) => both.iter().any(Self::has_object),
        }
    }

    /// What makes the value of an expression one for `luau-vm`. [`Self::Never`] is only a whole result, for which
    /// `for_plain_result` does not come here.
    fn converted(&self, value: &str) -> String {
        match self {
            _ if self.as_it_is().is_some() => value.to_owned(),
            Self::Optional(inside) => {
                let converter = inside.converter();
                format!("::std::option::Option::map({value}, {converter})")
            }
            Self::Pair(both) => {
                let [one, other] = &**both;
                let (one, other) = (one.converted("one"), other.converted("other"));
                format!("{{ let (one, other) = {value}; ({one}, {other}) }}")
            }
            Self::Never | Self::Text | Self::Object | Self::AsItIs(_) => {
                format!("{}({value})", self.converter())
            }
        }
    }

    /// The same as a function.
    fn converter(&self) -> String {
        match self {
            Self::Never => "|never| -> () { never }".to_owned(),
            Self::Text => "::luau_vm::copied".to_owned(),
            Self::Object => "::luau_vm::Object::new".to_owned(),
            Self::Optional(_) | Self::Pair(_) | Self::AsItIs(_) => {
                format!("|result| {}", self.converted("result"))
            }
        }
    }
}

impl Fitting<'_> {
    /// `luau-vm` takes most functions as they are. The others need a closure around the call.
    pub fn bindings(&self) -> Alternatives {
        let named = (0..).map(|place| format!("a{place}")).zip(&self.parameters);
        let (typed, passed): (Vec<_>, Vec<_>) = named
            .map(|(name, (_, passed))| {
                let typed = format!("{name}: {}", passed.parameter_type());
                (typed, passed.argument(&name))
            })
            .unzip();
        let typed = typed.join(", ");
        let call = format!("::{}({})", self.path, passed.join(", "));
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
        let returns = &self.result_in_source;
        let closure = if let Some(result) = returns.as_it_is() {
            format!("{parameters} -> {result} {{ {call} }}")
        } else if let Returns::Never = returns {
            format!("{parameters} -> () {{ {call} }}")
        } else {
            format!("{parameters} {}", returns.converted(call))
        };
        let mut passed = self.parameters.iter().map(|(_, passed)| passed);
        let needs_closure = self.is_generic
            || self.result_in_source.has_object()
            || passed.any(|passed| !matches!(passed, Passed::AsItIs(_)));
        let closure = self.binding(None, closure);
        if needs_closure {
            return Alternatives {
                function: self.function,
                best: closure,
                otherwise: None,
            };
        }
        Alternatives {
            function: self.function,
            best: self.binding(None, format!("::{}", self.path)),
            otherwise: Some(closure),
        }
    }

    /// Only some errors have a `kind()` that a binding can call and print. The binding names `Result`, so that
    /// rustc refuses it if the path leads to something else, such as a variant that hides the function.
    fn for_fallible_result(&self, parameters: &str, call: &str, code: &str) -> Alternatives {
        let returns = &self.result_in_source;
        let call = if returns.as_it_is().is_some() {
            call.to_owned()
        } else {
            format!(
                "::std::result::Result::map({call}, {})",
                returns.converter()
            )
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
            function: self.function,
            best: self.binding(Some(kind), by_kind),
            otherwise: Some(self.binding(Some(CodeSource::Fixed(code.to_owned())), by_type)),
        }
    }

    fn binding(&self, error: Option<CodeSource>, source: String) -> Binding {
        let parameters = self.parameters.iter().map(|(parameter, _)| parameter);
        Binding {
            parameters: parameters.cloned().collect(),
            result: self.result.clone(),
            error,
            is_async: self.is_async,
            source,
        }
    }
}
