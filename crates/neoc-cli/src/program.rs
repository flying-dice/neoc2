//! What a script can do to the program that runs it. It is here and not in the crate `lute`, because
//! only `neoc` knows that C holds some of the output.

use std::process;

use luau_vm::{Module, Offer, flush_output};

pub const MODULE: Module = Module {
    name: c"@neoc/program",
    functions: || {
        vec![Offer::new(c"exit", |status: i32| -> () {
            flush_output();
            process::exit(status)
        })]
    },
    modules: &[],
};
