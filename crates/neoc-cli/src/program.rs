//! What belongs to the program that runs a script. It is here and not in the crate `lute`, because only `neoc`
//! knows which arguments are for the script, and because `exit` needs `luau_vm` to write the output out first.

use std::{
    ffi::{CStr, c_int},
    io::{self, Write},
    sync::mpsc::Receiver,
};

use luau_vm::{Coded, Item, Module, Named, ObjectType, Offer, Refused, TextError, flush_output};

use crate::{arguments::Arguments, errors};

pub const MODULE: Module = Module {
    name: c"@neoc/program",
    functions: || {
        vec![
            Offer::new(c"argument", argument),
            Offer::new(c"argument_count", || Arguments::of_running_script().len()),
            Offer::new(c"exit", exit),
            // What scripts print waits in C's own buffer, and what Rust or another program writes does not.
            Offer::new(c"flush_output", flush_output),
            Offer::new_async(c"finish", finish),
        ]
    },
    methods_of: None,
    modules: Vec::new,
    refused: Vec::new,
};

const NOTHING_FREES_IT: &str = "the memory of its value would never be free again";
/// What a script gets from an `async` function must be complete here, because the script can resume the waiting coroutine before. The result then arrives wherever that waits next, as in Lute, and no Luau
/// of ours sees it.
pub fn as_lute_says<T>(result: Result<T, ::lute::Error>) -> Result<T, TextError> {
    result.map_err(|error| TextError(error.to_string()))
}

/// The values under these names.
type ProcessResult = Named<(((bool, i32), Option<String>), (Vec<u8>, Vec<u8>))>;

/// Waits for a program that `@rust/lute` has started, and gives Lute's `ProcessResult`.
async fn finish(program: usize) -> Result<ProcessResult, TextError> {
    let ((status, signal), output) = as_lute_says(::lute::process::finish(program).await)?;
    // For a program that a signal has ended, Lute has 0 here.
    let exit_code = status.unwrap_or(0);
    let signal = signal.map(|signal| signal.to_string());
    Ok(Named {
        names: &[c"ok", c"exitcode", c"signal", c"stdout", c"stderr"],
        values: (((status == Some(0), exit_code), signal), output),
    })
}

const NOTHING_WAKES_IT: &str = "nothing could wake the script again";

/// What `neoc` changes in `@rust/std`. It must come behind the module itself, since of two modules with one
/// name, the later one replaces and refuses functions of the earlier one.
pub const CHANGES_IN_STD: Module = Module {
    modules: || {
        vec![
            Module {
                modules: changes_in_boxed,
                ..nothing_in(c"boxed")
            },
            Module {
                modules: changes_in_mem,
                refused: || refuse("forget", NOTHING_FREES_IT),
                ..nothing_in(c"mem")
            },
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

fn changes_in_boxed() -> Vec<Module> {
    vec![Module {
        refused: || {
            refuse(
                "into_non_null into_non_null_with_allocator",
                NOTHING_FREES_IT,
            )
        },
        ..nothing_in(c"Box")
    }]
}

fn changes_in_mem() -> Vec<Module> {
    let without_new = |name| Module {
        refused: || refuse("new", NOTHING_FREES_IT),
        ..nothing_in(name)
    };
    vec![without_new(c"ManuallyDrop"), without_new(c"MaybeUninit")]
}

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
        Module {
            refused: || refuse("wait", NOTHING_WAKES_IT),
            ..nothing_in(c"OnceLock")
        },
        Module {
            modules: changes_in_mpsc,
            refused: || {
                refuse(
                    "sync_channel",
                    "it aborts the program if there is too little memory, use `channel`",
                )
            },
            ..nothing_in(c"mpsc")
        },
    ]
}

fn changes_in_mpsc() -> Vec<Module> {
    vec![Module {
        // Without a loop, which could wait for ever too.
        methods_of: Some(ObjectType::of::<Receiver<Item>>()),
        refused: || {
            refuse(
                "recv recv_timeout",
                "nothing is sent while it waits, use `try_recv`",
            )
        },
        ..nothing_in(c"Receiver")
    }]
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
    // Who reads the errors can be waiting for the end of one of these. Other files only end with the process.
    lute::fs::close_all();
    errors::finish_or_give_up();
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
