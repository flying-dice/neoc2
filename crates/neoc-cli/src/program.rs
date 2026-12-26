//! What belongs to the program that runs a script. It is here and not in the crate `lute`, because only `neoc`
//! knows which arguments are for the script, and because `exit` needs `luau_vm` to write the output out first.

use std::{
    ffi::{CStr, c_int},
    io::{self, Write},
    sync::mpsc::Receiver,
};

use luau_vm::{Coded, Item, Module, ObjectType, Offer, Refused, flush_output};

use crate::arguments::Arguments;

pub const MODULE: Module = Module {
    name: c"@neoc/program",
    functions: || {
        vec![
            Offer::new(c"argument", argument),
            Offer::new(c"argument_count", || Arguments::of_running_script().len()),
            Offer::new(c"exit", exit),
        ]
    },
    methods_of: None,
    modules: Vec::new,
    refused: Vec::new,
};

const NOTHING_WAKES_IT: &str = "nothing could wake the script again";

/// What `neoc` changes in `@rust/std`. It must come behind the module itself, since of two modules with one
/// name, the later one replaces and refuses functions of the earlier one.
pub const CHANGES_IN_STD: Module = Module {
    modules: || {
        vec![
            Module {
                functions: || vec![Offer::new(c"exit", exit)],
                refused: || one_refusal("it would lose what the script has printed", "abort"),
                ..nothing_in(c"process")
            },
            Module {
                modules: changes_in_sync,
                ..nothing_in(c"sync")
            },
            Module {
                refused: || one_refusal(NOTHING_WAKES_IT, "park"),
                ..nothing_in(c"thread")
            },
        ]
    },
    ..nothing_in(c"@rust/std")
};

fn changes_in_sync() -> Vec<Module> {
    let of_mpsc = || {
        vec![
            Module {
                // Without a loop, which could wait for ever too.
                methods_of: Some(ObjectType::of::<Receiver<Item>>()),
                refused: || {
                    one_refusal(
                        "nothing is sent while it waits, use `try_recv`",
                        "recv recv_timeout",
                    )
                },
                ..nothing_in(c"Receiver")
            },
            Module {
                refused: || one_refusal("it could wait for ever, use `try_send`", "send"),
                ..nothing_in(c"SyncSender")
            },
        ]
    };
    let mpsc = Module {
        modules: of_mpsc,
        ..nothing_in(c"mpsc")
    };
    vec![
        Module {
            refused: || one_refusal(NOTHING_WAKES_IT, "wait"),
            ..nothing_in(c"Barrier")
        },
        Module {
            refused: || one_refusal(NOTHING_WAKES_IT, "wait wait_force"),
            ..nothing_in(c"Once")
        },
        Module {
            refused: || one_refusal(NOTHING_WAKES_IT, "wait"),
            ..nothing_in(c"OnceLock")
        },
        mpsc,
    ]
}

pub const fn nothing_in(name: &'static CStr) -> Module {
    Module {
        name,
        functions: Vec::new,
        methods_of: None,
        modules: Vec::new,
        refused: Vec::new,
    }
}

fn one_refusal(reason: &'static str, names: &'static str) -> Vec<Refused> {
    vec![Refused { reason, names }]
}

fn exit(status: i32) {
    unsafe extern "C" {
        /// Of the C library on each system. Unlike `exit`, it does not first run what C++ has left for the end: that would take away what other
        /// VMs still use on their threads.
        safe fn _exit(status: c_int) -> !;
    }

    // As in Lute, this waits while the output is full, such as a pipe that nobody reads, also for what another VM is printing.
    flush_output();
    let _ = io::stdout().flush();
    _exit(status)
}

/// The argument at this place, of which 0 is the script. What is not UTF-8 in it becomes the character `U+FFFD`.
fn argument(place: u32) -> Result<String, Coded> {
    let argument = Arguments::of_running_script().get(place as usize);
    let argument = argument.ok_or_else(|| {
        let error = io::Error::other(format!("there is no argument {place}"));
        Coded::new(&error, "no_argument")
    })?;
    Ok(argument.to_string_lossy().into_owned())
}
