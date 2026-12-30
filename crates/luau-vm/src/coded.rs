//! Codes for errors that have none. Which one an error gets is our decision, since Rust has none
//! for it: `decisions/2026-12-23-take-the-code-of-an-error-from-its-kind.md`.

use std::{
    borrow::Cow,
    error::Error,
    fmt::{self, Debug, Display},
};

use heck::ToSnakeCase;

use crate::{
    ErrorCode,
    state::{NO_MEMORY, try_copy_text, try_text},
};
use neoc_module::has_room_for_parts;

/// An error of another crate, with a code. Your crate cannot implement [`ErrorCode`] for its type,
/// so a function around it wraps the error, written by hand or generated:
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
    code: Cow<'static, str>,
    message: Cow<'static, str>,
}

/// The code of `io::ErrorKind::OutOfMemory`.
const NO_MEMORY_CODE: &str = "out_of_memory";

/// Copies of both, or what tells of the lack of memory if there is too little for one of them.
pub(crate) fn code_and_message(
    code: &str,
    message: impl Display,
) -> (Cow<'static, str>, Cow<'static, str>) {
    match (try_copy_text(code), try_text(message)) {
        (Some(code), Some(message)) => (code.into(), message.into()),
        _ => (NO_MEMORY_CODE.into(), NO_MEMORY.into()),
    }
}

impl Coded {
    pub fn new(error: &dyn Error, code: &str) -> Self {
        let (code, message) = code_and_message(code, error);
        Self { code, message }
    }

    /// The code is the name that `{:?}` prints for what the error's method `kind()` returns:
    /// without quotes, and alone or before `(` or `{`. It gets small letters and `_`. If there is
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
        if !has_room_for_parts() {
            return Self {
                code: NO_MEMORY_CODE.into(),
                message: NO_MEMORY.into(),
            };
        }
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
        Self {
            code: code.into(),
            message: message.into(),
        }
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
