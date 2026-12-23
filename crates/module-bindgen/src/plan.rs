//! What the bindgen decided: an answer for every public item of a crate.
//!
//! Everything that is printed comes from here, so that it cannot disagree.

use std::{collections::BTreeSet, fmt};

pub use rustdoc_types::ItemKind;

use crate::crates::last_segment;

pub struct Plan {
    pub crate_name: String,
    /// Sorted by path.
    pub items: Vec<Item>,
    /// How many implementations of traits the crate writes, without negative ones and those whose
    /// trait or type names something private. They have no name, so no answer.
    pub implementations: usize,
}

pub struct Item {
    pub location: Location,
    /// The other paths to the item that work as well as `location`. What is inside a type is listed
    /// under the type's first path only. But a variant that is in a module too, by `use`, has its fields there as well.
    pub also: Vec<Location>,
    pub kind: ItemKind,
    pub answer: Answer,
}

/// Where Rust source finds an item.
pub struct Location {
    /// The names that lead to the item, joined by `::`, as rustdoc gives them. [`Self::in_rust`] and
    /// [`Self::is_luau_name`] tell what source needs around them. A primitive type that no module
    /// offers has only its own name.
    pub path: String,
    /// The conditions of `#[doc(cfg(..))]`, all of which must hold for the path to exist.
    pub only_on: Vec<String>,
}

pub enum Answer {
    /// Scripts get it.
    Offered(Offer),
    /// Not before all of this has changed. Never empty.
    NotYet(BTreeSet<Missing>),
    Never(Never),
}

pub enum Offer {
    /// A module or a type: a table with the names of what is inside.
    Table,
    /// A call with these arguments and this result compiles. Where a parameter is [`Takes::Open`], it
    /// can still depend on the type. `luau-vm` may not take the function
    /// itself, but a closure around the call: so it is for `-> !`, `extern "C"` and `&'static str`.
    Function(Binding),
}

/// The most that a typed function of `luau-vm` can take.
pub const MOST_PARAMETERS: usize = 8;

/// How a script calls a function.
pub struct Binding {
    pub parameters: Vec<Takes>,
    pub result: Gives,
    pub error: Option<ErrorCode>,
}

pub enum Takes {
    /// By its name in Rust.
    Number(String),
    /// `&str`, with its lifetime if it is written. No offered function needs it for longer than the
    /// call.
    Text(Option<String>),
    /// The caller chooses the type, by the bounds of the function. rustc has to say which of the
    /// types that Luau has fit. Equal names stand for one type; an `impl Trait` has no name.
    Open(Option<String>),
}

pub enum Gives {
    Nothing,
    /// By its name in Rust.
    Number(String),
    /// `String`
    Text,
    /// `&str`, with its lifetime if it is written. That need not be the lifetime of an argument, as
    /// in `&'static str`, which `luau-vm` only takes as a `String`.
    BorrowedText(Option<String>),
}

/// Where the code of a function's error comes from.
pub enum ErrorCode {
    /// From what the method `kind()` of the error returns: a text, or a variant of an enum. What
    /// `Debug` prints for that starts with its name.
    Kind,
    /// It is always this one, from the name of the error's type.
    Fixed(String),
}

/// What no version of neoc can offer, with this version of Rust.
pub enum Never {
    Unstable { feature: String },
    Unsafe,
    Processor { features: Vec<String> },
    Macro,
    RawPointer,
    NamesType,
    NamesConstant,
    PrivateType,
}

/// Why an item is not offered yet: what neoc must learn first or, for `SharedName` and `Description`,
/// what the crate or the files that were given must make clear.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Missing {
    Objects,
    AnyValue,
    FixedGeneric,
    Traits,
    AssociatedTypes,
    Functions,
    References,
    Lists,
    Tuples,
    Optional,
    NestedResults,
    Booleans,
    Characters,
    OwnedText,
    LastingText,
    Paths,
    OtherFloats,
    WideIntegers,
    Constants,
    Aliases,
    ErrorValues,
    Async,
    Conditions,
    ManyParameters,
    SharedName,
    Description,
}

/// The keywords of Rust 2024 that can be a name with `r#`, and those that it keeps for later.
const RUST_KEYWORDS: &[&str] = &[
    "abstract", "as", "async", "await", "become", "box", "break", "const", "continue", "do", "dyn",
    "else", "enum", "extern", "false", "final", "fn", "for", "gen", "if", "impl", "in", "let",
    "loop", "macro", "match", "mod", "move", "mut", "override", "priv", "pub", "ref", "return",
    "static", "struct", "trait", "true", "try", "type", "typeof", "unsafe", "unsized", "use",
    "virtual", "where", "while", "yield",
];

const LUAU_KEYWORDS: &[&str] = &[
    "and", "break", "do", "else", "elseif", "end", "false", "for", "function", "if", "in", "local",
    "nil", "not", "or", "repeat", "return", "then", "true", "until", "while",
];

impl Location {
    /// The path as Rust source has to write it, with `r#` before names that are keywords.
    pub fn in_rust(&self) -> String {
        let names = self.path.split("::").map(|name| {
            if RUST_KEYWORDS.contains(&name) {
                format!("r#{name}")
            } else {
                name.to_owned()
            }
        });
        names.collect::<Vec<_>>().join("::")
    }

    /// The last part of the path, which is the name in a Luau table.
    pub fn name(&self) -> &str {
        last_segment(&self.path)
    }

    /// Whether Luau takes the name after a dot. Other names need `table["end"]`.
    pub fn is_luau_name(&self) -> bool {
        let name = self.name();
        let is_letter = |letter: char| letter.is_ascii_alphanumeric() || letter == '_';
        name.chars().all(is_letter)
            && !name.starts_with(|first: char| first.is_ascii_digit())
            && !LUAU_KEYWORDS.contains(&name)
    }
}

impl Never {
    /// The reason without what differs from item to item.
    pub fn group(&self) -> &'static str {
        match self {
            Self::Unstable { .. } => "it is not in stable Rust",
            Self::Unsafe => "it is unsafe",
            Self::Processor { .. } => "it needs a processor with special features",
            Self::Macro => "it is a macro, which only Rust source can use",
            Self::RawPointer => "it uses a raw pointer, which only unsafe code can follow",
            Self::NamesType => "its caller must name a Rust type",
            Self::NamesConstant => "its caller must choose a constant when it is compiled",
            Self::PrivateType => "it uses a private type, so only its own crate can call it",
        }
    }
}

impl fmt::Display for Never {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unstable { feature } => write!(f, "{} (`{feature}`)", self.group()),
            Self::Processor { features } => {
                write!(f, "it needs a processor with {}", features.join(", "))
            }
            _ => f.write_str(self.group()),
        }
    }
}

impl fmt::Display for Missing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let reason = match self {
            Self::Objects => "it is or uses a Rust object",
            Self::AnyValue => "it holds or returns a value of any type",
            Self::FixedGeneric => "it uses a generic type for one type of value, as in `Vec<u8>`",
            Self::Traits => "it is or uses a trait",
            Self::AssociatedTypes => "it uses a type that depends on another one, as in `I::Item`",
            Self::Functions => "it takes or returns a function",
            Self::References => "it uses a reference to a plain value, or one that can change it",
            Self::Lists => "it uses a slice or an array",
            Self::Tuples => "it uses a tuple",
            Self::Optional => "it uses an `Option`",
            Self::NestedResults => "it uses a `Result` other than as its own result",
            Self::Booleans => "it uses a `bool`",
            Self::Characters => "it uses a `char`",
            Self::OwnedText => "it takes a `String`",
            Self::LastingText => "it takes a text that must never go away (`&'static str`)",
            Self::Paths => "it uses a path or another text of the system",
            Self::OtherFloats => "it uses a float other than `f64`",
            Self::WideIntegers => "it uses a 128-bit integer",
            Self::Constants => "it is a constant or a static",
            Self::Aliases => "it is another name for a type",
            Self::ErrorValues => "it fails with a type that does not always implement `Error`",
            Self::Async => "it is async",
            Self::Conditions => "it has a condition that Rust only checks in a call",
            Self::ManyParameters => {
                return write!(f, "it can take more than {MOST_PARAMETERS} arguments");
            }
            Self::SharedName => "another item has the same path",
            Self::Description => "rustdoc's JSON, as it was given, says too little about it",
        };
        f.write_str(reason)
    }
}

impl fmt::Display for Location {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "`{}`", self.path)?;
        if !self.only_on.is_empty() {
            write!(f, " (only on `{}`)", self.only_on.join("` and `"))?;
        }
        Ok(())
    }
}

impl fmt::Display for Binding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let parameters: Vec<String> = self.parameters.iter().map(Takes::to_string).collect();
        write!(f, "({}) -> {}", parameters.join(", "), self.result)?;
        match &self.error {
            None => Ok(()),
            Some(ErrorCode::Kind) => f.write_str(", or an error by its kind"),
            Some(ErrorCode::Fixed(code)) => write!(f, ", or the error '{code}'"),
        }
    }
}

impl fmt::Display for Takes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Number(name) | Self::Open(Some(name)) => f.write_str(name),
            Self::Text(lifetime) => write_borrowed_text(f, lifetime),
            Self::Open(None) => f.write_str("impl"),
        }
    }
}

impl fmt::Display for Gives {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Nothing => f.write_str("()"),
            Self::Number(name) => f.write_str(name),
            Self::Text => f.write_str("String"),
            Self::BorrowedText(lifetime) => write_borrowed_text(f, lifetime),
        }
    }
}

fn write_borrowed_text(f: &mut fmt::Formatter<'_>, lifetime: &Option<String>) -> fmt::Result {
    match lifetime {
        None => f.write_str("&str"),
        Some(lifetime) => write!(f, "&{lifetime} str"),
    }
}
