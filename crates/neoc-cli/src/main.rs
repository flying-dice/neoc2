mod arguments;
mod files;
mod install;
mod lute;
mod permissions;
mod program;
mod question;
mod sources;
mod terminal;

use std::{
    env,
    error::Error,
    ffi::CString,
    fmt::Display,
    fs,
    io::{self, Write},
    path::Path,
    process::ExitCode,
    thread,
};

use luau_vm::{
    CountingAllocator, Files, Module, Vm, hash_functions, task_functions, time_functions,
};

use crate::{arguments::Arguments, files::FilesAndLibrary, permissions::Grants};

/// So that Luau collects large values of Rust in time.
#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

const MODULES: &[Module] = &[
    lute::MODULE,
    program::MODULE,
    program::OUTPUT,
    TASK,
    TIME,
    CRYPTO,
    rust_std::MODULE,
    program::CHANGES_IN_STD,
];

const TASK: Module = Module {
    name: c"@neoc/task",
    functions: task_functions,
    modules: Vec::new,
    refused: Vec::new,
    methods_of: None,
};

const TIME: Module = Module {
    name: c"@neoc/time",
    functions: time_functions,
    ..TASK
};

const CRYPTO: Module = Module {
    name: c"@neoc/crypto",
    functions: hash_functions,
    ..TASK
};

const USAGE: &str = "\
usage: neoc [--no-native] [--allow MODULE,...] [-A] [--no-prompt] FILE [ARGUMENT...]
       neoc install [ARGUMENT...]";

fn main() -> ExitCode {
    // Returning, unlike `process::exit`, writes out what C still holds of the script's output.
    run_command_line().unwrap_or_else(|error| {
        // If nobody can read the error, the status still says it. `eprintln!` would panic.
        let _ = writeln!(io::stderr(), "{error}");
        ExitCode::FAILURE
    })
}

fn run_command_line() -> Outcome<ExitCode> {
    // A script with this name runs as `./install`.
    let mut arguments = env::args_os().skip(1);
    if arguments.next().is_some_and(|first| first == "install") {
        return install::run(arguments);
    }
    let arguments = Arguments::get().map_err(|error| format!("{error}\n{USAGE}"))?;
    let file = arguments.of_script.first().ok_or(USAGE)?;
    run_with_enough_stack(Path::new(file), arguments)?;
    Ok(ExitCode::SUCCESS)
}

/// Goes on if nobody can read it.
fn warn(problem: impl Display) {
    let _ = writeln!(io::stderr(), "warning: {problem}");
}

type Outcome<T = ()> = Result<T, Box<dyn Error + Send + Sync>>;

/// On the first thread if it has enough, because another one takes a tenth of the time that `neoc` needs to start.
fn run_with_enough_stack(file: &Path, arguments: &Arguments) -> Outcome {
    if has_enough_stack() {
        return run(file, arguments);
    }
    thread::scope(|scope| {
        let thread = thread::Builder::new().stack_size(Vm::STACK_SIZE);
        thread
            .spawn_scoped(scope, || run(file, arguments))?
            .join()
            .unwrap()
    })
}

/// Whoever starts a program on Unix can limit the stack of its first thread.
#[cfg(unix)]
fn has_enough_stack() -> bool {
    let limit = rustix::process::getrlimit(rustix::process::Resource::Stack).current;
    // The arguments and variables of the program are on it too.
    limit.is_none_or(|bytes| bytes >= 2 * Vm::STACK_SIZE as u64)
}

/// `build.rs` says how much it is.
#[cfg(windows)]
fn has_enough_stack() -> bool {
    true
}

fn run(file: &Path, arguments: &Arguments) -> Outcome {
    let permissions = Grants::new(arguments, MODULES)?;
    let source = fs::read(file).map_err(|error| format!("{}: {error}", file.display()))?;
    let files = FilesAndLibrary::new(permissions.sources_to_show());
    // Behind a `=`, a script can run but not load files, because nobody knows where to look for them.
    let (sign, name) = match files.path_of_script(file) {
        Some(path) => (b"@", files.name(&path)),
        None => (b"=", file.to_owned()),
    };
    // `luau_vm` only notes the sources of the modules that this one loads.
    files.note_source(&name, &source);
    let name = [sign, name.as_os_str().as_encoded_bytes()].concat();
    let name = CString::new(name)?;
    let mut vm = if arguments.wants_native_code {
        Vm::new()?
    } else {
        Vm::without_native_code()?
    };
    vm.add_require(files, MODULES, permissions)?;
    vm.run(&name, &source)?;
    Ok(())
}
