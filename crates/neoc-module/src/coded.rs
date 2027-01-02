//! Codes for errors that have none, as `module-bindgen` writes them into a native module. `luau-vm` has its own
//! `Coded` for the bindings of the same crate, in `crates/luau-vm/src/coded.rs`. The two must give the same code and
//! message, so that a script cannot tell them apart. A test of `orchard-native` compares them.
//!
//! Which code an error gets is our decision, since Rust has none for it:
//! `decisions/2026-12-23-take-the-code-of-an-error-from-its-kind.md`.

use std::{
    error::Error,
    fmt::{self, Debug, Display},
};

use heck::ToSnakeCase;

use crate::ErrorCode;

/// An error of another crate, with a code.
#[derive(Debug)]
pub struct Coded {
    code: String,
    message: String,
}

impl Coded {
    pub fn new(error: &dyn Error, code: &str) -> Self {
        Self {
            code: code.to_owned(),
            message: error.to_string(),
        }
    }

    /// The code is the name that `{:?}` prints for what the error's method `kind()` returns:
    /// without quotes, and alone or before `(` or `{`. It gets small letters and `_`. If there is
    /// no name, or only `Some`, `None`, `Ok`, `Err`, `true` or `false`, the code is `otherwise`. The
    /// message comes first, because `kind()` can take the error away.
    pub fn of_kind(message: String, kind: &dyn Debug, otherwise: &str) -> Self {
        Self::of_printed_kind(message, &format!("{kind:?}"), otherwise)
    }

    /// As [`Self::of_kind`], with what `{:?}` prints for the kind.
    fn of_printed_kind(message: String, kind: &str, otherwise: &str) -> Self {
        let kind = kind.trim_matches('"');
        let end = kind.find(['(', '{']).unwrap_or(kind.len());
        let name = kind[..end].trim_end();
        let code = name.to_snake_case();
        let is_name = code.starts_with(char::is_alphabetic)
            && name
                .chars()
                .all(|letter| letter.is_alphanumeric() || letter == '_');
        // These do not say what went wrong.
        let says_nothing = ["Some", "None", "Ok", "Err", "true", "false"].contains(&name);
        let code = if is_name && !says_nothing {
            code
        } else {
            otherwise.to_owned()
        };
        Self { code, message }
    }
}

impl Coded {
    #[doc(hidden)]
    pub fn with(code: String, message: String) -> Self {
        Self { code, message }
    }
}

impl Display for Coded {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl ErrorCode for Coded {
    fn code(&self) -> &str {
        &self.code
    }
}

/// The [`Coded`] for the error of a function that the attribute [`module`](macro@crate::module) offers. Only here is its type known, so this
/// looks which of the traits below it has: a code of its own, or as in a generated module that of its `kind()`, or the name of its type.
#[doc(hidden)]
#[macro_export]
macro_rules! __coded {
    ($error:expr) => {{
        // Which of them it needs depends on the error.
        #[allow(unused_imports)]
        use $crate::of_error::{
            HasKind as _, HasNoKind as _, IsBox as _, IsCoded as _, IsNoBox as _, IsNotCoded as _,
            NoKind as _,
        };
        let error = $error;
        let content = (&$crate::of_error::Error(&error)).content();
        #[allow(unused_mut)]
        let mut error = content.of(error);
        let message = $crate::of_error::message(&error);
        // The one that fits best comes first: Rust adds a `&` only if nothing fits without.
        match (&&$crate::of_error::Error(&error)).code() {
            $crate::of_error::Code::Own(code) => $crate::Coded::with(code, message),
            // This comes last, because `kind()` can take the error away.
            $crate::of_error::Code::Otherwise(otherwise) => {
                let kind = (&$crate::of_error::Kind(error.kind())).printed();
                $crate::of_error::coded(message, kind, &otherwise)
            }
        }
    }};
}

/// For [`__coded`](crate::__coded) only.
#[doc(hidden)]
pub mod of_error {
    use std::{
        any::type_name,
        fmt::{Debug, Display},
    };

    use heck::ToSnakeCase;

    use super::Coded;
    use crate::ErrorCode;

    /// What an error must have so that a script can be told about it.
    #[diagnostic::on_unimplemented(
        message = "scripts cannot be told about the error `{Self}`",
        label = "it has no message, since it does not implement `Display`",
        note = "implement `std::error::Error` for it, or `neoc_module::ErrorCode` to choose its code too"
    )]
    pub trait Message {
        fn message(&self) -> String;
    }

    impl<E: Display + ?Sized> Message for E {
        fn message(&self) -> String {
            self.to_string()
        }
    }

    pub fn message<E: Message>(error: &E) -> String {
        error.message()
    }

    pub enum Code {
        Own(String),
        /// If the error has no kind with a name.
        Otherwise(String),
    }

    pub struct Error<'a, E>(pub &'a E);

    /// An error in a `Box` is the one that is in there. A `Box<dyn Error>` stays, as nobody knows what is in it.
    pub trait IsBox {
        fn content(&self) -> InBox {
            InBox
        }
    }

    impl<E> IsBox for Error<'_, Box<E>> {}

    pub trait IsNoBox {
        fn content(&self) -> Itself {
            Itself
        }
    }

    impl<E> IsNoBox for &Error<'_, E> {}

    pub struct InBox;

    impl InBox {
        #[expect(
            clippy::boxed_local,
            reason = "taking it out of the box is all that this does"
        )]
        pub fn of<E>(self, error: Box<E>) -> E {
            *error
        }
    }

    pub struct Itself;

    impl Itself {
        pub fn of<E>(self, error: E) -> E {
            error
        }
    }

    pub trait IsCoded {
        fn code(&self) -> Code;
    }

    impl<E: ErrorCode> IsCoded for &Error<'_, E> {
        fn code(&self) -> Code {
            Code::Own(self.0.code().to_owned())
        }
    }

    pub trait IsNotCoded {
        fn code(&self) -> Code;
    }

    impl<E> IsNotCoded for Error<'_, E> {
        fn code(&self) -> Code {
            Code::Otherwise(code_of_type(type_name::<E>()))
        }
    }

    /// Types that hold any text or error, so that their names say nothing about it.
    const HOLDERS: &[&str] = &[
        "alloc::borrow::Cow",
        "alloc::boxed::Box",
        "alloc::rc::Rc",
        "alloc::string::String",
        "alloc::sync::Arc",
    ];

    /// The last part of a path such as `core::num::ParseIntError`.
    fn code_of_type(path: &str) -> String {
        let path = path.trim_start_matches(['&', ' ']);
        let path = path.strip_prefix("mut ").unwrap_or(path);
        let path = path.split('<').next().unwrap_or(path);
        // What has no path is of Rust itself, such as a `str`.
        let says_nothing =
            !path.contains("::") || path.starts_with("dyn ") || HOLDERS.contains(&path);
        if says_nothing {
            return "error".to_owned();
        }
        let code = path.rsplit("::").next().unwrap_or(path).to_snake_case();
        // Nothing is left of `__`.
        if code.starts_with(char::is_alphabetic) {
            code
        } else {
            "error".to_owned()
        }
    }

    /// Gives every error a `kind()`. Rust takes one of the error itself first.
    pub trait NoKind {
        fn kind(&self) -> Nothing {
            Nothing
        }
    }

    impl<E: ?Sized> NoKind for E {}

    pub struct Nothing;

    pub struct Kind<K>(pub K);

    pub trait HasKind {
        fn printed(&self) -> Option<String>;
    }

    impl<K: Debug> HasKind for Kind<K> {
        fn printed(&self) -> Option<String> {
            Some(format!("{:?}", self.0))
        }
    }

    pub trait HasNoKind {
        fn printed(&self) -> Option<String>;
    }

    impl<K> HasNoKind for &Kind<K> {
        fn printed(&self) -> Option<String> {
            None
        }
    }

    pub fn coded(message: String, kind: Option<String>, otherwise: &str) -> Coded {
        match kind {
            Some(kind) => Coded::of_printed_kind(message, &kind, otherwise),
            None => Coded::with(otherwise.to_owned(), message),
        }
    }

    #[cfg(test)]
    mod tests {
        use std::{borrow::Cow, error, fmt, io, num::ParseFloatError, sync::Arc};

        use super::*;

        #[derive(Debug)]
        struct Spoiled;

        impl Display for Spoiled {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("it is spoiled")
            }
        }

        impl error::Error for Spoiled {}

        /// It is no `Error`.
        struct Plain;

        impl Display for Plain {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("it is plain")
            }
        }

        /// What has a code of its own, and a kind too.
        struct Ripe;

        impl Display for Ripe {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("it is ripe")
            }
        }

        impl ErrorCode for Ripe {
            fn code(&self) -> &str {
                "own-Code"
            }
        }

        impl Ripe {
            fn kind(&self) -> io::ErrorKind {
                io::ErrorKind::NotFound
            }
        }

        /// Its `kind()` takes it away, and cannot be printed.
        #[derive(Debug)]
        struct Secret<T>(T);

        impl<T> Display for Secret<T> {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("it is secret")
            }
        }

        impl<T: Debug> error::Error for Secret<T> {}

        impl<T> Secret<T> {
            fn kind(self) -> Self {
                self
            }
        }

        struct Silent;

        impl Secret<Silent> {
            fn of() -> Self {
                Self(Silent)
            }
        }

        fn code(coded: &Coded) -> (&str, &str) {
            (ErrorCode::code(coded), &coded.message)
        }

        #[test]
        fn a_code_comes_from_the_best_that_the_error_has() {
            let _ = Ripe.kind();
            assert_eq!(code(&crate::__coded!(Ripe)), ("own-Code", "it is ripe"));
            let missing = io::Error::new(io::ErrorKind::NotFound, "no pears");
            assert_eq!(code(&crate::__coded!(missing)), ("not_found", "no pears"));
            let wrong: ParseFloatError = "x".parse::<f64>().unwrap_err();
            let coded = crate::__coded!(wrong);
            assert_eq!(code(&coded).0, "parse_float_error");
            assert_eq!(
                code(&crate::__coded!(Spoiled)),
                ("spoiled", "it is spoiled")
            );
            assert_eq!(
                code(&crate::__coded!(&Spoiled)),
                ("spoiled", "it is spoiled")
            );
            assert_eq!(code(&crate::__coded!("sold out")), ("error", "sold out"));
            let text = || "sold out".to_owned();
            assert_eq!(code(&crate::__coded!(text())), ("error", "sold out"));
            let either: Cow<'_, str> = text().into();
            assert_eq!(code(&crate::__coded!(either)), ("error", "sold out"));
            let shared: Arc<dyn error::Error> = Arc::new(Spoiled);
            assert_eq!(code(&crate::__coded!(shared)), ("error", "it is spoiled"));
            let lent: &dyn error::Error = &Spoiled;
            assert_eq!(code(&crate::__coded!(lent)), ("error", "it is spoiled"));
            assert_eq!(code(&crate::__coded!(7)), ("error", "7"));
            assert_eq!(code(&crate::__coded!(Plain)), ("plain", "it is plain"));
            assert_eq!(code(&crate::__coded!(&Plain)), ("plain", "it is plain"));
            let boxed = Box::new(Plain);
            assert_eq!(code(&crate::__coded!(boxed)), ("plain", "it is plain"));
            let boxed = |kind| Box::new(io::Error::new(kind, "no pears"));
            let coded = crate::__coded!(boxed(io::ErrorKind::NotFound));
            assert_eq!(code(&coded), ("not_found", "no pears"));
            let coded = crate::__coded!(Box::new(Spoiled));
            assert_eq!(code(&coded), ("spoiled", "it is spoiled"));
            let coded = crate::__coded!(Box::new(Ripe));
            assert_eq!(code(&coded), ("own-Code", "it is ripe"));
            let any: Box<dyn ErrorCode> = Box::new(Ripe);
            assert_eq!(code(&crate::__coded!(any)), ("own-Code", "it is ripe"));
            let boxed: Box<dyn error::Error + Send + Sync> = Box::new(Spoiled);
            assert_eq!(code(&crate::__coded!(boxed)), ("error", "it is spoiled"));
            let secret = Secret::<Silent>::of();
            assert_eq!(code(&crate::__coded!(secret)), ("secret", "it is secret"));
            let secret = Secret(io::ErrorKind::NotFound);
            assert_eq!(code(&crate::__coded!(secret)), ("secret", "it is secret"));
        }
    }
}
