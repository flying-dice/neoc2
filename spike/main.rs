//! Linux proof of concept with no embedded providers.
use luau_vm::{NativeOffer, Permissions, Vm};
use neoc_disk::{Disk, StartDirectory};
use std::{env, ffi::CString, fs, path::Path, process::ExitCode};
type Outcome<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
const OFFERS: &[NativeOffer] = NativeOffer::TASKS;

#[global_allocator]
static ALLOCATOR: luau_vm::CountingAllocator = luau_vm::CountingAllocator;

struct Allow(String);
impl Permissions for Allow {
    fn is_allowed(&self, name: &str, _: Option<&str>) -> bool {
        self.0
            .split(',')
            .map(str::trim)
            .any(|n| !n.is_empty() && n == name)
    }
    fn ask(&self, name: &str, _: Option<&str>, _: &str) -> Result<(), String> {
        Err(format!("permission denied for {name}"))
    }
}

fn main() -> Outcome<ExitCode> {
    let mut args = env::args_os().skip(1);
    let file = args.next().ok_or("expected script or install")?;
    if file == "install" {
        match neoc_packages::installer::run(args, "", &NativeOffer::names(OFFERS).join(","))? {}
    }
    std::thread::Builder::new()
        .stack_size(Vm::STACK_SIZE)
        .spawn(move || run(Path::new(&file)))?
        .join()
        .map_err(|_| "VM thread panicked")?
}

fn run(file: &Path) -> Outcome<ExitCode> {
    let disk = Disk::new(StartDirectory::of_process(), Default::default()).with_bare_packages();
    let path = disk.name_of_script(file).ok_or("cannot locate script")?;
    let source = fs::read(file)?;
    let name = CString::new([b"@", path.as_os_str().as_encoded_bytes()].concat())?;
    let mut vm = Vm::new()?;
    vm.offer_to_native_modules(OFFERS);
    vm.add_require(disk, &[], Allow(env::var("NEOC_ALLOW").unwrap_or_default()))?;
    vm.run(&name, &source).map_err(|e| format!("{e:?}"))?;
    Ok(ExitCode::SUCCESS)
}
