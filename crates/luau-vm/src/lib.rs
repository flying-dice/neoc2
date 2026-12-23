//! Runs Luau scripts that call Rust functions.
//!
//! ```
//! let mut vm = luau_vm::Vm::new()?;
//! vm.register(c"double", |state| {
//!     let number = state.number(1);
//!     state.return_number(number * 2.0)
//! })?;
//! vm.run(c"=example", b"assert(double(4) == 8)")?;
//! # Ok::<(), luau_vm::Error>(())
//! ```

#[cfg(not(panic = "unwind"))]
compile_error!(
    "luau-vm needs panic = \"unwind\": Luau's errors must be able to unwind through Rust"
);

mod state;
#[cfg(test)]
mod tests;
mod vm;

pub use state::{Returned, State};
pub use vm::{Error, Vm};
