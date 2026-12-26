//! What Lute's own library needs from the system, as ordinary Rust.
//!
//! This is a crate like any other for the module bindgen, and knows nothing of Luau. The files in
//! `neoc-cli/luau/lute` give these functions the shape of Lute's `@lute` modules.

#![forbid(unsafe_code)]

pub mod crypto;
mod error;
pub mod fs;
pub mod process;
pub mod system;
mod system_error;

pub use error::Error;
