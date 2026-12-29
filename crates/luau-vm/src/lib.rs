//! Runs Luau scripts that call Rust functions.
//!
//! ```
//! let mut vm = luau_vm::Vm::new()?;
//! vm.offer(c"double", |number: f64| number * 2.0)?;
//! vm.run(c"=example", b"assert(double(4) == 8)")?;
//! # Ok::<(), luau_vm::Error>(())
//! ```

#[cfg(not(panic = "unwind"))]
compile_error!(
    "luau-vm needs panic = \"unwind\": Luau's errors must be able to unwind through Rust"
);

mod child;
mod coded;
mod handles;
mod hashes;
mod integer;
mod item;
mod limits;
mod loaded;
mod loops;
mod luau;
mod memory;
mod native;
mod object;
mod permissions;
mod place;
mod requests;
mod require;
mod room;
mod schedule;
mod state;
mod stop;
mod tags;
mod tasks;
#[cfg(test)]
mod tests;
mod time;
mod typed;
mod values;
mod vm;
mod watchdog;

pub use child::{EndingVms, vm_functions};
pub use coded::Coded;
pub use handles::handle_functions;
pub use hashes::hash_functions;
pub use item::{Anything, Item, Key};
pub use limits::Limits;
pub use luau::luau_functions;
pub use memory::CountingAllocator;
pub use native::{NativeModule, NativeOffer, SharedThreads};
/// [`Coded`] gives a code to an error of another crate.
pub use neoc_module::ErrorCode;
pub use object::{Object, ObjectType};
pub use permissions::{Everything, Permissions};
pub use requests::request_functions;
pub use require::{Files, Module, NativeLibrary, Refused};
pub use room::{
    Container, room_for_one, room_for_parts, room_to_append, room_to_shrink, room_to_split,
};
pub use state::{Returned, State, flush_output};
pub use stop::StopHandle;
pub use tasks::task_functions;
pub use time::time_functions;
pub use typed::{Copied, Either, Named, TextError, Value, copied};
pub use vm::{Error, Offer, Vm};
