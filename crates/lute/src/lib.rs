//! What Lute's own library needs from the system, as ordinary Rust.
//!
//! This is a crate like any other for the module bindgen, and knows nothing of Luau. The files in
//! `neoc-cli/luau/lute` give these functions the shape of Lute's `@lute` modules.

#![forbid(unsafe_code)]

pub mod crypto;
pub mod environment;
mod error;
pub mod fs;
pub mod io;
mod os_text;
pub mod process;
pub mod system;
pub mod time;

pub use error::Error;
