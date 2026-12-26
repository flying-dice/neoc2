//! Runs Luau scripts that call Rust functions.
//!
//! ```
//! let mut vm = luau_vm::Vm::new()?;
//! vm.offer(c"double", |number: f64| number * 2.0)?;
//! vm.run(c"=example", b"assert(double(4) == 8)")?;
//! # Ok::<(), luau_vm::Error>(())
//! ```

#![cfg_attr(
    test,
    allow(clippy::disallowed_methods, reason = "no script waits for a test")
)]

#[cfg(not(panic = "unwind"))]
compile_error!(
    "luau-vm needs panic = \"unwind\": Luau's errors must be able to unwind through Rust"
);

mod budget;
mod coded;
mod copied;
mod integer;
mod item;
mod limits;
mod memory;
mod object;
mod permissions;
mod place;
mod require;
mod run_end;
mod schedule;
mod scope;
mod state;
mod tags;
mod tasks;
#[cfg(test)]
mod tests;
mod typed;
mod vm;
mod watchdog;
mod worker;

pub use coded::Coded;
pub use item::{Anything, Item, Key};
pub use limits::Limits;
pub use memory::CountingAllocator;
pub use object::{Object, ObjectType};
pub use permissions::{Everything, Permissions};
pub use require::{Files, Module, Refused};
pub use scope::{Stopper, WorkerLimits};
pub use state::{HeldOutput, Returned, State, flush_output};
pub use tasks::task_functions;
pub use typed::{Either, ErrorCode};
pub use vm::{Error, Offer, Vm};
pub use worker::worker_functions;
