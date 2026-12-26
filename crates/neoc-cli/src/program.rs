//! What belongs to the program that runs a script. It is here and not in the crate `lute`, because only `neoc`
//! knows which arguments are for the script, and because `exit` needs `luau_vm` to write the output out first.

use std::{
    ffi::{CStr, c_int},
    io::{self, Write},
};

use luau_vm::{Coded, Module, Offer, Refused, flush_output};

use crate::arguments::Arguments;

pub const MODULE: Module = Module {
    name: c"@neoc/program",
    functions: || {
        vec![
            Offer::new(c"argument", argument),
            Offer::new(c"argument_count", || Arguments::of_running_script().len()),
            Offer::new(c"exit", exit),
            // What scripts print waits in C's own buffer, and what Rust or another program writes does not.
            Offer::new(c"flush_output", flush_output),
        ]
    },
    methods_of: None,
    modules: Vec::new,
    refused: Vec::new,
};

/// The same for `@lute/io`, which needs another permission.
pub const OUTPUT: Module = Module {
    functions: || vec![Offer::new(c"flush", flush_output)],
    ..nothing_in(c"@neoc/output")
};

const NOTHING_WAKES_IT: &str = "nothing could wake the script again";

/// What `neoc` changes in `@rust/std`. It must come behind the module itself, since of two modules with one
/// name, the later one replaces and refuses functions of the earlier one.
pub const CHANGES_IN_STD: Module = Module {
    modules: || {
        vec![
            Module {
                functions: || vec![Offer::new(c"exit", exit)],
                refused: || refuse("abort", "it would lose what the script has printed"),
                ..nothing_in(c"process")
            },
            Module {
                modules: changes_in_sync,
                ..nothing_in(c"sync")
            },
            Module {
                refused: || refuse("park", NOTHING_WAKES_IT),
                ..nothing_in(c"thread")
            },
        ]
    },
    ..nothing_in(c"@rust/std")
};

fn changes_in_sync() -> Vec<Module> {
    vec![
        Module {
            refused: || refuse("wait", NOTHING_WAKES_IT),
            ..nothing_in(c"Barrier")
        },
        Module {
            refused: || refuse("wait wait_force", NOTHING_WAKES_IT),
            ..nothing_in(c"Once")
        },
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

fn refuse(names: &'static str, reason: &'static str) -> Vec<Refused> {
    vec![Refused { reason, names }]
}

/// The system ends a program that writes to a pipe after its reader is gone, such as `head`. That is how Lute ends too, but Rust switches it off for each program. Without it, a script
/// that never stops printing would go on for ever.
#[cfg(unix)]
pub fn end_when_nobody_reads() {
    /// `SIG_DFL` on each system.
    const DEFAULT: usize = 0;

    unsafe extern "C" {
        /// With [`DEFAULT`], nothing of this program runs when the signal comes.
        safe fn signal(signal: c_int, handler: usize) -> usize;
    }

    signal(rustix::process::Signal::PIPE.as_raw(), DEFAULT);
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

/// The argument at this place, of which 0 is the script. In WTF-8 on Windows, where it need not be proper UTF-16.
fn argument(place: u32) -> Result<Vec<u8>, Coded> {
    let argument = Arguments::of_running_script().get(place as usize);
    let argument = argument.ok_or_else(|| {
        let error = io::Error::other(format!("there is no argument {place}"));
        Coded::new(&error, "no_argument")
    })?;
    Ok(argument.as_encoded_bytes().to_owned())
}
