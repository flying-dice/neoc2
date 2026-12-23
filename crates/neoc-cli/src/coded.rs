use std::fmt;

use luau_vm::ErrorCode;

/// The error of a crate, with the code that the module bindgen gives it.
pub struct Coded<E> {
    pub error: E,
    pub code: &'static str,
}

impl<E: fmt::Display> fmt::Display for Coded<E> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        self.error.fmt(f)
    }
}

impl<E: fmt::Display> ErrorCode for Coded<E> {
    fn code(&self) -> &str {
        self.code
    }
}
