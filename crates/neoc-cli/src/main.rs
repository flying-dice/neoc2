mod arguments;
mod files;
mod install;
mod lute;
mod native;
mod program;

use std::{env, error::Error, ffi::CString, fs, path::Path, process::ExitCode, thread};

use luau_vm::{Files, Module, Permissions, Vm};

use crate::{arguments::Arguments, files::FilesAndLibrary};

const MODULES: &[Module] = &[lute::MODULE, program::MODULE];

const USAGE: &str = "usage: neoc [--no-native] [--allow=PERMISSION,...] FILE [ARGUMENT...]\n       neoc install [ARGUMENT...]";

fn main() -> ExitCode {
    // A script with this name runs as `./install`.
    let mut arguments = env::args_os().skip(1);
    if arguments.next().is_some_and(|first| first == "install") {
        return install::run(arguments).unwrap_or_else(|error| {
            eprintln!("{error}");
            ExitCode::FAILURE
        });
    }
    let arguments = match Arguments::get() {
        Ok(arguments) => arguments,
        Err(error) => {
            eprintln!("{error}\n{USAGE}");
            return ExitCode::FAILURE;
        }
    };
    let Some(file) = arguments.of_script.first().map(Path::new) else {
        eprintln!("{USAGE}");
        return ExitCode::FAILURE;
    };
    if let Err(error) = run_with_enough_stack(file, arguments) {
        eprintln!("{error}");
        return ExitCode::FAILURE;
    }
    // Returning, unlike `process::exit`, writes out what C still holds of the script's output.
    ExitCode::SUCCESS
}

type Outcome = Result<(), Box<dyn Error + Send + Sync>>;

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
    let source = fs::read(file).map_err(|error| format!("{}: {error}", file.display()))?;
    let files = FilesAndLibrary::new();
    // Behind a `=`, a script can run but not load files, because nobody knows where to look for them.
    let (sign, name) = match files.path_of_script(file) {
        Some(path) => (b"@", files.name(&path)),
        None => (b"=", file.to_owned()),
    };
    let name = [sign, name.as_os_str().as_encoded_bytes()].concat();
    let name = CString::new(name)?;
    let mut vm = if arguments.wants_native_code {
        Vm::new()?
    } else {
        Vm::without_native_code()?
    };
    let permissions = Permissions {
        allowed: arguments.allowed.clone(),
        how_to_allow: |missing| format!("To allow it, run neoc with --allow={missing}"),
    };
    vm.add_require(files, MODULES, permissions)?;
    vm.run(&name, &source)?;
    Ok(())
}
