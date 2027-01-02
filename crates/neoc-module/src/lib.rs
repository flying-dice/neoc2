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
//! Scripts can also hold Rust values and pass them back, as [`Object`] shows.
//!
//! Build this as a library with `crate-type = ["cdylib"]`. It works with every `neoc` that knows the same
//! [interface], whatever Rust and Luau that one was built with.

#[cfg(not(panic = "unwind"))]
compile_error!("neoc-module needs panic = \"unwind\", so that a panic is an error in the script");

#[cfg(feature = "async")]
mod block_on;
mod coded;
mod data;
pub mod files;
pub mod interface;
mod item;
mod memory;
mod module;
#[doc(hidden)]
pub mod needs;
mod neoc_function;
mod object;
mod room;
mod typed;

#[cfg(feature = "async")]
pub use block_on::block_on;
pub use coded::Coded;
#[doc(hidden)]
pub use coded::of_error;
pub use data::Data;
#[doc(hidden)]
pub use data::{KeptData, too_deep};
pub use item::{Anything, Item, Key};
#[doc(hidden)]
pub use item::{Scalar, Whole, whole};
#[doc(hidden)]
pub use memory::held;
pub use memory::{Counting, CountingAllocator, hold_elsewhere};
pub use module::Module;
#[doc(hidden)]
pub use module::{Libraries, flush_with, make_once, release_with};
pub use neoc_function::NeocFunction;
#[doc(hidden)]
pub use neoc_module_macros::Offer;
/// The library of a whole crate, without anything of one's own. To add to it, there is [`module`](macro@module).
///
/// `Cargo.toml` names the crate under `[package.metadata.neoc]`, as in `export = "uuid"`, and the `build.rs` calls `neoc_build::setup()`:
///
/// ```ignore
/// neoc_module::export_crate!();
/// ```
pub use neoc_module_macros::export_crate;
/// Offers each `pub fn` of a module to scripts, and each `pub mod` in it as a table with its functions.
///
/// ```ignore
/// #[neoc_module::module]
/// mod shop {
///     /// The first word of a text.
///     pub fn first_word(text: &str) -> Option<&str> {
///         text.split_whitespace().next()
///     }
///
///     /// Reads a whole file.
///     pub fn read(path: &str) -> std::io::Result<String> {
///         std::fs::read_to_string(path)
///     }
/// }
/// ```
///
/// The project has a `build.rs` with `neoc_build::setup()`, and `cargo build` writes the types for Luau. This is once in a library, in place of
/// [`export`].
///
/// A function can have what [`Module::function`] takes, but for objects and [`Data`]. Its arguments can also be a `String`, a `Vec<u8>` or a
/// `Vec` of these, and its results a text that is `'static`. Its error can be any with a message: the code is that of [`ErrorCode`] if it
/// has one, or else the name of what its `kind()` returns, or that of its type.
///
/// What is public and cannot be for scripts is an error. What is private or `pub(crate)` stays in the library.
///
/// The library gets a [`CountingAllocator`]. One that has a global allocator already says `#[neoc_module::module(own_allocator)]`.
pub use neoc_module_macros::module;
#[doc(hidden)]
pub use object::TypeOf;
pub use object::{Methods, Object, ScriptObject};
pub use room::{
    Container, TextToCopy, copied, room_for_one, room_for_parts, room_to_append, room_to_shrink,
    room_to_split,
};
#[doc(hidden)]
pub use room::{NO_MEMORY, has_room, has_room_for_parts, raise_no_memory};
pub use typed::{
    Argument, Either, ErrorCode, Exact, Function, FunctionThatCanAsk, Outcome, Refusal, Value,
    Waiting,
};
#[doc(hidden)]
pub use typed::{drop_panic, forget_function, forgotten_function, message_of_panic};
