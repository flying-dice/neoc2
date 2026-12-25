mod arguments;
mod files;
mod install;
mod lute;
mod program;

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

use luau_vm::{Files, Module, Vm};

use crate::{arguments::Arguments, files::FilesAndLibrary};

const MODULES: &[Module] = &[lute::MODULE, program::MODULE];

fn main() -> ExitCode {
    // A script with this name runs as `./install`.
    let mut arguments = env::args_os().skip(1);
    if arguments.next().is_some_and(|first| first == "install") {
        return install::run(arguments).unwrap_or_else(|error| fail(&error));
    }
    let arguments = Arguments::get();
    let Some(file) = arguments.of_script.first().map(Path::new) else {
        return fail(
            &"usage: neoc [--no-native] FILE [ARGUMENT...]\n       neoc install [ARGUMENT...]",
        );
    };
    if let Err(error) = run_with_enough_stack(file, arguments.wants_native_code) {
        return fail(&error);
    }
    // Returning, unlike `process::exit`, writes out what C still holds of the script's output.
    ExitCode::SUCCESS
}

/// Not with `eprintln`, which panics if nobody can read this.
fn fail(reason: &dyn Display) -> ExitCode {
    let _ = writeln!(io::stderr(), "{reason}");
    ExitCode::FAILURE
}

type Outcome = Result<(), Box<dyn Error + Send + Sync>>;

/// On the first thread if it has enough, because another one takes a tenth of the time that `neoc` needs to start.
fn run_with_enough_stack(file: &Path, wants_native_code: bool) -> Outcome {
    if has_enough_stack() {
        return run(file, wants_native_code);
    }
    thread::scope(|scope| {
        let thread = thread::Builder::new().stack_size(Vm::STACK_SIZE);
        thread
            .spawn_scoped(scope, || run(file, wants_native_code))?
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

fn run(file: &Path, wants_native_code: bool) -> Outcome {
    let source = fs::read(file).map_err(|error| format!("{}: {error}", file.display()))?;
    let files = FilesAndLibrary::new();
    // Behind a `=`, a script can run but not load files, because nobody knows where to look for them.
    let (sign, name) = match files.path_of_script(file) {
        Some(path) => (b"@", files.name(&path)),
        None => (b"=", file.to_owned()),
    };
    let name = [sign, name.as_os_str().as_encoded_bytes()].concat();
    let name = CString::new(name)?;
    let mut vm = if wants_native_code {
        Vm::new()?
    } else {
        Vm::without_native_code()?
    };
    vm.add_require(files, MODULES)?;
    vm.run(&name, &source)?;
    Ok(())
}
