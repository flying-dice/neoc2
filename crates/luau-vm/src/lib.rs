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

mod coded;
mod integer;
mod limits;
mod memory;
mod native;
mod object;
mod permissions;
mod place;
mod require;
mod state;
mod tags;
#[cfg(test)]
mod tests;
mod typed;
mod vm;
mod watchdog;

pub use coded::Coded;
pub use limits::Limits;
pub use memory::CountingAllocator;
pub use native::NativeModule;
/// [`Coded`] gives a code to an error of another crate.
pub use neoc_module::ErrorCode;
pub use object::{Object, ObjectType};
pub use permissions::{Permission, Permissions};
pub use require::{Files, Module, Refused};
pub use state::{Returned, State, flush_output};
pub use typed::Either;
pub use vm::{Error, Offer, Vm};
