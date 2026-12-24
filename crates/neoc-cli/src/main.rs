mod files;
mod lute;
mod program;

use std::{
    env,
    error::Error,
    ffi::CString,
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
    thread,
};

use luau_vm::{Files, Module, Vm};

use crate::files::{FilesAndLibrary, path_of_script};

const MODULES: &[Module] = &[lute::MODULE, program::MODULE];

fn main() -> ExitCode {
    let Some(file) = env::args_os().nth(1).map(PathBuf::from) else {
        eprintln!("usage: neoc FILE [ARGUMENT...]");
        return ExitCode::FAILURE;
    };
    if let Err(error) = run_with_enough_stack(&file) {
        eprintln!("{error}");
        return ExitCode::FAILURE;
    }
    // Returning, unlike `process::exit`, writes out what C still holds of the script's output.
    ExitCode::SUCCESS
}

type Outcome = Result<(), Box<dyn Error + Send + Sync>>;

/// On the first thread if it has enough, because another one takes a tenth of the time that `neoc` needs to start.
fn run_with_enough_stack(file: &Path) -> Outcome {
    if has_enough_stack() {
        return run(file);
    }
    thread::scope(|scope| {
        let thread = thread::Builder::new().stack_size(Vm::STACK_SIZE);
        thread.spawn_scoped(scope, || run(file))?.join().unwrap()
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

fn run(file: &Path) -> Outcome {
    let source = fs::read(file).map_err(|error| format!("{}: {error}", file.display()))?;
    let files = FilesAndLibrary::new();
    let name = files.name(&path_of_script(file));
    let name = [b"@", name.as_os_str().as_encoded_bytes()].concat();
    let name = CString::new(name)?;
    let mut vm = Vm::new()?;
    vm.add_require(files, MODULES)?;
    vm.run(&name, &source)?;
    Ok(())
}
