//! What a binding makes of an error, so that `luau-vm` can give it to a script. The source that rustc
//! builds has this file too.
//!
//! Which code an error gets is our decision, since Rust has none for it:
//! `decisions/2026-12-23-take-the-code-of-an-error-from-its-kind.md`.

// For a file that uses a crate called `String`.
use std::string::String;

/// An error with a name for what went wrong, as in `not_found`.
#[derive(Debug)]
pub struct Coded {
    pub code: String,
    pub message: String,
}

impl Coded {
    pub fn new(error: &dyn std::error::Error, code: &str) -> Self {
        Self {
            code: code.to_owned(),
            message: error.to_string(),
        }
    }

    /// The code is the name that `{:?}` prints for what the error's method `kind()` returns: without
    /// quotes, and alone or before `(` or ` {`. If there is none, it is `otherwise`. The message comes
    /// first, because `kind()` can take the error away.
    pub fn of_kind(message: String, kind: &dyn std::fmt::Debug, otherwise: &str) -> Self {
        let kind = format!("{kind:?}");
        let kind = kind.trim_matches('"');
        let end = kind.find(['(', '{']).unwrap_or(kind.len());
        let name = kind[..end].trim_end();
        let is_name = name != "_"
            && name.starts_with(|first: char| first.is_alphabetic() || first == '_')
            && name
                .chars()
                .all(|letter| letter.is_alphanumeric() || letter == '_');
        // These do not say what went wrong.
        let says_nothing = ["Some", "None", "Ok", "Err", "true", "false"].contains(&name);
        let code = if is_name && !says_nothing {
            snake_case(name)
        } else {
            otherwise.to_owned()
        };
        Self { code, message }
    }
}

impl std::fmt::Display for Coded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

/// `ParseFloatError` becomes `parse_float_error`, and `IOError` becomes `io_error`.
pub fn snake_case(name: &str) -> String {
    let mut letters = name.chars().peekable();
    let mut snake = String::new();
    let mut before = '_';
    while let Some(letter) = letters.next() {
        let is_before_small = letters.peek().is_some_and(|next| next.is_lowercase());
        let starts_word = letter.is_uppercase() && (!before.is_uppercase() || is_before_small);
        if starts_word && before != '_' {
            snake.push('_');
        }
        snake.extend(letter.to_lowercase());
        before = letter;
    }
    snake
}
