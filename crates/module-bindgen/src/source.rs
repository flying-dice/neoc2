//! Writes a binding: the Rust expression that `Vm::offer` takes.

use rustc_hir::def_id::DefPathHash;

use crate::plan::{Binding, CodeSource, HeldType, LuauType, NotNative, Parameter, Type, names_in};

/// The bindings for one choice of types.
pub struct Alternatives {
    /// What the path in the bindings must lead to. `None` for a loop, which has none.
    pub function: Option<DefPathHash>,
    /// For a loop in a native module, the type of objects that it goes over, as the library names it.
    pub loops_over: Option<String>,
    pub best: Binding,
    /// If rustc refuses the best one, each of these in turn.
    pub otherwise: Vec<Binding>,
}

/// The message of an error that has none.
const FAILED_SILENTLY: &str = "it failed, and does not say why";

/// What calls the function: `luau-vm` in the program, or `neoc` with a native module.
#[derive(Clone, Copy, PartialEq)]
pub enum Host {
    Embedded,
    /// The library has this name for the type that its values of other crates' types are inside.
    Native {
        wrapper: &'static str,
    },
}

impl Host {
    /// For the native module of this crate. The wrapper has another name than the crate, because the library names both in one place.
    pub fn native(crate_name: &str) -> Self {
        let wrapper = if crate_name == "Held" {
            "Holder"
        } else {
            "Held"
        };
        Self::Native { wrapper }
    }

    /// What makes of a borrowed text one that the result can be.
    fn copy_of_text(self) -> &'static str {
        match self {
            Self::Embedded => "::luau_vm::copied",
            // A result of a native module cannot point into what the function borrows from elsewhere, so it owns it.
            Self::Native { .. } => "::neoc_module::copied",
        }
    }

    /// The crate whose `Object`, `Item` and `Key` a binding takes and returns.
    pub fn crate_name(self) -> &'static str {
        match self {
            Self::Embedded => "::luau_vm",
            Self::Native { .. } => "::neoc_module",
        }
    }

    /// The type of the objects that hold a value of this one. A native module cannot implement a trait of `neoc-module` for a
    /// type of another crate, so its values are inside the wrapper.
    pub fn held(self, of: &str) -> String {
        match self {
            Self::Embedded => of.to_owned(),
            Self::Native { wrapper } => format!("{wrapper}<{of}>"),
        }
    }

    /// What lets the loop of an object go over what is in a wrapper, as Rust does over a reference to it.
    pub fn loop_over_wrapper(self) -> String {
        let held = self.held("T");
        format!(
            "impl<'a, T> ::std::iter::IntoIterator for &'a {held}\n\
             where\n    &'a T: ::std::iter::IntoIterator,\n{{\n    \
             type Item = <&'a T as ::std::iter::IntoIterator>::Item;\n    \
             type IntoIter = <&'a T as ::std::iter::IntoIterator>::IntoIter;\n\n    \
             fn into_iter(self) -> Self::IntoIter {{\n        \
             ::std::iter::IntoIterator::into_iter(&self.0)\n    }}\n}}\n"
        )
    }

    /// The value of the type itself, in what [`Self::held`] says.
    fn unwrapped(self, held: &str) -> String {
        match self {
            Self::Embedded => held.to_owned(),
            Self::Native { .. } => format!("{held}.0"),
        }
    }

    /// For a function that fails with `()`.
    fn coding_closure_without_error(self, code: &str) -> String {
        let host = self.crate_name();
        format!(
            "|()| {host}::Coded::new(&*::std::boxed::Box::<dyn ::std::error::Error>::from({FAILED_SILENTLY:?}), {code:?})"
        )
    }

    /// What gives an `error` a code: the closure that takes it from the error's kind, and the one that takes it from its
    /// type.
    fn coding_closures(self, code: &str) -> [String; 2] {
        let coded = match self {
            Self::Embedded => "::luau_vm::Coded",
            Self::Native { .. } => "::neoc_module::Coded",
        };
        [
            format!(
                "|mut error| {coded}::of_kind(::std::string::ToString::to_string(&error), &error.kind(), {code:?})"
            ),
            format!("|error| {coded}::new(&error, {code:?})"),
        ]
    }
}

/// A native module that uses `neoc-module` as the generated functions do, but calls no crate. What rustc says against it,
/// no function is the reason for.
pub fn native_module_without_calls(host: Host) -> String {
    // An error of Rust itself, which has a `kind()`.
    let failed = "<::std::primitive::u8 as ::std::str::FromStr>::from_str(\"\")";
    let functions = host.coding_closures("error").map(|coded| {
        format!(".function(\"\", || ::std::result::Result::map_err({failed}, {coded}))")
    });
    let exact = ".function(\"\", |_: ::neoc_module::Exact<f64>| ())";
    format!("::neoc_module::Module::new(){}{exact}", functions.concat())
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
    /// Whether it fails with `()`, which says nothing.
    pub fails_silently: bool,
    /// Whether its caller chooses types.
    pub is_generic: bool,
    pub is_async: bool,
    /// Whether a native module can have the call too, or why not. `None` if none is planned. If it can, this says for each
    /// parameter whether it is [exact](Passed::parameter_type_of_exact) there.
    pub native: Option<Result<Vec<bool>, NotNative>>,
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
    /// The statement in front of the call. `luau-vm` has these functions of `neoc-module`.
    fn check(&self, host: Host) -> String {
        let of = host.crate_name();
        let number =
            |place: Option<usize>| place.map_or("0".to_owned(), |place| format!("a{place}"));
        // The containers are the first argument, and for `Append` another one, which are changed or read.
        let changed = |place: usize| match host {
            Host::Embedded => format!("a{place}"),
            Host::Native { .. } => format!("&mut a{place}.0"),
        };
        let read = match host {
            Host::Embedded => "a0",
            Host::Native { .. } => "&a0.0",
        };
        match *self {
            Self::Parts => format!("{of}::room_for_parts();"),
            Self::One => format!("{of}::room_for_one({});", changed(0)),
            Self::Append(place) => {
                format!("{of}::room_to_append({}, {});", changed(0), changed(place))
            }
            Self::Split(at) => format!("{of}::room_to_split({read}, {});", number(at)),
            Self::Shrink(to) => format!("{of}::room_to_shrink({read}, {});", number(to)),
        }
    }
}

/// A type of values that scripts hold, which the source of each host names with its own `Item`. `None` for one that the crate has no
/// path to, which rustc finds out from the function.
pub struct InSource(pub Option<HeldType>);

impl InSource {
    fn under(&self, host: Host) -> String {
        let of = self.0.as_ref();
        of.map_or_else(|| "_".to_owned(), |of| of.in_source(host))
    }
}

/// How the binding gets an argument for the function.
pub enum Passed {
    /// `luau-vm` gives this type, as Rust source finds it everywhere.
    AsItIs(String),
    /// A reference to a value that scripts hold, of this type.
    Borrowed { of: InSource, is_mutable: bool },
    /// Rust copies this type, so the script keeps its value.
    Copied(InSource),
    /// The function has the value of this type for itself.
    Taken(InSource),
    /// Any value of a script, which the function only takes, as the `Anything` of the host.
    Anything,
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
    fn parameter_type(&self, host: Host) -> String {
        match self {
            Self::AsItIs(of) => of.clone(),
            Self::Anything => format!("{}::Anything", host.crate_name()),
            Self::Borrowed { of, is_mutable } => {
                let reference = if *is_mutable { "&mut " } else { "&" };
                format!("{reference}{}", host.held(&of.under(host)))
            }
            Self::Copied(of) => format!("&{}", host.held(&of.under(host))),
            Self::Taken(of) => {
                let held = host.held(&of.under(host));
                format!("{}::Object<{held}>", host.crate_name())
            }
            Self::Chosen {
                needs_key,
                is_optional,
                ..
            } => {
                let name = if *needs_key { "Key" } else { "Item" };
                let of = format!("{}::{name}", host.crate_name());
                if *is_optional {
                    format!("::std::option::Option<{of}>")
                } else {
                    of
                }
            }
        }
    }

    /// The parameter of a native module for an argument that `neoc` must not convert, because Rust's caller could pass a
    /// number as well as a text. What the closure passes on is its `.0`.
    fn parameter_type_of_exact(&self) -> String {
        let of = self.parameter_type(Host::Embedded);
        format!("::neoc_module::Exact<{of}>")
    }

    /// What it passes on, if the parameter has this name.
    fn argument(&self, name: &str, host: Host) -> String {
        match self {
            Self::AsItIs(_) | Self::Anything => name.to_owned(),
            Self::Borrowed { is_mutable, .. } => match (host, is_mutable) {
                (Host::Embedded, _) => name.to_owned(),
                (Host::Native { .. }, false) => format!("&{}", host.unwrapped(name)),
                (Host::Native { .. }, true) => format!("&mut {}", host.unwrapped(name)),
            },
            Self::Copied(_) => match host {
                Host::Embedded => format!("*{name}"),
                Host::Native { .. } => host.unwrapped(name),
            },
            Self::Taken(_) => host.unwrapped(&format!("{name}.into_inner()")),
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

/// What is around a call, and the call.
struct Closure {
    parameters: String,
    call: String,
}

const CLONE: &str = "::std::clone::Clone::clone";

pub enum Returns {
    Never,
    /// It can be a `&'static str`, but `luau-vm` only takes a text that was an argument.
    Text,
    /// A `Cow` of a text, which the script gets a copy of.
    SharedText,
    /// A value of this type, which the script holds from now on. The binding names the type, since nothing else in the call has to
    /// say what its parameters are.
    Object(InSource),
    /// What the script chooses, an `Item` of the host.
    Item,
    /// A reference, and the script gets this for a clone of what it leads to.
    Borrowed(Box<Self>),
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
            Self::Optional(inside) => inside.is_pair() || inside.can_be_shorter(),
            Self::Borrowed(inside) => inside.can_be_shorter(),
            // The first part never can: `Call::given` refuses such a pair.
            Self::Pair(both) => both[1].can_be_shorter(),
            Self::Never
            | Self::Text
            | Self::SharedText
            | Self::Object(_)
            | Self::Item
            | Self::AsItIs(_) => false,
        }
    }

    /// Whether it is a pair, or an `Option` of one, with a pair as one of its two parts.
    pub fn is_nested_pair(&self) -> bool {
        match self {
            Self::Pair(both) => both.iter().any(Self::has_pair),
            Self::Optional(inside) | Self::Borrowed(inside) => inside.is_nested_pair(),
            _ => false,
        }
    }

    /// Whether a pair ends with an `Option` of a pair inside, whose `None` is one `nil` in place of two results. The interface of
    /// native modules cannot say that.
    pub fn ends_with_optional_pair(&self) -> bool {
        match self {
            // The first part never can be shorter: `Call::given` refuses such a pair.
            Self::Pair(both) => both[1].can_be_shorter(),
            Self::Optional(inside) | Self::Borrowed(inside) => inside.ends_with_optional_pair(),
            _ => false,
        }
    }

    fn has_pair(&self) -> bool {
        match self {
            Self::Pair(_) => true,
            Self::Optional(inside) | Self::Borrowed(inside) => inside.has_pair(),
            _ => false,
        }
    }

    /// Whether it is several results, and one of them is an object.
    pub fn has_object_in_pair(&self) -> bool {
        match self {
            Self::Pair(both) => both.iter().any(Self::has_object),
            Self::Optional(inside) | Self::Borrowed(inside) => inside.has_object_in_pair(),
            _ => false,
        }
    }

    /// Whether it is two or more values: a pair, or a clone of one.
    pub fn is_pair(&self) -> bool {
        match self {
            Self::Pair(_) => true,
            Self::Borrowed(inside) => inside.is_pair(),
            _ => false,
        }
    }

    /// The type, if the host takes it as the function gives it.
    pub fn as_it_is(&self, host: Host) -> Option<String> {
        match self {
            Self::AsItIs(of) => Some(of.clone()),
            Self::Item => Some(format!("{}::Item", host.crate_name())),
            Self::Never | Self::Text | Self::SharedText | Self::Object(_) | Self::Borrowed(_) => {
                None
            }
            Self::Optional(inside) => {
                let inside = inside.as_it_is(host)?;
                Some(format!("::std::option::Option<{inside}>"))
            }
            Self::Pair(both) => {
                let [one, other] = &**both;
                Some(format!(
                    "({}, {})",
                    one.as_it_is(host)?,
                    other.as_it_is(host)?
                ))
            }
        }
    }

    fn is_as_it_is(&self) -> bool {
        match self {
            Self::AsItIs(_) | Self::Item => true,
            Self::Never | Self::Text | Self::SharedText | Self::Object(_) | Self::Borrowed(_) => {
                false
            }
            Self::Optional(inside) => inside.is_as_it_is(),
            Self::Pair(both) => both.iter().all(Self::is_as_it_is),
        }
    }

    /// The function that makes a script's object of what holds a value of this type.
    fn constructor(of: &InSource, host: Host) -> String {
        let held = host.held(&of.under(host));
        format!("{}::Object::<{held}>::new", host.crate_name())
    }

    /// What makes a script's object of a value of the type.
    fn object(of: &InSource, value: &str, host: Host) -> String {
        let constructor = Self::constructor(of, host);
        match host {
            Host::Embedded => format!("{constructor}({value})"),
            Host::Native { wrapper } => format!("{constructor}({wrapper}({value}))"),
        }
    }

    pub fn has_object(&self) -> bool {
        match self {
            Self::Object(_) => true,
            Self::Never | Self::Text | Self::SharedText | Self::Item | Self::AsItIs(_) => false,
            Self::Optional(inside) | Self::Borrowed(inside) => inside.has_object(),
            Self::Pair(both) => both.iter().any(Self::has_object),
        }
    }

    /// What makes the value of an expression one for `luau-vm`. [`Self::Never`] is only a whole result, for which
    /// `for_plain_result` does not come here.
    fn converted(&self, value: &str, host: Host) -> String {
        match self {
            _ if self.is_as_it_is() => value.to_owned(),
            Self::Object(of) => Self::object(of, value, host),
            Self::Optional(inside) => {
                let converter = inside.converter(host);
                format!("::std::option::Option::map({value}, {converter})")
            }
            Self::Pair(both) => {
                let [one, other] = &**both;
                let (one, other) = (one.converted("one", host), other.converted("other", host));
                format!("{{ let (one, other) = {value}; ({one}, {other}) }}")
            }
            Self::Borrowed(inside) => inside.converted(&format!("{CLONE}({value})"), host),
            Self::Never | Self::Text | Self::SharedText | Self::Item | Self::AsItIs(_) => {
                let converter = self.converter(host);
                // A closure needs parentheses for a call.
                if matches!(self, Self::SharedText) {
                    format!("{}(&*{value})", host.copy_of_text())
                } else {
                    format!("{converter}({value})")
                }
            }
        }
    }

    /// What makes the value of an expression the result of a closure. A native module gives the values of pairs in each other as one
    /// tuple.
    fn result(&self, value: &str, host: Host) -> String {
        let converted = self.converted(value, host);
        if self.is_flattened(host) {
            self.flattened(&converted)
        } else {
            converted
        }
    }

    /// Whether a closure for this host takes apart what the function gives.
    fn is_flattened(&self, host: Host) -> bool {
        matches!(host, Host::Native { .. }) && self.is_nested_pair()
    }

    /// One tuple of the values of the pairs in what the expression gives, which is this once it is converted.
    fn flattened(&self, value: &str) -> String {
        match self {
            Self::Borrowed(inside) => inside.flattened(value),
            Self::Optional(inside) => {
                let inside = inside.flattened("result");
                format!("::std::option::Option::map({value}, |result| {inside})")
            }
            _ => {
                let mut names = Vec::new();
                let pattern = self.pattern(&mut names);
                format!("{{ let {pattern} = {value}; ({}) }}", names.join(", "))
            }
        }
    }

    /// Takes the pairs apart, with a name for each value, which it adds to `names`.
    fn pattern(&self, names: &mut Vec<String>) -> String {
        match self {
            Self::Borrowed(inside) => inside.pattern(names),
            Self::Pair(both) => {
                let [one, other] = &**both;
                format!("({}, {})", one.pattern(names), other.pattern(names))
            }
            _ => {
                let name = format!("r{}", names.len());
                names.push(name.clone());
                name
            }
        }
    }

    /// The type for the values that scripts hold, with a loop over them whose entries are this.
    pub fn for_entries_of(&self, of: &HeldType) -> String {
        format!(
            "::luau_vm::ObjectType::of_iterable::<{}, _, _>({})",
            of.in_source(Host::Embedded),
            self.converter(Host::Embedded)
        )
    }

    /// The same as a function.
    pub fn converter(&self, host: Host) -> String {
        match self {
            Self::Never => "|never| -> () { never }".to_owned(),
            Self::Text => host.copy_of_text().to_owned(),
            Self::SharedText => format!("|text| {}(&*text)", host.copy_of_text()),
            Self::Object(of) => match host {
                Host::Embedded => Self::constructor(of, host),
                Host::Native { .. } => format!("|object| {}", Self::object(of, "object", host)),
            },
            Self::Borrowed(inside) if inside.is_as_it_is() => CLONE.to_owned(),
            Self::Borrowed(_)
            | Self::Optional(_)
            | Self::Pair(_)
            | Self::Item
            | Self::AsItIs(_) => {
                format!("|result| {}", self.converted("result", host))
            }
        }
    }
}

impl Fitting<'_> {
    /// `luau-vm` takes most functions as they are. The others need a closure around the call.
    pub fn bindings(&self) -> Alternatives {
        let crate_name = names_in(self.path).next().unwrap_or_default();
        let hosts = [Host::Embedded, Host::native(crate_name)];
        let closures = hosts.map(|host| (host, self.closure_for(host)));
        match &self.code {
            Some(code) => self.for_fallible_result(closures, code),
            None => self.for_plain_result(closures),
        }
    }

    /// The parameters of the closure and what it does with them, for this host.
    fn closure_for(&self, host: Host) -> Closure {
        let named = (0..).map(|place| format!("a{place}")).zip(&self.parameters);
        let exact = match (host, &self.native) {
            (Host::Native { .. }, Some(Ok(exact))) => &exact[..],
            _ => &[],
        };
        let (typed, passed): (Vec<_>, Vec<_>) = named
            .enumerate()
            .map(|(place, (name, (_, passed)))| {
                if exact.get(place) == Some(&true) {
                    let typed = format!("{name}: {}", passed.parameter_type_of_exact());
                    (typed, format!("{name}.0"))
                } else {
                    let typed = format!("{name}: {}", passed.parameter_type(host));
                    (typed, passed.argument(&name, host))
                }
            })
            .unzip();
        let typed = typed.join(", ");
        let mut call = format!("::{}({})", self.path, passed.join(", "));
        let mut parameters = format!("|{typed}|");
        match host {
            _ if !self.is_async => {}
            Host::Embedded => {
                call += ".await";
                parameters.insert_str(0, "async ");
            }
            // `neoc` calls it on a thread of its own, where the library waits for the future.
            Host::Native { .. } => {
                call = format!("::neoc_module::block_on(waiting, {call})");
                let comma = if typed.is_empty() { "" } else { ", " };
                parameters = format!("|waiting: &::neoc_module::Waiting{comma}{typed}|");
            }
        }
        if let Some(room) = &self.room {
            call = format!("{{ {} {call} }}", room.check(host));
        }
        Closure { parameters, call }
    }

    fn for_plain_result(&self, closures: [(Host, Closure); 2]) -> Alternatives {
        let [closure, native] = closures.map(|(host, closure)| self.plain_closure(&closure, host));
        let mut passed = self.parameters.iter().map(|(_, passed)| passed);
        let needs_closure = self.is_generic
            || self.result_in_source.has_object()
            || passed.any(|passed| {
                !matches!(
                    passed,
                    Passed::AsItIs(_) | Passed::Anything | Passed::Borrowed { .. }
                )
            });
        let closure = self.binding(None, closure, native.clone());
        if needs_closure {
            return self.alternatives(closure, None);
        }
        let itself = self.binding(None, format!("::{}", self.path), native);
        self.alternatives(itself, Some(closure))
    }

    fn plain_closure(&self, closure: &Closure, host: Host) -> String {
        let Closure { parameters, call } = closure;
        let returns = &self.result_in_source;
        if let Some(result) = returns
            .as_it_is(host)
            .filter(|_| !returns.is_flattened(host))
        {
            format!("{parameters} -> {result} {{ {call} }}")
        } else if let Returns::Never = returns {
            format!("{parameters} -> () {{ {call} }}")
        } else {
            format!("{parameters} {}", returns.result(call, host))
        }
    }

    fn alternatives(&self, best: Binding, otherwise: Option<Binding>) -> Alternatives {
        Alternatives {
            function: Some(self.function),
            loops_over: None,
            best,
            otherwise: otherwise.into_iter().collect(),
        }
    }

    /// Only some errors have a `kind()` that a binding can call and print. The binding names `Result`, so that
    /// rustc refuses it if the path leads to something else, such as a variant that hides the function.
    fn for_fallible_result(&self, closures: [(Host, Closure); 2], code: &str) -> Alternatives {
        let [[by_kind, by_type], [native_by_kind, native_by_type]] =
            closures.map(|(host, closure)| self.fallible_closures(&closure, code, host));
        let kind = CodeSource::Kind {
            otherwise: code.to_owned(),
        };
        let fixed = CodeSource::Fixed(code.to_owned());
        let by_type = self.binding(Some(fixed), by_type, native_by_type);
        if self.fails_silently {
            return self.alternatives(by_type, None);
        }
        let by_kind = self.binding(Some(kind), by_kind, native_by_kind);
        self.alternatives(by_kind, Some(by_type))
    }

    /// The closure that takes the code from the error's kind, and the one that takes it from its type.
    fn fallible_closures(&self, closure: &Closure, code: &str, host: Host) -> [String; 2] {
        let Closure { parameters, call } = closure;
        let returns = &self.result_in_source;
        let call = if returns.is_flattened(host) {
            let result = returns.result("result", host);
            format!("::std::result::Result::map({call}, |result| {result})")
        } else if returns.is_as_it_is() {
            call.to_owned()
        } else {
            format!(
                "::std::result::Result::map({call}, {})",
                returns.converter(host)
            )
        };
        let mut coding = host.coding_closures(code);
        if self.fails_silently {
            coding = coding.map(|_| host.coding_closure_without_error(code));
        }
        coding.map(|coded| format!("{parameters} ::std::result::Result::map_err({call}, {coded})"))
    }

    /// `native` is the source for a native module, which only counts if one can have the call.
    fn binding(&self, error: Option<CodeSource>, source: String, native: String) -> Binding {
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
            is_async: self.is_async,
            source,
            native: self.native.clone().map(|fits| fits.map(|_| native)),
        }
    }
}
