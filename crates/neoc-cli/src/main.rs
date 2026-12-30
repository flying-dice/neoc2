mod answers;
mod arguments;
mod errors;
mod files;
mod opening;
mod packages;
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

use luau_vm::{
    CountingAllocator, FLUSH_LIMIT, Files, NativeOffer, Vm, flush_native_libraries, flush_output,
};
use neoc_disk::StartDirectory;
use neoc_packages::installer;

use crate::{
    arguments::{About, Arguments},
    files::FilesAndLibrary,
    packages::Packages,
    permissions::{Grants, SharedGrants},
};

/// So that Luau collects large values of Rust in time.
#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

/// What native modules get of neoc, for this program and for the packages that it installs.
const OFFERS: &[NativeOffer] = &[
    NativeOffer::SPAWN,
    NativeOffer::DEFER,
    NativeOffer::DELAY,
    NativeOffer::WAIT,
    NativeOffer::RESUME,
    NativeOffer::DEFER_SELF,
    NativeOffer::CREATE_VM,
    NativeOffer::PARSE,
    NativeOffer::PARSE_EXPR,
    NativeOffer::CREATE_SPAN,
    NativeOffer::COMPILE,
    NativeOffer::LOAD,
    NativeOffer::RESOLVE_MODULE,
    NativeOffer::TYPE_OF_MODULE,
    NativeOffer::SCRIPT_ARGUMENTS,
    NativeOffer::FLUSH_OUTPUT,
    // neoc has files to close and errors to tell first.
    NativeOffer::exit(program::exit),
    NativeOffer::READ_INPUT,
    NativeOffer::SHARE_INPUT,
];

const USAGE: &str = "\
usage: neoc [--no-native] [--allow MODULE,...] [-A] [--no-prompt] FILE [ARGUMENT...]
       neoc --forget FILE
       neoc install [ARGUMENT...]
       neoc -h | --help | -V | --version";

/// The only command. It counts as the first argument.
const INSTALL: &str = "install";

/// What `--help` shows behind [`USAGE`].
const HELP: &str = "\
commands:
  FILE     runs the script. All that is behind FILE is for the script.
  install  installs packages into a project. `neoc install --help` says more.

As the first argument, `install` is always the command. A script with that name runs as `./install`.

flags, which come before FILE:
  --allow MODULE,...  lets scripts load these modules
  -A, --allow-all     lets scripts load every module
  --no-prompt         refuses what is not allowed, and does not ask
  --no-native         does not compile scripts to native code
  --forget            takes back what was always allowed for the project of FILE, and runs nothing
  -h, --help          shows this
  -V, --version       shows the version

environment:
  NEOC_ALLOW  modules that scripts may load, written as for --allow";

fn main() -> ExitCode {
    let status = run_command_line().unwrap_or_else(|error| {
        // If nobody can read it, the status still says that there was one. `eprintln!` would panic.
        let _ = writeln!(io::stderr(), "{error}");
        ExitCode::FAILURE
    });
    // C would do that as the process ends, but on Windows not always, once the script has started a program.
    flush_output();
    // What a library still has on the way would be lost with the process. Its status stays, also if this takes too long.
    flush_native_libraries(FLUSH_LIMIT);
    status
}

fn run_command_line() -> Outcome<ExitCode> {
    // A script with this name runs as `./install`.
    let mut arguments = env::args_os().skip(1);
    if arguments.next().is_some_and(|first| first == INSTALL) {
        let capabilities = NativeOffer::names(OFFERS).join(",");
        match installer::run(arguments, installer::NEOC_ALIASES, &capabilities)? {}
    }
    let with_usage = |problem: &str| format!("{problem}\n{USAGE}");
    let arguments = Arguments::get().map_err(with_usage)?;
    if let Some(about) = &arguments.about {
        tell(about);
        return Ok(ExitCode::SUCCESS);
    }
    let file = arguments.of_script.first();
    let file = file.ok_or_else(|| with_usage("no FILE is named"))?;
    if arguments.forgets {
        return forget(Path::new(file));
    }
    run_with_enough_stack(Path::new(file), arguments)
}

/// Goes on if nobody can read it.
fn tell(about: &About) {
    let mut stdout = io::stdout();
    let _ = match about {
        About::Help => writeln!(stdout, "Runs Luau scripts.\n\n{USAGE}\n\n{HELP}"),
        About::Version => writeln!(stdout, "neoc {}", env!("CARGO_PKG_VERSION")),
    };
}

/// Why the script cannot be read. A bare word can also be meant as a command, such as `run`.
fn unreadable(file: &Path, error: &io::Error) -> String {
    let name = file.display();
    let is_bare_word =
        file.extension().is_none() && !file.to_string_lossy().contains(std::path::is_separator);
    if !is_bare_word || error.kind() != io::ErrorKind::NotFound {
        format!("{name}: {error}")
    } else if file == Path::new(INSTALL) {
        format!("{name}: {error}. The command `{name}` has to be the first argument")
    } else {
        format!("{name}: {error}. There is also no command `{name}`, see neoc --help")
    }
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
    let packages = Packages::SHIPPED;
    let permissions = Grants::new(
        arguments,
        permissions::allowed_in_environment(),
        packages,
        &start_directory,
        script.as_deref(),
    )?;
    let source = fs::read(file).map_err(|error| unreadable(file, &error))?;
    let files = FilesAndLibrary::new(
        start_directory,
        packages,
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
        packages,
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
    packages: Packages,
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
    vm.add_require(files, other_vms.packages.modules(), permissions)?;
    vm.offer_to_native_modules(OFFERS);
    vm.add_child_vms(move || {
        let files = FilesAndLibrary::without_sources(
            other_vms.start_directory.clone(),
            other_vms.packages,
            other_vms.permissions.native_origins(),
        );
        let permissions = other_vms.permissions.for_other_vm();
        new_vm(files, permissions, other_vms.clone())
    });
    Ok(vm)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The list is written out only because `exit` is another one here.
    #[test]
    fn neoc_offers_native_modules_every_function() {
        assert_eq!(
            NativeOffer::names(OFFERS),
            NativeOffer::names(NativeOffer::ALL)
        );
    }
}
