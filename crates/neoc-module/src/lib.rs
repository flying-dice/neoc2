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
