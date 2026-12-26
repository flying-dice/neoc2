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
    convert::Infallible,
    env,
    error::Error,
    ffi::CString,
    fmt::Display,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::ExitCode,
    thread,
};

use luau_vm::{
    CountingAllocator, Files, Module, Permissions, Vm, WorkerLimits, task_functions, worker_functions,
};

use crate::{arguments::Arguments, files::FilesAndLibrary, permissions::{Grants, GrantsOfWorker}};

/// So that Luau collects large values of Rust in time.
#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

const MODULES: &[Module] = &[
    lute::MODULE,
    program::MODULE,
    TASK,
    WORKERS,
    rust_std::MODULE,
    program::CHANGES_IN_STD,
];

const TASK: Module = Module::of_functions(c"@neoc/task", task_functions);
const WORKERS: Module = Module::of_functions(c"@neoc/vm", worker_functions);

const USAGE: &str = "\
usage: neoc [--no-native] [--allow MODULE,...] [-A] [--no-prompt] FILE [ARGUMENT...]
       neoc install [ARGUMENT...]";

fn main() -> ExitCode {
    run_command_line().unwrap_or_else(|error| {
        show_error(error);
        ExitCode::FAILURE
    })
}

/// If nobody can read the error, the status still says it. `eprintln!` would panic.
fn show_error(error: impl Display) {
    let _ = writeln!(io::stderr(), "{error}");
}

fn run_command_line() -> Outcome<ExitCode> {
    // A script with this name runs as `./install`.
    let mut arguments = env::args_os().skip(1);
    if arguments.next().is_some_and(|first| first == "install") {
        return install::run(arguments);
    }
    let arguments = Arguments::get().map_err(|error| format!("{error}\n{USAGE}"))?;
    let file = arguments.of_script.first().ok_or(USAGE)?;
    match run_with_enough_stack(Path::new(file), arguments)? {}
}

/// Goes on if nobody can read it.
fn warn(problem: impl Display) {
    let _ = writeln!(io::stderr(), "warning: {problem}");
}

type Outcome<T> = Result<T, Box<dyn Error + Send + Sync>>;

/// On the first thread if it has enough, because another one takes a tenth of the time that `neoc` needs to start.
fn run_with_enough_stack(file: &Path, arguments: &Arguments) -> Outcome<Infallible> {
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

/// Ends the program with the script. It only returns why the script cannot start.
fn run(file: &Path, arguments: &Arguments) -> Outcome<Infallible> {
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
    let mut vm = new_vm(files, arguments.wants_native_code, permissions)?;
    let _ = program::STOPPER.set(vm.stopper());
    let result = vm.run(&name, &source);
    // A worker can have ended the program just now. Then this script has ended because of that, and nothing is shown for it.
    let end = program::End::begin();
    if vm.count_workers() == 0 {
        // What scripts have left can have something to do when it is dropped, such as to write the rest of a file.
        drop(vm);
    }
    let status = match result {
        Ok(()) => 0,
        Err(error) => {
            show_error(error);
            1
        }
    };
    end.finish(status)
}

fn new_vm(
    files: FilesAndLibrary,
    wants_native_code: bool,
    permissions: Grants,
) -> Result<Vm, luau_vm::Error> {
    let current_directory = files.current_directory().to_owned();
    let of_workers = permissions.for_workers();
    let mut vm = new_vm_without_workers(files, wants_native_code, permissions)?;
    add_workers(&mut vm, current_directory, wants_native_code, of_workers);
    Ok(vm)
}

/// Each worker can load what its script can, and can have workers too.
fn add_workers(
    vm: &mut Vm,
    current_directory: PathBuf,
    wants_native_code: bool,
    permissions: GrantsOfWorker,
) {
    vm.add_workers(WorkerLimits::default(), move || {
        program::note_worker();
        let files = FilesAndLibrary::for_worker(current_directory.clone());
        let mut vm = new_vm_without_workers(files, wants_native_code, permissions.clone())?;
        add_workers(
            &mut vm,
            current_directory.clone(),
            wants_native_code,
            permissions.clone(),
        );
        Ok(vm)
    });
}

fn new_vm_without_workers(
    files: FilesAndLibrary,
    wants_native_code: bool,
    permissions: impl Permissions + 'static,
) -> Result<Vm, luau_vm::Error> {
    let mut vm = if wants_native_code {
        Vm::new()?
    } else {
        Vm::without_native_code()?
    };
    vm.add_require(files, MODULES, permissions)?;
    Ok(vm)
}
