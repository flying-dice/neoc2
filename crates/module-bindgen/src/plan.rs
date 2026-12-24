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
}

pub struct Item {
    pub location: Location,
    /// The other paths to the item that work as well as `location`. What is inside a module or a type is
    /// listed under the first path of that only.
    pub also: Vec<Location>,
    pub kind: ItemKind,
    pub answer: Answer,
}

/// Where Rust source finds an item.
#[derive(Clone, PartialEq)]
pub struct Location {
    /// The names that lead to the item, joined by `::`, as rustdoc gives them. [`Self::in_rust`] and
    /// [`Self::is_luau_name`] tell what source needs around them. A primitive type that no module
    /// offers has only its own name.
    pub path: String,
    /// The conditions of `#[doc(cfg(..))]` that all ways to the path have. They are only for the reader:
    /// rustc says what is there.
    pub only_on: Vec<String>,
}

#[derive(Clone, PartialEq)]
pub enum Answer {
    /// Scripts get it.
    Offered(Offer),
    /// neoc cannot do it, before all of this has changed. Never empty.
    NotYet(BTreeSet<Missing>),
    /// neoc cannot do it with this version of Rust and the calls that it makes, whatever it learns.
    Never(Never),
}

#[derive(Clone, PartialEq)]
pub enum Offer {
    /// A module or a type: a table with the names of what is inside.
    Table,
    /// rustc accepts a call with these arguments and this result, whose texts live for the call only.
    /// If the caller chooses a type, there is one binding for each that fits. Never empty.
    ///
    /// `luau-vm` may not take the function itself, but a closure around the call: so it is for `-> !`,
    /// `extern "C"` and `&'static str`.
    Function(Vec<Binding>),
}

/// The most that a typed function of `luau-vm` can take.
pub const MOST_PARAMETERS: usize = 8;

/// The numbers that a typed function of `luau-vm` can take and return.
pub const NUMBERS: [&str; 11] = [
    "f64", "i8", "i16", "i32", "i64", "isize", "u8", "u16", "u32", "u64", "usize",
];

/// How a script calls a function.
#[derive(Clone, PartialEq)]
pub struct Binding {
    pub parameters: Vec<Takes>,
    pub result: Gives,
    pub error: Option<ErrorCode>,
}

#[derive(Clone, PartialEq)]
pub enum Takes {
    /// By its name in Rust.
    Number(String),
    /// `&str`
    Text,
}

#[derive(Clone, PartialEq)]
pub enum Gives {
    Nothing,
    /// By its name in Rust.
    Number(String),
    /// `String`
    Text,
    /// `&str`, which need not come from an argument: it can be `&'static str` too, which `luau-vm`
    /// only takes as a `String`.
    BorrowedText,
}

/// Where the code of a function's error comes from. Every code is a name as in `not_found`.
#[derive(Clone, PartialEq)]
pub enum ErrorCode {
    /// The name that `{:?}` prints for what the error's method `kind()` returns: without quotes, and alone
    /// or before `(` or ` {`. If it prints anything else, or `Some`, `None`, `Ok`, `Err`, `true` or `false`,
    /// which do not say what went wrong, the code is `otherwise`, from the name of the error's type. Only
    /// the binding can tell, when the error is there. `kind()` can take the error away, so what the error
    /// displays has to be read first.
    Kind { otherwise: String },
    /// It is always this one, from the name of the error's type.
    Fixed(String),
}

/// Why neoc can never offer an item with this version of Rust: the bindings have no unsafe code and use
/// stable Rust, macros are only for Rust source, and rustc refuses some calls.
#[derive(Clone, PartialEq)]
pub enum Never {
    Unstable {
        feature: String,
    },
    Unsafe,
    Processor {
        features: Vec<String>,
    },
    Macro,
    RawPointer,
    /// It takes a `!`.
    NoValue,
    /// What rustc says about the path, or about a call with what a script has.
    Refused(String),
}

/// Why an item is not offered yet: what neoc must learn first. Three are nothing to learn: the crate can
/// settle `SharedName`, more files `Description`, and a crate that is described and compiled for that
/// system or with that feature `NotCompiled`.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Missing {
    Objects,
    AnyValue,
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
    Paths,
    OtherFloats,
    WideIntegers,
    Constants,
    Aliases,
    ErrorValues,
    Async,
    FittingType,
    NotCompiled,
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

/// A path with `r#` before the names that are keywords.
pub(crate) fn in_rust(path: &str) -> String {
    let names = path.split("::").map(|name| {
        if RUST_KEYWORDS.contains(&name) {
            format!("r#{name}")
        } else {
            name.to_owned()
        }
    });
    names.collect::<Vec<_>>().join("::")
}

/// The report has one line for each item, so what others have written may not bring more.
pub(crate) fn in_one_line(text: &str) -> String {
    let lines = text.split(['\r', '\n']).map(str::trim);
    let lines: Vec<_> = lines.filter(|line| !line.is_empty()).collect();
    lines.join(" ")
}

impl Location {
    /// The path as Rust source has to write it.
    pub fn in_rust(&self) -> String {
        in_rust(&self.path)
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
            Self::NoValue => "it takes a value of the type `!`, and there is none",
            Self::Refused(_) => "rustc refuses it",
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
            Self::Refused(reason) => write!(f, "{}: {reason}", self.group()),
            _ => f.write_str(self.group()),
        }
    }
}

impl fmt::Display for Missing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let reason = match self {
            Self::Objects => "it is or uses a Rust object",
            Self::AnyValue => "it holds or returns a value of any type",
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
            Self::Paths => "it uses a path or another text of the system",
            Self::OtherFloats => "it uses a float other than `f64`",
            Self::WideIntegers => "it uses a 128-bit integer",
            Self::Constants => "it is a constant or a static",
            Self::Aliases => "it is another name for a type",
            Self::ErrorValues => "it fails with a type that does not always implement `Error`",
            Self::Async => "it is async",
            Self::FittingType => {
                "its caller chooses a type, and rustc refuses the call with `f64` as well as with `&str`"
            }
            Self::NotCompiled => {
                "the compiled crate does not have it, as on another system or without a feature"
            }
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
            Some(ErrorCode::Kind { otherwise }) => {
                write!(f, ", or an error by its kind, else '{otherwise}'")
            }
            Some(ErrorCode::Fixed(code)) => write!(f, ", or the error '{code}'"),
        }
    }
}

impl fmt::Display for Takes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Number(name) => f.write_str(name),
            Self::Text => f.write_str("&str"),
        }
    }
}

impl fmt::Display for Gives {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Nothing => f.write_str("()"),
            Self::Number(name) => f.write_str(name),
            Self::Text => f.write_str("String"),
            Self::BorrowedText => f.write_str("&str"),
        }
    }
}
