//! What belongs to the program that runs a script. It is here and not in the crate `lute`, because only `neoc`
//! knows which arguments are for the script, and because `exit` needs `luau_vm` to write the output out first.

use std::{
    env,
    ffi::{CStr, c_int},
    io::{self, Write},
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use luau_vm::{Coded, HeldOutput, Module, Offer, Refused, Stopper};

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
                functions: || vec![Offer::new(c"set_current_dir", set_current_dir)],
                ..nothing_in(c"env")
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

/// Ends the run of the script, and so of its workers. `main` sets it.
pub static STOPPER: OnceLock<Stopper> = OnceLock::new();

/// For scripts and workers.
fn exit(status: i32) {
    let end = End::begin();
    // Nobody does anything more. A question at the terminal goes on, and holds the output until it has its answer.
    if let Some(stopper) = STOPPER.get() {
        stopper.stop();
    }
    end.finish(status)
}

/// The end of the program, whether a script asks for it or has run to its end. There is one: whoever begins it first decides the status, and what is
/// still shown.
pub struct End(());

impl End {
    /// Never returns if there is one already.
    #[expect(clippy::disallowed_methods, reason = "the process ends")]
    pub fn begin() -> Self {
        static HAS_BEGUN: AtomicBool = AtomicBool::new(false);

        if HAS_BEGUN.swap(true, Ordering::Relaxed) {
            loop {
                thread::park();
            }
        }
        Self(())
    }

    /// Writes out what scripts have printed. As for any program, that takes until somebody reads it.
    pub fn finish(self, status: i32) -> ! {
        unsafe extern "C" {
            /// Of the C library on each system. Unlike `exit`, it runs nothing first.
            safe fn _exit(status: c_int) -> !;
        }

        // From here on, no other thread shows anything.
        let _output = HeldOutput::new();
        let _ = io::stdout().flush();
        // Without the destructors of C++, because workers can still run. If one of them gets an error of Luau meanwhile, it would crash.
        _exit(status)
    }
}

static HAS_WORKERS: AtomicBool = AtomicBool::new(false);

/// Call this before a worker runs anything. The script waits meanwhile, so it is not about to change the directory.
pub fn note_worker() {
    HAS_WORKERS.store(true, Ordering::Relaxed);
}

/// All threads of a process share its current directory, so with workers, any path could lead somewhere else at any time.
fn set_current_dir(path: &str) -> Result<(), Coded> {
    if HAS_WORKERS.load(Ordering::Relaxed) {
        let problem = "the current directory cannot change once the script has started a worker";
        return Err(Coded::new(&io::Error::other(problem), "has_workers"));
    }
    env::set_current_dir(path)
        .map_err(|error| Coded::of_kind(error.to_string(), &error.kind(), "error"))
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
