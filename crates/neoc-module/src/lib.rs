//! Makes a native module for `neoc` from ordinary Rust functions.
//!
//! ```
//! use neoc_module::Module;
//!
//! fn price(name: &str, count: u32) -> u32 {
//!     count * 10 * name.len() as u32
//! }
//!
//! neoc_module::export!(|| Module::new().function("price", price));
//! # assert!(!neoc_module_v1().is_null());
//! ```
//!
//! Build this as a library with `crate-type = ["cdylib"]`. It works with every `neoc` that knows the same
//! [interface], whatever Rust and Luau that one was built with.

#[cfg(not(panic = "unwind"))]
compile_error!("neoc-module needs panic = \"unwind\", so that a panic is an error in the script");

mod coded;
mod data;
pub mod files;
pub mod interface;
mod module;
mod typed;

pub use coded::Coded;
pub use data::Data;
#[doc(hidden)]
pub use data::{KeptData, too_deep};
pub use module::Module;
pub use typed::{Argument, ErrorCode, Function, Outcome, Value};
#[doc(hidden)]
pub use typed::{drop_panic, forget_function, forgotten_function, message_of_panic};
