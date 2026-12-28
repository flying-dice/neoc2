//! Lute's library for scripts on `luau-vm`: its sources, the Rust modules behind them, and the permission that each module needs.
//!
//! Programs that run scripts share this. What only one of them can do for a script, such as to ask at a terminal, is not here: `@lute/process`, `@lute/io` and
//! `@lute/fs` also need the modules `@neoc/program`, `@neoc/stdio` and `@neoc/fs` from the program.

pub mod files;
mod lute;
pub mod names;

use std::ffi::CStr;

use luau_vm::{
    Module, handle_functions, hash_functions, luau_functions, request_functions, task_functions,
    time_functions, vm_functions,
};

/// The generated bindings of the crate `lute`.
pub const LUTE: Module = lute::MODULE;

pub const LUAU: Module = Module {
    functions: luau_functions,
    ..nothing_in(c"@neoc/luau")
};

pub const TASK: Module = Module {
    functions: task_functions,
    ..nothing_in(c"@neoc/task")
};

pub const VM: Module = Module {
    functions: vm_functions,
    ..nothing_in(c"@neoc/vm")
};

pub const TIME: Module = Module {
    functions: time_functions,
    ..nothing_in(c"@neoc/time")
};

pub const CRYPTO: Module = Module {
    functions: hash_functions,
    ..nothing_in(c"@neoc/crypto")
};

pub const REQUESTS: Module = Module {
    functions: request_functions,
    ..nothing_in(c"@neoc/requests")
};

pub const HANDLES: Module = Module {
    functions: handle_functions,
    ..nothing_in(c"@neoc/handles")
};

/// To add to with `..nothing_in(name)`.
pub const fn nothing_in(name: &'static CStr) -> Module {
    Module {
        name,
        functions: Vec::new,
        methods_of: None,
        modules: Vec::new,
        refused: Vec::new,
    }
}
