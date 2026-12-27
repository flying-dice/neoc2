//! Writes a binding: the Rust expression that `Vm::offer` takes.

use std::collections::VecDeque;

use rustc_hir::def_id::DefPathHash;

use crate::plan::{Binding, CodeSource, LuauType, Parameter, Type};

/// The bindings for one choice of types.
pub struct Alternatives {
    /// What the path in the bindings must lead to.
    pub function: DefPathHash,
    pub best: Binding,
    /// What to try in this order if rustc refuses the best one.
    pub otherwise: VecDeque<Binding>,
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
}

/// The name of a type whose values scripts hold.
#[derive(Clone)]
pub struct HeldInSource {
    /// `_` leaves it to rustc.
    pub path: String,
    /// Whether the path can lead nowhere here, as for a private type, or for one of a crate that this crate only uses itself.
    pub can_be_wrong: bool,
}

impl HeldInSource {
    fn inferred_if_uncertain(&self) -> Self {
        let mut inferred = self.clone();
        if self.can_be_wrong {
            "_".clone_into(&mut inferred.path);
        }
        inferred
    }
}

/// How the binding gets an argument for the function.
#[derive(Clone)]
pub enum Passed {
    /// `luau-vm` gives this type, as Rust source finds it everywhere.
    AsItIs(String),
    /// A reference to a value of this type. The first part is `&` or `&mut `.
    Borrowed(&'static str, HeldInSource),
    /// Rust copies this type, so the script keeps its value.
    Copied(HeldInSource),
    /// The function has the value of this type for itself.
    Taken(HeldInSource),
    /// What the script chooses, as an `Item`, or an `Option` of that. If the function orders or hashes it, it comes as a `Key`, which
    /// has an `Item` that is no NaN. To ask whether two are equal, no `Key` is needed: NaN is equal to itself there.
    Chosen {
        needs_key: bool,
        is_borrowed: bool,
        is_optional: bool,
    },
}

impl Passed {
    fn inferred_if_uncertain(&self) -> Self {
        match self {
            Self::Borrowed(reference, of) => Self::Borrowed(reference, of.inferred_if_uncertain()),
            Self::Copied(of) => Self::Copied(of.inferred_if_uncertain()),
            Self::Taken(of) => Self::Taken(of.inferred_if_uncertain()),
            Self::AsItIs(_) | Self::Chosen { .. } => self.clone(),
        }
    }

    /// The type of the parameter that the closure has for it.
    fn parameter_type(&self) -> String {
        match self {
            Self::AsItIs(of) => of.clone(),
            Self::Borrowed(reference, of) => format!("{reference}{}", of.path),
            Self::Copied(of) => format!("&{}", of.path),
            Self::Taken(of) => format!("::luau_vm::Object<{}>", of.path),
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
            Self::AsItIs(_) | Self::Borrowed(..) => name.to_owned(),
            Self::Copied(_) => format!("*{name}"),
            Self::Taken(_) => format!("{name}.into_inner()"),
            Self::Chosen {
                needs_key,
                is_borrowed,
                is_optional,
            } => {
                let start = if *is_borrowed { "&" } else { "" };
                let end = if *needs_key { ".0" } else { "" };
                let inside = |name: &str| format!("{start}{name}{end}");
                match (is_optional, is_borrowed, needs_key) {
                    (false, _, _) => inside(name),
                    (true, false, false) => name.to_owned(),
                    (true, true, false) => format!("::std::option::Option::as_ref(&{name})"),
                    (true, false, true) => {
                        format!(
                            "::std::option::Option::map({name}, |key| {})",
                            inside("key")
                        )
                    }
                    (true, true, true) => format!(
                        "::std::option::Option::map(::std::option::Option::as_ref(&{name}), |key| {})",
                        inside("key")
                    ),
                }
            }
        }
    }
}

#[derive(Clone)]
pub enum Returns {
    Never,
    /// It can be a `&'static str`, but `luau-vm` only takes a text that was an argument.
    Text,
    /// A value of this type, which the script holds from now on. The binding names the type, since
    /// nothing else in the call has to say what its parameters are.
    Object(HeldInSource),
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
            Self::Never | Self::Text | Self::BorrowedItem | Self::Object(_) | Self::AsItIs(_) => {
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

    fn inferred_if_uncertain(&self) -> Self {
        match self {
            Self::Object(of) => Self::Object(of.inferred_if_uncertain()),
            Self::Optional(inside) => Self::Optional(Box::new(inside.inferred_if_uncertain())),
            Self::Pair(both) => {
                Self::Pair(Box::new(both.each_ref().map(Self::inferred_if_uncertain)))
            }
            Self::Never | Self::Text | Self::BorrowedItem | Self::AsItIs(_) => self.clone(),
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
            Self::Object(of) => format!("::luau_vm::Object::<{}>::new", of.path),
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
        let passed: Vec<_> = self.parameters.iter().map(|(_, one)| one.clone()).collect();
        let mut all = self.with_paths(&passed, &self.result_in_source);
        let passed: Vec<_> = passed.iter().map(Passed::inferred_if_uncertain).collect();
        let inferred = self.with_paths(&passed, &self.result_in_source.inferred_if_uncertain());
        if inferred[0].source != all[0].source {
            all.extend(inferred);
        }
        let mut all = VecDeque::from(all);
        Alternatives {
            function: self.function,
            best: all.pop_front().expect("each kind of result has a binding"),
            otherwise: all,
        }
    }

    /// In the order in which to try them, and at least one.
    fn with_paths(&self, passed: &[Passed], returns: &Returns) -> Vec<Binding> {
        let named = (0..).map(|place| format!("a{place}")).zip(passed);
        let (typed, arguments): (Vec<_>, Vec<_>) = named
            .map(|(name, passed)| {
                let typed = format!("{name}: {}", passed.parameter_type());
                (typed, passed.argument(&name))
            })
            .unzip();
        let typed = typed.join(", ");
        let call = format!("::{}({})", self.path, arguments.join(", "));
        match &self.code {
            Some(code) => self.for_fallible_result(&typed, &call, code, returns),
            None => self.for_plain_result(&typed, &call, returns),
        }
    }

    /// In the order in which to try them, and at least one.
    fn for_plain_result(&self, typed: &str, call: &str, returns: &Returns) -> Vec<Binding> {
        let closure = if let Some(result) = returns.as_it_is() {
            format!("|{typed}| -> {result} {{ {call} }}")
        } else if let Returns::Never = returns {
            format!("|{typed}| -> () {{ {call} }}")
        } else {
            format!("|{typed}| {}", returns.converted(call))
        };
        let mut passed = self.parameters.iter().map(|(_, passed)| passed);
        let needs_closure = self.is_generic
            || returns.has_object()
            || passed.any(|passed| !matches!(passed, Passed::AsItIs(_) | Passed::Borrowed(..)));
        let closure = self.binding(None, closure);
        if needs_closure {
            return vec![closure];
        }
        vec![self.binding(None, format!("::{}", self.path)), closure]
    }

    /// Only some errors have a `kind()` that a binding can call and print. The binding names `Result`, so that
    /// rustc refuses it if the path leads to something else, such as a variant that hides the function.
    ///
    /// In the order in which to try them, and at least one.
    fn for_fallible_result(
        &self,
        typed: &str,
        call: &str,
        code: &str,
        returns: &Returns,
    ) -> Vec<Binding> {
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
        .map(|coded| format!("|{typed}| ::std::result::Result::map_err({call}, {coded})"));
        let kind = CodeSource::Kind {
            otherwise: code.to_owned(),
        };
        vec![
            self.binding(Some(kind), by_kind),
            self.binding(Some(CodeSource::Fixed(code.to_owned())), by_type),
        ]
    }

    fn binding(&self, error: Option<CodeSource>, source: String) -> Binding {
        let parameters = self.parameters.iter().map(|(parameter, _)| parameter);
        let mut result = self.result.clone();
        // No argument tells the checker what the script chooses here, as in `BTreeMap::new()`. With `any`, the result fits the
        // type that the script writes for it. TypeScript has the same for `new Map()`.
        let is_told = |name: &str| {
            let mut types = parameters.clone().flat_map(|one| one.of.luau.chosen());
            types.any(|told| told == name)
        };
        result
            .luau
            .forget(&|of| matches!(of, LuauType::Chosen(name) if !is_told(name)));
        Binding {
            parameters: parameters.cloned().collect(),
            result,
            error,
            source,
        }
    }
}
