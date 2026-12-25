//! What belongs to the program that runs a script. It is here and not in the crate `lute`, because only `neoc`
//! knows which arguments are for the script, and because `exit` needs `luau_vm` to write the output out first.

use std::{io, process};

use luau_vm::{Coded, Module, Offer, Refused, flush_output};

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
    name: c"@rust/std",
    functions: Vec::new,
    methods_of: None,
    modules: || {
        vec![
            Module {
                name: c"process",
                functions: || vec![Offer::new(c"exit", exit)],
                methods_of: None,
                modules: Vec::new,
                refused: || {
                    vec![Refused {
                        reason: "it would lose what the script has printed",
                        names: "abort",
                    }]
                },
            },
            Module {
                name: c"sync",
                functions: Vec::new,
                methods_of: None,
                modules: || {
                    vec![Module {
                        name: c"Barrier",
                        functions: Vec::new,
                        methods_of: None,
                        modules: Vec::new,
                        refused: || {
                            vec![Refused {
                                reason: NOTHING_WAKES_IT,
                                names: "wait",
                            }]
                        },
                    }]
                },
                refused: Vec::new,
            },
            Module {
                name: c"thread",
                functions: Vec::new,
                methods_of: None,
                modules: Vec::new,
                refused: || {
                    vec![Refused {
                        reason: NOTHING_WAKES_IT,
                        names: "park",
                    }]
                },
            },
        ]
    },
    refused: Vec::new,
};

fn exit(status: i32) {
    flush_output();
    process::exit(status)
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
