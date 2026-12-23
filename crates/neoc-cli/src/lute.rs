//! Connects the crate `lute` to scripts by hand, until the module bindgen does it from the crate alone.

use std::{fmt, process};

use luau_vm::{ErrorCode, Module, Offer, flush_output};
use lute::{process as lute_process, system};

pub const MODULES: &[Module] = &[
    Module {
        name: "@rust/lute/process",
        functions: || {
            vec![
                Offer::new(c"argument", |place: u32| {
                    lute_process::argument(place).map_err(Coded)
                }),
                Offer::new(c"argument_count", lute_process::argument_count),
                Offer::new(c"current_directory", || {
                    lute_process::current_directory().map_err(Coded)
                }),
                Offer::new(c"executable_path", || {
                    lute_process::executable_path().map_err(Coded)
                }),
                Offer::new(c"home_directory", || {
                    lute_process::home_directory().map_err(Coded)
                }),
            ]
        },
    },
    Module {
        name: "@rust/lute/system",
        functions: || {
            vec![
                Offer::new(c"architecture", system::architecture),
                Offer::new(c"operating_system", system::operating_system),
                Offer::new(c"temporary_directory", system::temporary_directory),
                Offer::new(c"thread_count", system::thread_count),
            ]
        },
    },
    // Not part of the crate, because only `neoc` knows that C holds some of the output.
    Module {
        name: "@neoc/program",
        functions: || {
            vec![Offer::new(c"exit", |status: i32| -> () {
                flush_output();
                process::exit(status)
            })]
        },
    },
];

struct Coded(lute_process::Error);

impl fmt::Display for Coded {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// What the bindgen gives an error that has no kind.
impl ErrorCode for Coded {
    fn code(&self) -> &str {
        "error"
    }
}
