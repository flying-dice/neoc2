mod arguments;
mod files;
mod lute;
mod program;

use std::{error::Error, ffi::CString, fs, path::Path, process::ExitCode, thread};

use luau_vm::{Files, Module, Vm, task_functions, worker_functions};

use crate::{arguments::Arguments, files::FilesAndLibrary};

const MODULES: &[Module] = &[lute::MODULE, program::MODULE, TASK, WORKER];

const TASK: Module = Module {
    name: c"@neoc/task",
    functions: task_functions,
    modules: Vec::new,
    refused: Vec::new,
};

const WORKER: Module = Module {
    name: c"@neoc/vm",
    functions: worker_functions,
    modules: Vec::new,
    refused: Vec::new,
};

fn main() -> ExitCode {
    let arguments = Arguments::get();
    let Some(file) = arguments.of_script.first().map(Path::new) else {
        eprintln!("usage: neoc [--no-native] FILE [ARGUMENT...]");
        return ExitCode::FAILURE;
    };
    if let Err(error) = run_with_enough_stack(file, arguments.wants_native_code) {
        eprintln!("{error}");
        return ExitCode::FAILURE;
    }
    // Returning, unlike `process::exit`, writes out what C still holds of the script's output.
    ExitCode::SUCCESS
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
    new_vm(files, wants_native_code)?.run(&name, &source)?;
    Ok(())
}

/// For the script and for each of its workers, which can do the same.
fn new_vm(files: FilesAndLibrary, wants_native_code: bool) -> Result<Vm, luau_vm::Error> {
    let mut vm = if wants_native_code {
        Vm::new()?
    } else {
        Vm::without_native_code()?
    };
    vm.add_require(files, MODULES)?;
    vm.add_workers(move || new_vm(FilesAndLibrary::new(), wants_native_code))?;
    Ok(vm)
}
