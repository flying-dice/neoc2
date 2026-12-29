mod answers;
mod arguments;
mod errors;
mod files;
mod opening;
mod permissions;
mod private_folder;
mod program;
mod project;
mod question;
mod sources;
mod stdio;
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

use luau_vm::{CountingAllocator, Files, Module, Vm, flush_output};
use neoc_disk::StartDirectory;
use neoc_packages::installer;

use crate::{
    arguments::Arguments,
    files::FilesAndLibrary,
    permissions::{Grants, SharedGrants},
};

/// So that Luau collects large values of Rust in time.
#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

const MODULES: &[Module] = &[
    lute_library::LUTE,
    program::MODULE,
    stdio::MODULE,
    opening::MODULE,
    lute_library::LUAU,
    lute_library::TASK,
    lute_library::VM,
    lute_library::TIME,
    lute_library::CRYPTO,
    lute_library::HANDLES,
    lute_library::REQUESTS,
    rust_std::MODULE,
    program::CHANGES_IN_STD,
];

const USAGE: &str = "\
usage: neoc [--no-native] [--allow MODULE,...] [-A] [--no-prompt] FILE [ARGUMENT...]
       neoc --forget FILE
       neoc install [ARGUMENT...]";

fn main() -> ExitCode {
    let status = run_command_line().unwrap_or_else(|error| {
        // If nobody can read it, the status still says that there was one. `eprintln!` would panic.
        let _ = writeln!(io::stderr(), "{error}");
        ExitCode::FAILURE
    });
    // C would do that as the process ends, but on Windows not always, once the script has started a program.
    flush_output();
    status
}

fn run_command_line() -> Outcome<ExitCode> {
    // A script with this name runs as `./install`.
    let mut arguments = env::args_os().skip(1);
    if arguments.next().is_some_and(|first| first == "install") {
        return Ok(installer::run(arguments, installer::NEOC_ALIASES)?);
    }
    let arguments = Arguments::get().map_err(|error| format!("{error}\n{USAGE}"))?;
    let file = arguments.of_script.first().ok_or(USAGE)?;
    if arguments.forgets {
        return forget(Path::new(file));
    }
    run_with_enough_stack(Path::new(file), arguments)
}

/// Takes back what was always allowed for the project of this script. Runs nothing.
fn forget(file: &Path) -> Outcome<ExitCode> {
    let directory = StartDirectory::of_process();
    let script = directory.path_of_script(file);
    let scope = project::scope_of(&directory, script.as_deref())
        .map_err(|reason| format!("{}: {reason}", file.display()))?;
    let done = if answers::forget(&scope)? {
        "forgot what was always allowed for"
    } else {
        "there are no answers for"
    };
    let path = question::visible(&scope.path().to_string_lossy());
    writeln!(io::stdout(), "{done} {path}")?;
    Ok(ExitCode::SUCCESS)
}

/// Goes on if nobody can read it.
fn warn(problem: impl Display) {
    let _ = writeln!(io::stderr(), "warning: {problem}");
}

type Outcome<T = ()> = Result<T, Box<dyn Error + Send + Sync>>;

/// On the first thread if it has enough, because another one takes a tenth of the time that `neoc` needs to start.
fn run_with_enough_stack(file: &Path, arguments: &Arguments) -> Outcome<ExitCode> {
    #[cfg(unix)]
    program::end_when_nobody_reads();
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

fn run(file: &Path, arguments: &Arguments) -> Outcome<ExitCode> {
    let start_directory = StartDirectory::of_process();
    let script = start_directory.path_of_script(file);
    let permissions = Grants::new(arguments, MODULES, &start_directory, script.as_deref())?;
    let source = fs::read(file).map_err(|error| format!("{}: {error}", file.display()))?;
    let files = FilesAndLibrary::new(
        start_directory,
        permissions.sources_to_show(),
        permissions.of_all_vms().native_origins(),
    );
    // Behind a `=`, a script can run but not load files, because nobody knows where to look for them.
    let (sign, name) = match files.disk().name_of_script(file) {
        Some(name) => (b"@", name),
        None => (b"=", file.to_owned()),
    };
    // `luau_vm` only notes the sources of the modules that this one loads.
    files.note_source(&name, &source);
    let name = [sign, name.as_os_str().as_encoded_bytes()].concat();
    let name = CString::new(name)?;
    let other_vms = OtherVms {
        start_directory: files.disk().start_directory().clone(),
        permissions: permissions.of_all_vms(),
        wants_native_code: arguments.wants_native_code,
    };
    let mut vm = new_vm(files, permissions, other_vms)?;
    let of_script = &arguments.of_script;
    let of_script: Vec<_> = (of_script.iter().map(|text| text.as_encoded_bytes())).collect();
    let result = vm.run_with_arguments(&name, &source, &of_script);
    // As in Lute, only the last thing that ran decides, and not always. What fails before that, or in another VM, is told when it does.
    let has_failed = result.is_err() && !vm.is_last_error_ignored();
    let ending = vm.close();
    lute::fs::close_all();
    // Before the wait, because other VMs can go on for long. After closing the files, because who reads this can be waiting for the end of one.
    if let Err(error) = result {
        errors::tell(error);
    }
    // Waits for other VMs, of which one can be reading from a pipe that was open here.
    drop(ending);
    errors::finish();
    Ok(if has_failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}

/// What each VM from `vm.create` gets, however deep they are in each other.
#[derive(Clone)]
struct OtherVms {
    start_directory: StartDirectory,
    permissions: SharedGrants,
    wants_native_code: bool,
}

fn new_vm(files: FilesAndLibrary, permissions: Grants, other_vms: OtherVms) -> Result<Vm, String> {
    let mut vm = if other_vms.wants_native_code {
        Vm::new()?
    } else {
        Vm::without_native_code()?
    };
    vm.show_stack();
    vm.report_failed_tasks(errors::tell);
    vm.add_require(files, MODULES, permissions)?;
    vm.add_child_vms(move || {
        let files = FilesAndLibrary::without_sources(
            other_vms.start_directory.clone(),
            other_vms.permissions.native_origins(),
        );
        let permissions = other_vms.permissions.for_other_vm();
        new_vm(files, permissions, other_vms.clone())
    });
    Ok(vm)
}
