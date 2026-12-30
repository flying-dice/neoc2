//! A host with nothing of Lute's or Rust's: only what loads a script, its files, and the native modules that it is allowed. The tests look
//! at what its programs link.
//!
//! Each program runs the script that its first argument names, or the installer beside it if that is `install`. As with `neoc`, the script
//! gets that and all behind it as `...`, and native modules can get them too if the program offers that. `NEOC_ALLOW` has the native modules
//! that it may load, with commas between them. For any other one, only the program that asks does so: it writes `allow NAME? ` to stderr,
//! and only the line `y` on stdin allows it.

use std::{
    env,
    error::Error,
    ffi::{CString, OsString},
    fs,
    io::{self, Write},
    iter, panic,
    path::Path,
    thread,
};

use luau_vm::{
    CountingAllocator, FLUSH_LIMIT, NativeOffer, Permissions, Vm, flush_native_libraries,
    flush_output, reserve_input,
};
use neoc_disk::{Disk, NativeOrigins, StartDirectory};
use neoc_packages::installer;

/// So that Luau collects large values of native modules in time.
#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

#[derive(Clone)]
struct Allowed {
    names: String,
    /// Whether somebody is asked about a module that is not named.
    asks: bool,
}

impl Permissions for Allowed {
    fn is_allowed(&self, module: &str, _: Option<&str>) -> bool {
        self.names.split(',').any(|allowed| allowed == module)
    }

    fn ask(&self, module: &str, _: Option<&str>, _: &str) -> Result<(), String> {
        let denied = || format!("permission denied for {module}");
        if !self.asks {
            return Err(denied());
        }
        // Kept until the answer is read, so that nothing else gets it.
        let _input = reserve_input().ok_or_else(|| format!("cannot ask for {module}"))?;
        let mut stderr = io::stderr();
        let mut answer = String::new();
        // One line only. What came with it stays in Rust's stdin, from which scripts read too.
        let result = write!(stderr, "allow {module}? ")
            .and_then(|()| stderr.flush())
            .and_then(|()| io::stdin().read_line(&mut answer));
        if result.is_ok() && answer == "y\n" {
            Ok(())
        } else {
            Err(denied())
        }
    }
}

/// What all VMs of a run get, however deep they are in each other.
#[derive(Clone)]
struct Setup {
    start_directory: StartDirectory,
    native_origins: NativeOrigins,
    allowed: Allowed,
    offers: &'static [NativeOffer],
}

impl Setup {
    fn new_vm(&self) -> Result<Vm, luau_vm::Error> {
        let disk = Disk::new(self.start_directory.clone(), self.native_origins.clone());
        let mut vm = Vm::new()?;
        vm.add_require(disk.with_bare_packages(), &[], self.allowed.clone())?;
        vm.offer_to_native_modules(self.offers);
        let of_child = self.clone();
        // Only a module that got `create_vm` can use this.
        vm.add_child_vms(move || of_child.new_vm());
        Ok(vm)
    }
}

type Outcome = Result<(), Box<dyn Error + Send + Sync>>;

/// Runs the script, whose native modules get these functions of neoc, or installs packages for a host that has these.
pub fn run(offers: &'static [NativeOffer]) -> Result<(), Box<dyn Error>> {
    run_host(offers, false)
}

/// As [`run`], but asks about a module that it may not load.
pub fn run_asking(offers: &'static [NativeOffer]) -> Result<(), Box<dyn Error>> {
    run_host(offers, true)
}

fn run_host(offers: &'static [NativeOffer], asks: bool) -> Result<(), Box<dyn Error>> {
    let mut arguments = env::args_os().skip(1);
    let file = arguments.next().ok_or("which script?")?;
    if file == "install" {
        match installer::run(arguments, "", &NativeOffer::names(offers).join(","))? {}
    }
    let of_script: Vec<_> = iter::once(file).chain(arguments).collect();
    let setup = Setup {
        start_directory: StartDirectory::of_process(),
        native_origins: NativeOrigins::default(),
        allowed: Allowed {
            names: env::var("NEOC_ALLOW").unwrap_or_default(),
            asks,
        },
        offers,
    };
    // The first thread can have less stack than a VM needs.
    let thread = thread::Builder::new().stack_size(Vm::STACK_SIZE);
    let thread = thread.spawn(move || run_script(&setup, &of_script))?;
    let outcome = thread
        .join()
        .unwrap_or_else(|panic| panic::resume_unwind(panic));
    // The VMs are gone, and what a library freed with them can have written something. First what scripts have printed gets out, and then
    // what libraries still have on the way.
    flush_output();
    flush_native_libraries(FLUSH_LIMIT);
    outcome.map_err(|error| error as _)
}

/// The first argument is the script.
fn run_script(setup: &Setup, arguments: &[OsString]) -> Outcome {
    let file = Path::new(&arguments[0]);
    let disk = Disk::new(setup.start_directory.clone(), setup.native_origins.clone());
    let name = disk.name_of_script(file).ok_or("no such script")?;
    // As `neoc` does, which also takes a pipe.
    let source = fs::read(file)?;
    let name = CString::new([b"@", name.as_os_str().as_encoded_bytes()].concat())?;
    let arguments: Vec<_> = arguments
        .iter()
        .map(|text| text.as_encoded_bytes())
        .collect();
    Ok(setup
        .new_vm()?
        .run_with_arguments(&name, &source, &arguments)?)
}
