//! What an author of a native module depends on.
pub use neoc_module;
pub use neoc_rs_macros::module;

use neoc_module::{Coded, ErrorCode};
use std::error::Error;

/// Takes an error's own code if it has one, or else any `Error`.
pub struct Failed<E>(pub E);
pub trait WithCode {
    fn coded(&self) -> Coded;
}
pub trait WithoutCode {
    fn coded(&self) -> Coded;
}
impl<E: ErrorCode> WithCode for Failed<E> {
    fn coded(&self) -> Coded {
        Coded::of_kind(self.0.to_string(), &self.0.code(), "error")
    }
}
impl<E: Error> WithoutCode for &Failed<E> {
    fn coded(&self) -> Coded {
        Coded::new(&self.0, "error")
    }
}

/// Offers the whole crate that `export` in `[package.metadata.neoc]` names. `neoc_build::setup()` writes what this includes.
#[macro_export]
macro_rules! export_crate {
    () => {
        #[allow(warnings, clippy::all)]
        mod neoc_generated {
            include!(concat!(
                env!(
                    "OUT_DIR",
                    "this needs a `build.rs` with `neoc_build::setup()`"
                ),
                "/native.rs"
            ));
        }
    };
}
