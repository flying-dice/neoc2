//! What belongs to the program that runs a script: how it ends, and what it changes in `@rust/std` for that.

#[cfg(unix)]
use std::ffi::c_int;
use std::{
    ffi::CStr,
    io::{self, Write},
    sync::mpsc::Receiver,
};

use luau_vm::{
    Item, Module, ObjectType, Offer, Refused, end_program, flush_output, release_native_libraries,
};

use crate::errors;

const NOTHING_FREES_IT: &str = "the memory of its value would never be free again";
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

/// To add to with `..nothing_in(name)`.
const fn nothing_in(name: &'static CStr) -> Module {
    Module {
        name,
        functions: Vec::new,
        methods_of: None,
        modules: Vec::new,
        refused: Vec::new,
    }
}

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

fn refuse(names: &'static str, reason: &'static str) -> Vec<Refused> {
    vec![Refused { reason, names }]
}

/// The system ends a program that writes to a pipe after its reader is gone, such as `head`. Rust switches that off for each program. Without it, a script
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

pub fn exit(status: i32) {
    // This waits while the output is full, such as a pipe that nobody reads, also for what another VM is printing.
    flush_output();
    let _ = io::stdout().flush();
    // Who reads the errors can be waiting for the end of something that a library has open.
    release_native_libraries();
    errors::finish_or_give_up();
    end_program(status)
}
