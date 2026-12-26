//! What belongs to the program that runs a script. It is here and not in the crate `lute`, because only `neoc`
//! knows which arguments are for the script, and because `exit` needs `luau_vm` to write the output out first.

use std::{
    ffi::{CStr, c_int},
    io::{self, Write},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

use luau_vm::{Coded, Module, Offer, Refused, flush_output, hold_output};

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

fn exit(status: i32) {
    unsafe extern "C" {
        /// Of the C library on each system. Unlike `exit`, it does not first run what C++ has left for the end: that would take away what other
        /// VMs still use on their threads.
        safe fn _exit(status: c_int) -> !;
    }

    if has_created_vm() {
        flush_beside_other_vms();
    } else {
        flush();
    }
    _exit(status)
}

/// Another thread can be in the middle of printing something that nobody reads, and holds the output until somebody does.
const LONGEST_WAIT_FOR_OUTPUT: Duration = Duration::from_secs(5);

/// Gives up if another thread does not let go of the output. After that it takes as long as whoever reads the output needs.
fn flush_beside_other_vms() {
    let (sender, steps) = mpsc::channel();
    let _ = thread::Builder::new().spawn(move || {
        hold_output();
        let _held = io::stdout().lock();
        let _ = sender.send(());
        flush();
        let _ = sender.send(());
    });
    if steps.recv_timeout(LONGEST_WAIT_FOR_OUTPUT).is_ok() {
        let _ = steps.recv();
    }
}

fn flush() {
    flush_output();
    let _ = io::stdout().flush();
}

/// Stays set when all others have ended.
static HAS_CREATED_VM: AtomicBool = AtomicBool::new(false);

/// Whether a script has used `vm.create`, so that other threads can print something.
pub fn has_created_vm() -> bool {
    HAS_CREATED_VM.load(Ordering::Relaxed)
}

/// The script that creates it waits meanwhile, so nothing else that looks at this can be running yet.
pub fn note_created_vm() {
    HAS_CREATED_VM.store(true, Ordering::Relaxed);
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
