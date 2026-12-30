//! What Lute's own library needs from the system, as ordinary Rust.
//!
//! This is a crate like any other for the module bindgen, and knows nothing of Luau. The files in
//! `lute-library/luau/lute` give these functions the shape of Lute's `@lute` modules.

#![forbid(unsafe_code)]

pub mod crypto;
pub mod environment;
mod error;
pub mod fs;
mod handles;
mod net;
pub mod net_client;
pub mod net_server;
#[doc(hidden)]
pub mod order;
mod os_text;
pub mod process;
pub mod system;
mod system_error;
mod thread_bound;

pub use error::Error;
/// For a program that answers requests of its own, so that scripts get the same as from [`net_server`].
#[doc(hidden)]
pub use net::query;

/// What a text in a script can have at most, `MAXSSIZE` in Luau. This crate knows nothing of Luau, so this has to be
/// changed by hand if that ever is. Until then the smaller of the two counts, as Luau refuses a longer text itself.
const MAX_TEXT_SIZE: usize = 1 << 30;
