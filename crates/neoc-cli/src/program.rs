//! What belongs to the program that runs a script. It is here and not in the crate `lute`, because only `neoc`
//! knows which arguments are for the script, and because `exit` needs `luau_vm` to write the output out first.

use std::{
    ffi::{CStr, c_int},
    io::{self, Write},
    sync::{
        LazyLock,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use luau_vm::{Coded, HeldOutput, Module, Offer, Refused, RunEnd};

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

const fn nothing_in(name: &'static CStr) -> Module {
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

pub fn exit(status: i32) {
    unsafe extern "C" {
        /// Of the C library on each system. Unlike `exit`, it runs nothing first.
        safe fn _exit(status: c_int) -> !;
    }

    if IS_EXITING.swap(true, Ordering::Relaxed) {
        // Another worker, or the script, was first.
        wait_for_exit();
    }
    // A question of a worker would hold up the output. The others also stop here, so that they do nothing more.
    END.end();
    // This writes out what C still holds. From here on, no other thread shows anything.
    let _output = HeldOutput::new();
    let _ = io::stdout().flush();
    // Without the destructors of C++, because other threads still run. If one of them gets an error of Luau meanwhile, it would crash.
    _exit(status)
}

/// Whether a script is ending the program. Who does it decides the status, and what is still shown.
static IS_EXITING: AtomicBool = AtomicBool::new(false);

/// Above the runs of all scripts in this process.
pub static END: LazyLock<RunEnd> = LazyLock::new(RunEnd::new);

/// Must come after a script that has ended, before anything is shown for it: if a worker is ending the program, the script has ended because of that.
pub fn stay_if_exiting() {
    if IS_EXITING.load(Ordering::Relaxed) {
        wait_for_exit();
    }
}

#[expect(clippy::disallowed_methods, reason = "the process ends")]
fn wait_for_exit() -> ! {
    loop {
        thread::park();
    }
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
