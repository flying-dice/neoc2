mod answers;
mod arguments;
mod bundle;
mod code;
mod errors;
mod eval;
mod files;
mod init;
mod permissions;
mod private_folder;
mod program;
mod project;
mod question;
mod sources;
mod terminal;
mod test;

use std::{
    env,
    error::Error,
    ffi::{CStr, CString, OsStr, OsString},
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
    bundle::{Bundle, BundleFiles, Form},
    files::ScriptFiles,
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
    // neoc has errors to tell first.
    NativeOffer::exit(program::exit),
    NativeOffer::READ_INPUT,
    NativeOffer::SHARE_INPUT,
];

const USAGE: &str = "\
usage: neoc [--no-native] [--allow MODULE,...] [-A] [--no-prompt] FILE [ARGUMENT...]
       neoc --forget FILE
       neoc init [FOLDER]
       neoc eval [FLAG...] [--] CODE [ARGUMENT...]
       neoc install [ARGUMENT...]
       neoc bundle [ARGUMENT...]
       neoc build [ARGUMENT...]
       neoc package [ARGUMENT...]
       neoc test [FLAG...] FILE... [-- ARGUMENT...]
       neoc -h | --help | -V | --version";

const INIT: &str = "init";
const INSTALL: &str = "install";
const PACKAGE: &str = "package";

/// Each counts only as the first argument.
const COMMANDS: [&str; 5] = [eval::COMMAND, INIT, INSTALL, PACKAGE, test::COMMAND];

/// What `--help` shows behind [`USAGE`].
const HELP: &str = "\
commands:
  FILE     runs the script or a bundle. All that is behind FILE is for the script.
  init     writes a first script into a folder. `neoc init --help` says more.
  eval     runs CODE. `neoc eval --help` says more.
  install  installs packages into a project. `neoc install --help` says more.
  package  checks, builds and publishes a package. `neoc package --help` says more.
  test     runs each FILE, and says which failed. `neoc test --help` says more.
  bundle   puts a script and all that it needs into one file for another neoc. `neoc bundle --help` says more.
  build    makes a program of them that runs without neoc. `neoc build --help` says more.

As the first argument, `build`, `bundle`, `eval`, `init`, `install`, `package` and `test` are always commands. A script with such a name runs as `./init` or `./install`.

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
    // Before anything else, because no argument of such a program is for neoc.
    if let Some(bundle) = bundle::of_this_program()? {
        return run_built_program(&bundle);
    }
    // A script with the name of a command runs as `./install`.
    let mut arguments = env::args_os().skip(1);
    let first = arguments.next();
    match first.as_deref().and_then(OsStr::to_str) {
        Some(eval::COMMAND) => return eval::run(arguments),
        Some(INIT) => {
            init::run(arguments)?;
            return Ok(ExitCode::SUCCESS);
        }
        Some(INSTALL) => {
            let capabilities = NativeOffer::names(OFFERS);
            let status = neoc_install::run(arguments, installer::NEOC_ALIASES, &capabilities);
            return Ok(status);
        }
        Some(PACKAGE) => {
            return Ok(neoc_install::run_package(
                arguments,
                installer::NEOC_ALIASES,
                &NativeOffer::names(OFFERS),
            ));
        }
        Some(test::COMMAND) => return test::run(arguments),
        _ => {}
    }
    if let Some(form) = first.as_deref().and_then(Form::of_command) {
        // It compiles the scripts.
        with_enough_stack(|| Ok(bundle::run(form, env::args_os().skip(2))?))?;
        return Ok(ExitCode::SUCCESS);
    }
    let with_usage = |problem: &str| format!("{problem}\n{USAGE}");
    let arguments = Arguments::get().map_err(|problem| with_usage(&problem))?;
    if let Some(about) = &arguments.about {
        tell(about, &format!("Runs Luau scripts.\n\n{USAGE}\n\n{HELP}"));
        return Ok(ExitCode::SUCCESS);
    }
    let file = arguments.of_script.first();
    let file = file.ok_or_else(|| with_usage("no FILE is named"))?;
    if arguments.forgets {
        return forget(Path::new(file));
    }
    run_with_enough_stack(|| run(Path::new(file), &arguments))
}

/// Goes on if nobody can read it.
fn tell(about: &About, help: &str) {
    let mut stdout = io::stdout();
    let _ = match about {
        About::Help => writeln!(stdout, "{help}"),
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
    } else if COMMANDS.map(Path::new).contains(&file)
        || Form::of_command(file.as_os_str()).is_some()
    {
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
fn run_with_enough_stack(run: impl FnOnce() -> Outcome<ExitCode> + Send) -> Outcome<ExitCode> {
    #[cfg(unix)]
    program::end_when_nobody_reads();
    with_enough_stack(run)
}

fn with_enough_stack<T: Send>(run: impl FnOnce() -> Outcome<T> + Send) -> Outcome<T> {
    if has_enough_stack() {
        return run();
    }
    thread::scope(|scope| {
        let thread = thread::Builder::new().stack_size(Vm::STACK_SIZE);
        thread.spawn_scoped(scope, run)?.join().unwrap()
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

/// What runs in a VM of its own.
struct Script<'a> {
    /// What errors call it, and where `require` starts. Nothing needs to be there.
    file: &'a Path,
    source: &'a [u8],
    /// What it gets as `...`.
    arguments: &'a [OsString],
}

fn run(file: &Path, arguments: &Arguments) -> Outcome<ExitCode> {
    let start_directory = StartDirectory::of_process();
    let script = start_directory.path_of_script(file);
    let permissions = Grants::new(
        arguments,
        permissions::allowed_in_environment(),
        &start_directory,
        script.as_deref(),
    )?;
    let source = fs::File::open(file).and_then(bundle::read);
    let source = source.map_err(|error| unreadable(file, &error))?;
    if Bundle::is_one(&source) {
        let bundle = Bundle::parse(source);
        let bundle = bundle.map_err(|problem| format!("{}: {problem}", file.display()))?;
        return run_bundle(&bundle, permissions, arguments);
    }
    let script = Script {
        file,
        source: &source,
        arguments: &arguments.of_script,
    };
    let wants_native_code = arguments.wants_native_code;
    run_script(&script, start_directory, permissions, wants_native_code)
}

/// Returns once nothing of it is left to do, and all its errors are told. The status is that of `neoc FILE`.
fn run_script(
    script: &Script<'_>,
    start_directory: StartDirectory,
    permissions: Grants,
    wants_native_code: bool,
) -> Outcome<ExitCode> {
    let &Script {
        file,
        source,
        arguments,
    } = script;
    let files = ScriptFiles::new(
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
    files.note_source(&name, source);
    let name = [sign, name.as_os_str().as_encoded_bytes()].concat();
    let name = CString::new(name)?;
    let other_vms = OtherVms {
        start_directory: files.disk().start_directory().clone(),
        permissions: permissions.of_all_vms(),
        wants_native_code,
    };
    let vm = new_vm(files, permissions, other_vms)?;
    Ok(run_in(vm, &name, source, arguments))
}

/// What `neoc build` has made. It is no file of a project, so no `neoc.json` and no earlier answer is for it.
fn run_built_program(bundle: &Bundle) -> Outcome<ExitCode> {
    #[cfg(unix)]
    program::end_when_nobody_reads();
    with_enough_stack(|| {
        let arguments = Arguments::of_built_program();
        let permissions = Grants::new(
            &arguments,
            permissions::allowed_in_environment(),
            &StartDirectory::of_process(),
            None,
        )?;
        run_bundle(bundle, permissions, &arguments)
    })
}

/// A bundle has the same permissions as a script, and nothing to use them for: it can only load what is in it, which has no native module. So nothing
/// in it can create another VM either.
fn run_bundle(bundle: &Bundle, permissions: Grants, arguments: &Arguments) -> Outcome<ExitCode> {
    let name = CString::new(format!("@{}", bundle.name_of_main()))?;
    let files = BundleFiles::new(bundle.clone());
    let vm = new_vm_without_others(files, permissions, arguments.wants_native_code)?;
    Ok(run_in(
        vm,
        &name,
        bundle.source_of_main(),
        &arguments.of_script,
    ))
}

/// Runs the script until nothing of it is left to do, and tells its error.
fn run_in(mut vm: Vm, name: &CStr, source: &[u8], of_script: &[OsString]) -> ExitCode {
    let of_script: Vec<_> = (of_script.iter().map(|text| text.as_encoded_bytes())).collect();
    let result = vm.run_with_arguments(name, source, &of_script);
    // Only the last thing that ran decides, and not always. What fails before that, or in another VM, is told when it does.
    let has_failed = result.is_err() && !vm.is_last_error_ignored();
    let ending = vm.close();
    // Before the wait, because other VMs can go on for long. After closing this one with all its files, because who reads this can be waiting for the end of one.
    if let Err(error) = result {
        errors::tell(error);
    }
    // Waits for other VMs, of which one can be reading from a pipe that was open here.
    drop(ending);
    errors::finish();
    if has_failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// What each VM that a script creates gets, however deep they are in each other.
#[derive(Clone)]
struct OtherVms {
    start_directory: StartDirectory,
    permissions: SharedGrants,
    wants_native_code: bool,
}

fn new_vm(files: ScriptFiles, permissions: Grants, other_vms: OtherVms) -> Result<Vm, String> {
    let mut vm = new_vm_without_others(files, permissions, other_vms.wants_native_code)?;
    vm.offer_to_native_modules(OFFERS);
    vm.add_child_vms(move || {
        let files = ScriptFiles::without_sources(
            other_vms.start_directory.clone(),
            other_vms.permissions.native_origins(),
        );
        let permissions = other_vms.permissions.for_other_vm();
        new_vm(files, permissions, other_vms.clone())
    });
    Ok(vm)
}

/// A VM that native modules get nothing of.
fn new_vm_without_others(
    files: impl Files + 'static,
    permissions: Grants,
    wants_native_code: bool,
) -> Result<Vm, String> {
    let mut vm = if wants_native_code {
        Vm::new()?
    } else {
        Vm::without_native_code()?
    };
    vm.show_stack();
    vm.report_failed_tasks(errors::tell);
    // Nothing is linked: all modules are files, and the native ones come with packages.
    vm.add_require(files, &[], permissions)?;
    Ok(vm)
}

#[cfg(test)]
mod tests {
    use luau_vm::Permissions;
    use neoc_disk::NativeOrigins;

    use super::*;

    /// The list is written out only because `exit` is another one here.
    #[test]
    fn neoc_offers_native_modules_every_function() {
        assert_eq!(
            NativeOffer::names(OFFERS),
            NativeOffer::names(NativeOffer::ALL)
        );
    }

    /// What `neoc` checks of `--allow`.
    fn grants(allowed: &[&str], script: &Path) -> Result<Grants, String> {
        let arguments = Arguments {
            about: None,
            wants_native_code: true,
            allowed: allowed.iter().map(|&name| name.to_owned()).collect(),
            allows_everything: false,
            can_ask: false,
            forgets: false,
            of_script: Vec::new(),
        };
        Grants::new(
            &arguments,
            Vec::new(),
            &StartDirectory::of_process(),
            Some(script),
        )
    }

    /// Runs `script` as the `main.luau` of this folder, as `neoc` would: in its first VM, and in another one with the same grants.
    fn run(allowed: &[&str], folder: &Path, script: &str) -> [Result<(), String>; 2] {
        let main = folder.join("main.luau");
        [false, true].map(|is_other_vm| {
            let start_directory = StartDirectory::of_process();
            let permissions = grants(allowed, &main)?;
            let shared = permissions.of_all_vms();
            let origins = shared.native_origins();
            let files = ScriptFiles::without_sources(start_directory.clone(), origins);
            let permissions = if is_other_vm {
                shared.for_other_vm()
            } else {
                permissions
            };
            let other_vms = OtherVms {
                start_directory,
                permissions: shared,
                wants_native_code: true,
            };
            let mut vm = new_vm(files, permissions, other_vms)?;
            let name = [b"@", main.as_os_str().as_encoded_bytes()].concat();
            let result = vm.run(&CString::new(name).unwrap(), script.as_bytes());
            result.map_err(|error| error.to_string())
        })
    }

    /// The script runs if there is no `refusal`, and else fails with it.
    fn check(allowed: &[&str], folder: &Path, script: &str, refusal: Option<&str>) {
        for result in run(allowed, folder, script) {
            let is_as_expected = match (&result, refusal) {
                (Ok(()), None) => true,
                (Err(error), Some(reason)) => error.contains(reason),
                _ => false,
            };
            assert!(
                is_as_expected,
                "{allowed:?}, {script}: {result:?}, not {refusal:?}"
            );
        }
    }

    #[test]
    fn neoc_has_no_modules_of_its_own() {
        let folder = tempfile::tempdir().unwrap();
        for alias in ["rust", "std", "neoc", "lute"] {
            let script = format!("require('@{alias}/std')");
            let refusal = format!("@{alias} is not a valid alias");
            check(&[], folder.path(), &script, Some(&refusal));
        }
    }

    #[test]
    fn a_project_can_have_every_alias() {
        let folder = tempfile::tempdir().unwrap();
        let aliases = r#"{ "aliases": { "rust": "./installed", "std": "./installed", "neoc": "./installed" } }"#;
        fs::write(folder.path().join(".luaurc"), aliases).unwrap();
        let installed = folder.path().join("installed");
        fs::create_dir(&installed).unwrap();
        fs::write(installed.join("std.luau"), "return 'installed'").unwrap();
        for alias in ["rust", "std", "neoc"] {
            let script = format!("assert(require('@{alias}/std') == 'installed')");
            check(&[], folder.path(), &script, None);
        }
    }

    #[test]
    fn a_name_with_an_at_sign_that_neoc_does_not_have_is_an_error() {
        let folder = tempfile::tempdir().unwrap();
        let script = folder.path().join("main.luau");
        for name in ["@none/such", "@rust/std", "@rust/std/fs", "@neoc"] {
            let error = grants(&["pears", name], &script).err().unwrap();
            let expected =
                format!("--allow: there is no module `{name}` to allow, only: @neoc/stdio");
            assert!(error.starts_with(&expected), "{error}");
        }
    }

    #[test]
    fn a_grant_for_the_input_is_for_nothing_else() {
        let folder = tempfile::tempdir().unwrap();
        let script = folder.path().join("main.luau");
        let files =
            ScriptFiles::without_sources(StartDirectory::of_process(), NativeOrigins::default());
        let input = files.module_for_input().unwrap();
        let native = Some("stdio/native.luau");
        for (allowed, may_read, may_load) in [
            (&[][..], false, false),
            (&["@neoc/stdio"], true, false),
            (&["stdio"], false, true),
        ] {
            let grants = grants(allowed, &script).unwrap();
            for grants in [grants.of_all_vms().for_other_vm(), grants] {
                assert_eq!(grants.is_allowed(input, None), may_read, "{allowed:?}");
                assert_eq!(grants.is_allowed("stdio", native), may_load, "{allowed:?}");
            }
        }
    }

    #[test]
    fn a_native_module_needs_a_grant_before_it_is_opened() {
        let folder = tempfile::tempdir().unwrap();
        let pears = folder.path().join("pears");
        fs::create_dir(&pears).unwrap();
        fs::write(pears.join("native.luau"), "return nil").unwrap();
        fs::write(pears.join(neoc_module::files::library()), "no library").unwrap();
        let script = "require('./pears/native')";
        let denied = "permission denied for module `pears`";
        check(&[], folder.path(), script, Some(denied));
        for result in run(&["pears"], folder.path(), script) {
            let error = result.unwrap_err();
            assert!(!error.contains("permission denied"), "{error}");
            assert!(error.contains(&neoc_module::files::library()), "{error}");
        }
    }
}
