//! Codes for errors that have none. Which one an error gets is our decision, since Rust has none
//! for it: `decisions/2026-12-23-take-the-code-of-an-error-from-its-kind.md`.

use std::{
    error::Error,
    fmt::{self, Debug, Display},
};

use heck::ToSnakeCase;

use crate::ErrorCode;

/// An error of another crate, with a code. Rust lets nobody else implement [`ErrorCode`] for its
/// type, so a function around it wraps the error, written by hand or generated:
///
/// ```
/// use luau_vm::{Coded, Vm};
///
/// let mut vm = Vm::new()?;
/// vm.offer(c"parse", |text: &str| {
///     text.parse::<f64>().map_err(|error| Coded::new(&error, "parse_float_error"))
/// })?;
/// let source = br#"assert(select(2, pcall(parse, "no")).code == "parse_float_error")"#;
/// vm.run(c"=example", source)?;
/// # Ok::<(), luau_vm::Error>(())
/// ```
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
    /// without quotes, and alone or before `(` or ` {`. It gets small letters and `_`. If there is
    /// no name, or only `Some`, `None`, `Ok`, `Err`, `true` or `false`, the code is `otherwise`. The
    /// message comes first, because `kind()` can take the error away.
    ///
    /// ```
    /// use luau_vm::{Coded, ErrorCode};
    ///
    /// #[derive(Debug)]
    /// struct BadPear(u32);
    ///
    /// let error = Coded::of_kind("too small".to_owned(), &BadPear(3), "fruit_error");
    /// assert_eq!(error.code(), "bad_pear");
    /// let error = Coded::of_kind("too small".to_owned(), &Some(BadPear(3)), "fruit_error");
    /// assert_eq!(error.code(), "fruit_error");
    /// ```
    pub fn of_kind(message: String, kind: &dyn Debug, otherwise: &str) -> Self {
        let kind = format!("{kind:?}");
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
