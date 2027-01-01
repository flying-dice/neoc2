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
mod global_requires;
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
mod program;
mod requests;
mod require;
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
pub use global_requires::global_requires;
pub use handles::{garbage_functions, handle_functions};
pub use hashes::hash_functions;
pub use item::{Anything, Item, Key};
pub use limits::Limits;
pub use luau::luau_functions;
pub use memory::count_held_by_library;
pub use native::{NativeModule, NativeOffer, SharedThreads};
/// Rust's own allocator, which also counts what the program holds. One that gives scripts
/// [objects](crate::Object) needs it:
///
/// ```
/// #[global_allocator]
/// static ALLOCATOR: luau_vm::CountingAllocator = luau_vm::CountingAllocator;
/// ```
///
/// Luau's own collector runs by itself, but only counts what Luau allocated. This adds collections of all garbage, for when
/// the program holds twice as much as after the last one of a VM, and at least 64 MB more. They happen in a call from a
/// script: before it gets a new object, or before the function gets one whose type has something to drop, or any as
/// [`Anything`](crate::Anything). In a new VM, the first one is due when the program holds 64 MB. If the program gives
/// back memory by itself, less than before is enough for the next one.
///
/// The count is that of the whole program, but for the last few kilobytes of each thread. Each VM compares it with a
/// threshold of its own, and collects only its own garbage. What Luau itself holds does not count, since its collector
/// knows that. But the more it holds, the longer a collection takes. So a VM whose own values take more than the 64 MB, and
/// more than the program held after the last collection, waits until the program holds that much more.
///
/// A native library has an allocator of its own. What it [says that it holds](count_held_by_library) counts too, from the
/// next call with one of its objects.
pub use neoc_module::CountingAllocator;
/// [`Coded`] gives a code to an error of another crate.
pub use neoc_module::ErrorCode;
pub use neoc_module::{
    Container, room_for_one, room_for_parts, room_to_append, room_to_shrink, room_to_split,
};
pub use object::{Object, ObjectType};
pub use permissions::{Everything, Permissions};
pub use program::{
    FLUSH_LIMIT, Input, end_program, flush_library_at_the_end, flush_native_libraries,
    has_shared_input, lock_input, read_input, release_library_at_exit, release_native_libraries,
    reserve_input, share_input,
};
pub use requests::request_functions;
pub use require::{Files, Module, NativeLibrary, Refused};
pub use state::{Returned, State, flush_output};
pub use stop::StopHandle;
pub use tasks::task_functions;
pub use time::time_functions;
pub use typed::{Copied, Either, Named, TextError, Value, copied};
pub use vm::{Error, Offer, Vm};
