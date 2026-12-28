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
    /// What the function needs memory for, if Rust would end the program without it.
    pub room: Option<Room>,
    pub parameters: Vec<(Parameter, Passed)>,
    pub result: Type,
    pub result_in_source: Returns,
    /// The name of the error's type as a code, if the function can fail.
    pub code: Option<String>,
    /// Whether its caller chooses types.
    pub is_generic: bool,
    pub is_async: bool,
}

/// What a function needs memory for. The binding asks for it before the call, so that a script gets an error without it.
pub enum Room {
    /// For parts of a small size, such as what an `Rc` or the next values of a channel are in.
    Parts,
    /// For one more value in the container that is the first argument.
    One,
    /// For what is in the container at this place of the arguments, too.
    Append(usize),
    /// For a new container with its values, or with those from the place on that this argument has.
    Split(Option<usize>),
    /// For the same values in less memory: as much as this argument says, or as they need.
    Shrink(Option<usize>),
}

impl Room {
    /// The statement in front of the call.
    fn check(&self) -> String {
        let number =
            |place: Option<usize>| place.map_or("0".to_owned(), |place| format!("a{place}"));
        match *self {
            Self::Parts => "::luau_vm::room_for_parts();".to_owned(),
            Self::One => "::luau_vm::room_for_one(a0);".to_owned(),
            Self::Append(place) => format!("::luau_vm::room_to_append(a0, a{place});"),
            Self::Split(at) => format!("::luau_vm::room_to_split(a0, {});", number(at)),
            Self::Shrink(to) => format!("::luau_vm::room_to_shrink(a0, {});", number(to)),
        }
    }
}

/// How the binding gets an argument for the function.
pub enum Passed {
    /// `luau-vm` gives this type, as Rust source finds it everywhere.
    AsItIs(String),
    /// Rust copies this type, so the script keeps its value.
    Copied(String),
    /// The function has the value of this type for itself.
    Taken(String),
    /// What the script chooses, as an `Item`, or an `Option` of that. If the function orders or hashes it, it comes as a `Key`, which
    /// has an `Item` that is no NaN. To ask whether two are equal, no `Key` is needed: NaN is equal to itself there.
    Chosen {
        needs_key: bool,
        is_borrowed: bool,
        is_optional: bool,
    },
}

impl Passed {
    /// The type of the parameter that the closure has for it.
    fn parameter_type(&self) -> String {
        match self {
            Self::AsItIs(of) => of.clone(),
            Self::Copied(of) => format!("&{of}"),
            Self::Taken(of) => format!("::luau_vm::Object<{of}>"),
            Self::Chosen {
                needs_key,
                is_optional,
                ..
            } => {
                let of = if *needs_key { "Key" } else { "Item" };
                if *is_optional {
                    format!("::std::option::Option<::luau_vm::{of}>")
                } else {
                    format!("::luau_vm::{of}")
                }
            }
        }
    }

    /// What it passes on, if the parameter has this name.
    fn argument(&self, name: &str) -> String {
        match self {
            Self::AsItIs(_) => name.to_owned(),
            Self::Copied(_) => format!("*{name}"),
            Self::Taken(_) => format!("{name}.into_inner()"),
            Self::Chosen {
                needs_key,
                is_borrowed,
                is_optional,
            } => match (is_optional, is_borrowed, needs_key) {
                (false, false, false) => name.to_owned(),
                (false, false, true) => format!("{name}.0"),
                (false, true, false) => format!("&{name}"),
                (false, true, true) => format!("&{name}.0"),
                (true, false, false) => name.to_owned(),
                (true, false, true) => format!("::std::option::Option::map({name}, |key| key.0)"),
                (true, true, false) => format!("::std::option::Option::as_ref(&{name})"),
                (true, true, true) => format!(
                    "::std::option::Option::map(::std::option::Option::as_ref(&{name}), |key| &key.0)"
                ),
            },
        }
    }
}

pub enum Returns {
    Never,
    /// It can be a `&'static str`, but `luau-vm` only takes a text that was an argument.
    Text,
    /// A value of this type, which the script holds from now on. The binding names the type, since nothing else in the call has to
    /// say what its parameters are.
    Object(String),
    /// A `&Item`, of which the script gets a copy.
    BorrowedItem,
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
            Self::Never | Self::Text | Self::Object(_) | Self::BorrowedItem | Self::AsItIs(_) => {
                false
            }
        }
    }

    /// The type, if `luau-vm` takes it as the function gives it.
    pub fn as_it_is(&self) -> Option<String> {
        match self {
            Self::AsItIs(of) => Some(of.clone()),
            Self::Never | Self::Text | Self::Object(_) | Self::BorrowedItem => None,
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
            Self::Object(_) => true,
            Self::Never | Self::Text | Self::BorrowedItem | Self::AsItIs(_) => false,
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
            Self::Never | Self::Text | Self::Object(_) | Self::BorrowedItem | Self::AsItIs(_) => {
                format!("{}({value})", self.converter())
            }
        }
    }

    /// The same as a function.
    fn converter(&self) -> String {
        match self {
            Self::Never => "|never| -> () { never }".to_owned(),
            Self::Text => "::luau_vm::copied".to_owned(),
            Self::Object(of) => format!("::luau_vm::Object::<{of}>::new"),
            Self::BorrowedItem => "::std::clone::Clone::clone".to_owned(),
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
        let mut call = format!("::{}({})", self.path, passed.join(", "));
        let mut parameters = format!("|{typed}|");
        if self.is_async {
            call += ".await";
            parameters.insert_str(0, "async ");
        }
        if let Some(room) = &self.room {
            call = format!("{{ {} {call} }}", room.check());
        }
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
