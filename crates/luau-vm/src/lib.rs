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

#[cfg(feature = "luajit")]
use luajit_sys as sys;
#[cfg(not(feature = "luajit"))]
use luau_sys as sys;

#[cfg(feature = "luajit")]
mod convert;
mod integer;
mod state;
#[cfg(test)]
mod tests;
mod typed;
mod vm;

pub use state::{Returned, State};
pub use typed::ErrorCode;
pub use vm::{Error, Vm};
