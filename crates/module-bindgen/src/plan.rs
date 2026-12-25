//! What the bindgen decided: an answer for every public item of a crate.
//!
//! Everything that is printed comes from here, so that it cannot disagree.

/// The answers for one crate.
pub struct Plan {
    pub crate_name: String,
    /// Sorted by path.
    pub items: Vec<Item>,
}

/// A public item of the crate.
pub struct Item {
    /// The best path to the item, with `r#` before a keyword as in Rust source. If the crate has no name for
    /// it, this only describes it. To compile, there is [`Binding::source`].
    pub path: String,
    /// What rustc calls it, such as `function` or `struct`.
    pub kind: &'static str,
    /// As the crate has it, in Markdown.
    pub documentation: String,
    pub answer: Answer,
}

pub enum Answer {
    /// Scripts get it.
    Offered(Offer),
    /// Why they do not.
    NotAvailable(String),
}

pub enum Offer {
    /// A module or a type: a table with the names of what is inside.
    Table,
    /// If the caller chooses a type, there is a binding for each that fits. Never empty.
    Function(Vec<Binding>),
}

/// How a script calls a function. Only `source` is there to be compiled.
pub struct Binding {
    pub parameters: Vec<Parameter>,
    pub result: Type,
    pub error: Option<CodeSource>,
    /// The Rust expression that `Vm::offer` takes, as rustc has built it: the function itself, or a
    /// closure around the call. It works wherever the crate, `luau_vm` and `std` have these names.
    ///
    /// Nobody corrects what is generated, and it can have warnings, such as about a function that Rust no
    /// longer recommends. So a file of bindings begins with `#![allow(warnings, clippy::all)]`. It has no
    /// `use`, which could bring a trait with a `kind()` of its own, and so another code for an error.
    pub source: String,
}

#[derive(Clone)]
pub struct Parameter {
    /// `None` where rustc has none: for a pattern, as in `(x, y): (f64, f64)`, for `_`, and for what makes a
    /// variant or a struct, as in `Some(..)`.
    pub name: Option<String>,
    pub of: Type,
}

/// A type that `luau-vm` takes or gives.
#[derive(Clone)]
pub struct Type {
    /// For people, with names as short as rustc can make them. That of a parameter is also in the source of a
    /// closure, so it must stay valid Rust.
    pub rust: String,
    pub luau: LuauType,
}

/// What a value of Rust is in a script.
#[derive(Clone)]
pub enum LuauType {
    Nothing,
    Number,
    Boolean,
    /// Bytes too: Luau's texts need not be UTF-8.
    Text,
    Texts,
    U64,
    I64,
    /// This or nil.
    Optional(Box<LuauType>),
    /// The results of a function that has more than one.
    Several(Vec<LuauType>),
}

/// Where the code of a function's error comes from. Every code is a name as in `not_found`.
#[derive(PartialEq)]
pub enum CodeSource {
    /// From what the error's method `kind()` returns, if that has a name. Otherwise from the name of the
    /// error's type.
    Kind { otherwise: String },
    /// Always from the name of the error's type.
    Fixed(String),
}

/// `kReserved` in Luau's `Lexer.cpp`. A test compares the two.
pub(crate) const LUAU_KEYWORDS: &[&str] = &[
    "and", "break", "do", "else", "elseif", "end", "false", "for", "function", "if", "in", "local",
    "nil", "not", "or", "repeat", "return", "then", "true", "until", "while",
];

impl Item {
    /// With the names that scripts have, so without the `r#` of keywords, but with the `::` of Rust.
    pub fn path_in_report(&self) -> String {
        self.names().collect::<Vec<_>>().join("::")
    }

    /// Its name in the table that it is in.
    pub fn name(&self) -> &str {
        self.names().last().unwrap_or_default()
    }

    /// Whether Luau takes the name after a dot. Others need `table["end"]`.
    pub fn is_luau_name(&self) -> bool {
        is_luau_name(self.name())
    }

    pub(crate) fn names(&self) -> impl Iterator<Item = &str> {
        self.path
            .split("::")
            .map(|name| name.strip_prefix("r#").unwrap_or(name))
    }
}

pub(crate) fn is_luau_name(name: &str) -> bool {
    let is_allowed = |character: char| character.is_ascii_alphanumeric() || character == '_';
    name.chars().all(is_allowed)
        && !name.starts_with(|first: char| first.is_ascii_digit())
        && !LUAU_KEYWORDS.contains(&name)
}
